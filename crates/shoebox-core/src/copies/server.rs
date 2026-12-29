//! A copy on a server, reached with the system's own `ssh` and `rsync`.
//!
//! Commands are sent to `sh` on its standard input, so they mean the same whatever shell the
//! server signs people in with. Nothing here can stop to ask for a password.

use std::collections::{HashMap, HashSet};
use std::io::{self, Write};
use std::path::Path;
use std::process::{Command, Output, Stdio};
use std::thread;

use super::{Far, OURS};

const OPTIONS: [&str; 4] = ["BatchMode=yes", "ConnectTimeout=15", "ServerAliveInterval=15", "ServerAliveCountMax=4"];
/// How a script says the folder isn't there.
const NOT_THERE: i32 = 3;
/// How it says the server has none of the tools it needs.
const NO_TOOLS: i32 = 4;

pub(super) struct Server {
    host: String,
    folder: String,
    made: HashSet<String>,
}

impl Server {
    pub(super) fn open(host: &str, folder: &str, create: bool) -> io::Result<Self> {
        let server = Self { host: host.to_owned(), folder: folder.to_owned(), made: HashSet::new() };
        let name = folder;
        let folder = quote(folder);
        let otherwise = if create {
            // Only the last folder is made, so an unmounted drive isn't silently replaced.
            format!("[ -d \"$(dirname -- {folder})\" ] || exit {NOT_THERE}\nmkdir -- {folder} || exit 1")
        } else {
            format!("exit {NOT_THERE}")
        };
        let tools =
            format!("sha256sum /dev/null >/dev/null 2>&1 && find /dev/null -printf '' 2>/dev/null || exit {NO_TOOLS}");
        let output = server.ssh(format!("{tools}\nif [ ! -d {folder} ]; then\n{otherwise}\nfi\n"))?;
        if output.status.code() == Some(NO_TOOLS) {
            return Err(io::Error::other(format!(
                "{host} is missing GNU find or sha256sum. Linux servers have them. Macs and some network drives don't, \
                 so connect it as a folder instead."
            )));
        }
        if output.status.code() == Some(NOT_THERE) {
            return Err(io::Error::other(format!(
                "{name} isn't there on {host}. Check its drive is connected and the folder's name."
            )));
        }
        server.succeeded(output)?;
        Ok(server)
    }

    fn ssh(&self, script: String) -> io::Result<Output> {
        let mut command = Command::new("ssh");
        let shared = shared_connection();
        for option in OPTIONS.into_iter().chain(shared.iter().map(String::as_str)) {
            command.args(["-o", option]);
        }
        let mut child = command
            .args(["--", &self.host, "sh -s"])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|error| missing("ssh", error))?;
        let mut input = child.stdin.take().expect("it was piped");
        // Written from another thread, so a long script and its long answer can't block each other.
        let writer = thread::spawn(move || input.write_all(script.as_bytes()));
        let output = child.wait_with_output();
        let _ = writer.join();
        output
    }

    /// Run a script inside the copy's folder and return what it printed.
    fn run(&self, script: &str) -> io::Result<Vec<u8>> {
        let folder = quote(&self.folder);
        let output = self.ssh(format!("cd -- {folder} || exit {NOT_THERE}\n{script}\n"))?;
        self.succeeded(output)
    }

    fn succeeded(&self, output: Output) -> io::Result<Vec<u8>> {
        if output.status.success() {
            return Ok(output.stdout);
        }
        let host = &self.host;
        let said = String::from_utf8_lossy(&output.stderr);
        let said = said.trim();
        Err(io::Error::other(match output.status.code() {
            Some(255) | None => format!(
                "Couldn't reach {host}. Check that it is switched on and on your network, and that \
                 `ssh {host}` signs in without asking for a password. ({said})"
            ),
            _ => format!("{host} couldn't do that. Check the drive there has room and can be written to. ({said})"),
        }))
    }
}

