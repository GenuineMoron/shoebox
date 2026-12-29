//! Where the prints are kept, and how to reach that drive.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::{env, fs, io};

use serde::{Deserialize, Serialize};

use shoebox_core::archive::Archive;

/// Where drives that come and go are mounted. Anything else is always there, and found by its path.
const FOR_DRIVES: [&str; 3] = ["/run/media", "/media", "/mnt"];

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Config {
    /// The folder on the drive, such as `Family Photos`, or a full path when it's on this computer.
    pub folder: PathBuf,
    /// The drive's own ID, so it is found wherever it gets mounted.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub drive: Option<String>,
    /// Where a second copy is kept: a folder, or `server:folder`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub second_copy: Option<String>,
}

impl Config {
    fn path() -> PathBuf {
        let home = env::var_os("XDG_CONFIG_HOME").map(PathBuf::from).unwrap_or_else(|| home().join(".config"));
        home.join("shoebox/config.json")
    }

    pub fn load() -> Option<Self> {
        serde_json::from_slice(&fs::read(Self::path()).ok()?).ok()
    }

    /// Remember a folder someone picked, and which drive it is on.
    pub fn choose(folder: &Path) -> io::Result<Self> {
        let found = output("findmnt", &["-nro", "TARGET,UUID", "-T", &folder.to_string_lossy()]);
        let config = found
            .and_then(|line| {
                let mut parts = line.split_whitespace();
                let (mount, drive) = (PathBuf::from(unescape(parts.next()?)), parts.next()?.to_owned());
                FOR_DRIVES.iter().any(|place| mount.starts_with(place)).then(|| Self {
                    folder: folder.strip_prefix(&mount).unwrap_or(folder).into(),
                    drive: Some(drive),
                    second_copy: None,
                })
            })
            .unwrap_or_else(|| Self { folder: folder.into(), drive: None, second_copy: None });
        config.save()?;
        Ok(config)
    }

    pub fn keep_second_copy(place: Option<&str>) -> Result<(), String> {
        let mut config = Self::load().ok_or("Choose where your prints live first.")?;
        config.second_copy = place.map(str::to_owned);
        config.save().map_err(|error| error.to_string())
    }

    fn save(&self) -> io::Result<()> {
        let path = Self::path();
        fs::create_dir_all(path.parent().unwrap_or(Path::new("/")))?;
        fs::write(path, serde_json::to_vec_pretty(self)?)
    }

    /// Open the prints, mounting the drive if it is only plugged in.
    pub fn open(&self) -> Result<Archive, String> {
        let Some(drive) = &self.drive else {
            return Archive::open(&self.folder).map_err(|error| error.to_string());
        };
        let device = Path::new("/dev/disk/by-uuid").join(drive);
        if !device.exists() {
            return Err("Plug in the drive your prints are on.".into());
        }
        let device = device.to_string_lossy().into_owned();
        let mounted = || output("findmnt", &["-nro", "TARGET", "-S", &format!("UUID={drive}")]);
        let mount = mounted()
            .or_else(|| {
                output("udisksctl", &["mount", "--no-user-interaction", "-b", &device]);
                mounted()
            })
            .ok_or("The drive is plugged in but won't open. Unplug it, plug it back in and try again.")?;
        Archive::open(Path::new(&unescape(&mount)).join(&self.folder)).map_err(|error| error.to_string())
    }

    /// Let go of the drive so it can be unplugged.
    pub fn eject(&self) -> Result<(), String> {
        let Some(drive) = &self.drive else {
            return Ok(());
        };
        let device = format!("/dev/disk/by-uuid/{drive}");
        output("udisksctl", &["unmount", "-b", &device])
            .ok_or("Something still has the drive open. Close it and try again.")?;
        output("udisksctl", &["power-off", "-b", &device]);
        Ok(())
    }
}

pub fn home() -> PathBuf {
    env::var_os("HOME").map(PathBuf::from).unwrap_or_default()
}

/// The model that turns photos upright.
pub fn model() -> PathBuf {
    let data = env::var_os("XDG_DATA_HOME").map(PathBuf::from).unwrap_or_else(|| home().join(".local/share"));
    data.join("shoebox/orientation.onnx")
}

fn output(program: &str, arguments: &[&str]) -> Option<String> {
    let done = Command::new(program).args(arguments).output().ok()?;
    let text = String::from_utf8(done.stdout).ok()?;
    done.status
        .success()
        .then(|| text.lines().next().unwrap_or_default().trim().to_owned())
        .filter(|line| !line.is_empty())
}

/// findmnt writes spaces as `\x20`.
fn unescape(path: &str) -> String {
    path.replace("\\x20", " ")
}
