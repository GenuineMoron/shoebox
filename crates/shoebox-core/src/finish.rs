//! Finished copies to share, print or put on a website: upright, neatly trimmed, in ordinary
//! sRGB, and carrying everything known about the photo inside the file. Masters are only read.

mod catalogue;
mod colour;
mod export;
mod facts;
mod mend;
pub(crate) mod trim;

use std::io;
use std::path::Path;

use image::imageops::{FilterType, crop_imm, resize, rotate90, rotate180, rotate270};
use image::{ImageError, ImageReader, RgbImage};

use crate::{picture, profile};

pub use export::{Exported, export};

/// How the copies should look.
#[derive(Debug, Clone)]
pub struct Look {
    /// Cut the sliver of scanner backing off the edges.
    pub trim: bool,
    /// Fill in hairlines that dust drew.
    pub mend_lines: bool,
    /// Bring back faded colour.
    pub restore_colour: bool,
    /// Longest edge in pixels, or `None` for full size.
    pub longest: Option<u32>,
    /// JPEG quality.
    pub quality: u8,
    /// Also make copies of the backs.
    pub backs: bool,
}

impl Default for Look {
    fn default() -> Self {
        Self { trim: true, mend_lines: true, restore_colour: false, longest: None, quality: 92, backs: false }
    }
}

/// A finished picture, and whether it came off the scanner.
struct Finished {
    picture: RgbImage,
    scanned: bool,
}

/// The finished picture of one side, turned by `turn` quarter turns clockwise.
pub fn finish(master: &Path, turn: u8, look: &Look) -> io::Result<RgbImage> {
    make(master, turn, look).map(|finished| finished.picture)
}

fn make(master: &Path, turn: u8, look: &Look) -> io::Result<Finished> {
    let (mut picture, scanned) = open(master)?;
    // Backing and dust lines come from the scanner, so pictures from elsewhere are left alone.
    if scanned {
        if look.mend_lines {
            mend::mend(&mut picture);
        }
        if look.trim {
            let [left, top, width, height] = trim::inside_backing(&picture);
            picture = crop_imm(&picture, left, top, width, height).to_image();
        }
        let tones = profile::srgb_tones();
        picture.iter_mut().for_each(|value| *value = tones[usize::from(*value)]);
    }
    if look.restore_colour {
        colour::restore(&mut picture);
    }
    picture = match turn % 4 {
        1 => rotate90(&picture),
        2 => rotate180(&picture),
        3 => rotate270(&picture),
        _ => picture,
    };
    let longest = picture.width().max(picture.height());
    if let Some(wanted) = look.longest.filter(|&wanted| wanted < longest) {
        let scale = wanted.max(1) as f64 / longest as f64;
        let fit = |length: u32| ((length as f64 * scale).round() as u32).max(1);
        picture = resize(&picture, fit(picture.width()), fit(picture.height()), FilterType::Lanczos3);
    }
    Ok(Finished { picture, scanned })
}

/// The pixels, and whether they are in the scanner's own tones.
fn open(path: &Path) -> io::Result<(RgbImage, bool)> {
    let read = || {
        let mut file = ImageReader::open(path)?.with_guessed_format()?;
        file.limits(picture::limits());
        picture::read(file.into_decoder()?)
    };
    read().map_err(|error| match error {
        ImageError::IoError(error) if error.kind() == io::ErrorKind::NotFound => {
            io::Error::other("its picture file is missing")
        }
        ImageError::Limits(_) => io::Error::other("its picture is too big to open"),
        _ => io::Error::other("its picture file is damaged or isn't a picture"),
    })
}

/// A straight line through points that ignores the odd ones out: the middle slope of every
/// pair, then the middle offset. Gives the value at zero and the slope.
fn straight_line(points: &[(f32, f32)]) -> (f32, f32) {
    let middle = |mut values: Vec<f32>| {
        let place = values.len() / 2;
        match values.is_empty() {
            true => 0.0,
            false => *values.select_nth_unstable_by(place, f32::total_cmp).1,
        }
    };
    let slopes = points
        .iter()
        .enumerate()
        .flat_map(|(place, a)| points[place + 1..].iter().filter(|b| b.0 != a.0).map(|b| (b.1 - a.1) / (b.0 - a.0)))
        .collect();
    let slope = middle(slopes);
    let start = middle(points.iter().map(|(x, y)| y - slope * x).collect());
    (start, slope)
}
