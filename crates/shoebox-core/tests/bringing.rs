//! What someone adding their relatives' pictures would notice.

use std::fs;
use std::io::Cursor;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use exif::experimental::Writer;
use exif::{Field, In, Tag, Value};
use ff680w::Stop;
use image::{ImageFormat, Rgb, RgbImage};
use jpeg_encoder::{ColorType, Encoder};
use shoebox_core::archive::{Archive, Batch, Print};
use shoebox_core::bring::{Brought, bring, look};
use shoebox_core::when::When;
use tempfile::TempDir;

struct Shelf {
    _folder: TempDir,
    theirs: PathBuf,
    archive: Archive,
    batch: Batch,
}

impl Shelf {
    fn new() -> Self {
        let folder = tempfile::tempdir().unwrap();
        let theirs = folder.path().join("From Aunt May");
        fs::create_dir_all(&theirs).unwrap();
        let archive = Archive::open(folder.path().join("Family Photos")).unwrap();
        let batch = archive.create("From May").unwrap();
        Self { _folder: folder, theirs, archive, batch }
    }

    fn put(&self, name: &str, data: &[u8]) -> PathBuf {
        let path = self.theirs.join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, data).unwrap();
        path
    }

    fn bring(&self) -> (Brought, Vec<Print>) {
        let added = Mutex::new(Vec::new());
        let found = look(&self.theirs).unwrap();
        let brought = bring(&self.archive, &self.batch, &found, None, &Stop::default(), &|print| {
            added.lock().unwrap().push(print);
        })
        .unwrap();
        (brought, added.into_inner().unwrap())
    }

    fn master(&self, file: &str) -> Vec<u8> {
        fs::read(self.batch.folder().join(file)).unwrap()
    }
}

/// A wide picture, different for every shade.
fn jpeg(shade: u8, segments: &[(u8, Vec<u8>)]) -> Vec<u8> {
    let mut data = Vec::new();
    let mut encoder = Encoder::new(&mut data, 90);
    for (marker, segment) in segments {
        encoder.add_app_segment(*marker, segment.clone()).unwrap();
    }
    encoder.encode(&vec![shade; 40 * 20 * 3], 40, 20, ColorType::Rgb).unwrap();
    data
}

fn exif(fields: &[(Tag, Value)]) -> (u8, Vec<u8>) {
    let fields: Vec<Field> =
        fields.iter().map(|(tag, value)| Field { tag: *tag, ifd_num: In::PRIMARY, value: value.clone() }).collect();
    let mut writer = Writer::new();
    fields.iter().for_each(|field| writer.push_field(field));
    let mut data = Cursor::new(Vec::new());
    writer.write(&mut data, false).unwrap();
    (1, [b"Exif\0\0".as_slice(), &data.into_inner()].concat())
}

fn words(text: &str) -> Value {
    Value::Ascii(vec![text.as_bytes().to_vec()])
}

fn xmp(inside: &str) -> (u8, Vec<u8>) {
    let packet = format!(
        "<x:xmpmeta xmlns:x=\"adobe:ns:meta/\"><rdf:RDF><rdf:Description>{inside}</rdf:Description></rdf:RDF></x:xmpmeta>"
    );
    (1, [b"http://ns.adobe.com/xap/1.0/\0", packet.as_bytes()].concat())
}

fn iptc_caption(text: &str) -> (u8, Vec<u8>) {
    let mut data = b"Photoshop 3.0\x008BIM\x04\x04\0\0".to_vec();
    data.extend(((text.len() + 5) as u32).to_be_bytes());
    data.extend([0x1c, 2, 120]);
    data.extend((text.len() as u16).to_be_bytes());
    data.extend(text.as_bytes());
    data.resize(data.len().next_multiple_of(2), 0);
    (13, data)
}

#[test]
fn pictures_arrive_byte_for_byte_in_order_with_their_backs() {
    let shelf = Shelf::new();
    let pictures = [
        ("photo 2.jpg", jpeg(10, &[])),
        ("photo 2_b.jpg", jpeg(20, &[])),
        ("photo 2_a.jpg", jpeg(30, &[])),
        ("photo 10.jpg", jpeg(40, &[])),
        ("photo 10-back.jpg", jpeg(50, &[])),
        ("trip/beach.jpg", jpeg(60, &[])),
        ("trip/beach_back.jpg", jpeg(70, &[])),
    ];
    for (name, data) in &pictures {
        shelf.put(name, data);
    }
    shelf.put(".hidden.jpg", &jpeg(80, &[]));
    shelf.put("phone.heic", b"not one we can read");
    shelf.put("letter.txt", b"Dear all");
    shelf.put("broken.jpg", b"half a file");

    let (brought, added) = shelf.bring();
    assert_eq!((brought.added, brought.already_here), (3, 0));
    assert_eq!(added.iter().map(|print| print.id.as_str()).collect::<Vec<_>>(), ["FP-00001", "FP-00002", "FP-00003"]);
    for (id, front, back) in [("FP-00001", 0, 1), ("FP-00002", 3, 4), ("FP-00003", 5, 6)] {
        assert_eq!(shelf.master(&format!("{id}-front.jpg")), pictures[front].1);
        assert_eq!(shelf.master(&format!("{id}-back.jpg")), pictures[back].1);
    }
    let skipped = brought.skipped.join("\n");
    assert_eq!(brought.skipped.len(), 3, "{skipped}");
    assert!(skipped.contains("phone.heic") && skipped.contains("Convert it to JPEG"));
    assert!(skipped.contains("photo 2_a.jpg") && skipped.contains("broken.jpg"));
    assert_eq!(shelf.batch.problems(), [""; 0]);
    for (name, data) in &pictures {
        assert_eq!(&fs::read(shelf.theirs.join(name)).unwrap(), data);
    }
}

