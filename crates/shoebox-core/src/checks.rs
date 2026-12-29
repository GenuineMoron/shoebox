//! Looks at a scan the way a careful person would, and says in plain words what to look at again.

use ff680w::Side;

const SIZE_MISMATCH_MM: f32 = 3.0;
const LINE_LEVELS: f32 = 1.6;
const BAND: usize = 8;
/// The print's own cut edge can look like a line.
const EDGE: usize = 40;
/// Columns closer than this belong to one line.
const SAME_LINE: usize = 8;

/// A hairline from dust on the glass, at a distance from the middle of the scanner.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Dust {
    pub mm_from_middle: f32,
    strength: f32,
}

#[derive(Debug, Default)]
pub struct Report {
    pub warnings: Vec<String>,
    pub front_dust: Option<Dust>,
    pub back_dust: Option<Dust>,
    /// The print was loaded face down.
    pub swapped: bool,
}

pub fn report(up: &Side, down: &Side) -> Report {
    let mut report = Report::default();
    let (up_blank, down_blank) = (is_blank(up), is_blank(down));
    report.swapped = up_blank && !down_blank;
    let (front, back) = if report.swapped { (down, up) } else { (up, down) };
    if report.swapped {
        report.warnings.push("was loaded face down, so front and back were swapped to match".into());
    } else if up_blank {
        report.warnings.push("both sides look blank".into());
    }
    let gap = front.width.abs_diff(back.width).max(front.height.abs_diff(back.height)) as f32 * 25.4 / front.dpi as f32;
    if gap > SIZE_MISMATCH_MM {
        report
            .warnings
            .push(format!("front and back differ in size by {gap:.0} mm, so two prints may have fed together"));
    }
    (report.front_dust, report.back_dust) = (dust(front), dust(back));
    if report.front_dust.is_some() {
        report.warnings.push("a hairline runs down the front, from dust on the scanner glass".into());
    }
    report
}

fn is_blank(side: &Side) -> bool {
    let (mut greys, mut colour) = (Vec::new(), 0.0);
    for y in (side.height / 12..side.height - side.height / 12).step_by(4) {
        for x in (side.width / 12..side.width - side.width / 12).step_by(4) {
            let pixel = &side.rgb[(y * side.width + x) * 3..][..3];
            let (low, high) = (pixel.iter().min().copied().unwrap_or(0), pixel.iter().max().copied().unwrap_or(0));
            greys.push(pixel.iter().map(|&v| f32::from(v)).sum::<f32>() / 3.0);
            colour += f32::from(high - low);
        }
    }
    if greys.is_empty() {
        return false;
    }
    let count = greys.len() as f32;
    let mean = greys.iter().sum::<f32>() / count;
    let spread = (greys.iter().map(|grey| (grey - mean).powi(2)).sum::<f32>() / count).sqrt();
    let place = greys.len() * 3 / 5;
    let paper = *greys.select_nth_unstable_by(place, f32::total_cmp).1;
    let ink = greys.iter().filter(|&&grey| grey < paper - 60.0).count() as f32 / count;
    paper > 170.0 && ink < 0.06 && spread < 28.0 && colour / count < 30.0
}

/// A thin bright line along the feed.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Hairline {
    /// Its column halfway down the rows that were searched.
    column: usize,
    /// How many pixels further right it is at the bottom of those rows than at the top.
    lean: isize,
    strength: f32,
    top: usize,
    depth: usize,
}

impl Hairline {
    /// Where the line crosses a row of the picture.
    pub(crate) fn column_at(&self, row: usize) -> f32 {
        let down = (row as f32 - self.top as f32) / self.depth as f32;
        self.column as f32 + self.lean as f32 * (down - 0.5)
    }
}

/// Dust stays put while the paper moves, so it draws a line along the feed, a pixel or so wide
/// and brighter than both its neighbours. The scanner straightens each print, which makes the
/// line lean by a few pixels, so the search follows it. Strongest first, one for each line, and
/// none within `edge` pixels of the sides.
pub(crate) fn hairlines(rgb: &[u8], width: usize, height: usize, edge: usize) -> Vec<Hairline> {
    let rows = (height - height / 10) / BAND;
    if width < 4 * edge || rows < 8 {
        return Vec::new();
    }
    let top = height / 20;
    let mut lines = vec![0.0f32; rows * width];
    let mut band = vec![0.0f32; width];
    for (row, line) in lines.chunks_exact_mut(width).enumerate() {
        band.fill(0.0);
        for y in 0..BAND {
            let start = (top + row * BAND + y) * width * 3;
            for (grey, pixel) in band.iter_mut().zip(rgb[start..start + width * 3].as_chunks::<3>().0) {
                *grey += pixel.iter().map(|&v| f32::from(v)).sum::<f32>();
            }
        }
        for x in 4..width - 4 {
            let beside = ((band[x - 3] + band[x - 4]) / 2.0).max((band[x + 3] + band[x + 4]) / 2.0);
            line[x] = ((band[x] - beside) / (3 * BAND) as f32).clamp(-1.0, 6.0);
        }
    }
    let mut found = Vec::new();
    let mut sums = vec![0.0f32; width];
    for lean in (-14..=14).step_by(2) {
        sums.fill(0.0);
        for (row, line) in lines.chunks_exact(width).enumerate() {
            let shift = (lean as f32 * (row as f32 / rows as f32 - 0.5)).round() as isize;
            for (sum, value) in sums[edge..width - edge].iter_mut().zip(&line[edge.wrapping_add_signed(shift)..]) {
                *sum += value;
            }
        }
        for (column, sum) in sums.iter().enumerate().take(width - edge).skip(edge) {
            let strength = sum / rows as f32;
            if strength > LINE_LEVELS {
                found.push(Hairline { column, lean, strength, top, depth: rows * BAND });
            }
        }
    }
    // One line shows up at several leans and neighbouring columns: keep its best.
    found.sort_by(|a, b| b.strength.total_cmp(&a.strength));
    let mut separate: Vec<Hairline> = Vec::new();
    for line in found {
        if separate.iter().all(|other| other.column.abs_diff(line.column) > SAME_LINE) {
            separate.push(line);
        }
    }
    separate
}

fn dust(side: &Side) -> Option<Dust> {
    let strongest = *hairlines(&side.rgb, side.width, side.height, EDGE).first()?;
    Some(Dust {
        mm_from_middle: (strongest.column as f32 - side.width as f32 / 2.0) * 25.4 / side.dpi as f32,
        strength: strongest.strength,
    })
}
