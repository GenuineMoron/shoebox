use crate::{Error, Result};

const TILE: usize = 16;

/// Puts an uncompressed side together, and gives back its pixels and height.
///
/// It arrives in tiles of 16 by 16 pixels, left to right and top to bottom, and the pixels inside
/// each tile run down its columns. Tiles at the right are cut to fit. Those at the bottom are not:
/// the scanner sends them full height, but stops once it has sent as many pixels as the picture
/// should have, part of the way across. That last row of tiles is left out, and
/// [`Settings::margin`](crate::Settings::margin) makes sure it holds nothing but the scanner's backing.
pub(crate) fn assemble(sent: &[u8], width: usize, height: usize) -> Result<(Vec<u8>, usize)> {
    if width == 0 || height < TILE || sent.len() != width * height * 3 {
        log::warn!("a side of {width} x {height} came with {} bytes", sent.len());
        return Err(Error::Garbled);
    }
    let whole = height - height % TILE;
    let mut picture = vec![0; width * whole * 3];
    let mut pixels = sent.as_chunks::<3>().0.iter();
    for top in (0..whole).step_by(TILE) {
        for left in (0..width).step_by(TILE) {
            for x in left..(left + TILE).min(width) {
                for y in top..top + TILE {
                    let at = (y * width + x) * 3;
                    picture[at..at + 3].copy_from_slice(pixels.next().expect("the size was checked"));
                }
            }
        }
    }
    Ok((picture, whole))
}
