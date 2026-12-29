//! Scans a stack. Every print is checked and saved to the drive while the next one feeds.

use std::collections::HashMap;
use std::io;
use std::sync::{Arc, Mutex, mpsc};
use std::thread;

use async_channel::Sender;
use ff680w::{Error, Facing, Scanner, Settings, Side, Stop, Transport};

use crate::archive::{Archive, Batch, Print};
use crate::checks::Dust;
use crate::develop::develop;
use crate::upright::Upright;

const WORKERS: usize = 6;

pub enum Event {
    /// This many prints have gone through the scanner.
    Fed(usize),
    /// On the drive, read back and logged.
    Saved(Box<Print>),
    Finished(Outcome),
}

#[derive(Debug, Default)]
pub struct Outcome {
    pub saved: usize,
    /// What went wrong and what to do about it.
    pub problem: Option<String>,
    /// Prints with a dust line, and where to wipe.
    pub dusty: usize,
    pub wipe: Vec<String>,
}

/// Runs on its own threads and reports through `events`.
pub fn scan<T: Transport>(
    open: impl FnOnce() -> ff680w::Result<Scanner<T>> + Send + 'static,
    archive: Archive,
    batch: Arc<Batch>,
    upright: Option<Arc<Upright>>,
    stop: Stop,
    events: Sender<Event>,
) {
    thread::spawn(move || {
        let outcome = run(open, &archive, &batch, upright.as_deref(), &stop, &events)
            .unwrap_or_else(|problem| Outcome { problem: Some(problem), ..Outcome::default() });
        let _ = events.send_blocking(Event::Finished(outcome));
    });
}

#[derive(Default)]
struct Tally {
    saved: usize,
    last: Option<String>,
    /// Why prints that went through weren't saved, and the first of them.
    problem: Option<String>,
    unsaved: Option<String>,
    front_dust: Vec<Dust>,
    back_dust: Vec<Dust>,
}

fn run<T: Transport>(
    open: impl FnOnce() -> ff680w::Result<Scanner<T>>,
    archive: &Archive,
    batch: &Batch,
    upright: Option<&Upright>,
    stop: &Stop,
    events: &Sender<Event>,
) -> Result<Outcome, String> {
    if !archive.has_room() {
        return Err("The drive is nearly full. Free some space before scanning more.".into());
    }
    let first = archive.next_number().map_err(|error| error.to_string())? as usize;
    let name = batch.log().name.clone();
    let mut scanner = open().map_err(|error| error.to_string())?;
    let tally = Mutex::new(Tally::default());
    let (work, waiting) = mpsc::sync_channel::<(Side, Side)>(WORKERS);
    let waiting = Mutex::new(waiting);
    let mut stopped = None;
    thread::scope(|scope| {
        for _ in 0..WORKERS {
            scope.spawn(|| {
                while let Ok((up, down)) = { waiting.lock().unwrap().recv() } {
                    let id = format!("FP-{:05}", first + up.sheet);
                    let done = develop(&up, &down, id.clone(), &name, upright).and_then(|made| {
                        let print = batch.save(made.print, &made.files)?;
                        Ok::<_, io::Error>((print, made.front_dust, made.back_dust))
                    });
                    let mut tally = tally.lock().unwrap();
                    match done {
                        Ok((print, front, back)) => {
                            tally.saved += 1;
                            tally.last = tally.last.take().max(Some(print.id.clone()));
                            tally.front_dust.extend(front);
                            tally.back_dust.extend(back);
                            let _ = events.send_blocking(Event::Saved(Box::new(print)));
                        }
                        Err(error) => {
                            // Most likely the drive is full or gone, so feeding more would only lose more.
                            stop.stop();
                            tally.problem.get_or_insert(error.to_string());
                            tally.unsaved = Some(tally.unsaved.take().map_or(id.clone(), |first| first.min(id)));
                        }
                    }
                }
            });
        }
        stopped = feed(&mut scanner, stop, work, events).err();
    });
    drop(scanner);
    let tally = tally.into_inner().unwrap();
    let from_here = |last: Option<String>| match last {
        Some(last) => format!("The last print saved is {last}. Put everything after it back in the tray."),
        None => "Nothing was saved, so put the whole stack back.".into(),
    };
    let problem = match (tally.problem, stopped) {
        (Some(problem), _) => {
            let safe = tally.unsaved.and_then(|id| before(&id)).filter(|id| *id >= format!("FP-{first:05}"));
            Some(match safe {
                Some(safe) => {
                    format!(
                        "{problem} Everything up to {safe} is saved. Check what came after it, and feed what's missing again."
                    )
                }
                None => format!("{problem} Check this stack against what is saved, and feed what's missing again."),
            })
        }
        (None, Some(error)) if tally.last.is_some() || error.is_feed_problem() => {
            Some(format!("{error} {}", from_here(tally.last)))
        }
        (None, error) => error.map(|error| error.to_string()),
    };
    let wipe = [("front", &tally.front_dust), ("back", &tally.back_dust)]
        .into_iter()
        .filter_map(|(side, dust)| where_to_wipe(side, dust))
        .collect();
    Ok(Outcome { saved: tally.saved, problem, dusty: tally.front_dust.len(), wipe })
}

fn feed<T: Transport>(
    scanner: &mut Scanner<T>,
    stop: &Stop,
    work: mpsc::SyncSender<(Side, Side)>,
    events: &Sender<Event>,
) -> Result<(), Error> {
    let mut partners: HashMap<usize, Side> = HashMap::new();
    let mut fed = 0;
    for side in scanner.scan(&Settings::default(), stop)? {
        let side = side?;
        let Some(partner) = partners.remove(&side.sheet) else {
            partners.insert(side.sheet, side);
            continue;
        };
        let pair = if side.facing == Facing::Up { (side, partner) } else { (partner, side) };
        fed += 1;
        let _ = events.send_blocking(Event::Fed(fed));
        let _ = work.send(pair);
    }
    Ok(())
}

/// The same speck draws the same line on print after print. Say where it sits.
fn where_to_wipe(side: &str, dust: &[Dust]) -> Option<String> {
    let mut places: Vec<f32> = dust.iter().map(|dust| dust.mm_from_middle).collect();
    places.sort_by(f32::total_cmp);
    let middle = *places.get(places.len() / 2)?;
    let steady = places.iter().filter(|place| (**place - middle).abs() < 1.5).count();
    (places.len() >= 2 && steady * 2 > places.len()).then(|| match middle.abs() {
        distance if distance < 5.0 => format!("the {side} glass, near its middle"),
        distance => format!("the {side} glass, about {:.0} mm from its middle", distance),
    })
}

/// The number before this one.
fn before(id: &str) -> Option<String> {
    let number: u32 = id.strip_prefix("FP-")?.parse().ok()?;
    Some(format!("FP-{:05}", number.checked_sub(1)?))
}
