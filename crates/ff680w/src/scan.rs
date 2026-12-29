use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::sleep;
use std::time::{Duration, Instant};

use crate::protocol::{Reply, ask, find, numbers};
use crate::{Error, Result, Transport, Usb, tiles};

const ACK: u8 = 0x06;
const CONNECTING: Duration = Duration::from_secs(10);
const BETWEEN_TRIES: Duration = Duration::from_millis(500);
/// Sheets follow each other within 3 seconds, so this much of nothing means it has stalled.
const SILENCE: Duration = Duration::from_secs(20);
/// It takes about 20 seconds to start up.
const STARTING_UP: Duration = Duration::from_secs(40);
/// Once it feeds, it answers within milliseconds, even if only to say there is nothing yet.
const WHILE_FEEDING: Duration = Duration::from_secs(8);
/// It has gone silent for good when asked for a picture straight after being told to start.
const AFTER_STARTING: Duration = Duration::from_millis(150);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Resolution {
    /// Quick, and enough for documents.
    Dpi300,
    /// Everything the sensor can see.
    Dpi600,
}

impl Resolution {
    pub fn dpi(self) -> u32 {
        match self {
            Self::Dpi300 => 300,
            Self::Dpi600 => 600,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Settings {
    pub resolution: Resolution,
    pub both_sides: bool,
    pub straighten: bool,
    /// Cut away the scanner's own backing around each sheet.
    pub crop: bool,
    /// How much backing to leave around a cropped sheet, from 0 to 20. Each step is about 5 pixels
    /// at 600 dpi. The scanner loses up to 15 rows at the end of a side, so at 600 dpi anything
    /// under 4 can cost a sliver of the picture.
    pub margin: u8,
    /// Stop when two sheets go through together. Made for paper: thick prints can set it off.
    pub stop_on_double_feed: bool,
    /// The longest sheet to expect, in inches. Panoramas can be up to 36.
    pub longest_inches: f32,
}

impl Default for Settings {
    /// Photos at full quality, front and back.
    fn default() -> Self {
        Self {
            resolution: Resolution::Dpi600,
            both_sides: true,
            straighten: true,
            crop: true,
            margin: 6,
            stop_on_double_feed: false,
            longest_inches: 15.5,
        }
    }
}

impl Settings {
    fn command(&self) -> Vec<u8> {
        let dpi = self.resolution.dpi();
        let feeder: String = [
            (self.both_sides, "DPLX"),
            (true, "PEDT"), // stop at the end of the paper
            (self.stop_on_double_feed, "DFL1"),
            (self.straighten, "SKEW"),
            (self.crop, "CRP "),
        ]
        .iter()
        .filter_map(|&(on, name)| on.then_some(name))
        .collect();
        let margin = self.margin.min(20);
        let (width, length) = (dpi * 17 / 2, (dpi as f32 * self.longest_inches.clamp(2.0, 36.0)) as u32);
        // Plain colour, uncompressed, with the sensor's own tones (gamma 1.8) and colours.
        format!("#ADF{feeder}#COLC024#FMTRAW #GMMUG18#CMXUNIT#RSMd{dpi}#RSSd{dpi}#BSZi1048576#CRPd{margin:03}#ACQi0000000i0000000i{width:07}i{length:07}").into_bytes()
    }
}

/// Stops a scan from another thread. The sheet that is going through is lost and has to be fed
/// again. The ones before it are fine.
#[derive(Debug, Clone, Default)]
pub struct Stop(Arc<AtomicBool>);

impl Stop {
    pub fn stop(&self) {
        self.0.store(true, Ordering::Relaxed);
    }

    pub fn is_wanted(&self) -> bool {
        self.0.load(Ordering::Relaxed)
    }
}

/// Which way the side was facing in the tray. Photos are loaded picture up.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Facing {
    Down,
    Up,
}

/// One side of one sheet: rows of 8-bit red, green and blue, stored at gamma 1.8.
#[derive(Clone, PartialEq, Eq)]
pub struct Side {
    /// Counts from 0 in the order the sheets were fed.
    pub sheet: usize,
    pub facing: Facing,
    pub width: usize,
    pub height: usize,
    pub dpi: u32,
    pub rgb: Vec<u8>,
}

pub struct Scanner<T: Transport = Usb> {
    link: T,
    /// It has stopped answering, so there is no one left to say goodbye to.
    lost: bool,
}

impl Scanner {
    pub fn open() -> Result<Self> {
        Self::connect(Usb::open()?)
    }
}

impl<T: Transport> Scanner<T> {
    /// Start a conversation. No one else can use the scanner until this is dropped.
    pub fn connect(mut link: T) -> Result<Self> {
        let give_up = Instant::now() + CONNECTING;
        loop {
            link.send(b"\x1cX")?;
            let answer = link.receive(1)?;
            if answer.first() == Some(&ACK) {
                return Ok(Self { link, lost: false });
            }
            log::warn!("said hello, heard {:?}", String::from_utf8_lossy(&answer));
            if Instant::now() > give_up {
                return Err(Error::Busy);
            }
            // Nobody else can be on the cable, so this is a conversation that was cut off. End it.
            if answer.starts_with(b"UNKN") {
                let _ = ask(&mut link, b"FIN ", b"");
            }
            sleep(BETWEEN_TRIES);
        }
    }

    /// Ready to feed, or the reason it isn't.
    pub fn ready(&mut self) -> Result<()> {
        let status = ask(&mut self.link, b"STAT", b"")?;
        find(&status.data, "ERR").map_or(Ok(()), |trouble| Err(Error::from_scanner(trouble)))
    }

    /// Ask again for as long as the scanner says it's busy starting up.
    fn when_ready<R>(
        &mut self,
        stop: &Stop,
        give_up: Instant,
        mut question: impl FnMut(&mut Self) -> Result<R>,
    ) -> Result<R> {
        loop {
            match question(self) {
                Err(Error::NotReady) if stop.is_wanted() => return Err(Error::Stopped),
                Err(Error::NotReady) if Instant::now() < give_up => sleep(BETWEEN_TRIES),
                Err(Error::NotResponding) => {
                    self.lost = true;
                    return Err(Error::NotResponding);
                }
                answer => return answer,
            }
        }
    }

    /// Feed everything in the tray. If the feed stops early, the sides before that are still good.
    pub fn scan(&mut self, settings: &Settings, stop: &Stop) -> Result<Scan<'_, T>> {
        let give_up = Instant::now() + STARTING_UP;
        self.when_ready(stop, give_up, Self::ready)?;
        let command = settings.command();
        let answer = self.when_ready(stop, give_up, |scanner| ask(&mut scanner.link, b"PARA", &command))?;
        if !answer.token("par").is_some_and(|result| result.starts_with(b"OK")) {
            return Err(Error::Refused);
        }
        self.when_ready(stop, give_up, |scanner| ask(&mut scanner.link, b"TRDT", b""))?;
        sleep(AFTER_STARTING);
        self.link.wait_up_to(WHILE_FEEDING);
        Ok(Scan {
            scanner: self,
            dpi: settings.resolution.dpi(),
            facing: Facing::Down,
            arriving: Default::default(),
            sheets: [0; 2],
            stop: stop.clone(),
            stopping: None,
            feeding: true,
            done: false,
            last_news: Instant::now(),
        })
    }
}

impl<T: Transport> Drop for Scanner<T> {
    fn drop(&mut self) {
        if !self.lost {
            let _ = ask(&mut self.link, b"FIN ", b"");
        }
    }
}

/// The sides of a stack as they come through.
pub struct Scan<'a, T: Transport> {
    scanner: &'a mut Scanner<T>,
    dpi: u32,
    facing: Facing,
    arriving: [Vec<u8>; 2],
    sheets: [usize; 2],
    stop: Stop,
    stopping: Option<Error>,
    feeding: bool,
    done: bool,
    last_news: Instant,
}

