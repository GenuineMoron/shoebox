//! What someone would notice about finished copies, using made-up pictures only.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};

use ff680w::Stop;
use image::{Rgb, RgbImage};
use shoebox_core::archive::{Archive, Batch, File, Files, Print};
use shoebox_core::finish::{Look, export, finish};
use shoebox_core::profile;
use tempfile::TempDir;
use tiff::encoder::{TiffEncoder, colortype::RGB8};
use tiff::tags::Tag;

/// The scanner's own tones for its backing and for white paper.
const BACKING: Rgb<u8> = Rgb([170, 178, 180]);
const PAPER: Rgb<u8> = Rgb([228, 226, 220]);
const SIZE: (u32, u32) = (900, 600);

/// Warm, busy detail that reaches every edge.
fn scene() -> RgbImage {
    RgbImage::from_fn(SIZE.0, SIZE.1, |x, y| {
        let grain = ((x * 7 + y * 13) % 11) as u8;
        Rgb([
            110 + ((x / 40 + y / 50) % 5) as u8 * 20 + grain,
            80 + (x / 90 % 3) as u8 * 25 + grain,
            50 + (y / 70 % 4) as u8 * 15 + grain,
        ])
    })
}

/// A scene with the scanner's backing down the left and along the top, a little slanted.
fn with_backing(mut picture: RgbImage) -> RgbImage {
    for (x, y, pixel) in picture.enumerate_pixels_mut() {
        if x < 14 + y / 100 || y < 9 {
            *pixel = BACKING;
        }
    }
    picture
}

fn hairline(mut picture: RgbImage, column: u32) -> RgbImage {
    for y in 0..picture.height() {
        let pixel = picture.get_pixel_mut(column + y / 120, y);
        pixel.0 = pixel.0.map(|value| value.saturating_add(40));
    }
    picture
}

/// A TIFF the way the scanner's masters are saved.
fn master(picture: &RgbImage) -> Vec<u8> {
    let mut data = std::io::Cursor::new(Vec::new());
    let mut tiff = TiffEncoder::new(&mut data).unwrap();
    let mut image = tiff.new_image::<RGB8>(picture.width(), picture.height()).unwrap();
    image.encoder().write_tag(Tag::IccProfile, profile::scanner().as_slice()).unwrap();
    image.write_data(picture).unwrap();
    data.into_inner()
}

struct Box {
    folder: TempDir,
    batch: Batch,
}

impl Box {
    fn new() -> Self {
        let folder = tempfile::tempdir().unwrap();
        let archive = Archive::open(folder.path().join("Family Photos")).unwrap();
        let batch = archive.create("Box 1").unwrap();
        Self { folder, batch }
    }

    fn add(&self, id: &str, picture: &RgbImage, facts: impl FnOnce(&mut Print)) {
        let file = |data, kind| File { data, kind, preview: Vec::new() };
        let mut print = Print::default();
        print.id = id.into();
        facts(&mut print);
        let files = Files { front: file(master(picture), "tif"), back: Some(file(master(picture), "tif")) };
        self.batch.save(print, &files).unwrap();
    }

    fn file(&self, name: &str) -> PathBuf {
        self.batch.folder().join(name)
    }

    fn copies(&self) -> PathBuf {
        self.folder.path().join("Copies")
    }

    fn export(&self, ids: &[&str], look: &Look) {
        let ids: Vec<String> = ids.iter().map(|id| id.to_string()).collect();
        let heard = AtomicUsize::new(0);
        let done = export(&self.batch, &ids, &self.copies(), look, &Stop::default(), &|count| {
            heard.fetch_max(count, Ordering::Relaxed);
        })
        .unwrap();
        assert_eq!((done.made, done.skipped), (ids.len(), Vec::new()));
        assert_eq!(heard.into_inner(), ids.len());
    }
}

