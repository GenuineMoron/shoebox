//! Reads dates the way people write them on the backs of photos: "about 1985", "summer 1972",
//! "late 60s", "12 March 1990". A guess stays a guess all the way into the finished files.

use jiff::ToSpan as _;
use jiff::civil::{Date, date};

const MONTHS: [&str; 12] = [
    "january",
    "february",
    "march",
    "april",
    "may",
    "june",
    "july",
    "august",
    "september",
    "october",
    "november",
    "december",
];
/// Months from north and south don't agree on these, so a season is kept as its name.
const SEASONS: [(&str, &str); 5] =
    [("spring", "21"), ("summer", "22"), ("autumn", "23"), ("fall", "23"), ("winter", "24")];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    Day,
    Month,
    Season(&'static str),
    Year,
    Decade,
    Range,
    Before,
    After,
}

/// The days a photo could have been taken on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct When {
    pub first: Date,
    pub last: Date,
    /// Somebody's best guess: "about", "circa", or a question mark.
    pub guess: bool,
    kind: Kind,
}

impl When {
    /// Make sense of what someone wrote, or `None` if it isn't a date.
    pub fn read(text: &str) -> Option<Self> {
        let lower = text.trim().to_lowercase().replace(['–', '—'], "-");
        let mut rest = lower.trim_end_matches('?').trim();
        let mut guess = rest.len() < lower.len();
        for word in [
            "about ",
            "around ",
            "circa ",
            "approximately ",
            "approx ",
            "approx. ",
            "probably ",
            "maybe ",
            "possibly ",
            "c. ",
            "ca. ",
            "ca ",
            "c.",
            "c ",
            "~",
        ] {
            if let Some(after) = rest.strip_prefix(word) {
                (rest, guess) = (after.trim(), true);
            }
        }
        let when = read_plain(rest)?;
        Some(Self { guess: guess || when.guess, ..when })
    }

    /// The Library of Congress's way of writing uncertain dates, which archives share.
    pub fn edtf(&self) -> String {
        let (first, last) = (self.first, self.last);
        let mut text = match self.kind {
            Kind::Day => first.to_string(),
            Kind::Month => format!("{:04}-{:02}", first.year(), first.month()),
            Kind::Season(code) => format!("{:04}-{code}", first.year()),
            Kind::Year => format!("{:04}", first.year()),
            Kind::Decade => format!("{:03}X", first.year() / 10),
            Kind::Range => format!("{:04}/{:04}", first.year(), last.year()),
            Kind::Before => return format!("../{:04}", last.year()),
            Kind::After => return format!("{:04}/..", first.year()),
        };
        if self.guess {
            text = text.split('/').map(|part| format!("{part}~")).collect::<Vec<_>>().join("/");
        }
        text
    }

    /// The year, month or day as far as it's known, such as `1985` or `1985-03`.
    pub fn known(&self) -> Option<String> {
        match self.kind {
            Kind::Day => Some(self.first.to_string()),
            Kind::Month => Some(format!("{:04}-{:02}", self.first.year(), self.first.month())),
            Kind::Season(_) | Kind::Year => Some(format!("{:04}", self.first.year())),
            _ => None,
        }
    }

    /// One day to sort by, for software that insists on one: the first it could have been.
    pub fn sort_day(&self) -> Date {
        if self.kind == Kind::Before { self.last } else { self.first }
    }

    /// Known to the day, and nobody was guessing.
    pub fn exact(&self) -> bool {
        self.kind == Kind::Day && !self.guess
    }

    /// A whole sentence for a caption, such as "Taken about 1985."
    pub fn sentence(&self) -> String {
        let said = self.describe();
        let joined = match self.kind {
            _ if self.guess => "",
            Kind::Before | Kind::After => "",
            Kind::Day => "on ",
            Kind::Decade => "in the ",
            Kind::Range => "from ",
            Kind::Month | Kind::Season(_) | Kind::Year => "in ",
        };
        format!("Taken {joined}{said}.")
    }

