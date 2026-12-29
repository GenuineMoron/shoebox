//! Makes copies of many prints at once, and keeps the folder's catalogue up to date.

use std::fs;
use std::io::{self, Write};
use std::path::Path;
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::thread;

use ff680w::{Resolution, Stop};
use jpeg_encoder::{ColorType, Density, Encoder, SamplingFactor};

use super::catalogue::{self, Entry};
use super::facts::Facts;
use super::{Finished, Look, make};
use crate::archive::{Batch, Print, now};
use crate::profile;

/// Full-size pictures take a lot of memory, so only a few are made at once.
const WORKERS: usize = 4;

/// How an export went.
#[derive(Debug, Default)]
pub struct Exported {
    /// Prints copied.
    pub made: usize,
    /// The prints that weren't, each with why.
    pub skipped: Vec<String>,
}

/// Make copies of the chosen prints in `into`, replacing copies already there. `on_done` hears
/// how many prints have been dealt with so far.
pub fn export(
    batch: &Batch,
    ids: &[String],
    into: &Path,
    look: &Look,
    stop: &Stop,
    on_done: &(dyn Fn(usize) + Sync),
) -> io::Result<Exported> {
    fs::create_dir_all(into)?;
    refuse_masters(batch, into)?;
    let mut entries = catalogue::read(into)?;
    let log = batch.log().clone();
    let made = now();
    let (next, done) = (AtomicUsize::new(0), AtomicUsize::new(0));
    let results = Mutex::new((Vec::new(), Vec::new()));
    let workers = thread::available_parallelism().map_or(1, |cores| cores.get().min(WORKERS));
    thread::scope(|scope| {
        for _ in 0..workers {
            scope.spawn(|| {
                while !stop.is_wanted()
                    && let Some(id) = ids.get(next.fetch_add(1, Ordering::Relaxed))
                {
                    let outcome = match log.prints.iter().find(|print| print.id == *id) {
                        Some(print) => {
                            let facts = Facts { print, batch: &log.name, from: &log.from, made: &made };
                            copy(batch.folder(), &facts, into, look)
                        }
                        None => Err(io::Error::other("it isn't in this batch any more")),
                    };
                    let mut results = results.lock().unwrap_or_else(|held| held.into_inner());
                    match outcome {
                        Ok(entry) => results.0.push(entry),
                        Err(error) => results.1.push(format!("{id}: {}", reason(&error))),
                    }
                    on_done(done.fetch_add(1, Ordering::Relaxed) + 1);
                }
            });
        }
    });
    let (copied, mut skipped) = results.into_inner().unwrap_or_else(|held| held.into_inner());
    skipped.sort();
    let made = copied.len();
    for mut entry in copied {
        // A back copied last time is still there, even if this time only fronts were asked for.
        if let Some(before) = entries.remove(&entry.number) {
            entry.back = entry.back.or(before.back.filter(|back| into.join(back).exists()));
        }
        entries.insert(entry.number.clone(), entry);
    }
    catalogue::write(into, &entries)?;
    Ok(Exported { made, skipped })
}

/// A copy of a back has the same name as its master, so copies must never go in with those.
fn refuse_masters(batch: &Batch, into: &Path) -> io::Result<()> {
    let masters = batch.folder().parent().unwrap_or(batch.folder());
    if into.canonicalize()?.starts_with(masters.canonicalize()?) {
        return Err(io::Error::other("Choose a folder outside your masters, so nothing there gets replaced."));
    }
    Ok(())
}

fn reason(error: &io::Error) -> String {
    match error.kind() {
        io::ErrorKind::StorageFull => "the drive is full".into(),
        io::ErrorKind::PermissionDenied => "you aren't allowed to write in that folder".into(),
        io::ErrorKind::ReadOnlyFilesystem => "that drive can only be read".into(),
        _ => error.to_string(),
    }
}

/// Copy one print: its front, and its back when asked for.
fn copy(folder: &Path, facts: &Facts, into: &Path, look: &Look) -> io::Result<Entry> {
    let Print { id, front, back, turn, back_turn, when, place, people, note, .. } = facts.print;
    let finished = make(&folder.join(&front.file), *turn, look)?;
    let (width, height) = finished.picture.dimensions();
    let file = format!("{id}.jpg");
    write_whole(into, &file, &jpeg(&finished, facts, look)?)?;
    let back = match back.as_ref().filter(|_| look.backs) {
        Some(back) => {
            let plain = Look { restore_colour: false, ..look.clone() };
            let finished = make(&folder.join(&back.file), *back_turn, &plain)?;
            let name = format!("{id}-back.jpg");
            write_whole(into, &name, &jpeg(&finished, facts, look)?)?;
            Some(name)
        }
        None => None,
    };
    let taken = facts.when();
    Ok(Entry {
        file,
        back,
        number: id.clone(),
        batch: facts.batch.into(),
        from: facts.from.into(),
        when: when.clone(),
        edtf: taken.map(|taken| taken.edtf()),
        year: taken.map(|taken| taken.sort_day().year()),
        place: place.clone(),
        people: people.clone(),
        note: note.clone(),
        width,
        height,
    })
}

fn jpeg(finished: &Finished, facts: &Facts, look: &Look) -> io::Result<Vec<u8>> {
    let (width, height) = finished.picture.dimensions();
    let mut data = Vec::new();
    let mut save = || {
        let mut encoder = Encoder::new(&mut data, look.quality);
        encoder.set_sampling_factor(SamplingFactor::F_1_1);
        // So a full-size copy prints at the size of the original.
        if finished.scanned && look.longest.is_none() {
            let dpi = Resolution::Dpi600.dpi() as u16;
            encoder.set_density(Density::Inch { x: dpi, y: dpi });
        }
        encoder.add_app_segment(1, &facts.exif())?;
        encoder.add_app_segment(1, &facts.xmp())?;
        encoder.add_icc_profile(&profile::srgb())?;
        encoder.encode(&finished.picture, width as u16, height as u16, ColorType::Rgb)
    };
    save().map_err(|error| match error {
        jpeg_encoder::EncodingError::AppSegmentTooLarge(_) => {
            io::Error::other("its note is too long to fit inside the picture")
        }
        other => io::Error::other(other),
    })?;
    Ok(data)
}

/// Write beside the target first, so a half-written file never takes its name.
pub(super) fn write_whole(folder: &Path, name: &str, data: &[u8]) -> io::Result<()> {
    let part = folder.join(format!("{name}.part"));
    let written = fs::File::create(&part)
        .and_then(|mut file| {
            file.write_all(data)?;
            file.sync_all()
        })
        .and_then(|()| fs::rename(&part, folder.join(name)));
    if written.is_err() {
        // Nothing more to do if the leftover can't be cleared: the real error is returned.
        let _ = fs::remove_file(&part);
    }
    written
}
