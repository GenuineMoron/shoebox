//! What a picture file already says about itself, from its EXIF, XMP and IPTC.

use std::io::Cursor;

use exif::{Exif, In, Tag, Value};
use image::{ImageDecoder, ImageReader};

use crate::when::When;

/// Makers, models and programs that mean the file's date is when it was scanned.
const SCANNERS: [&str; 10] =
    ["epson", "scan", "fastfoto", "perfection", "coolscan", "opticfilm", "plustek", "silverfast", "noritsu", "lide"];
/// Captions that cameras write by themselves.
const CAMERA_CHATTER: [&str; 3] = ["OLYMPUS DIGITAL CAMERA", "SONY DSC", "MINOLTA DIGITAL CAMERA"];

#[derive(Default)]
pub(super) struct Details {
    pub caption: String,
    /// In a form [`When::read`] understands.
    pub when: String,
    pub place: String,
    pub people: Vec<String>,
}

pub(super) fn read(data: &[u8]) -> Details {
    let exif = exif::Reader::new().read_from_container(&mut Cursor::new(data)).ok();
    let (xmp, iptc) = packets(data);
    let first = |name: &str| values(&xmp, name).into_iter().next();
    let exif_text = |tag| exif.as_ref().and_then(|exif| text(exif, tag));

    let caption = first("dc:description")
        .or_else(|| dataset(&iptc, 120))
        .or_else(|| exif_text(Tag::ImageDescription))
        .filter(|caption| !CAMERA_CHATTER.contains(&caption.as_str()))
        .unwrap_or_default();

    let scanner = [
        exif_text(Tag::Make),
        exif_text(Tag::Model),
        exif_text(Tag::Software),
        first("tiff:Make"),
        first("tiff:Model"),
        first("xmp:CreatorTool"),
    ]
    .into_iter()
    .flatten()
    .any(|made_by| {
        let made_by = made_by.to_lowercase();
        SCANNERS.iter().any(|scanner| made_by.contains(scanner))
    });
    let when = (!scanner)
        .then(|| {
            exif_text(Tag::DateTimeOriginal)
                .and_then(|written| day(&written))
                .or_else(|| day(&first("photoshop:DateCreated")?))
        })
        .flatten()
        .unwrap_or_default();

    let place =
        [("Iptc4xmpCore:Location", 92), ("photoshop:City", 90), ("photoshop:State", 95), ("photoshop:Country", 101)]
            .into_iter()
            .filter_map(|(name, number)| first(name).or_else(|| dataset(&iptc, number)))
            .collect::<Vec<_>>()
            .join(", ");

    Details { caption, when, place, people: values(&xmp, "Iptc4xmpExt:PersonInImage") }
}

/// The XMP and IPTC blocks, empty when there are none.
fn packets(data: &[u8]) -> (String, Vec<u8>) {
    let decoder =
        ImageReader::new(Cursor::new(data)).with_guessed_format().ok().and_then(|reader| reader.into_decoder().ok());
    let Some(mut decoder) = decoder else {
        return Default::default();
    };
    let xmp = decoder.xmp_metadata().ok().flatten().unwrap_or_default();
    let iptc = decoder.iptc_metadata().ok().flatten().unwrap_or_default();
    (String::from_utf8_lossy(&xmp).into_owned(), iptc)
}

fn text(exif: &Exif, tag: Tag) -> Option<String> {
    let Value::Ascii(lines) = &exif.get_field(tag, In::PRIMARY)?.value else {
        return None;
    };
    tidy(&String::from_utf8_lossy(lines.first()?))
}

fn tidy(text: &str) -> Option<String> {
    let text = text.trim_matches(|c: char| c.is_whitespace() || c == '\0');
    (!text.is_empty()).then(|| text.to_owned())
}

/// `1985:06:12 10:00:00` or `1985-06-12T10:00:00+10:00` to `1985-06-12`.
fn day(written: &str) -> Option<String> {
    let day = written.split(['T', ' ']).next()?.replace(':', "-");
    When::read(&day).map(|_| day)
}

/// Every value of an XMP property, whether written as an element, a list or an attribute.
fn values(xmp: &str, name: &str) -> Vec<String> {
    let mut values: Vec<String> = elements(xmp, name)
        .into_iter()
        .flat_map(|inside| {
            let items = elements(inside, "rdf:li");
            if items.is_empty() { vec![inside] } else { items }
        })
        .filter_map(|value| tidy(&unescape(value)))
        .collect();
    if values.is_empty() {
        let attribute = format!("{name}=");
        values.extend(xmp.split_once(&attribute).and_then(|(_, after)| {
            let quote = after.chars().next().filter(|c| *c == '"' || *c == '\'')?;
            tidy(&unescape(after[1..].split(quote).next()?))
        }));
    }
    values
}

/// What is between each `<name …>` and `</name>`.
fn elements<'a>(xmp: &'a str, name: &str) -> Vec<&'a str> {
    let (open, close) = (format!("<{name}"), format!("</{name}>"));
    xmp.split(&open)
        .skip(1)
        .filter(|after| after.starts_with(['>', ' ', '\t', '\r', '\n']))
        .filter_map(|after| {
            let (_, inside) = after.split_once('>')?;
            inside.split_once(&close).map(|(inside, _)| inside)
        })
        .collect()
}

fn unescape(text: &str) -> String {
    [("&lt;", "<"), ("&gt;", ">"), ("&quot;", "\""), ("&apos;", "'"), ("&#xA;", "\n"), ("&#10;", "\n"), ("&amp;", "&")]
        .into_iter()
        .fold(text.to_owned(), |text, (from, to)| text.replace(from, to))
}

/// One of IPTC's numbered fields: 120 is the caption, 90 the city.
fn dataset(iptc: &[u8], number: u8) -> Option<String> {
    let start = iptc.windows(3).position(|marker| marker == [0x1c, 2, number])? + 3;
    let length = u16::from_be_bytes(iptc.get(start..start + 2)?.try_into().ok()?);
    let value = iptc.get(start + 2..start + 2 + usize::from(length))?;
    tidy(&String::from_utf8_lossy(value))
}