    /// Say it back, so people can see it was understood.
    pub fn describe(&self) -> String {
        let (first, last) = (self.first, self.last);
        let month = |date: Date| {
            let name = MONTHS[date.month() as usize - 1];
            name[..1].to_uppercase() + &name[1..]
        };
        let plain = match self.kind {
            Kind::Day => format!("{} {} {}", first.day(), month(first), first.year()),
            Kind::Month => format!("{} {}", month(first), first.year()),
            Kind::Season(code) => {
                let name = SEASONS.iter().find(|(_, other)| *other == code).map_or("", |(name, _)| name);
                format!("{name} {}", first.year())
            }
            Kind::Year => first.year().to_string(),
            Kind::Decade => format!("{}s", first.year()),
            Kind::Range => format!("{} to {}", first.year(), last.year()),
            Kind::Before => format!("before {}", last.year() + 1),
            Kind::After => format!("after {}", first.year() - 1),
        };
        if self.guess { format!("about {plain}") } else { plain }
    }
}

fn span(first: Date, last: Date, kind: Kind) -> Option<When> {
    (first <= last).then_some(When { first, last, guess: false, kind })
}

fn years(first: i16, last: i16, kind: Kind) -> Option<When> {
    span(date(first, 1, 1), date(last, 12, 31), kind)
}

/// Photography starts around 1826. Anything outside is a typing slip or a print number.
fn year(text: &str) -> Option<i16> {
    let digits = text.trim_start_matches('\'');
    let number: i16 = digits.parse().ok()?;
    match digits.len() {
        4 => (1826..=2100).contains(&number).then_some(number),
        // '85 on the back of a print is 1985.
        2 if text.starts_with('\'') => Some(if number > 40 { 1900 + number } else { 2000 + number }),
        _ => None,
    }
}

fn month(text: &str) -> Option<i8> {
    let text = text.trim_end_matches(['.', ',']);
    let place = MONTHS.iter().position(|name| *name == text || (text.len() >= 3 && name.starts_with(text)))?;
    Some(place as i8 + 1)
}

fn decade(text: &str) -> Option<i16> {
    let start = text.strip_suffix("'s").or_else(|| text.strip_suffix('s'))?;
    let start = start.trim_start_matches('\'');
    let number: i16 = start.parse().ok()?;
    match start.len() {
        4 if number % 10 == 0 => year(start),
        2 if number % 10 == 0 => Some(1900 + number),
        _ => None,
    }
}

fn whole_month(year: i16, month: i8) -> Option<When> {
    let first = Date::new(year, month, 1).ok()?;
    span(first, first.last_of_month(), Kind::Month)
}

fn one_day(year: i16, month: i8, day: i8) -> Option<When> {
    let day = Date::new(year, month, day).ok()?;
    span(day, day, Kind::Day)
}