/// What other software reads from a file, when `exiftool` is installed to ask.
fn exiftool(file: &Path) -> Option<serde_json::Value> {
    let output = Command::new("exiftool").arg("-j").arg(file).output().ok()?;
    let mut list: Vec<serde_json::Value> = serde_json::from_slice(&output.stdout).ok()?;
    list.pop()
}

fn contains(data: &[u8], text: &str) -> bool {
    data.windows(text.len()).any(|window| window == text.as_bytes())
}

/// What a scanner value should look like in a finished copy.
fn finished_tone(value: u8) -> u8 {
    profile::srgb_tones()[usize::from(value)]
}

#[test]
fn copies_come_out_upright_trimmed_and_in_screen_tones() {
    let shelf = Box::new();
    let mut picture = with_backing(scene());
    // A marker in the top left of the print, to see which way it was turned.
    for y in 20..80 {
        for x in 30..90 {
            picture.put_pixel(x, y, Rgb([20, 200, 40]));
        }
    }
    shelf.add("FP-00001", &picture, |_| {});
    let copy = finish(&shelf.file("FP-00001-front.tif"), 1, &Look::default()).unwrap();
    // Turned a quarter clockwise, so it is tall and the marker is top right.
    let (width, height) = copy.dimensions();
    assert!((578..=591).contains(&width), "{width}");
    assert!((870..=886).contains(&height), "{height}");
    let marker = copy.get_pixel(width - 40, 40).0;
    assert_eq!(marker, [20, 200, 40].map(finished_tone));
    let backing = BACKING.0.map(finished_tone);
    let edges = copy.enumerate_pixels().filter(|(x, y, _)| *x == 0 || *y == 0 || *x == width - 1 || *y == height - 1);
    for (x, y, pixel) in edges {
        assert_ne!(pixel.0, backing, "backing left at {x},{y}");
    }
    let small = Look { longest: Some(300), ..Look::default() };
    let small = finish(&shelf.file("FP-00001-front.tif"), 0, &small).unwrap();
    assert_eq!(small.width(), 300);
}

#[test]
fn a_white_border_is_kept_and_a_picture_to_the_edge_is_not_cut() {
    let shelf = Box::new();
    let mut bordered = RgbImage::from_pixel(SIZE.0, SIZE.1, PAPER);
    image::imageops::replace(&mut bordered, &image::imageops::crop_imm(&scene(), 0, 0, 800, 500).to_image(), 50, 50);
    shelf.add("FP-00001", &bordered, |_| {});
    shelf.add("FP-00002", &scene(), |_| {});
    for id in ["FP-00001", "FP-00002"] {
        let file = shelf.file(&format!("{id}-front.tif"));
        let copy = finish(&file, 0, &Look::default()).unwrap();
        assert_eq!(copy.dimensions(), SIZE, "{id}");
    }
}

#[test]
fn the_shadow_a_print_casts_is_cut_off_with_the_backing() {
    let folder = tempfile::tempdir().unwrap();
    let print = scene();
    let (width, height) = print.dimensions();
    // The edge that goes in first: flat backing, then 20 rows sinking into shadow.
    let whole = RgbImage::from_fn(width, height + 40, |x, y| match y {
        0..20 => BACKING,
        20..40 => Rgb(BACKING.0.map(|value| value - (y as u8 - 20) * 6)),
        _ => *print.get_pixel(x, y - 40),
    });
    let file = folder.path().join("front.tif");
    fs::write(&file, master(&whole)).unwrap();
    let look = Look { mend_lines: false, ..Look::default() };
    let copy = finish(&file, 0, &look).unwrap();
    assert_eq!(copy.width(), width);
    // Everything but a hair of the print's own cut edge is kept.
    assert!((height - 6..=height).contains(&copy.height()), "{} of {height} rows", copy.height());
}

