//! A second copy of the archive, on another drive or a server, that checks itself.
//!
//! The copy has the same `1 Masters` folder as the archive, so it can be opened in its place. A
//! file only gets its real name there after it has been read back and matches the fingerprint in
//! the log, so damage in the archive cannot travel. Nothing in the copy is ever deleted: what was
//! deleted for good in the archive moves to the copy's `Deleted` folder.

mod folder;
mod server;

use std::collections::{HashMap, HashSet};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

use ff680w::Stop;
use sha2::{Digest, Sha256};

use crate::archive::{Archive, HIGHEST, LOG, Log, MASTERS, PREVIEWS, Print, REMOVED, fingerprint, hex, preview_name};

const DELETED: &str = "Deleted";
/// The only folders of a copy that are ours to look in.
const OURS: [&str; 2] = [MASTERS, DELETED];
const PART: &str = ".part";
const DAMAGED: &str = ".damaged";

/// Where the second copy lives.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Place {
    Folder(PathBuf),
    Server { host: String, folder: String },
}

impl Place {
    /// Read `/mnt/usb/Photos`, `~/Photos` or `server:folder/Photos`.
    pub fn read(text: &str) -> Option<Place> {
        let text = text.trim();
        if text.starts_with('/') {
            return Some(Place::Folder(text.into()));
        }
        if let Some(rest) = text.strip_prefix("~/") {
            return Some(Place::Folder(Path::new(&std::env::var_os("HOME")?).join(rest)));
        }
        let (host, folder) = text.split_once(':')?;
        let folder = folder.strip_prefix("~/").unwrap_or(folder);
        let folder = match folder.trim_end_matches('/') {
            "" | "~" | "." => return None,
            // So that no command mistakes it for an option.
            folder if folder.starts_with('-') => format!("./{folder}"),
            folder => folder.to_owned(),
        };
        let plain_host =
            !host.is_empty() && !host.starts_with('-') && !host.contains(|c: char| c == '/' || c.is_whitespace());
        plain_host.then(|| Place::Server { host: host.to_owned(), folder })
    }

    /// The place as someone would type it, with a file in it.
    fn spell(&self, path: &str) -> String {
        match self {
            Place::Folder(folder) => folder.join(path).display().to_string(),
            Place::Server { host, folder } => format!("{host}:{folder}/{path}"),
        }
    }
}

#[derive(Debug)]
pub struct Copied {
    /// Masters written this time.
    pub files: usize,
    pub bytes: u64,
    /// Files now safe in the copy.
    pub everything: usize,
}

/// What has to be possible wherever the copy lives. Paths are inside the copy, with `/`.
trait Far {
    /// Every file and its size.
    fn files(&mut self) -> io::Result<HashMap<String, u64>>;
    /// What the drive holds for each file that can be read.
    fn fingerprints(&mut self, paths: &[String]) -> io::Result<HashMap<String, String>>;
    fn read(&mut self, path: &str) -> io::Result<Vec<u8>>;
    /// Write a file and make sure it is on the drive.
    fn write(&mut self, source: &Path, path: &str) -> io::Result<()>;
    fn rename(&mut self, from: &str, to: &str) -> io::Result<()>;
    fn discard(&mut self, path: &str) -> io::Result<()>;
}

/// A file the archive's logs say the copy should hold.
struct Wanted {
    batch: String,
    /// Its name inside the batch, which stays the same when a print is removed or restored.
    name: String,
    path: String,
    source: PathBuf,
    sha256: String,
    bytes: u64,
}

impl Wanted {
    fn preview(&self) -> (PathBuf, String) {
        let name = preview_name(&self.name);
        let source = self.source.with_file_name(PREVIEWS).join(&name);
        let (folder, _) = self.path.rsplit_once('/').expect("it is inside a batch");
        (source, format!("{folder}/{PREVIEWS}/{name}"))
    }
}

struct Batch {
    name: String,
    log: Vec<u8>,
    wanted: Vec<Wanted>,
}

/// The archive as its logs describe it right now. Prints still being scanned aren't in them yet.
fn read_archive(archive: &Archive) -> io::Result<Vec<Batch>> {
    let mut batches = Vec::new();
    let (found, problems) = archive.look()?;
    // A batch that can't be read would look as if it had been deleted.
    if let Some(problem) = problems.into_iter().next() {
        return Err(io::Error::other(problem));
    }
    for batch in found {
        let folder = batch.folder();
        let Some(name) = folder.file_name() else {
            continue;
        };
        let name = name.to_string_lossy().into_owned();
        let log = batch.log().clone();
        let mut wanted = Vec::new();
        for (within, prints) in [("", &log.prints), (REMOVED, &log.removed)] {
            for file in prints.iter().flat_map(Print::files) {
                let within = Path::new(within).join(&file.file);
                wanted.push(Wanted {
                    batch: name.clone(),
                    name: file.file.clone(),
                    path: format!("{MASTERS}/{name}/{}", within.display()),
                    source: folder.join(within),
                    sha256: file.sha256.clone(),
                    bytes: file.bytes,
                });
            }
        }
        batches.push(Batch { name, log: serde_json::to_vec_pretty(&log)?, wanted });
    }
    batches.sort_by(|a, b| a.name.cmp(&b.name));
    Ok(batches)
}

