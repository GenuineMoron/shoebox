//! Fills in the hairlines that dust on the scanner glass draws, from the clean pixels either
//! side. Only the line itself changes.

use image::RgbImage;

use super::straight_line;
use crate::checks::{Hairline, hairlines};

/// Lines are searched for this far in from the sides: past any backing and the print's own edge.
const EDGE: usize = 40;
const BLOCK: usize = 32;
/// The furthest a line spreads either side of its middle.
const SPREAD: isize = 2;
/// How much brighter than its surroundings a line must be to count as showing.
const SHOWING: f32 = 0.8;
/// How far the fitted position of a line can be out, in pixels.
const BETWEEN: f32 = 0.3;

pub(super) fn mend(picture: &mut RgbImage) {
    let (width, height) = (picture.width() as usize, picture.height() as usize);
    for line in hairlines(picture, width, height, EDGE) {
        mend_line(picture, &line);
    }
}

fn mend_line(picture: &mut RgbImage, line: &Hairline) {
    let (width, height) = (picture.width() as usize, picture.height() as usize);
    let blocks: Vec<(usize, usize)> = (0..height).step_by(BLOCK).map(|top| (top, (top + BLOCK).min(height))).collect();
    // The search only knows the line to a pixel or so. Find it again block by block.
    let seen: Vec<(f32, f32)> = blocks
        .iter()
        .filter_map(|&rows| {
            let (offset, excess) = (-3..=3)
                .map(|offset| (offset, excess(picture, rows, |y| line.column_at(y), offset)))
                .max_by(|a, b| a.1.total_cmp(&b.1))?;
            let middle = (rows.0 + rows.1) / 2;
            (excess > SHOWING).then(|| (middle as f32, line.column_at(middle) + offset as f32))
        })
        .collect();
    // Dust marks the whole length. Something in only part of the picture is part of the picture.
    if seen.len() * 2 < blocks.len() {
        return;
    }
    let (start, slope) = straight_line(&seen);
    let column = |y: usize| start + slope * y as f32;
    let showing: Vec<bool> = blocks.iter().map(|&rows| excess(picture, rows, column, 0) > SHOWING).collect();
    let profile = |offset: isize| {
        let shown: Vec<f32> = blocks
            .iter()
            .zip(&showing)
            .filter(|(_, shows)| **shows)
            .map(|(&rows, _)| excess(picture, rows, column, offset))
            .collect();
        shown.iter().sum::<f32>() / shown.len().max(1) as f32
    };
    let faintest = profile(0) * 0.3;
    let reach = |side: isize| (1..=SPREAD).take_while(|&step| profile(side * step) > faintest).count() as isize;
    let (left, right) = (reach(-1), reach(1));
    for (place, &(top, bottom)) in blocks.iter().enumerate() {
        // A block beside one where the line shows gets mended too, so it doesn't stop short.
        let near = &showing[place.saturating_sub(1)..(place + 2).min(blocks.len())];
        if !near.contains(&true) {
            continue;
        }
        for y in top..bottom {
            // Where the line falls between two columns, take both.
            let first = (column(y) - BETWEEN).round() as isize - left;
            let last = (column(y) + BETWEEN).round() as isize + right;
            if first < 2 || last + 2 >= width as isize {
                continue;
            }
            blend(picture, y as u32, first as u32, last as u32);
        }
    }
}

/// How much brighter one column beside the line is than the pixels around it, over some rows.
fn excess(picture: &RgbImage, (top, bottom): (usize, usize), column: impl Fn(usize) -> f32, offset: isize) -> f32 {
    let grey = |x: isize, y: usize| {
        let x = x.clamp(0, picture.width() as isize - 1) as u32;
        picture.get_pixel(x, y as u32).0.map(f32::from).iter().sum::<f32>() / 3.0
    };
    let total: f32 = (top..bottom)
        .map(|y| {
            let x = column(y).round() as isize + offset;
            (grey(x, y) - (grey(x - 4, y) + grey(x + 4, y)) / 2.0).clamp(-12.0, 12.0)
        })
        .sum();
    total / (bottom - top) as f32
}

/// Replace columns `first..=last` of one row with a blend of what is on either side.
fn blend(picture: &mut RgbImage, y: u32, first: u32, last: u32) {
    let side = |a: u32, b: u32| {
        let (a, b) = (picture.get_pixel(a, y).0, picture.get_pixel(b, y).0);
        [0, 1, 2].map(|channel| (f32::from(a[channel]) + f32::from(b[channel])) / 2.0)
    };
    let (before, after) = (side(first - 2, first - 1), side(last + 1, last + 2));
    for x in first..=last {
        let along = (x + 1 - first) as f32 / (last + 2 - first) as f32;
        picture.get_pixel_mut(x, y).0 =
            [0, 1, 2].map(|channel| (before[channel] + (after[channel] - before[channel]) * along).round() as u8);
    }
}