#[test]
fn other_kinds_of_picture_are_kept_as_they_are() {
    let shelf = Shelf::new();
    for (name, format) in [("a.png", ImageFormat::Png), ("b.tiff", ImageFormat::Tiff), ("c.webp", ImageFormat::WebP)] {
        RgbImage::from_pixel(30, 20, Rgb([name.as_bytes()[0]; 3]))
            .save_with_format(shelf.theirs.join(name), format)
            .unwrap();
    }
    let (brought, added) = shelf.bring();
    assert_eq!(brought.added, 3, "{:?}", brought.skipped);
    let kept: Vec<_> = added.iter().map(|print| print.front.file.clone()).collect();
    assert_eq!(kept, ["FP-00001-front.png", "FP-00002-front.tif", "FP-00003-front.webp"]);
    assert_eq!(shelf.master(&kept[1]), fs::read(shelf.theirs.join("b.tiff")).unwrap());
}

#[test]
fn the_same_file_is_only_added_once() {
    let shelf = Shelf::new();
    shelf.put("one.jpg", &jpeg(10, &[]));
    shelf.put("again/one copy.jpg", &jpeg(10, &[]));
    let (brought, _) = shelf.bring();
    assert_eq!((brought.added, brought.already_here), (1, 1));
    shelf.batch.remove(&["FP-00001".to_owned()]).unwrap();
    let (brought, _) = shelf.bring();
    assert_eq!((brought.added, brought.already_here), (0, 2));
    shelf.put("one_b.jpg", &jpeg(20, &[]));
    let (brought, _) = shelf.bring();
    assert!(brought.skipped[0].contains("one_b.jpg wasn't added"));
}

#[test]
fn what_the_file_says_about_itself_comes_across() {
    let shelf = Shelf::new();
    shelf.put(
        "IMG_1234.jpg",
        &jpeg(
            10,
            &[
                exif(&[
                    (Tag::ImageDescription, words("OLYMPUS DIGITAL CAMERA")),
                    (Tag::DateTimeOriginal, words("2003:07:19 14:02:11")),
                ]),
                xmp(
                    "<dc:description><rdf:Alt><rdf:li xml:lang=\"x-default\">Nan &amp; Grandad</rdf:li></rdf:Alt></dc:description>\
                     <Iptc4xmpExt:PersonInImage><rdf:Bag><rdf:li>Nan</rdf:li><rdf:li>Grandad</rdf:li></rdf:Bag></Iptc4xmpExt:PersonInImage>\
                     <photoshop:City>Whitstable</photoshop:City><photoshop:Country>England</photoshop:Country>",
                ),
            ],
        ),
    );
    shelf.put(
        "Wedding day.jpg",
        &jpeg(20, &[iptc_caption("Outside the church"), xmp("<photoshop:DateCreated>1968-05</photoshop:DateCreated>")]),
    );
    shelf.put(
        "Scan0001.jpg",
        &jpeg(
            30,
            &[
                exif(&[(Tag::Make, words("EPSON")), (Tag::DateTimeOriginal, words("2024:01:05 09:00:00"))]),
                xmp("<photoshop:DateCreated>2024-01-05</photoshop:DateCreated>"),
            ],
        ),
    );
    let (_, added) = shelf.bring();
    let [camera, scan, wedding] = &added[..] else { panic!("{added:?}") };
    assert_eq!(camera.note, "Nan & Grandad");
    assert_eq!(camera.when, "2003-07-19");
    assert!(When::read(&camera.when).is_some());
    assert_eq!(camera.people, ["Nan", "Grandad"]);
    assert_eq!(camera.place, "Whitstable, England");
    assert_eq!(wedding.note, "Outside the church (Wedding day)");
    assert_eq!(wedding.when, "1968-05");
    assert_eq!((scan.note.as_str(), scan.when.as_str()), ("", ""));
}

#[test]
fn a_sideways_phone_picture_is_shown_the_right_way_up() {
    let shelf = Shelf::new();
    let data = jpeg(10, &[exif(&[(Tag::Orientation, Value::Short(vec![6]))])]);
    shelf.put("sideways.jpg", &data);
    let (_, added) = shelf.bring();
    let preview = image::open(shelf.batch.picture(&added[0].front, false)).unwrap();
    assert_eq!((preview.width(), preview.height()), (20, 40));
    assert_eq!(added[0].turn, 0);
    assert_eq!(shelf.master(&added[0].front.file), data);
}

#[test]
fn a_folder_that_has_gone_says_so() {
    let refused = look(Path::new("/nowhere/pictures")).unwrap_err();
    assert!(refused.to_string().contains("Check that it is still there"));
}