impl<T: Transport> Scan<'_, T> {
    fn take(&mut self, reply: Reply) -> Result<Option<Side>> {
        match reply.token("typ") {
            Some(b"IMGA") => self.facing = Facing::Down,
            Some(b"IMGB") => self.facing = Facing::Up,
            _ => {}
        }
        let place = self.facing as usize;
        self.arriving[place].extend_from_slice(&reply.data);
        if reply.token("pst").is_some() {
            log::info!("sheet {}, {:?}: starts", self.sheets[place], self.facing);
        }
        if let Some(trouble) = reply.token("err") {
            log::info!("trouble: {}", trouble.escape_ascii());
            self.stopping = Some(Error::from_scanner(trouble));
        } else if reply.token("atn").is_some_and(|notice| notice.starts_with(b"CAN")) {
            self.stopping = Some(Error::Stopped);
        }
        self.done = self.stopping.is_some() || reply.token("lft") == Some(b"d000");
        self.feeding = !self.done;
        let Some(&[width, height]) = reply.token("pen").map(numbers).as_deref() else {
            return Ok(None);
        };
        let (width, height) = (width as usize, height as usize);
        let (rgb, height) = tiles::assemble(&std::mem::take(&mut self.arriving[place]), width, height)?;
        let sheet = self.sheets[place];
        self.sheets[place] += 1;
        log::info!("sheet {sheet}, {:?}: {width} x {height}", self.facing);
        Ok(Some(Side { sheet, facing: self.facing, width, height, dpi: self.dpi, rgb }))
    }
}

impl<T: Transport> Scan<'_, T> {
    /// Ask for the next piece. A side comes back when its last piece is in.
    fn step(&mut self) -> Result<Option<Side>> {
        if self.stop.is_wanted() {
            return Err(Error::Stopped);
        }
        let answer = ask(&mut self.scanner.link, b"IMG ", b"");
        self.scanner.lost = matches!(answer, Err(Error::NotResponding));
        let reply = answer?;
        if !reply.is_empty() {
            self.last_news = Instant::now();
        } else if self.last_news.elapsed() > SILENCE {
            return Err(Error::Stalled);
        } else {
            sleep(Duration::from_millis(5));
        }
        self.take(reply)
    }
}

impl<T: Transport> Drop for Scan<'_, T> {
    /// Hanging up on a scanner that is still feeding can lock it up, so stop it first.
    fn drop(&mut self) {
        if self.feeding && !self.scanner.lost {
            let answer = ask(&mut self.scanner.link, b"CAN ", b"");
            log::info!("told it to stop: {}", answer.as_ref().map_or_else(ToString::to_string, |_| "it did".into()));
            self.scanner.lost = matches!(answer, Err(Error::NotResponding));
        }
    }
}

impl<T: Transport> Iterator for Scan<'_, T> {
    type Item = Result<Side>;

    fn next(&mut self) -> Option<Self::Item> {
        while !self.done {
            match self.step() {
                Ok(Some(side)) => return Some(Ok(side)),
                Ok(None) => {}
                Err(error) => {
                    log::warn!(
                        "{error:?} after {:?} sides, with {:?} bytes of the next ones in, {} ms since the last news",
                        self.sheets,
                        self.arriving.each_ref().map(Vec::len),
                        self.last_news.elapsed().as_millis()
                    );
                    self.done = true;
                    return Some(Err(error));
                }
            }
        }
        // An empty tray is how a stack normally ends.
        self.stopping.take().filter(|error| *error != Error::TrayEmpty).map(Err)
    }
}