/// Copy what is missing or changed. Safe to stop and run again at any point.
pub fn copy(
    archive: &Archive,
    place: &Place,
    stop: &Stop,
    on_progress: &mut dyn FnMut(usize, usize),
) -> io::Result<Copied> {
    let mut far = open(archive, place, true)?;
    let batches = read_archive(archive)?;
    let mut mirror = Mirror::look(far.as_mut())?;
    mirror.follow_moves(&batches)?;
    mirror.set_aside_deleted(&batches)?;

    let safe = mirror.already_safe(&batches)?;
    let missing = |wanted: &&Wanted| !safe.contains(&wanted.path);
    let total = batches.iter().flat_map(|batch| &batch.wanted).filter(missing).count();
    let mut done = Copied { files: 0, bytes: 0, everything: safe.len() };
    let (mut problems, mut tried) = (Vec::new(), 0);
    for batch in &batches {
        for wanted in batch.wanted.iter().filter(missing) {
            if stop.is_wanted() {
                return Err(io::Error::other("Stopped part-way. It carries on from there next time."));
            }
            if mirror.put(&wanted.source, &wanted.path, &wanted.sha256)? {
                done.files += 1;
                done.bytes += wanted.bytes;
                done.everything += 1;
            } else {
                problems.extend(why_not(archive, wanted)?);
            }
            tried += 1;
            on_progress(tried, total);
        }
        mirror.put_previews(batch)?;
        mirror.put_changed(&batch.log, &format!("{MASTERS}/{}/{LOG}", batch.name))?;
    }
    if let Ok(highest) = fs::read(archive.masters().join(HIGHEST)) {
        mirror.put_changed(&highest, &format!("{MASTERS}/{HIGHEST}"))?;
    }
    if problems.is_empty() {
        Ok(done)
    } else {
        Err(io::Error::other(format!("Everything else was copied, but:\n{}", problems.join("\n"))))
    }
}

/// Plain-language problems with the copy or the archive, empty when the copy is good.
///
/// A damaged file in the copy is renamed out of the way, so the next [`copy`] replaces it.
pub fn check(archive: &Archive, place: &Place) -> io::Result<Vec<String>> {
    let mut far = open(archive, place, false)?;
    let batches = read_archive(archive)?;
    let mut mirror = Mirror::look(far.as_mut())?;
    let held: Vec<String> = batches
        .iter()
        .flat_map(|batch| &batch.wanted)
        .map(|wanted| wanted.path.clone())
        .filter(|path| mirror.files.contains_key(path))
        .collect();
    let there = mirror.far.fingerprints(&held)?;
    let mut problems = Vec::new();
    for batch in &batches {
        for wanted in &batch.wanted {
            let name = &wanted.name;
            let here = fingerprint(&wanted.source).ok();
            let good_here = here.as_ref() == Some(&wanted.sha256);
            let good_there = there.get(&wanted.path) == Some(&wanted.sha256);
            if !good_here {
                let what = if here.is_some() { "damaged" } else { "missing" };
                problems.push(if good_there {
                    format!(
                        "{name} is {what} in your archive. The copy has a good one: put {} back at {}.",
                        place.spell(&wanted.path),
                        wanted.source.display()
                    )
                } else {
                    format!("{name} is {what} in your archive, and the copy has no good one either.")
                });
            }
            if good_there {
                continue;
            }
            if mirror.files.contains_key(&wanted.path) {
                let aside = mirror.free_name(&format!("{}{DAMAGED}", wanted.path));
                mirror.rename(&wanted.path, &aside)?;
                problems.push(format!(
                    "{name} was damaged in the copy. It is now {}. Copy again to replace it, \
                     and check that drive: it may be failing.",
                    place.spell(&aside)
                ));
            } else if good_here {
                problems.push(format!("{name} isn't in the copy yet. Copy again."));
            }
        }
        let log = format!("{MASTERS}/{}/{LOG}", batch.name);
        if mirror.logs.get(&log) != Some(&batch.log) {
            problems.push(format!("The notes for {} in the copy are out of date. Copy again.", batch.name));
        }
    }
    Ok(problems)
}

