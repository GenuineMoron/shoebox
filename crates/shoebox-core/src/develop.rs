//! Turns two sides from the scanner into finished files: the front with nothing lost, the back as
//! a fine JPEG, and a small screen copy of each.

use std::io::{self, Cursor};

use ff680w::{Facing, Side};
use image::RgbImage;
use image::imageops::{crop_imm, thumbnail};
use jpeg_encoder::{ColorType, Density, Encoder, SamplingFactor};
use tiff::decoder::{Decoder, DecodingResult};
use tiff::encoder::colortype::RGB8;
use tiff::encoder::{Compression, DeflateLevel, Predictor, Rational, TiffEncoder};
use tiff::tags::{ResolutionUnit, Tag};

use crate::archive::{File, Files, Print, now};
use crate::checks::{Dust, report};
use crate::finish::trim::inside_backing;
use crate::profile;
use crate::upright::Upright;

pub(crate) const PREVIEW: u32 = 1600;

pub struct Developed {
    pub print: Print,
    pub files: Files,
    pub front_dust: Option<Dust>,
    pub back_dust: Option<Dust>,
}

pub fn develop(up: &Side, down: &Side, id: String, batch: &str, upright: Option<&Upright>) -> io::Result<Developed> {
    debug_assert!(up.facing == Facing::Up && down.facing == Facing::Down);
    let (up_inside, down_inside) = (inside(up), inside(down));
    let report = report(&up_inside, &down_inside);
    let (front, back) = if report.swapped { (down, up) } else { (up, down) };
    let scanned = now();
    let facts = facts(&id, batch, &scanned);
    let master = exact(front, &facts)?;
    if !matches!(Decoder::new(Cursor::new(&master)).and_then(|mut saved| saved.read_image()), Ok(DecodingResult::U8(saved)) if saved == front.rgb)
    {
        return Err(io::Error::other(format!("{id} didn't save exactly. Scan it again.")));
    }
    let (front_inside, back_inside) = if report.swapped { (down_inside, up_inside) } else { (up_inside, down_inside) };
    let (front_view, back_view) = (for_screen(&front_inside), for_screen(&back_inside));
    let files = Files {
        front: File { data: master, kind: "tif", preview: preview(&front_view)? },
        back: Some(File {
            data: jpeg(&back.rgb, back.width, back.height, 95, Some((back.dpi, &facts)))?,
            kind: "jpg",
            preview: preview(&back_view)?,
        }),
    };
    let (turn, back_turn) = upright.map_or((0, 0), |upright| (upright.turn(&front_view), upright.turn(&back_view)));
    let print = Print {
        id,
        scanned,
        warnings: report.warnings,
        turn,
        back_turn,
        upright: upright.is_some(),
        ..Print::default()
    };
    Ok(Developed { print, files, front_dust: report.front_dust, back_dust: report.back_dust })
}

fn exact(side: &Side, facts: &str) -> io::Result<Vec<u8>> {
    let mut data = Cursor::new(Vec::with_capacity(side.rgb.len() * 2 / 3));
    let mut save = || {
        let mut tiff = TiffEncoder::new(&mut data)?
            .with_compression(Compression::Deflate(DeflateLevel::Balanced))
            .with_predictor(Predictor::Horizontal);
        let mut image = tiff.new_image::<RGB8>(side.width as u32, side.height as u32)?;
        image.resolution(ResolutionUnit::Inch, Rational { n: side.dpi, d: 1 });
        image.encoder().write_tag(Tag::Make, "EPSON")?;
        image.encoder().write_tag(Tag::Model, "FF-680W")?;
        image.encoder().write_tag(Tag::IccProfile, profile::scanner().as_slice())?;
        image.encoder().write_tag(Tag::Unknown(700), facts.as_bytes())?;
        image.write_data(&side.rgb)
    };
    save().map_err(io::Error::other)?;
    Ok(data.into_inner())
}

pub(crate) fn jpeg(
    rgb: &[u8],
    width: usize,
    height: usize,
    quality: u8,
    scan: Option<(u32, &str)>,
) -> io::Result<Vec<u8>> {
    let mut data = Vec::new();
    let mut save = || {
        let mut encoder = Encoder::new(&mut data, quality);
        encoder.set_sampling_factor(SamplingFactor::F_1_1);
        if let Some((dpi, facts)) = scan {
            encoder.set_density(Density::Inch { x: dpi as u16, y: dpi as u16 });
            encoder.add_icc_profile(&profile::scanner())?;
            encoder.add_app_segment(1, &[b"http://ns.adobe.com/xap/1.0/\0", facts.as_bytes()].concat())?;
        }
        encoder.encode(rgb, width as u16, height as u16, ColorType::Rgb)
    };
    save().map_err(io::Error::other)?;
    Ok(data)
}

/// The side without the scanner's backing round it. The master keeps the backing; what people see
/// doesn't need it.
fn inside(side: &Side) -> Side {
    let whole = RgbImage::from_raw(side.width as u32, side.height as u32, side.rgb.clone())
        .expect("the driver checked the size");
    let [left, top, width, height] = inside_backing(&whole);
    let rgb = crop_imm(&whole, left, top, width, height).to_image().into_raw();
    Side { width: width as usize, height: height as usize, rgb, ..*side }
}

/// A small copy. Scans are stored at gamma 1.8 and screens expect about 2.2.
fn for_screen(side: &Side) -> RgbImage {
    let full = image::ImageBuffer::<image::Rgb<u8>, &[u8]>::from_raw(side.width as u32, side.height as u32, &side.rgb)
        .expect("the driver checked the size");
    let scale = (PREVIEW as f32 / side.width.max(side.height) as f32).min(1.0);
    let mut small = thumbnail(&full, (side.width as f32 * scale) as u32, (side.height as f32 * scale) as u32);
    let tones = profile::screen_tones();
    small.iter_mut().for_each(|value| *value = tones[usize::from(*value)]);
    small
}

pub(crate) fn preview(view: &RgbImage) -> io::Result<Vec<u8>> {
    jpeg(view, view.width() as usize, view.height() as usize, 88, None)
}

fn facts(id: &str, batch: &str, scanned: &str) -> String {
    let batch = batch.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;");
    format!(
        "<?xpacket begin=\"\u{feff}\" id=\"W5M0MpCehiHzreSzNTczkc9d\"?><x:xmpmeta xmlns:x=\"adobe:ns:meta/\"><rdf:RDF xmlns:rdf=\"http://www.w3.org/1999/02/22-rdf-syntax-ns#\"><rdf:Description rdf:about=\"\" xmlns:dc=\"http://purl.org/dc/elements/1.1/\" xmlns:xmp=\"http://ns.adobe.com/xap/1.0/\"><dc:identifier>{id}</dc:identifier><dc:source>{batch}</dc:source><xmp:MetadataDate>{scanned}</xmp:MetadataDate></rdf:Description></rdf:RDF></x:xmpmeta><?xpacket end=\"w\"?>"
    )
}