fn read_plain(text: &str) -> Option<When> {
    if let Some(year) = year(text) {
        return years(year, year, Kind::Year);
    }
    for (words, kind) in [("before ", Kind::Before), ("after ", Kind::After)] {
        if let Some(year) = text.strip_prefix(words).and_then(|rest| year(rest.trim())) {
            return match kind {
                Kind::Before => span(date(1826, 1, 1), date(year, 1, 1).checked_sub(1.day()).ok()?, kind),
                _ => span(date(year + 1, 1, 1), date(2100, 12, 31), kind),
            };
        }
    }
    let between = text.strip_prefix("between ").and_then(|rest| rest.split_once(" and "));
    if let Some((first, last)) = between.or_else(|| text.split_once(" to ")).or_else(|| text.split_once('-'))
        && let (Some(first), Some(last)) = (year(first.trim()), year(last.trim()))
    {
        return years(first, last, Kind::Range);
    }
    let words: Vec<&str> =
        text.split([' ', ',']).filter(|word| !word.is_empty() && *word != "of" && *word != "the").collect();
    match words[..] {
        [one] => decade(one).and_then(|start| years(start, start + 9, Kind::Decade)).or_else(|| numbers(one)),
        [part @ ("early" | "mid" | "late"), rest] => {
            let start = decade(rest)?;
            let (first, last) = match part {
                "early" => (0, 3),
                "mid" => (4, 6),
                _ => (7, 9),
            };
            years(start + first, start + last, Kind::Range).map(|when| When { guess: true, ..when })
        }
        ["christmas" | "xmas", rest] => one_day(year(rest)?, 12, 25).map(|when| When { guess: true, ..when }),
        [name, rest] => {
            let year = year(rest)?;
            if let Some((_, code)) = SEASONS.iter().find(|(season, _)| *season == name) {
                return years(year, year, Kind::Season(code));
            }
            whole_month(year, month(name)?)
        }
        [a, b, c] => {
            let day = |text: &str| text.trim_end_matches(|c: char| c.is_alphabetic()).parse::<i8>().ok();
            match (month(a), month(b)) {
                (None, Some(month)) => one_day(year(c)?, month, day(a)?),
                (Some(month), _) => one_day(year(c)?, month, day(b)?),
                _ => None,
            }
        }
        _ => None,
    }
}

/// `1985-03-12`, `1985-03`, `12/3/1985` or `3/1985`. The day comes first unless it can't.
fn numbers(text: &str) -> Option<When> {
    let parts: Vec<&str> = text.split(['/', '-', '.']).collect();
    let small = |text: &str| text.parse::<i8>().ok();
    match parts[..] {
        [y, m, d] if y.len() == 4 => one_day(year(y)?, small(m)?, small(d)?),
        [d, m, y] => {
            let y = if y.len() == 2 { year(&format!("'{y}"))? } else { year(y)? };
            one_day(y, small(m)?, small(d)?).or_else(|| one_day(y, small(d)?, small(m)?))
        }
        [y, m] if y.len() == 4 => whole_month(year(y)?, small(m)?),
        [m, y] => whole_month(year(y)?, small(m)?),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_what_people_write_on_photos() {
        for (written, understood, archive) in [
            ("1985", "1985", "1985"),
            ("about 1985", "about 1985", "1985~"),
            ("c.1985", "about 1985", "1985~"),
            ("1985?", "about 1985", "1985~"),
            ("Summer 1972", "summer 1972", "1972-22"),
            ("the 1960s", "1960s", "196X"),
            ("60s", "1960s", "196X"),
            ("late 60s", "about 1967 to 1969", "1967~/1969~"),
            ("March 1990", "March 1990", "1990-03"),
            ("Sept 1990", "September 1990", "1990-09"),
            ("12 March 1990", "12 March 1990", "1990-03-12"),
            ("March 12th, 1990", "12 March 1990", "1990-03-12"),
            ("12/3/1990", "12 March 1990", "1990-03-12"),
            ("3/25/90", "25 March 1990", "1990-03-25"),
            ("1990-03-12", "12 March 1990", "1990-03-12"),
            ("1983-1986", "1983 to 1986", "1983/1986"),
            ("between 1983 and 1986", "1983 to 1986", "1983/1986"),
            ("before 1960", "before 1960", "../1959"),
            ("after 1960", "after 1960", "1961/.."),
            ("Christmas 1985", "about 25 December 1985", "1985-12-25~"),
            ("'85", "1985", "1985"),
        ] {
            let when = When::read(written).unwrap_or_else(|| panic!("{written:?} wasn't understood"));
            assert_eq!((when.describe().as_str(), when.edtf().as_str()), (understood, archive), "{written:?}");
        }
    }

    #[test]
    fn does_not_make_dates_out_of_other_things() {
        for written in ["", "Nan and Grandad", "FP-00012", "31 February 1990", "1590", "No. 12", "85", "1986-1983"] {
            assert_eq!(When::read(written), None, "{written:?}");
        }
    }
}
