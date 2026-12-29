//! Brings in pictures that other people scanned or photographed. Each file is kept byte for byte,
//! with whatever it already says about itself.
//!
//! A picture can carry an EXIF note saying which way up it goes. The preview follows that note and
//! `turn` counts from what the preview shows, so anything made from the master later must apply
//! the file's own note first and `turn` second. Our own scans carry no note, so one rule fits all.

mod details;

use std::cmp::Ordering;
use std::collections::HashSet;
use std::fs;
use std::io::{self, Cursor};
use std::path::{Path, PathBuf};

use ff680w::Stop;
use image::imageops::thumbnail;
use image::{ImageError, ImageFormat, ImageReader, RgbImage};
use sha2::{Digest, Sha256};

use crate::archive::{Archive, Batch, File, Files, Print, hex, now};
use crate::develop::{PREVIEW, preview};
use crate::upright::Upright;
use crate::{picture, profile};

/// What we can keep, by the end of a file's name.
const KINDS: [&str; 6] = ["jpg", "jpeg", "png", "tif", "tiff", "webp"];
/// Pictures we can't keep yet, listed so that nobody thinks they came across.
const OTHER_KINDS: [&str; 14] =
    ["heic", "heif", "avif", "jxl", "gif", "bmp", "psd", "pdf", "dng", "cr2", "cr3", "nef", "arw", "raf"];
/// How people and Epson FastFoto name the back of `photo`.
const BACKS: [&str; 3] = ["-back", "_back", "_b"];
/// FastFoto's touched-up copy of `photo`.
const ENHANCED: &str = "_a";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Found {
    pub picture: PathBuf,
    pub back: Option<PathBuf>,
}

#[derive(Debug, Default)]
pub struct Brought {
    pub added: usize,
    pub already_here: usize,
    /// What was left out, why, and what to do about it.
    pub skipped: Vec<String>,
}

/// The pictures in a folder and the folders inside it, each with its back.
pub fn look(folder: &Path) -> io::Result<Vec<Found>> {
    let mut pictures = Vec::new();
    walk(folder, &mut pictures).map_err(|error| {
        io::Error::other(format!(
            "Couldn't read {}. Check that it is still there and that you may open it. ({error})",
            folder.display()
        ))
    })?;
    pictures.sort_by(|a, b| naturally(a, b));
    let keepable: HashSet<(PathBuf, String)> =
        pictures.iter().filter(|path| is_one_of(path, &KINDS)).map(|path| key(path)).collect();
    let front_of = |path: &Path| {
        let (folder, stem) = key(path);
        let front = BACKS.iter().find_map(|end| stem.strip_suffix(end))?;
        let front = (folder, front.to_owned());
        (is_one_of(path, &KINDS) && keepable.contains(&front)).then_some(front)
    };
    let (backs, fronts): (Vec<&PathBuf>, Vec<&PathBuf>) = pictures.iter().partition(|path| front_of(path).is_some());
    let mut found: Vec<Found> =
        fronts.into_iter().map(|picture| Found { picture: picture.clone(), back: None }).collect();
    for back in backs {
        let front = front_of(back);
        match found
            .iter_mut()
            .find(|one| one.back.is_none() && is_one_of(&one.picture, &KINDS) && Some(key(&one.picture)) == front)
        {
            Some(one) => one.back = Some(back.clone()),
            None => found.push(Found { picture: back.clone(), back: None }),
        }
    }
    Ok(found)
}

fn walk(folder: &Path, pictures: &mut Vec<PathBuf>) -> io::Result<()> {
    for entry in fs::read_dir(folder)? {
        let entry = entry?;
        if entry.file_name().to_string_lossy().starts_with('.') {
            continue;
        }
        let path = entry.path();
        // Links to folders aren't followed, so a loop of links can't trap us.
        if entry.file_type()?.is_dir() {
            walk(&path, pictures)?;
        } else if path.is_file() && (is_one_of(&path, &KINDS) || is_one_of(&path, &OTHER_KINDS)) {
            pictures.push(path);
        }
    }
    Ok(())
}

