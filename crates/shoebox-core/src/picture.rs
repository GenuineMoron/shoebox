//! Reads a picture the way its file says it should be seen: the right way up, in screen colours.

use image::{DynamicImage, ImageDecoder, ImageResult, Limits, RgbImage};
use moxcms::{ColorProfile, DataColorSpace, Layout, TransformOptions};

use crate::profile;

/// Room for the largest scans people make, such as A3 at 1200 dpi in 16-bit colour.
const LARGEST: u64 = 4_000_000_000;

pub(crate) fn limits() -> Limits {
    let mut limits = Limits::default();
    limits.max_alloc = Some(LARGEST);
    limits
}

/// The pixels, and whether they came off the scanner. Those are still in the scanner's own tones.
pub(crate) fn read(mut decoder: impl ImageDecoder) -> ImageResult<(RgbImage, bool)> {
    let icc = decoder.icc_profile()?;
    let orientation = decoder.orientation()?;
    let mut picture = DynamicImage::from_decoder(decoder)?;
    picture.apply_orientation(orientation);
    let mut picture = picture.into_rgb8();
    let scanned = icc.as_ref().is_some_and(|icc| *icc == profile::scanner());
    if let Some(icc) = icc.filter(|_| !scanned) {
        to_srgb(&mut picture, &icc);
    }
    Ok((picture, scanned))
}

/// Phones and cameras often save in a wider range of colours than screens expect. A profile that
/// makes no sense is ignored, which is what other viewers do.
fn to_srgb(picture: &mut RgbImage, icc: &[u8]) {
    let Ok(from) = ColorProfile::new_from_slice(icc) else { return };
    if from.color_space != DataColorSpace::Rgb {
        return;
    }
    let change =
        from.create_transform_8bit(Layout::Rgb, &ColorProfile::new_srgb(), Layout::Rgb, TransformOptions::default());
    let mut changed = RgbImage::new(picture.width(), picture.height());
    if change.is_ok_and(|change| change.transform(picture, &mut changed).is_ok()) {
        *picture = changed;
    }
}
