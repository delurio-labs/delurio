//! Whether the program an act was done by still runs, so that an act whose session died without a word is ended.

use serde::{Deserialize, Serialize};

/// A process, told apart from a later one with the same number.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Program {
    pid: u32,
    /// when it started, in the system's own words
    start: String,
    /// the start of the machine that numbers it
    #[serde(default, skip_serializing_if = "Option::is_none")]
    boot: Option<String>,
    /// the space it is numbered in: a container's numbers say nothing outside it
    #[serde(default, skip_serializing_if = "Option::is_none")]
    space: Option<String>,
}

impl Program {
    /// The process that has this number now; `None` where there is none or the system does not say.
    #[must_use]
    pub fn of(pid: u32) -> Option<Self> {
        Some(Self { pid, start: start_of(pid)?, boot: boot(), space: space() })
    }

    /// The nearest program above this process that has one of these names, as an agent's is above the commands it runs.
    #[must_use]
    pub fn above(names: &[&str]) -> Option<Self> {
        let mut pid = std::process::id();
        // no tree of processes is deeper, but one whose numbers were used again while it was read
        for _ in 0..32 {
            let (parent, name) = parent_and_name(pid)?;
            if pid != std::process::id() && names.contains(&name.as_str()) {
                return Self::of(pid);
            }
            pid = parent;
        }
        None
    }

    /// Whether it still runs; `None` when that cannot be told from here.
    #[must_use]
    pub fn runs(&self) -> Option<bool> {
        if self.boot != boot() {
            return Some(false);
        }
        if self.space != space() || cfg!(not(any(target_os = "linux", target_os = "macos"))) {
            return None;
        }
        Some(start_of(self.pid).as_ref() == Some(&self.start))
    }
}

#[cfg(target_os = "linux")]
fn start_of(pid: u32) -> Option<String> {
    let stat = std::fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
    // the name, in parentheses, may hold anything: the fields are counted after it. The start is the 22nd of them all
    stat.rsplit_once(')')?.1.split_whitespace().nth(19).map(str::to_string)
}

/// a process's parent and its own name
#[cfg(target_os = "linux")]
fn parent_and_name(pid: u32) -> Option<(u32, String)> {
    let stat = std::fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
    let (before, after) = stat.rsplit_once(')')?;
    Some((after.split_whitespace().nth(1)?.parse().ok()?, before.split_once('(')?.1.to_string()))
}

#[cfg(target_os = "macos")]
fn parent_and_name(pid: u32) -> Option<(u32, String)> {
    let ps = std::process::Command::new("/bin/ps").args(["-o", "ppid=,comm=", "-p", &pid.to_string()]).output().ok()?;
    let line = String::from_utf8_lossy(&ps.stdout).trim().to_string();
    let (parent, path) = line.split_once(' ')?;
    Some((parent.parse().ok()?, path.trim().rsplit('/').next()?.to_string()))
}

#[cfg(not(any(target_os = "linux", target_os = "macos")))]
fn parent_and_name(_pid: u32) -> Option<(u32, String)> {
    None
}

#[cfg(target_os = "macos")]
fn start_of(pid: u32) -> Option<String> {
    let ps = std::process::Command::new("/bin/ps")
        .args(["-o", "lstart=", "-p", &pid.to_string()])
        .env("LC_ALL", "C")
        .env("TZ", "UTC")
        .output()
        .ok()?;
    Some(String::from_utf8_lossy(&ps.stdout).trim().to_string()).filter(|s| !s.is_empty())
}

#[cfg(not(any(target_os = "linux", target_os = "macos")))]
fn start_of(_pid: u32) -> Option<String> {
    None
}

fn boot() -> Option<String> {
    let id = std::fs::read_to_string("/proc/sys/kernel/random/boot_id").ok()?;
    Some(id.trim().to_string())
}

fn space() -> Option<String> {
    Some(std::fs::read_link("/proc/self/ns/pid").ok()?.to_string_lossy().into_owned())
}