#[test]
fn a_hairline_goes_and_nothing_else_changes() {
    let shelf = Box::new();
    shelf.add("FP-00001", &hairline(scene(), 420), |_| {});
    let file = shelf.file("FP-00001-front.tif");
    let left = Look { mend_lines: false, ..Look::default() };
    let (dusty, mended) = (finish(&file, 0, &left).unwrap(), finish(&file, 0, &Look::default()).unwrap());
    let clean = scene();
    for (x, y, pixel) in mended.enumerate_pixels() {
        let line = 420 + y / 120;
        if x.abs_diff(line) > 2 {
            assert_eq!(pixel, dusty.get_pixel(x, y), "changed at {x},{y}");
        } else if x == line {
            let was = finished_tone(clean.get_pixel(x, y).0[1]);
            assert!(pixel.0[1].abs_diff(was) < 30, "line still shows at {x},{y}");
            assert_ne!(pixel, dusty.get_pixel(x, y));
        }
    }
}

/// How far apart the channels are, on average.
fn colourfulness(picture: &RgbImage) -> f32 {
    let total: u32 = picture
        .pixels()
        .map(|pixel| {
            let [red, green, blue] = pixel.0;
            u32::from(red.max(green).max(blue) - red.min(green).min(blue))
        })
        .sum();
    total as f32 / (picture.width() * picture.height()) as f32
}

#[test]
fn faded_colour_comes_back_and_sepia_stays_sepia() {
    let shelf = Box::new();
    // Washed out, with a yellow cast.
    let faded = RgbImage::from_fn(SIZE.0, SIZE.1, |x, y| {
        let colours = [[200, 60, 50], [60, 150, 70], [50, 90, 190], [220, 220, 220]];
        let colour = colours[(x / 75 + y / 100) as usize % 4];
        let shade = (y % 100) as f32 / 200.0 + 0.5;
        Rgb([0, 1, 2].map(|c| (f32::from(colour[c] as u8) * shade * 0.6 + [90.0, 80.0, 55.0][c]) as u8))
    });
    let sepia = RgbImage::from_fn(SIZE.0, SIZE.1, |x, y| {
        let grey = 70.0 + ((x / 9 + y / 7) % 100) as f32;
        Rgb([grey * 1.1, grey, grey * 0.82].map(|value| value as u8))
    });
    shelf.add("FP-00001", &faded, |_| {});
    shelf.add("FP-00002", &sepia, |_| {});
    let restored = Look { restore_colour: true, ..Look::default() };
    let both = |id: &str| {
        let file = shelf.file(&format!("{id}-front.tif"));
        (finish(&file, 0, &Look::default()).unwrap(), finish(&file, 0, &restored).unwrap())
    };
    let (before, after) = both("FP-00001");
    assert!(colourfulness(&after) > colourfulness(&before) * 1.15);
    let (before, after) = both("FP-00002");
    let spread = |picture: &RgbImage| {
        let values = picture.pixels().map(|pixel| pixel.0[1]);
        values.clone().max().unwrap() - values.min().unwrap()
    };
    assert!(spread(&after) > spread(&before), "more contrast");
    for pixel in after.pixels() {
        let [red, green, blue] = pixel.0;
        assert!(red >= green && green >= blue, "tone lost: {pixel:?}");
    }
    let warmth = |picture: &RgbImage| {
        let sum = |c: usize| picture.pixels().map(|p| f64::from(p.0[c])).sum::<f64>();
        sum(0) / sum(2)
    };
    assert!((warmth(&after) - warmth(&before)).abs() < 0.12);
}

