//! `photos.json` and `photos.csv`, kept beside the copies for websites and spreadsheets.

use std::collections::BTreeMap;
use std::fs;
use std::io;
use std::path::Path;

use serde::{Deserialize, Serialize};

use super::export::write_whole;

const JSON: &str = "photos.json";
const CSV: &str = "photos.csv";

#[derive(Debug, Serialize, Deserialize)]
pub(super) struct Entry {
    pub file: String,
    pub back: Option<String>,
    pub number: String,
    pub batch: String,
    pub from: String,
    pub when: String,
    pub edtf: Option<String>,
    pub year: Option<i16>,
    pub place: String,
    pub people: Vec<String>,
    pub note: String,
    pub width: u32,
    pub height: u32,
}

/// What a folder already holds, by number, so exporting into it again adds up.
pub(super) fn read(folder: &Path) -> io::Result<BTreeMap<String, Entry>> {
    let text = match fs::read(folder.join(JSON)) {
        Ok(text) => text,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(BTreeMap::new()),
        Err(error) => return Err(error),
    };
    let entries: Vec<Entry> = serde_json::from_slice(&text).map_err(|_| {
        io::Error::other(
            "The photos.json already in that folder can't be read. Move it elsewhere, or choose another folder.",
        )
    })?;
    Ok(entries.into_iter().map(|entry| (entry.number.clone(), entry)).collect())
}

pub(super) fn write(folder: &Path, entries: &BTreeMap<String, Entry>) -> io::Result<()> {
    let list: Vec<&Entry> = entries.values().collect();
    write_whole(folder, JSON, &serde_json::to_vec_pretty(&list)?)?;
    write_whole(folder, CSV, csv(&list).as_bytes())
}

fn csv(entries: &[&Entry]) -> String {
    // The mark at the start tells spreadsheets the accents in names are UTF-8.
    let mut text =
        String::from("\u{feff}file,back,number,batch,from,when,edtf,year,place,people,note,width,height\r\n");
    for entry in entries {
        let cells = [
            entry.file.clone(),
            entry.back.clone().unwrap_or_default(),
            entry.number.clone(),
            entry.batch.clone(),
            entry.from.clone(),
            entry.when.clone(),
            entry.edtf.clone().unwrap_or_default(),
            entry.year.map(|year| year.to_string()).unwrap_or_default(),
            entry.place.clone(),
            entry.people.join("; "),
            entry.note.clone(),
            entry.width.to_string(),
            entry.height.to_string(),
        ];
        text += &cells.map(|cell| safe_cell(&cell)).join(",");
        text += "\r\n";
    }
    text
}

/// Spreadsheets run cells that start like a sum, so those get an apostrophe in front.
fn safe_cell(cell: &str) -> String {
    let guard = if cell.starts_with(['=', '+', '-', '@', '\t', '\r']) { "'" } else { "" };
    if cell.contains([',', '"', '\n', '\r']) {
        format!("\"{guard}{}\"", cell.replace('"', "\"\""))
    } else {
        format!("{guard}{cell}")
    }
}
