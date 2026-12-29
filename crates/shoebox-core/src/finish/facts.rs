//! What is known about a photo, written inside its copy as EXIF and XMP so it travels with it.
//! A guessed date is marked as one, and an unknown date is left out, so no other software
//! mistakes the day it was scanned for the day it was taken.

use crate::archive::Print;
use crate::when::When;

const APPROXIMATE: &str = "Date is approximate";

/// One print's facts, shared by the files made from it and the catalogue.
pub(super) struct Facts<'a> {
    pub print: &'a Print,
    pub batch: &'a str,
    pub from: &'a str,
    pub made: &'a str,
}

impl Facts<'_> {
    pub fn when(&self) -> Option<When> {
        When::read(&self.print.when)
    }

    /// The note, then when it was taken if that needs saying.
    fn description(&self) -> String {
        let guess = self.when().filter(|when| !when.exact()).map(|when| when.sentence());
        [Some(self.print.note.trim().to_owned()), guess]
            .into_iter()
            .flatten()
            .filter(|part| !part.is_empty())
            .collect::<Vec<_>>()
            .join("\n")
    }

    /// The APP1 segment that carries EXIF: a tiny TIFF file with two lists of tags.
    pub fn exif(&self) -> Vec<u8> {
        let text = |tag: u16, value: &str| {
            (!value.is_empty()).then(|| Tag { tag, kind: 2, data: [value.as_bytes(), &[0]].concat() })
        };
        let taken = self.when().map(|when| format!("{} 12:00:00", when.sort_day().to_string().replace('-', ":")));
        let details: Vec<Tag> = [
            Some(Tag { tag: 0x9000, kind: 7, data: b"0232".to_vec() }),
            taken.and_then(|taken| text(0x9003, &taken)),
            // sRGB.
            Some(Tag { tag: 0xa001, kind: 3, data: 1u16.to_le_bytes().to_vec() }),
        ]
        .into_iter()
        .flatten()
        .collect();
        let mut main: Vec<Tag> =
            [text(0x010e, &self.description()), text(0x013b, self.from)].into_iter().flatten().collect();
        // Where the second list starts, filled in once the first list's size is known.
        main.push(Tag { tag: 0x8769, kind: 4, data: vec![0; 4] });
        let start = 8;
        let after = start + directory(&main, start).len();
        if let Some(pointer) = main.last_mut() {
            pointer.data = (after as u32).to_le_bytes().to_vec();
        }
        [
            b"Exif\0\0II*\0".as_slice(),
            &(start as u32).to_le_bytes(),
            &directory(&main, start),
            &directory(&details, after),
        ]
        .concat()
    }

    /// The APP1 segment that carries XMP.
    pub fn xmp(&self) -> Vec<u8> {
        let when = self.when();
        let people: Vec<&str> = self.print.people.iter().map(String::as_str).collect();
        let mut subjects = people.clone();
        subjects.push(&self.print.place);
        if when.is_some_and(|when| !when.exact()) {
            subjects.push(APPROXIMATE);
        }
        let description = self.description();
        let mut body = String::new();
        if !description.is_empty() {
            body += &format!(
                "<dc:description><rdf:Alt><rdf:li xml:lang=\"x-default\">{}</rdf:li></rdf:Alt></dc:description>",
                escape(&description)
            );
        }
        body += &element("dc:identifier", &self.print.id);
        body += &element("dc:source", self.batch);
        body += &bag("dc:subject", &subjects);
        body += &element("photoshop:DateCreated", &when.and_then(|when| when.known()).unwrap_or_default());
        body += &bag("Iptc4xmpExt:PersonInImage", &people);
        body += &element("Iptc4xmpCore:Location", &self.print.place);
        body += &element("xmp:MetadataDate", self.made);
        format!(
            "http://ns.adobe.com/xap/1.0/\0<?xpacket begin=\"\u{feff}\" id=\"W5M0MpCehiHzreSzNTczkc9d\"?><x:xmpmeta xmlns:x=\"adobe:ns:meta/\"><rdf:RDF xmlns:rdf=\"http://www.w3.org/1999/02/22-rdf-syntax-ns#\"><rdf:Description rdf:about=\"\" xmlns:dc=\"http://purl.org/dc/elements/1.1/\" xmlns:xmp=\"http://ns.adobe.com/xap/1.0/\" xmlns:photoshop=\"http://ns.adobe.com/photoshop/1.0/\" xmlns:Iptc4xmpExt=\"http://iptc.org/std/Iptc4xmpExt/2008-02-29/\" xmlns:Iptc4xmpCore=\"http://iptc.org/std/Iptc4xmpCore/1.0/xmlns/\">{body}</rdf:Description></rdf:RDF></x:xmpmeta><?xpacket end=\"w\"?>"
        )
        .into_bytes()
    }
}

struct Tag {
    tag: u16,
    /// TIFF's number for the sort of value: text, short, long or raw bytes.
    kind: u16,
    data: Vec<u8>,
}

/// A TIFF list of tags that will sit at `start`. Values over 4 bytes go straight after it.
fn directory(tags: &[Tag], start: usize) -> Vec<u8> {
    let mut list = (tags.len() as u16).to_le_bytes().to_vec();
    let mut long = Vec::new();
    let values = start + 2 + 12 * tags.len() + 4;
    for Tag { tag, kind, data } in tags {
        let size = match kind {
            3 => 2,
            4 => 4,
            _ => 1,
        };
        list.extend(tag.to_le_bytes());
        list.extend(kind.to_le_bytes());
        list.extend(((data.len() / size) as u32).to_le_bytes());
        if data.len() <= 4 {
            let mut short = data.clone();
            short.resize(4, 0);
            list.extend(short);
        } else {
            list.extend(((values + long.len()) as u32).to_le_bytes());
            long.extend(data);
            long.resize(long.len().next_multiple_of(2), 0);
        }
    }
    list.extend([0; 4]);
    list.extend(long);
    list
}

fn element(name: &str, value: &str) -> String {
    match value.is_empty() {
        true => String::new(),
        false => format!("<{name}>{}</{name}>", escape(value)),
    }
}

fn bag(name: &str, values: &[&str]) -> String {
    let items: String = values
        .iter()
        .filter(|value| !value.is_empty())
        .map(|value| format!("<rdf:li>{}</rdf:li>", escape(value)))
        .collect();
    match items.is_empty() {
        true => items,
        false => format!("<{name}><rdf:Bag>{items}</rdf:Bag></{name}>"),
    }
}

fn escape(text: &str) -> String {
    text.chars()
        .filter(|&c| !c.is_control() || c == '\n' || c == '\t')
        .collect::<String>()
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}