fn is_one_of(path: &Path, kinds: &[&str]) -> bool {
    path.extension().is_some_and(|end| kinds.iter().any(|kind| end.eq_ignore_ascii_case(kind)))
}

/// What pictures that belong together share: their folder and name, ignoring capitals.
fn key(path: &Path) -> (PathBuf, String) {
    let stem = path.file_stem().unwrap_or_default().to_string_lossy();
    (path.parent().unwrap_or(Path::new("")).to_owned(), stem.to_lowercase())
}

/// `photo 2` before `photo 10`.
fn naturally(a: &Path, b: &Path) -> Ordering {
    let parts = |path: &Path| -> Vec<(u128, String)> {
        let text = path.to_string_lossy().to_lowercase();
        let mut parts = Vec::new();
        let mut rest = text.as_str();
        while !rest.is_empty() {
            let words = rest.find(|c: char| c.is_ascii_digit()).unwrap_or(rest.len());
            let (word, after) = rest.split_at(words);
            let digits = after.find(|c: char| !c.is_ascii_digit()).unwrap_or(after.len());
            let (number, after) = after.split_at(digits);
            parts.push((0, word.to_owned()));
            parts.push((number.parse().unwrap_or(0), String::new()));
            rest = after;
        }
        parts
    };
    parts(a).cmp(&parts(b)).then_with(|| a.cmp(b))
}

/// A file read from someone's folder, which is never changed.
struct Picture {
    data: Vec<u8>,
    sha256: String,
}

fn read(path: &Path) -> Result<Picture, String> {
    let data = fs::read(path)
        .map_err(|error| format!("{} couldn't be read. Check that it is still there. ({error})", path.display()))?;
    let sha256 = hex(&Sha256::digest(&data));
    Ok(Picture { data, sha256 })
}

/// A file ready to save, and the way up it says it goes.
fn prepare(path: &Path, picture: Picture) -> Result<(File, RgbImage), String> {
    let damaged = |error| match error {
        ImageError::Limits(_) => format!("{} is too big to open.", path.display()),
        ImageError::Unsupported(_) => unsupported(path),
        _ => format!("{} couldn't be opened as a picture. It may be damaged, so ask for it again.", path.display()),
    };
    let mut reader =
        ImageReader::new(Cursor::new(&picture.data)).with_guessed_format().map_err(|error| damaged(error.into()))?;
    let kind = match reader.format() {
        Some(ImageFormat::Jpeg) => "jpg",
        Some(ImageFormat::Png) => "png",
        Some(ImageFormat::Tiff) => "tif",
        Some(ImageFormat::WebP) => "webp",
        _ => return Err(unsupported(path)),
    };
    reader.limits(picture::limits());
    let (full, scanned) = reader.into_decoder().and_then(picture::read).map_err(damaged)?;
    let scale = (PREVIEW as f32 / full.width().max(full.height()) as f32).min(1.0);
    let mut small =
        thumbnail(&full, ((full.width() as f32 * scale) as u32).max(1), ((full.height() as f32 * scale) as u32).max(1));
    if scanned {
        let tones = profile::srgb_tones();
        small.iter_mut().for_each(|value| *value = tones[usize::from(*value)]);
    }
    let preview = preview(&small).map_err(|error| damaged(error.into()))?;
    Ok((File { data: picture.data, kind, preview }, small))
}

fn unsupported(path: &Path) -> String {
    format!(
        "{} is a kind of picture Shoebox can't keep yet. Convert it to JPEG, then bring it in again.",
        path.display()
    )
}