/// Why a master couldn't be copied, or nothing if it was moved in the archive while we worked.
fn why_not(archive: &Archive, wanted: &Wanted) -> io::Result<Option<String>> {
    let name = &wanted.name;
    Ok(match fingerprint(&wanted.source) {
        Ok(here) if here == wanted.sha256 => {
            Some(format!("{name} did not read back correctly from the copy. Check that drive and its cable."))
        }
        Ok(_) => {
            Some(format!("{name} is damaged in your archive, so it was not copied over anything. Check your drive."))
        }
        Err(_) => read_archive(archive)?
            .iter()
            .flat_map(|batch| &batch.wanted)
            .any(|now| now.path == wanted.path)
            .then(|| format!("{name} is missing from your archive.")),
    })
}

fn open(archive: &Archive, place: &Place, create: bool) -> io::Result<Box<dyn Far>> {
    Ok(match place {
        Place::Folder(folder) => Box::new(folder::Folder::open(archive.root(), folder, create)?),
        Place::Server { host, folder } => Box::new(server::Server::open(host, folder, create)?),
    })
}

/// What the copy holds, kept up to date as we change it.
struct Mirror<'a> {
    far: &'a mut dyn Far,
    files: HashMap<String, u64>,
    /// The copy's own logs, by path.
    logs: HashMap<String, Vec<u8>>,
}

impl<'a> Mirror<'a> {
    fn look(far: &'a mut dyn Far) -> io::Result<Self> {
        let files = far.files()?;
        let mut logs = HashMap::new();
        for path in files.keys() {
            if path.starts_with(MASTERS) && path.ends_with(&format!("/{LOG}")) {
                logs.insert(path.clone(), far.read(path)?);
            }
        }
        Ok(Self { far, files, logs })
    }

    fn rename(&mut self, from: &str, to: &str) -> io::Result<()> {
        self.far.rename(from, to)?;
        if let Some(size) = self.files.remove(from) {
            self.files.insert(to.to_owned(), size);
        }
        Ok(())
    }

    /// `path`, or `path` with a number if something is already there.
    fn free_name(&self, path: &str) -> String {
        let (stem, kind) = match path.rsplit_once('.') {
            Some((stem, kind)) if !kind.contains('/') => (stem, format!(".{kind}")),
            _ => (path, String::new()),
        };
        std::iter::once(path.to_owned())
            .chain((2..).map(|number| format!("{stem} ({number}){kind}")))
            .find(|name| !self.files.contains_key(name))
            .expect("there is always another number")
    }

    fn set_aside(&mut self, path: &str) -> io::Result<()> {
        let within = path.strip_prefix(MASTERS).unwrap_or(path);
        let aside = self.free_name(&format!("{DELETED}/{}", within.trim_start_matches('/')));
        self.rename(path, &aside)
    }

    /// Prints removed or restored since last time only need moving, not copying again.
    fn follow_moves(&mut self, batches: &[Batch]) -> io::Result<()> {
        let wanted: HashSet<&str> =
            batches.iter().flat_map(|batch| &batch.wanted).map(|wanted| wanted.path.as_str()).collect();
        for file in batches.iter().flat_map(|batch| &batch.wanted) {
            let preview = file.preview().1;
            for path in [&file.path, &preview] {
                let removed = format!("/{REMOVED}/");
                let before = match path.contains(&removed) {
                    true => path.replacen(&removed, "/", 1),
                    false => {
                        let prefix = format!("{MASTERS}/{}/", file.batch);
                        path.replacen(&prefix, &format!("{prefix}{REMOVED}/"), 1)
                    }
                };
                if !self.files.contains_key(path)
                    && self.files.contains_key(&before)
                    && !wanted.contains(before.as_str())
                {
                    self.rename(&before, path)?;
                }
            }
        }
        Ok(())
    }

    /// Move whatever the archive no longer has at all into `Deleted`, with the log that
    /// describes it, so that a mistake can still be undone.
    fn set_aside_deleted(&mut self, batches: &[Batch]) -> io::Result<()> {
        let wanted: HashSet<String> = batches
            .iter()
            .flat_map(|batch| &batch.wanted)
            .flat_map(|wanted| [wanted.path.clone(), wanted.preview().1])
            .collect();
        let gone: Vec<String> = self
            .files
            .keys()
            .filter(|path| {
                let name = path.rsplit('/').next().unwrap_or_default();
                path.starts_with(MASTERS)
                    && name.starts_with("FP-")
                    && !name.ends_with(PART)
                    && !name.contains(DAMAGED)
                    && !wanted.contains(*path)
            })
            .cloned()
            .collect();
        let kept: HashSet<String> = batches.iter().map(|batch| format!("{MASTERS}/{}/{LOG}", batch.name)).collect();
        let logs: Vec<String> = self
            .logs
            .keys()
            .filter(|log| {
                let folder = log.trim_end_matches(LOG);
                !kept.contains(*log) || gone.iter().any(|path| path.starts_with(folder))
            })
            .cloned()
            .collect();
        // Logs first: if we are stopped here, the next run still knows what was in them.
        for path in logs.iter().chain(&gone) {
            self.set_aside(path)?;
        }
        for log in logs {
            self.logs.remove(&log);
        }
        Ok(())
    }