/// One connection for the whole run, where this computer has somewhere private to keep it.
fn shared_connection() -> Vec<String> {
    let Some(runtime) = std::env::var_os("XDG_RUNTIME_DIR") else {
        return Vec::new();
    };
    vec![
        "ControlMaster=auto".into(),
        "ControlPersist=30".into(),
        format!("ControlPath={}/shoebox-%C", runtime.display()),
    ]
}

fn missing(program: &str, error: io::Error) -> io::Error {
    io::Error::other(format!("Couldn't start {program}. Install it to copy to a server. ({error})"))
}

/// One word for `sh`, whatever is in it.
fn quote(text: &str) -> String {
    format!("'{}'", text.replace('\'', r"'\''"))
}

impl Far for Server {
    fn files(&mut self) -> io::Result<HashMap<String, u64>> {
        let folders = OURS.map(quote).join(" ");
        let listed = self.run(&format!(
            "for folder in {folders}; do\n\
             [ ! -d \"$folder\" ] || find \"$folder\" -type f -printf '%s\\t%p\\0' || exit 1\n\
             done"
        ))?;
        Ok(String::from_utf8_lossy(&listed)
            .split_terminator('\0')
            .filter_map(|entry| {
                let (size, path) = entry.split_once('\t')?;
                Some((path.to_owned(), size.parse().ok()?))
            })
            .collect())
    }

    fn fingerprints(&mut self, paths: &[String]) -> io::Result<HashMap<String, String>> {
        let mut found = HashMap::new();
        for some in paths.chunks(200) {
            let names: Vec<String> = some.iter().map(|path| quote(path)).collect();
            // Forget what is in memory first, so it's the drive that gets read.
            let script = format!(
                "for file in {names}; do dd if=\"$file\" iflag=nocache count=0 2>/dev/null; done\n\
                 sha256sum -- {names} 2>/dev/null\ntrue",
                names = names.join(" ")
            );
            found.extend(
                String::from_utf8_lossy(&self.run(&script)?)
                    .lines()
                    .filter_map(|line| line.split_once("  "))
                    .map(|(sha256, path)| (path.to_owned(), sha256.to_owned())),
            );
        }
        Ok(found)
    }

    fn read(&mut self, path: &str) -> io::Result<Vec<u8>> {
        self.run(&format!("cat -- {}", quote(path)))
    }

    fn write(&mut self, source: &Path, path: &str) -> io::Result<()> {
        if let Some((folder, _)) = path.rsplit_once('/')
            && !self.made.contains(folder)
        {
            self.run(&format!("mkdir -p -- {}", quote(folder)))?;
            self.made.insert(folder.to_owned());
        }
        let shell: Vec<String> = ["ssh".to_owned()]
            .into_iter()
            .chain(
                OPTIONS
                    .into_iter()
                    .map(str::to_owned)
                    .chain(shared_connection())
                    .map(|option| format!("-o '{option}'")),
            )
            .collect();
        // `-s` sends the name as it is, so spaces and quotes never meet the server's shell.
        let output = Command::new("rsync")
            .args(["-s", "--timeout=60", "-e", &shell.join(" "), "--"])
            .arg(source)
            .arg(format!("{}:{}/{path}", self.host, self.folder))
            .stdin(Stdio::null())
            .output()
            .map_err(|error| missing("rsync", error))?;
        self.succeeded(output)?;
        self.run(&format!("sync -- {}", quote(path))).map(drop)
    }

    fn rename(&mut self, from: &str, to: &str) -> io::Result<()> {
        let folder = to.rsplit_once('/').map_or(".", |(folder, _)| folder);
        self.run(&format!(
            "mkdir -p -- {folder} && mv -f -- {} {} && sync -- {folder}",
            quote(from),
            quote(to),
            folder = quote(folder),
        ))
        .map(drop)
    }

    fn discard(&mut self, path: &str) -> io::Result<()> {
        self.run(&format!("rm -f -- {}", quote(path))).map(drop)
    }
}