/// Add pictures to a batch, leaving out any the archive already holds.
pub fn bring(
    archive: &Archive,
    batch: &Batch,
    found: &[Found],
    upright: Option<&Upright>,
    stop: &Stop,
    on_added: &(dyn Fn(Print) + Sync),
) -> io::Result<Brought> {
    let mut here: HashSet<String> = HashSet::new();
    for other in archive.batches()? {
        let log = other.log();
        here.extend(log.prints.iter().chain(&log.removed).flat_map(Print::files).map(|file| file.sha256.clone()));
    }
    let originals: HashSet<(PathBuf, String)> =
        found.iter().filter(|one| is_one_of(&one.picture, &KINDS)).map(|one| key(&one.picture)).collect();
    let mut brought = Brought::default();
    for one in found {
        if stop.is_wanted() {
            break;
        }
        let path = &one.picture;
        let (folder, stem) = key(path);
        if let Some(original) = stem.strip_suffix(ENHANCED)
            && originals.contains(&(folder, original.to_owned()))
        {
            brought.skipped.push(format!(
                "{} is FastFoto's touched-up copy, so only the original was brought in.",
                path.display()
            ));
            continue;
        }
        if !is_one_of(path, &KINDS) {
            brought.skipped.push(unsupported(path));
            continue;
        }
        let picture = match read(path) {
            Ok(picture) => picture,
            Err(problem) => {
                brought.skipped.push(problem);
                continue;
            }
        };
        if here.contains(&picture.sha256) {
            brought.already_here += 1;
            // Say so if this time it came with a back we don't have.
            if let Some(back) = &one.back
                && read(back).is_ok_and(|back| !here.contains(&back.sha256))
            {
                brought
                    .skipped
                    .push(format!("{} wasn't added, because its picture is already in the archive.", back.display()));
            }
            continue;
        }
        if !archive.has_room() {
            return Err(io::Error::other("The drive is nearly full. Free some space, then bring the rest in."));
        }
        let details = details::read(&picture.data);
        let sha256 = picture.sha256.clone();
        let (front, view) = match prepare(path, picture) {
            Ok(ready) => ready,
            Err(problem) => {
                brought.skipped.push(problem);
                continue;
            }
        };
        let back = one.back.as_ref().and_then(|back| {
            let ready = read(back).and_then(|picture| {
                if here.contains(&picture.sha256) || picture.sha256 == sha256 {
                    return Err(format!("{} is already in the archive, so it wasn't added again.", back.display()));
                }
                let sha256 = picture.sha256.clone();
                Ok((prepare(back, picture)?, sha256))
            });
            ready.map_err(|problem| brought.skipped.push(problem)).ok()
        });
        here.insert(sha256);
        let (back, back_view) = match back {
            Some(((file, view), sha256)) => {
                here.insert(sha256);
                (Some(file), Some(view))
            }
            None => (None, None),
        };
        let turn = |view: &RgbImage| upright.map_or(0, |upright| upright.turn(view));
        let print = Print {
            id: format!("FP-{:05}", archive.next_number()?),
            scanned: now(),
            turn: turn(&view),
            back_turn: back_view.as_ref().map_or(0, turn),
            upright: upright.is_some(),
            note: note(path, details.caption),
            when: details.when,
            place: details.place,
            people: details.people,
            ..Print::default()
        };
        on_added(batch.save(print, &Files { front, back })?);
        brought.added += 1;
    }
    Ok(brought)
}

/// The caption, with the file's name after it when someone named the file in words.
fn note(path: &Path, caption: String) -> String {
    let name = path.file_stem().unwrap_or_default().to_string_lossy();
    if !has_words(&name) || caption.contains(name.as_ref()) {
        caption
    } else if caption.is_empty() {
        name.into_owned()
    } else {
        format!("{caption} ({name})")
    }
}

/// Whether a file name says something, unlike `IMG_1234`, `Scan0001` or a string of codes.
fn has_words(name: &str) -> bool {
    const MACHINE: [&str; 14] = [
        "img",
        "dsc",
        "dscn",
        "dscf",
        "scan",
        "photo",
        "pic",
        "image",
        "picture",
        "pxl",
        "mvimg",
        "fastfoto",
        "copy",
        "screenshot",
    ];
    let code = name.chars().all(|c| c.is_ascii_hexdigit() || c == '-');
    !code
        && name
            .split(|c: char| !c.is_alphabetic())
            .any(|word| word.len() >= 3 && !MACHINE.contains(&word.to_lowercase().as_str()))
}