    /// Masters that don't need copying. The copy's log vouches for a file of the right size;
    /// anything it doesn't mention, such as after being stopped, is read and compared.
    fn already_safe(&mut self, batches: &[Batch]) -> io::Result<HashSet<String>> {
        let mut safe = HashSet::new();
        let mut unsure = Vec::new();
        for batch in batches {
            let log = format!("{MASTERS}/{}/{LOG}", batch.name);
            let recorded = self.logs.get(&log).map(|log| recorded(log));
            for wanted in &batch.wanted {
                let Some(&size) = self.files.get(&wanted.path) else {
                    continue;
                };
                let vouched = recorded
                    .as_ref()
                    .and_then(|files| files.get(&wanted.name))
                    .is_some_and(|sha256| *sha256 == wanted.sha256);
                if vouched && size == wanted.bytes {
                    safe.insert(wanted.path.clone());
                } else {
                    unsure.push(wanted);
                }
            }
        }
        let paths: Vec<String> = unsure.iter().map(|wanted| wanted.path.clone()).collect();
        let there = self.far.fingerprints(&paths)?;
        safe.extend(
            unsure
                .into_iter()
                .filter(|wanted| there.get(&wanted.path) == Some(&wanted.sha256))
                .map(|wanted| wanted.path.clone()),
        );
        Ok(safe)
    }

    /// Write beside the real name, read it back, and only then give it the name. Anything already
    /// there is kept in `Deleted`. False if what arrived wasn't what the fingerprint promised.
    fn put(&mut self, source: &Path, path: &str, sha256: &str) -> io::Result<bool> {
        if !source.is_file() {
            return Ok(false);
        }
        let part = format!("{path}{PART}");
        if let Err(error) = self.far.write(source, &part) {
            // Moved in the archive while we were reading it, which isn't the copy's fault.
            return if source.is_file() { Err(error) } else { Ok(false) };
        }
        if self.far.fingerprints(std::slice::from_ref(&part))?.get(&part).is_none_or(|arrived| arrived != sha256) {
            self.far.discard(&part)?;
            return Ok(false);
        }
        let replaceable = path.ends_with(LOG) || path.ends_with(HIGHEST);
        if self.files.contains_key(path) && !replaceable {
            self.set_aside(path)?;
        }
        self.far.rename(&part, path)?;
        let size = fs::metadata(source).map_or(0, |file| file.len());
        self.files.insert(path.to_owned(), size);
        Ok(true)
    }

    fn put_previews(&mut self, batch: &Batch) -> io::Result<()> {
        for wanted in &batch.wanted {
            let (source, path) = wanted.preview();
            if !self.files.contains_key(&path)
                && let Ok(sha256) = fingerprint(&source)
            {
                self.put(&source, &path, &sha256)?;
            }
        }
        Ok(())
    }

    /// The files that do change: logs and the highest number.
    fn put_changed(&mut self, data: &[u8], path: &str) -> io::Result<()> {
        let unchanged = match self.logs.get(path) {
            Some(there) => there == data,
            None => self.files.contains_key(path) && self.far.read(path)? == data,
        };
        if unchanged {
            return Ok(());
        }
        let held = Snapshot::new(data)?;
        if !self.put(&held.0, path, &hex(&Sha256::digest(data)))? {
            return Err(io::Error::other(
                "The notes did not read back correctly from the copy. Check that drive and its cable.",
            ));
        }
        Ok(())
    }
}

/// The fingerprint a log gives each file.
fn recorded(log: &[u8]) -> HashMap<String, String> {
    let log: Log = serde_json::from_slice(log).unwrap_or_default();
    log.prints
        .iter()
        .chain(&log.removed)
        .flat_map(Print::files)
        .map(|file| (file.file.clone(), file.sha256.clone()))
        .collect()
}

/// A snapshot held in a temporary file, so that what is copied is what was read even if the
/// archive's own log changes meanwhile.
struct Snapshot(PathBuf);

impl Snapshot {
    fn new(data: &[u8]) -> io::Result<Self> {
        static COUNT: AtomicUsize = AtomicUsize::new(0);
        let held = Self(std::env::temp_dir().join(format!(
            "shoebox-copy-{}-{}",
            std::process::id(),
            COUNT.fetch_add(1, Ordering::Relaxed)
        )));
        fs::write(&held.0, data)?;
        Ok(held)
    }
}

impl Drop for Snapshot {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.0);
    }
}