#[test]
fn what_is_known_travels_inside_the_copy() {
    let shelf = Box::new();
    shelf.add("FP-00012", &scene(), |print| {
        print.when = "about 1985".into();
        print.place = "Whitstable".into();
        print.people = vec!["Nan".into(), "Zoë & Tom".into()];
        print.note = "On the beach".into();
    });
    shelf.export(&["FP-00012"], &Look::default());
    let file = shelf.copies().join("FP-00012.jpg");
    let data = fs::read(&file).unwrap();
    for text in [
        "1985:01:01 12:00:00",
        "Taken about 1985.",
        "<photoshop:DateCreated>1985</photoshop:DateCreated>",
        "Date is approximate",
        "Zoë &amp; Tom",
        "Whitstable",
    ] {
        assert!(contains(&data, text), "{text}");
    }
    if let Some(read) = exiftool(&file) {
        assert_eq!(read["ImageDescription"], "On the beach\nTaken about 1985.");
        assert_eq!(read["DateTimeOriginal"], "1985:01:01 12:00:00");
        assert_eq!(read["DateCreated"], 1985);
        assert_eq!(read["Identifier"], "FP-00012");
        assert_eq!(read["Source"], "Box 1");
        assert_eq!(read["PersonInImage"][1], "Zoë & Tom");
        assert_eq!(read["Location"], "Whitstable");
        assert_eq!(read["ProfileDescription"], "sRGB");
        assert!(read.get("GPSLatitude").is_none() && read.get("Warning").is_none());
    }
}

#[test]
fn a_photo_with_no_date_gets_none_and_an_exact_one_is_not_called_approximate() {
    let shelf = Box::new();
    shelf.add("FP-00001", &scene(), |_| {});
    shelf.add("FP-00002", &scene(), |print| print.when = "12 March 1990".into());
    shelf.export(&["FP-00001", "FP-00002"], &Look::default());
    let undated = shelf.copies().join("FP-00001.jpg");
    let data = fs::read(&undated).unwrap();
    assert!(!contains(&data, "DateCreated") && !contains(&data, "approximate"));
    if let Some(read) = exiftool(&undated) {
        assert!(read.get("DateTimeOriginal").is_none() && read.get("DateCreated").is_none());
    }
    let dated = shelf.copies().join("FP-00002.jpg");
    let data = fs::read(&dated).unwrap();
    assert!(contains(&data, "1990:03:12 12:00:00") && !contains(&data, "approximate"));
}

fn catalogue(shelf: &Box) -> BTreeMap<String, serde_json::Value> {
    let text = fs::read(shelf.copies().join("photos.json")).unwrap();
    let list: Vec<serde_json::Value> = serde_json::from_slice(&text).unwrap();
    list.into_iter().map(|entry| (entry["number"].as_str().unwrap().to_owned(), entry)).collect()
}

#[test]
fn exporting_again_into_a_folder_adds_to_its_catalogue() {
    let shelf = Box::new();
    shelf.add("FP-00001", &scene(), |print| print.note = "=HYPERLINK(\"x\"), \"Nan\"".into());
    shelf.add("FP-00002", &scene(), |print| print.when = "1972".into());
    let backs = Look { backs: true, ..Look::default() };
    shelf.export(&["FP-00001"], &backs);
    shelf.export(&["FP-00002"], &Look::default());
    shelf.export(&["FP-00001"], &Look::default());
    let entries = catalogue(&shelf);
    assert_eq!(entries.len(), 2);
    assert_eq!(entries["FP-00001"]["back"], "FP-00001-back.jpg");
    assert_eq!(entries["FP-00002"]["year"], 1972);
    assert!(entries["FP-00002"]["back"].is_null());
    let sheet = fs::read_to_string(shelf.copies().join("photos.csv")).unwrap();
    assert_eq!(sheet.lines().count(), 3);
    assert!(sheet.contains("\"'=HYPERLINK(\"\"x\"\"), \"\"Nan\"\"\""));
    let mut names: Vec<_> =
        fs::read_dir(shelf.copies()).unwrap().map(|entry| entry.unwrap().file_name().into_string().unwrap()).collect();
    names.sort();
    assert_eq!(names, ["FP-00001-back.jpg", "FP-00001.jpg", "FP-00002.jpg", "photos.csv", "photos.json"]);
}

