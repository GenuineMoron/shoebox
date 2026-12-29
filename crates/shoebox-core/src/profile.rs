//! The colour profiles: one for the scanner's own tones (gamma 1.8 with sRGB primaries), and
//! standard sRGB for finished copies.

const D50: [f64; 3] = [0.9642, 1.0, 0.8249];
const RED: [f64; 3] = [0.4360747, 0.2225045, 0.0139322];
const GREEN: [f64; 3] = [0.3850649, 0.7168786, 0.0971045];
const BLUE: [f64; 3] = [0.1430804, 0.0606169, 0.7141733];
const GAMMA: f64 = 1.8;

pub fn scanner() -> Vec<u8> {
    let curve = [((GAMMA * 256.0).round() as u16)];
    build(b"scnr", b"FF-680W scan, gamma 1.8\0", &curve)
}

/// Standard sRGB, for finished copies.
pub fn srgb() -> Vec<u8> {
    let curve: [u16; 1024] =
        std::array::from_fn(|step| (srgb_to_linear(step as f64 / 1023.0) * 65535.0).round() as u16);
    build(b"mntr", b"sRGB\0", &curve)
}

fn srgb_to_linear(value: f64) -> f64 {
    if value <= 0.04045 { value / 12.92 } else { ((value + 0.055) / 1.055).powf(2.4) }
}

fn srgb_from_linear(light: f64) -> f64 {
    if light <= 0.003_130_8 { light * 12.92 } else { 1.055 * light.powf(1.0 / 2.4) - 0.055 }
}

/// A profile with sRGB primaries. One point in `curve` is a gamma, more are a table.
fn build(class: &[u8; 4], name: &[u8], curve: &[u16]) -> Vec<u8> {
    let mut tone = b"curv\0\0\0\0".to_vec();
    tone.extend((curve.len() as u32).to_be_bytes());
    tone.extend(curve.iter().flat_map(|point| point.to_be_bytes()));
    let description = [b"desc\0\0\0\0".as_slice(), &(name.len() as u32).to_be_bytes(), name, &[0; 78]].concat();
    let tags: [(&[u8; 4], Vec<u8>); 9] = [
        (b"desc", description),
        (b"cprt", b"text\0\0\0\0Public domain\0".to_vec()),
        (b"wtpt", xyz(D50)),
        (b"rXYZ", xyz(RED)),
        (b"gXYZ", xyz(GREEN)),
        (b"bXYZ", xyz(BLUE)),
        (b"rTRC", tone.clone()),
        (b"gTRC", tone.clone()),
        (b"bTRC", tone),
    ];
    let start = 128 + 4 + 12 * tags.len();
    let (mut table, mut data) = ((tags.len() as u32).to_be_bytes().to_vec(), Vec::new());
    for (name, mut body) in tags {
        body.resize(body.len().next_multiple_of(4), 0);
        table.extend(
            [name.as_slice(), &((start + data.len()) as u32).to_be_bytes(), &(body.len() as u32).to_be_bytes()]
                .concat(),
        );
        data.extend(body);
    }
    let mut profile = ((start + data.len()) as u32).to_be_bytes().to_vec();
    profile.extend(b"\0\0\0\0\x02\x10\0\0");
    profile.extend(class);
    profile.extend(b"RGB XYZ ");
    profile.extend([2026u16, 12, 29, 0, 0, 0].iter().flat_map(|part| part.to_be_bytes()));
    profile.extend(b"acsp");
    profile.resize(68, 0);
    profile.extend(D50.iter().flat_map(|&value| fixed(value)));
    profile.resize(128, 0);
    [profile, table, data].concat()
}

fn xyz(values: [f64; 3]) -> Vec<u8> {
    b"XYZ \0\0\0\0".iter().copied().chain(values.into_iter().flat_map(fixed)).collect()
}

fn fixed(value: f64) -> [u8; 4] {
    ((value * 65536.0).round() as i32).to_be_bytes()
}

/// Scanner tones to screen tones.
pub fn screen_tones() -> [u8; 256] {
    std::array::from_fn(|value| (255.0 * (value as f64 / 255.0).powf(GAMMA / 2.2)).round() as u8)
}

/// Scanner tones to true sRGB, for finished copies.
pub fn srgb_tones() -> [u8; 256] {
    std::array::from_fn(|value| {
        let light = (value as f64 / 255.0).powf(GAMMA);
        (255.0 * srgb_from_linear(light)).round() as u8
    })
}
