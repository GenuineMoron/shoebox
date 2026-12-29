use std::fmt;

/// Something the person at the scanner can act on. The message says what to do.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Error {
    NotFound,
    NoAccess,
    Busy,
    NotResponding,
    /// It took a sheet and never sent its picture.
    Stalled,
    /// Still starting up, or finishing something.
    NotReady,
    /// A side came through with pieces missing.
    Garbled,
    Refused,
    TrayEmpty,
    /// The feed stopped part-way. Sheets that already went through are fine.
    Jam,
    DoubleFeed,
    CoverOpen,
    Stopped,
    Unknown(String),
}

impl Error {
    /// True when the sheets left in the tray can carry on once the person has sorted it out.
    pub fn is_feed_problem(&self) -> bool {
        matches!(
            self,
            Self::Jam
                | Self::DoubleFeed
                | Self::CoverOpen
                | Self::Stopped
                | Self::Garbled
                | Self::Stalled
                | Self::Unknown(_)
        )
    }

    /// The scanner names its troubles, such as `ADF PJ  ` for a paper jam in the feeder.
    pub(crate) fn from_scanner(value: &[u8]) -> Self {
        let cause = String::from_utf8_lossy(value.get(3..).unwrap_or_default()).trim().to_owned();
        match cause.as_str() {
            "PE" => Self::TrayEmpty,
            "PJ" => Self::Jam,
            "OPN" => Self::CoverOpen,
            "DFED" => Self::DoubleFeed,
            _ => Self::Unknown(cause),
        }
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::NotFound => "No FF-680W found. Check it's switched on and its USB cable is in.",
            Self::NoAccess => "You don't have permission to use the scanner. Install the udev rule from the README, then unplug it and plug it back in.",
            Self::Busy => "The scanner says it's already in use. Close any other app that uses it, or switch it off and on.",
            Self::NotResponding => "The scanner stopped answering. Switch it off and on, then try again.",
            Self::Stalled => "The scanner stopped part-way through a photo. Switch it off and on. If the same photo does it again, keep that one for a flatbed.",
            Self::NotReady => "The scanner is still getting ready. Wait for its light to stop blinking, then try again.",
            Self::Garbled => "A picture came through with pieces missing.",
            Self::Refused => "The scanner refused these settings.",
            Self::TrayEmpty => "The tray is empty.",
            Self::Jam => "The scanner jammed. Open the cover, take the sheet out gently and close it.",
            Self::DoubleFeed => "Two sheets went through together. Take them out and feed them one at a time.",
            Self::CoverOpen => "The scanner's cover is open. Close it.",
            Self::Stopped => "Stopped.",
            Self::Unknown(cause) => return write!(f, "The scanner reported a problem it calls {cause:?}."),
        })
    }
}

impl std::error::Error for Error {}

pub type Result<T> = std::result::Result<T, Error>;