#[test]
fn a_print_that_fails_says_why_and_the_masters_are_never_written_over() {
    let shelf = Box::new();
    shelf.add("FP-00001", &scene(), |_| {});
    shelf.add("FP-00002", &scene(), |_| {});
    fs::remove_file(shelf.file("FP-00001-front.tif")).unwrap();
    let ids = ["FP-00001".to_owned(), "FP-00002".to_owned()];
    let done = export(&shelf.batch, &ids, &shelf.copies(), &Look::default(), &Stop::default(), &|_| {}).unwrap();
    assert_eq!(done.made, 1);
    assert_eq!(done.skipped, ["FP-00001: its picture file is missing"]);
    let inside = export(&shelf.batch, &ids, shelf.batch.folder(), &Look::default(), &Stop::default(), &|_| {});
    assert!(inside.is_err());
}

/// A picture the way a phone saves it: on its side with a note saying so, in Display P3.
fn phone_photo(picture: &RgbImage) -> Vec<u8> {
    let turn_right = b"Exif\0\0II*\0\x08\0\0\0\x01\0\x12\x01\x03\0\x01\0\0\0\x06\0\0\0\0\0\0\0";
    let mut data = Vec::new();
    let mut encoder = jpeg_encoder::Encoder::new(&mut data, 95);
    encoder.add_app_segment(1, turn_right.to_vec()).unwrap();
    encoder.add_icc_profile(&moxcms::ColorProfile::new_display_p3().encode().unwrap()).unwrap();
    let (width, height) = picture.dimensions();
    encoder.encode(picture, width as u16, height as u16, jpeg_encoder::ColorType::Rgb).unwrap();
    data
}

#[test]
fn a_phone_photo_comes_out_the_right_way_up_in_ordinary_colours() {
    let folder = tempfile::tempdir().unwrap();
    let photo = folder.path().join("phone.jpg");
    let red_then_grey =
        RgbImage::from_fn(300, 200, |x, _| if x < 150 { Rgb([200, 60, 60]) } else { Rgb([120, 120, 120]) });
    fs::write(&photo, phone_photo(&red_then_grey)).unwrap();

    let copy = finish(&photo, 0, &Look::default()).unwrap();

    assert_eq!(copy.dimensions(), (200, 300), "it stands up, and nothing is trimmed off it");
    let (top, bottom) = (copy.get_pixel(100, 60), copy.get_pixel(100, 240));
    // What 200, 60, 60 in Display P3 is in sRGB.
    for (value, wanted) in top.0.into_iter().zip([217, 42, 52]) {
        assert!(value.abs_diff(wanted) <= 4, "red came out as {top:?}");
    }
    assert!(bottom.0.into_iter().all(|value| value.abs_diff(120) <= 2), "grey came out as {bottom:?}");
}

#[test]
fn a_wavy_edge_is_kept_whole() {
    let shelf = Box::new();
    let wave = |along: u32| 24 + (9.0 * (along as f32 / 28.0).sin()) as i32;
    let on_paper = |x: u32, y: u32| {
        let (right, bottom) = (SIZE.0 - 1 - x, SIZE.1 - 1 - y);
        x as i32 >= wave(y) && y as i32 >= wave(x) && right as i32 >= wave(y) && bottom as i32 >= wave(x)
    };
    let print = RgbImage::from_fn(SIZE.0, SIZE.1, |x, y| if on_paper(x, y) { PAPER } else { BACKING });
    shelf.add("FP-00001", &print, |_| {});

    let copy = finish(&shelf.batch.folder().join("FP-00001-front.tif"), 0, &Look::default()).unwrap();

    // The paper comes to within 15 pixels of each edge, so that much backing can go and no more.
    let cut = (SIZE.0 - copy.width(), SIZE.1 - copy.height());
    assert!((16..=30).contains(&cut.0) && (16..=30).contains(&cut.1), "{cut:?} was cut off");
}
