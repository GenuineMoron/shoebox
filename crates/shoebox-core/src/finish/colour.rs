//! Brings back faded colour by stretching each channel back towards a true black and white.
//! Black-and-white and sepia prints only get their contrast back, so their tone stays.

use std::f32::consts::TAU;

use image::RgbImage;
use image::imageops::thumbnail;

/// The share of pixels allowed to reach pure black or white.
const CLIPPED: f32 = 0.002;
/// The most contrast is stretched.
const STRONGEST: f32 = 1.35;
/// How far the channels are brought into line with each other.
const NEUTRALISE: f32 = 0.7;
/// Weaker colour than this is as good as grey.
const COLOURFUL: f32 = 14.0;
/// Hues this far from a print's tint, in radians, are a different colour.
const OTHER_HUE: f32 = 0.6;

pub(super) fn restore(picture: &mut RgbImage) {
    let samples = inside_borders(picture, 4);
    if samples.is_empty() {
        return;
    }
    let mut counts = [[0u32; 256]; 3];
    for pixel in &samples {
        for (counts, &value) in counts.iter_mut().zip(pixel) {
            counts[usize::from(value)] += 1;
        }
    }
    let skipped = (samples.len() as f32 * CLIPPED) as u32;
    let dark = counts.map(|counts| reached(counts.iter(), skipped));
    let light = counts.map(|counts| 255.0 - reached(counts.iter().rev(), skipped));
    let black = dark.into_iter().fold(255.0, f32::min);
    let white = light.into_iter().fold(0.0, f32::max);
    // Small blocks of colour, so grain isn't mistaken for colour.
    let blocks = thumbnail(picture, (picture.width() / 8).max(1), (picture.height() / 8).max(1));
    let one_tone = is_one_tone(&inside_borders(&blocks, 1));
    let apart = if one_tone { 0.0 } else { NEUTRALISE };
    let mut curves = [0, 1, 2]
        .map(|channel| levels(black + apart * (dark[channel] - black), white - apart * (white - light[channel])));
    if !one_tone {
        balance(&mut curves, &counts);
    }
    for pixel in picture.pixels_mut() {
        for (value, curve) in pixel.0.iter_mut().zip(&curves) {
            *value = curve[usize::from(*value)].round() as u8;
        }
    }
}

/// The first value, from whichever end the counts start at, with more than `skipped` before it.
fn reached<'a>(counts: impl Iterator<Item = &'a u32>, skipped: u32) -> f32 {
    let mut seen = 0;
    counts
        .take_while(|&&count| {
            seen += count;
            seen <= skipped
        })
        .count() as f32
}

/// A straight stretch of `black..white` to the full range, held back so it stays natural.
fn levels(black: f32, white: f32) -> [f32; 256] {
    let (mut black, mut white) = (black.min(60.0), white.max(190.0));
    let spare = 255.0 / STRONGEST - (white - black);
    if spare > 0.0 {
        black = (black - spare / 2.0).max(0.0);
        white = (black + 255.0 / STRONGEST).min(255.0);
    }
    std::array::from_fn(|value| ((value as f32 - black) * 255.0 / (white - black)).clamp(0.0, 255.0))
}

/// Ease a cast out of the middle tones without moving black or white.
fn balance(curves: &mut [[f32; 256]; 3], counts: &[[u32; 256]; 3]) {
    let middles = [0, 1, 2].map(|channel| {
        let half = counts[channel].iter().sum::<u32>() / 2;
        let middle = reached(counts[channel].iter(), half) as usize;
        (curves[channel][middle.min(255)] / 255.0).clamp(0.05, 0.95)
    });
    let common = middles.iter().sum::<f32>() / 3.0;
    for (curve, middle) in curves.iter_mut().zip(middles) {
        let wanted = middle + (common - middle) * 0.3;
        let bend = (wanted.ln() / middle.ln()).clamp(0.9, 1.1);
        curve.iter_mut().for_each(|value| *value = 255.0 * (*value / 255.0).powf(bend));
    }
}

/// A sepia or black-and-white print has hardly anything far from its one tint. A colour
/// photo has colours of other hues.
fn is_one_tone(samples: &[[u8; 3]]) -> bool {
    // Each colour as a point on the colour wheel: how strong, and in which direction.
    let wheel: Vec<(f32, f32)> = samples
        .iter()
        .map(|pixel| {
            let [red, green, blue] = pixel.map(f32::from);
            (red - (green + blue) / 2.0, (green - blue) * 0.866)
        })
        .collect();
    let (x, y) = wheel.iter().fold((0.0, 0.0), |(x, y), point| (x + point.0, y + point.1));
    let tint = y.atan2(x);
    let others = wheel
        .iter()
        .filter(|(x, y)| {
            let away = (y.atan2(*x) - tint).rem_euclid(TAU);
            x.hypot(*y) > COLOURFUL && away.min(TAU - away) > OTHER_HUE
        })
        .count();
    others * 100 < wheel.len()
}

/// Every `step` pixels of the picture, leaving out any white border around it.
fn inside_borders(picture: &RgbImage, step: usize) -> Vec<[u8; 3]> {
    let (width, height) = picture.dimensions();
    let is_paper = |x: u32, y: u32| {
        let pixel = picture.get_pixel(x, y).0;
        let (low, high) = (pixel.into_iter().min().unwrap_or(0), pixel.into_iter().max().unwrap_or(0));
        low > 180 && high - low < 45
    };
    // How many lines in from one side are nearly all paper.
    let border = |across: u32, along: u32, at: &dyn Fn(u32, u32) -> bool| {
        (0..across * 3 / 20)
            .take_while(|&depth| {
                let checked = (0..along).step_by(2 * step);
                let total = checked.len();
                checked.filter(|&place| at(depth, place)).count() * 10 >= total * 8
            })
            .count() as u32
    };
    let left = border(width, height, &|depth, y| is_paper(depth, y));
    let right = border(width, height, &|depth, y| is_paper(width - 1 - depth, y));
    let top = border(height, width, &|depth, x| is_paper(x, depth));
    let bottom = border(height, width, &|depth, x| is_paper(x, height - 1 - depth));
    (top..height - bottom)
        .step_by(step)
        .flat_map(|y| (left..width - right).step_by(step).map(move |x| (x, y)))
        .map(|(x, y)| picture.get_pixel(x, y).0)
        .collect()
}
