//! Finds what the scanner leaves around a print: a sliver of its pale blue-grey backing. Cutting
//! into a photo is worse than leaving a sliver, so anything doubtful stays.

use image::RgbImage;

use super::straight_line;

/// 2.5 mm at 600 dpi: the margin the scan asks for, and some more for a print that went in crooked.
const DEEPEST: u32 = 60;
/// The cut edge of the paper itself shows as a thin line, a few pixels wide.
const CUT_EDGE: u32 = 4;
const PIECES: usize = 24;
/// Fewer pieces than this agreeing isn't an edge.
const AGREEING: usize = 4;
/// Paper curls a little, so a straight edge can bow by this many pixels.
const CURVE: f32 = 6.0;
/// Straight edges stray by 1 to 3 pixels at 600 dpi, and wavy ones by about 10.
const WAVE: f32 = 7.0;

#[derive(Clone, Copy)]
enum Edge {
    Left,
    Top,
    Right,
    Bottom,
}

/// The left, top, width and height of the picture without its surroundings. Needs scanner tones.
pub(crate) fn inside_backing(picture: &RgbImage) -> [u32; 4] {
    let (width, height) = picture.dimensions();
    if width < 8 * DEEPEST || height < 8 * DEEPEST {
        return [0, 0, width, height];
    }
    let edges = [Edge::Left, Edge::Top, Edge::Right, Edge::Bottom].map(|edge| look(picture, edge));
    // Old prints were often cut with a wavy edge all the way round, and the wave is part of the print.
    let wavy = edges.iter().filter(|found| found.unevenness >= WAVE).count() >= 3;
    let [left, top, right, bottom] = edges.map(|found| if wavy { found.nearest } else { found.sliver });
    [left, top, width - left - right, height - top - bottom]
}

/// What one edge of the print looks like.
#[derive(Default)]
struct Found {
    /// How much to cut for a straight edge: everything outside it, and the cut edge itself.
    sliver: u32,
    /// Where the paper comes nearest to the edge of the picture.
    nearest: u32,
    /// How far most of the edge strays from a straight line, in pixels.
    unevenness: f32,
}

fn look(picture: &RgbImage, edge: Edge) -> Found {
    let length = match edge {
        Edge::Left | Edge::Right => picture.height(),
        Edge::Top | Edge::Bottom => picture.width(),
    };
    let along: Vec<u32> = (2..length - 2).step_by(4).collect();
    let runs: Vec<(u32, u32)> = along.iter().map(|&along| (along, run(picture, edge, along))).collect();
    // Each piece of the edge says how far in its backing goes.
    let pieces: Vec<(f32, f32)> = runs
        .chunks(runs.len().div_ceil(PIECES))
        .filter_map(|piece| {
            // The backing can sit right on the edge of what counts as its colour, so some spots miss it.
            let mut depths: Vec<u32> = piece.iter().map(|&(_, depth)| depth).filter(|&depth| depth > 0).collect();
            if depths.len() * 3 < piece.len() {
                return None;
            }
            let place = depths.len() / 2;
            let depth = *depths.select_nth_unstable(place).1;
            // Deeper than a sliver can be means the picture itself is this colour here.
            (depth <= DEEPEST).then_some((piece[piece.len() / 2].0 as f32, depth as f32))
        })
        .collect();
    let (start, slope) = straight_line(&pieces);
    let mut found = Found::default();

    let mut backing: Vec<(f32, f32)> = runs
        .iter()
        .filter(|&&(_, depth)| depth > 0 && depth <= DEEPEST)
        .map(|&(along, depth)| (depth as f32 - start - slope * along as f32, depth as f32))
        .collect();
    if backing.len() * 2 > runs.len() {
        let size = backing.len();
        let at = |share: usize| size * share / 100;
        backing.sort_by(|a, b| a.0.total_cmp(&b.0));
        found.unevenness = backing[at(90)].0 - backing[at(10)].0;
        backing.sort_by(|a, b| a.1.total_cmp(&b.1));
        found.nearest = (backing[at(2)].1 as u32).saturating_sub(2);
    }

    // A straight edge lines up all the way along. Speckled detail doesn't.
    let agreeing: Vec<f32> = pieces
        .iter()
        .filter(|(along, depth)| (start + slope * along - depth).abs() <= CURVE)
        .map(|&(_, depth)| depth)
        .collect();
    if agreeing.len() >= AGREEING && agreeing.len() * 10 >= pieces.len() * 7 {
        let deepest = agreeing.into_iter().fold(0.0, f32::max) as u32;
        found.sliver = (deepest + CUT_EDGE).min(DEEPEST);
    }
    found
}

/// How many pixels of backing lead in from the edge at one spot, or 0 when what follows looks
/// no different.
fn run(picture: &RgbImage, edge: Edge, along: u32) -> u32 {
    let pixel = |depth: u32| {
        let mut sum = [0u32; 3];
        for along in along - 2..=along + 2 {
            let (x, y) = match edge {
                Edge::Left => (depth, along),
                Edge::Top => (along, depth),
                Edge::Right => (picture.width() - 1 - depth, along),
                Edge::Bottom => (along, picture.height() - 1 - depth),
            };
            for (sum, &value) in sum.iter_mut().zip(&picture.get_pixel(x, y).0) {
                *sum += u32::from(value);
            }
        }
        sum.map(|sum| (sum / 5) as i32)
    };
    let outer = pixel(0);
    if !is_backing(outer) {
        return 0;
    }
    // On the edge that goes in first, the backing sinks smoothly into the shadow the print casts.
    // The print starts where that breaks: a colour, a lighter tone, or a sudden step.
    let mut darkest = brightness(outer);
    for depth in 1..=DEEPEST {
        let here = pixel(depth);
        let light = brightness(here);
        if !is_grey(here) || light > darkest + 6 || light < darkest - 14 {
            let inner = pixel(depth + 3);
            let differs = outer.iter().zip(inner).any(|(a, b)| (a - b).abs() >= 12);
            return if differs { depth } else { 0 };
        }
        darkest = darkest.min(light);
    }
    DEEPEST + 1
}

fn brightness(pixel: [i32; 3]) -> i32 {
    pixel.iter().sum::<i32>() / 3
}

/// Backing or its shadow: next to no colour. A bright print tints the darkest part of its shadow.
fn is_grey(pixel: [i32; 3]) -> bool {
    let [red, green, blue] = pixel;
    let warmth = if brightness(pixel) < 100 { 14 } else { 4 };
    (-warmth..=14).contains(&(green - red)) && (-warmth..=18).contains(&(blue - red)) && (blue - green).abs() <= 8
}

/// A faintly cool grey, from lit to shadowed. Photo paper is warmer.
fn is_backing([red, green, blue]: [i32; 3]) -> bool {
    (45..=195).contains(&brightness([red, green, blue]))
        && (-1..=14).contains(&(green - red))
        && (1..=18).contains(&(blue - red))
        && (blue - green).abs() <= 8
}
