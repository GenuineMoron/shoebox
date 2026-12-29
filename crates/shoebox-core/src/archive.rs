//! Prints on disk: numbered files, one log per batch, nothing overwritten and nothing lost by accident.
//!
//! Removing a print moves its files into `.removed` inside the batch, so it can always come back
//! until someone empties it on purpose.

use std::fs;
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard};

use rustix::fs::{Advice, FlockOperation, fadvise, flock, statvfs};
use rustix::io::Errno;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use sha2::{Digest, Sha256};

pub(crate) const LOG: &str = "batch.json";
pub(crate) const PREVIEWS: &str = ".previews";
/// The log as it was before the last change, in case the drive loses power while it's being replaced.
const LOG_BEFORE: &str = "batch.before.json";
/// Whoever holds this file's lock may change the log beside it. The one beside the batches is for
/// anything that moves files about.
const TURN: &str = ".turn";
/// Held by the window that has the archive open.
const OPEN: &str = ".open";
pub(crate) const REMOVED: &str = ".removed";
/// Remembers the highest number once the batch that used it is gone.
pub(crate) const HIGHEST: &str = ".highest-number";
pub(crate) const MASTERS: &str = "1 Masters";
/// The kinds of file a back can be.
const BACKS: [&str; 6] = ["jpg", "jpeg", "png", "tif", "tiff", "webp"];
const SPACE_TO_KEEP: u64 = 5_000_000_000;

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Saved {
    pub file: String,
    pub bytes: u64,
    pub sha256: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Print {
    pub id: String,
    pub scanned: String,
    #[serde(default)]
    pub warnings: Vec<String>,
    pub front: Saved,
    /// Pictures brought in from elsewhere may have none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub back: Option<Saved>,
    /// Quarter turns clockwise that make the picture upright. The master itself is never turned.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub turn: u8,
    /// The same for the back, so its writing can be read.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub back_turn: u8,
    /// The turns have been worked out, or someone chose them.
    #[serde(default)]
    pub upright: bool,
    /// What someone knows about it, in their own words.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub note: String,
    /// When it was taken, as they wrote it: "about 1985", "summer 1972", "12 March 1990".
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub when: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub place: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub people: Vec<String>,
    #[serde(flatten)]
    pub(crate) other: Map<String, Value>,
}

fn is_zero(turn: &u8) -> bool {
    *turn == 0
}

impl Print {
    /// Take on everything people have said and chosen about another print, but not its files.
    pub fn describe_as(&mut self, other: &Self) {
        self.note.clone_from(&other.note);
        self.when.clone_from(&other.when);
        self.place.clone_from(&other.place);
        self.people.clone_from(&other.people);
        (self.turn, self.back_turn, self.upright) = (other.turn, other.back_turn, other.upright);
    }

    pub fn bytes(&self) -> u64 {
        self.files().map(|file| file.bytes).sum()
    }

    /// The front, then the back if there is one.
    pub fn files(&self) -> impl Iterator<Item = &Saved> {
        [&self.front].into_iter().chain(&self.back)
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Log {
    pub name: String,
    #[serde(default)]
    pub note: String,
    /// Whose photos these are, when they come from someone else.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub from: String,
    pub started: String,
    pub prints: Vec<Print>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub removed: Vec<Print>,
    /// Numbers of prints that were deleted for good, so they are never given out again.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    retired: Vec<String>,
    #[serde(flatten)]
    pub(crate) other: Map<String, Value>,
}

/// One side of a print, ready to be written.
pub struct File {
    pub data: Vec<u8>,
    /// Such as `tif` or `jpg`.
    pub kind: &'static str,
    /// A small JPEG for the screen.
    pub preview: Vec<u8>,
}

pub struct Files {
    pub front: File,
    pub back: Option<File>,
}

#[derive(Debug, Clone)]
pub struct Archive {
    root: PathBuf,
}

impl Archive {
    pub fn open(root: impl Into<PathBuf>) -> io::Result<Self> {
        let archive = Self { root: root.into() };
        fs::create_dir_all(archive.masters())?;
        Ok(archive)
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    pub(crate) fn masters(&self) -> PathBuf {
        self.root.join(MASTERS)
    }

    /// Every batch that can be read, newest first.
    pub fn batches(&self) -> io::Result<Vec<Batch>> {
        self.look().map(|(batches, _)| batches)
    }

    /// Every batch, newest first, and anything about them that someone needs to sort out.
    pub fn look(&self) -> io::Result<(Vec<Batch>, Vec<String>)> {
        // Nothing may be half-way between two batches while they are read.
        let _turn = take_turn(&self.masters())?;
        let (mut batches, mut problems) = (Vec::new(), Vec::new());
        for entry in fs::read_dir(self.masters())? {
            let folder = entry?.path();
            if !has_log(&folder) {
                continue;
            }
            match Batch::open(folder) {
                Ok(batch) => batches.push(batch),
                Err(error) => problems.push(error.to_string()),
            }
        }
        batches.iter().try_for_each(Batch::finish_shift)?;
        problems.extend(settle(&batches)?);
        batches.iter().try_for_each(Batch::take_in_strays)?;
        batches.sort_by_key(|batch| std::cmp::Reverse(batch.log().started.clone()));
        Ok((batches, problems))
    }

    /// Keep other windows out for as long as the file is held.
    pub fn hold(&self) -> io::Result<fs::File> {
        let file = fs::File::create(self.masters().join(OPEN))?;
        match flock(&file, FlockOperation::NonBlockingLockExclusive) {
            Err(Errno::WOULDBLOCK) => Err(io::Error::other("These prints are already open in another window.")),
            // Some network drives can't lock files, and that's no reason to refuse them.
            _ => Ok(file),
        }
    }

    pub fn create(&self, name: &str) -> io::Result<Batch> {
        let safe: String =
            name.trim().chars().map(|c| if c.is_control() || r#"\/:*?"<>|"#.contains(c) { '-' } else { c }).collect();
        let safe = safe.trim_matches(['.', ' ']);
        if safe.is_empty() {
            return Err(io::Error::other("Give the batch a name, such as Blue album 1985."));
        }
        // A batch keeps its folder when it is renamed, so the folder may belong to another one by now.
        for number in 1.. {
            let folder = self.masters().join(if number == 1 { safe.to_owned() } else { format!("{safe} ({number})") });
            if !has_log(&folder) {
                fs::create_dir_all(&folder)?;
                write_log(&folder, &Log { name: name.trim().into(), started: now(), ..Log::default() })?;
                return Batch::open(folder);
            }
            if let Ok(batch) = Batch::open(folder)
                && batch.log().name == name.trim()
            {
                return Ok(batch);
            }
        }
        unreachable!("there is always another number")
    }

    /// Delete a batch that has nothing in it, not even removed prints.
    pub fn delete(&self, batch: &Batch) -> io::Result<()> {
        if !batch.log().removed.is_empty() {
            return Err(io::Error::other(
                "Its removed prints are still here. Put them back or delete them for good first.",
            ));
        }
        if !batch.log().prints.is_empty() {
            return Err(io::Error::other("Remove its prints first."));
        }
        let folder = batch.folder();
        for entry in fs::read_dir(folder)? {
            let name = entry?.file_name().to_string_lossy().into_owned();
            if ![LOG, LOG_BEFORE, TURN, PREVIEWS, REMOVED].contains(&name.as_str()) {
                return Err(io::Error::other(format!(
                    "There is still a file called {name} in its folder. Move it first."
                )));
            }
        }
        replace(&self.masters().join(HIGHEST), (self.next_number()? - 1).to_string().as_bytes())?;
        for ours in [PREVIEWS, REMOVED] {
            ignore_missing(fs::remove_dir_all(folder.join(ours)))?;
        }
        for ours in [TURN, LOG_BEFORE, LOG] {
            ignore_missing(fs::remove_file(folder.join(ours)))?;
        }
        fs::remove_dir(folder)
    }

    /// One more than the highest number ever used.
    pub fn next_number(&self) -> io::Result<u32> {
        let mut highest = fs::read_to_string(self.masters().join(HIGHEST))
            .ok()
            .and_then(|number| number.trim().parse().ok())
            .unwrap_or(0);
        let number = |id: &str| id.strip_prefix("FP-")?.parse().ok();
        for batch in self.batches()? {
            let log = batch.log();
            let ids = log.prints.iter().chain(&log.removed).map(|print| &print.id).chain(&log.retired);
            highest = ids.filter_map(|id| number(id)).chain([highest]).max().unwrap_or(0);
        }
        // Then the files themselves. A scan that was cut off can leave a back on its own, and a log
        // may be unreadable.
        for folder in fs::read_dir(self.masters())? {
            let folder = folder?.path();
            for folder in [folder.join(REMOVED), folder] {
                for entry in fs::read_dir(folder).into_iter().flatten() {
                    let name = entry?.file_name();
                    let id = name.to_str().and_then(|name| name.rsplit_once('-'));
                    highest = id.and_then(|(id, _)| number(id)).unwrap_or(0).max(highest);
                }
            }
        }
        Ok(highest + 1)
    }

    pub fn free_space(&self) -> u64 {
        statvfs(&self.root).map_or(0, |space| space.f_bavail * space.f_frsize)
    }

    pub fn has_room(&self) -> bool {
        self.free_space() > SPACE_TO_KEEP
    }
}

pub struct Batch {
    folder: PathBuf,
    log: Mutex<Log>,
}

impl Batch {
    fn open(folder: PathBuf) -> io::Result<Self> {
        let log = read_log(&folder)?;
        Ok(Self { folder, log: Mutex::new(log) })
    }

    pub fn folder(&self) -> &Path {
        &self.folder
    }

    pub fn log(&self) -> MutexGuard<'_, Log> {
        self.log.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// Where the small picture of a file is, or the file itself for scans that never had one.
    pub fn picture(&self, file: &Saved, removed: bool) -> PathBuf {
        let folder = if removed { self.folder.join(REMOVED) } else { self.folder.clone() };
        let preview = folder.join(PREVIEWS).join(preview_name(&file.file));
        if preview.exists() { preview } else { folder.join(&file.file) }
    }

    /// Write a print to the drive, read it back, then log it. When this returns, it is safe.
    ///
    /// The front goes last. A front that isn't in the log yet can then be taken in later, knowing
    /// that its back is there too.
    pub fn save(&self, mut print: Print, files: &Files) -> io::Result<Print> {
        fs::create_dir_all(self.folder.join(PREVIEWS))?;
        print.back = files
            .back
            .as_ref()
            .map(|back| self.store(&format!("{}-back.{}", print.id, back.kind), back))
            .transpose()?;
        print.front = self.store(&format!("{}-front.{}", print.id, files.front.kind), &files.front)?;
        self.change(|log| insert(&mut log.prints, print.clone()))?;
        Ok(print)
    }

    fn store(&self, name: &str, File { data, preview, .. }: &File) -> io::Result<Saved> {
        let (target, part) = (self.folder.join(name), self.folder.join(format!("{name}.part")));
        if target.exists() {
            return Err(io::Error::other(format!("{name} already exists, so nothing was overwritten.")));
        }
        let mut file = fs::File::create(&part)?;
        file.write_all(data)?;
        file.sync_all()?;
        let sha256 = hex(&Sha256::digest(data));
        if fingerprint(&part)? != sha256 {
            fs::remove_file(&part)?;
            return Err(io::Error::other(format!(
                "{name} did not read back correctly. Check the drive and its cable."
            )));
        }
        fs::write(self.folder.join(PREVIEWS).join(preview_name(name)), preview)?;
        fs::rename(&part, &target)?;
        settle_folder(&self.folder);
        Ok(Saved { file: name.into(), bytes: data.len() as u64, sha256 })
    }

    /// Every change starts from what is on the drive, never from memory: a scan can be saving
    /// prints while someone renames the batch, and neither may undo the other.
    fn change<R>(&self, edit: impl FnOnce(&mut Log) -> R) -> io::Result<R> {
        let mut log = self.log();
        let _turn = take_turn(&self.folder)?;
        let mut edited = read_log(&self.folder)?;
        let result = edit(&mut edited);
        write_log(&self.folder, &edited)?;
        *log = edited;
        Ok(result)
    }

    /// Catch up with what is on the drive.
    pub fn reread(&self) -> io::Result<()> {
        let mut log = self.log();
        *log = read_log(&self.folder)?;
        Ok(())
    }

    /// Put prints back in the list whose files are here but which it doesn't mention.
    fn take_in_strays(&self) -> io::Result<()> {
        let mut strays = Vec::new();
        for entry in fs::read_dir(&self.folder)? {
            let entry = entry?;
            let name = entry.file_name().to_string_lossy().into_owned();
            let Some((id, kind)) = name.split_once("-front.") else { continue };
            let known = {
                let log = self.log();
                let mut ids = log.prints.iter().chain(&log.removed).map(|print| &print.id).chain(&log.retired);
                ids.any(|known| known == id)
            };
            if known || !id.starts_with("FP-") || kind.ends_with("part") {
                continue;
            }
            let saved = |file: String| -> io::Result<Saved> {
                let path = self.folder.join(&file);
                Ok(Saved { bytes: fs::metadata(&path)?.len(), sha256: fingerprint(&path)?, file })
            };
            let back =
                BACKS.iter().map(|kind| format!("{id}-back.{kind}")).find(|back| self.folder.join(back).exists());
            let back = back.map(saved).transpose()?;
            let scanned = jiff::Timestamp::try_from(entry.metadata()?.modified()?).map_err(io::Error::other)?;
            let scanned = written(&scanned.to_zoned_datetime(jiff::tz::TimeZone::system()));
            strays.push(Print { id: id.to_owned(), scanned, front: saved(name.clone())?, back, ..Print::default() });
        }
        if strays.is_empty() {
            return Ok(());
        }
        self.change(|log| {
            for print in strays {
                // It may have been saved properly while its fingerprint was being taken.
                if !log.prints.iter().chain(&log.removed).any(|known| known.id == print.id) {
                    insert(&mut log.prints, print);
                }
            }
        })
    }

    /// Change what is known about some prints. The scans themselves are never touched.
    pub fn edit(&self, ids: &[String], edit: impl Fn(&mut Print)) -> io::Result<()> {
        self.change(|log| log.prints.iter_mut().filter(|print| ids.contains(&print.id)).for_each(edit))
    }

    /// Move prints to another batch, keeping their numbers.
    pub fn give(&self, ids: &[String], other: &Self) -> io::Result<()> {
        if self.folder == other.folder {
            return Ok(());
        }
        let _turn = self.take_everyones_turn()?;
        let moving: Vec<Print> = self.log().prints.iter().filter(|print| ids.contains(&print.id)).cloned().collect();
        // Both logs name the prints until every file has moved, so if the power goes in the
        // middle, `settle` can see what was happening and finish it.
        other.change(|log| moving.iter().for_each(|print| insert(&mut log.prints, print.clone())))?;
        for print in &moving {
            move_files(print, &self.folder, &other.folder)?;
        }
        self.change(|log| log.prints.retain(|print| !moving.iter().any(|moved| moved.id == print.id)))
    }

    /// Set prints aside. They can come back with `restore`.
    pub fn remove(&self, ids: &[String]) -> io::Result<()> {
        self.shift(ids, "", REMOVED, |log| (&mut log.prints, &mut log.removed))
    }

    pub fn restore(&self, ids: &[String]) -> io::Result<()> {
        self.shift(ids, REMOVED, "", |log| (&mut log.removed, &mut log.prints))
    }

    fn shift(
        &self,
        ids: &[String],
        from: &str,
        to: &str,
        lists: impl Fn(&mut Log) -> (&mut Vec<Print>, &mut Vec<Print>),
    ) -> io::Result<()> {
        let _turn = self.take_everyones_turn()?;
        let (from, to) = (self.folder.join(from), self.folder.join(to));
        let moving: Vec<Print> =
            lists(&mut self.log().clone()).0.iter().filter(|print| ids.contains(&print.id)).cloned().collect();
        for print in &moving {
            move_files(print, &from, &to)?;
        }
        self.change(|log| {
            let (source, target) = lists(log);
            source.retain(|print| !moving.iter().any(|moved| moved.id == print.id));
            moving.iter().for_each(|print| insert(target, print.clone()));
        })
    }

    /// Finish a `remove` or `restore` that was cut off: the files say where the print was going.
    fn finish_shift(&self) -> io::Result<()> {
        let (here, removed) = (self.folder.clone(), self.folder.join(REMOVED));
        let log = self.log().clone();
        let moved = |prints: &[Print], from: &Path, to: &Path| -> Vec<Print> {
            let gone = |print: &&Print| !from.join(&print.front.file).exists() && to.join(&print.front.file).exists();
            prints.iter().filter(gone).cloned().collect()
        };
        let (out, back) = (moved(&log.prints, &here, &removed), moved(&log.removed, &removed, &here));
        if out.is_empty() && back.is_empty() {
            return Ok(());
        }
        out.iter().try_for_each(|print| move_files(print, &here, &removed))?;
        back.iter().try_for_each(|print| move_files(print, &removed, &here))?;
        self.change(|log| {
            log.prints.retain(|print| !out.iter().any(|moved| moved.id == print.id));
            log.removed.retain(|print| !back.iter().any(|moved| moved.id == print.id));
            out.into_iter().for_each(|print| insert(&mut log.removed, print));
            back.into_iter().for_each(|print| insert(&mut log.prints, print));
        })
    }

    /// Delete removed prints for good. Their numbers are never used again.
    pub fn empty_removed(&self) -> io::Result<()> {
        let _turn = self.take_everyones_turn()?;
        self.reread()?;
        let gone = self.log().removed.clone();
        if gone.is_empty() {
            return Ok(());
        }
        let folder = self.folder.join(REMOVED);
        for file in gone.iter().flat_map(Print::files) {
            ignore_missing(fs::remove_file(folder.join(&file.file)))?;
            ignore_missing(fs::remove_file(folder.join(PREVIEWS).join(preview_name(&file.file))))?;
        }
        self.change(|log| {
            log.removed.retain(|print| !gone.iter().any(|gone| gone.id == print.id));
            log.retired.extend(gone.into_iter().map(|print| print.id));
        })
    }

    /// Say whose photos these are.
    pub fn belongs_to(&self, from: &str) -> io::Result<()> {
        self.change(|log| log.from = from.trim().to_owned())
    }

    pub fn rename(&self, name: &str) -> io::Result<()> {
        self.change(|log| log.name = name.trim().to_owned())
    }

    /// Read a file back, and say what's wrong if it isn't exactly what was saved.
    pub fn problem_with(&self, file: &Saved) -> Option<String> {
        match fingerprint(&self.folder.join(&file.file)) {
            Ok(now) if now == file.sha256 => None,
            Ok(_) => Some(format!("{} has changed or is damaged", file.file)),
            Err(_) => Some(format!("{} is missing", file.file)),
        }
    }

    /// Files that are missing or no longer match their fingerprints.
    pub fn problems(&self) -> Vec<String> {
        let log = self.log().clone();
        log.prints.iter().flat_map(Print::files).filter_map(|file| self.problem_with(file)).collect()
    }

    /// The turn to move files, which only one part of Shoebox may have at a time.
    fn take_everyones_turn(&self) -> io::Result<fs::File> {
        take_turn(self.folder.parent().unwrap_or(&self.folder))
    }
}

/// Wait for the lock in a folder. It is let go when the file is dropped.
fn take_turn(folder: &Path) -> io::Result<fs::File> {
    let turn = fs::File::create(folder.join(TURN))?;
    flock(&turn, FlockOperation::LockExclusive)?;
    Ok(turn)
}

/// Keep a list in the order of its numbers.
fn insert(prints: &mut Vec<Print>, print: Print) {
    match prints.binary_search_by(|other| other.id.cmp(&print.id)) {
        Ok(place) => prints[place] = print,
        Err(place) => prints.insert(place, print),
    }
}

/// Move a print's files and previews. Files that have already moved are left where they are.
fn move_files(print: &Print, from: &Path, to: &Path) -> io::Result<()> {
    fs::create_dir_all(to.join(PREVIEWS))?;
    for file in print.files() {
        let (source, target) = (from.join(&file.file), to.join(&file.file));
        if source.exists() {
            if target.exists() {
                return Err(io::Error::other(format!("{} is already there, so nothing was moved.", target.display())));
            }
            fs::rename(source, target)?;
        }
        let preview = Path::new(PREVIEWS).join(preview_name(&file.file));
        ignore_missing(fs::rename(from.join(&preview), to.join(&preview)))?;
    }
    [from, to].into_iter().for_each(settle_folder);
    Ok(())
}

/// Finish a move that was cut off half-way: the print is named in two logs, and some of its files
/// may still be in the batch it was leaving. Two different prints with one number are left alone,
/// and mentioned.
fn settle(batches: &[Batch]) -> io::Result<Vec<String>> {
    let mut clashes = Vec::new();
    for (place, batch) in batches.iter().enumerate() {
        for other in &batches[place + 1..] {
            let (mine, theirs) = (batch.log().prints.clone(), other.log().prints.clone());
            let shared = mine.iter().filter_map(|print| Some((print, theirs.iter().find(|twin| twin.id == print.id)?)));
            let (halves, clashing): (Vec<_>, Vec<_>) =
                shared.partition(|(print, twin)| print.front.sha256 == twin.front.sha256);
            for (print, _) in &halves {
                move_files(print, &other.folder, &batch.folder)?;
            }
            if !halves.is_empty() {
                other.change(|log| log.prints.retain(|twin| !halves.iter().any(|(print, _)| print.id == twin.id)))?;
            }
            if let Some((print, _)) = clashing.first() {
                clashes.push(format!(
                    "\u{201c}{}\u{201d} and \u{201c}{}\u{201d} both have a print called {}. Move one of their folders out of \u{201c}{MASTERS}\u{201d}, then use Bring in photos to add it.",
                    batch.log().name,
                    other.log().name,
                    print.id
                ));
            }
        }
    }
    Ok(clashes)
}

fn has_log(folder: &Path) -> bool {
    [LOG, LOG_BEFORE].iter().any(|log| folder.join(log).is_file())
}

fn ignore_missing(done: io::Result<()>) -> io::Result<()> {
    done.or_else(|error| if error.kind() == io::ErrorKind::NotFound { Ok(()) } else { Err(error) })
}

/// Make sure new names in a folder survive a power cut. Some kinds of drive can't, and that's fine.
fn settle_folder(folder: &Path) {
    let _ = fs::File::open(folder).and_then(|folder| folder.sync_all());
}

/// Swap a file for a new version, so that there is a whole one there at every moment.
fn replace(path: &Path, data: &[u8]) -> io::Result<()> {
    let part = path.with_extension("part");
    let mut file = fs::File::create(&part)?;
    file.write_all(data)?;
    file.sync_all()?;
    fs::rename(part, path)?;
    path.parent().into_iter().for_each(settle_folder);
    Ok(())
}

pub(crate) fn preview_name(file: &str) -> String {
    format!("{}.jpg", file.rsplit_once('.').map_or(file, |(stem, _)| stem))
}

fn read_log(folder: &Path) -> io::Result<Log> {
    let read = |name: &str| -> io::Result<Log> {
        let path = folder.join(name);
        let problem = |why: String| io::Error::other(format!("{} can't be read: {why}.", path.display()));
        let data = fs::read(&path).map_err(|error| problem(error.to_string()))?;
        let log: Log = serde_json::from_slice(&data).map_err(|error| problem(error.to_string()))?;
        // A log from someone else must not be able to point at files outside its own folder.
        let bad = |name: &&str| name.is_empty() || *name == ".." || name.contains(['/', '\\']);
        let names = |print: &Print| {
            let mut names = print.files().map(|file| file.file.as_str()).chain([print.id.as_str()]);
            names.find(bad).map(str::to_owned)
        };
        match log.prints.iter().chain(&log.removed).find_map(names) {
            Some(name) => Err(problem(format!("{name:?} isn't a name it can use"))),
            None => Ok(log),
        }
    };
    read(LOG).or_else(|error| read(LOG_BEFORE).map_err(|_| error))
}

fn write_log(folder: &Path, log: &Log) -> io::Result<()> {
    let path = folder.join(LOG);
    // Only a log that can be read is worth falling back on.
    if let Ok(data) = fs::read(&path)
        && serde_json::from_slice::<Log>(&data).is_ok()
    {
        replace(&folder.join(LOG_BEFORE), &data)?;
    }
    replace(&path, &serde_json::to_vec_pretty(log)?)
}

/// Reads what the drive holds, not the copy Linux still has in memory.
pub(crate) fn fingerprint(path: &Path) -> io::Result<String> {
    let mut file = fs::File::open(path)?;
    let _ = fadvise(&file, 0, None, Advice::DontNeed);
    let (mut digest, mut buffer) = (Sha256::new(), vec![0; 1 << 20]);
    loop {
        match file.read(&mut buffer)? {
            0 => return Ok(hex(&digest.finalize())),
            count => digest.update(&buffer[..count]),
        }
    }
}

pub(crate) fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

pub fn now() -> String {
    written(&jiff::ZonedDateTime::now())
}

fn written(time: &jiff::ZonedDateTime) -> String {
    time.strftime("%Y-%m-%dT%H:%M:%S%:z").to_string()
}
