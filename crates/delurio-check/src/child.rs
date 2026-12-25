//! A check child, started and held to its memory: so a runaway check never takes the editor down (plan §4.1;
//! F(lsp.serve)'s need `a-check-never-takes-the-server-down`).
//!
//! - **RLIMIT_DATA**, the memory a process may reserve: what a check's walk needs is the peak of its VmData, 19 to 30 %
//!   above its resident memory (S1 §4). A unit's check (T1) gets 2,048 MB, the largest unit floor measured on delurio's
//!   own graphs (videos.produce, 1,637 MB) with a quarter on top; the folder's (T2) 4,096 MB on two threads, as each
//!   check thread reserves its own stack and walks a flow of its own (1,635 MB at one, 3,260 MB at two). Both are
//!   settings, and a check that runs out says so with the limit and the setting's name (CHECK_TOO_LARGE), as the
//!   panel's does.
//! - **oom_score_adj** 1000: when the machine runs out, the kernel kills a check before the editor. A check is run
//!   again; an editor's unsaved text is not.
//! - **No core file**: a check that aborts leaves nothing on the disk.
//!
//! These are Linux's: macOS does not hold a process to RLIMIT_DATA and Windows needs a Job Object, so there a check
//! runs unlimited (the plan's M9 adds them).

use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, ExitStatus, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use delurio_core::config::numbers;
use delurio_core::release::READS_FILE_SINCE;

use crate::request::{Request, Run};

/// the setting that gives a unit's check (T1) its memory, in MB
pub const UNIT_MEMORY_SETTING: &str = "check.unitMemoryMb";
/// the setting that gives the whole folder's check (T2) its memory, in MB
pub const FOLDER_MEMORY_SETTING: &str = "check.folderMemoryMb";
/// the setting that gives the whole folder's check (T2) its threads
pub const FOLDER_THREADS_SETTING: &str = "check.folderThreads";
/// the setting past which a unit's check runs on save only, in ms
pub const SAVE_ONLY_SETTING: &str = "check.saveOnlyAfterMs";

/// how check children are held, each value a setting
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Limits {
    /// a unit's check (T1), in MB (`check.unitMemoryMb`)
    pub unit_memory_mb: u64,
    /// the whole folder's check (T2), in MB (`check.folderMemoryMb`)
    pub folder_memory_mb: u64,
    /// the whole folder's check's threads (`check.folderThreads`, `DELURIO_CHECK_THREADS` in its child)
    pub folder_threads: u32,
    /// a unit whose last check took longer runs its check on save only (`check.saveOnlyAfterMs`)
    pub save_only_after: Duration,
}

impl Default for Limits {
    fn default() -> Self {
        Limits {
            unit_memory_mb: 2048,
            folder_memory_mb: 4096,
            folder_threads: 2,
            save_only_after: Duration::from_secs(2),
        }
    }
}

/// what one child is held to
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Limit {
    /// RLIMIT_DATA, in MB
    pub memory_mb: u64,
    /// the setting that gives it, said when the check runs out of it
    pub setting: &'static str,
    /// `DELURIO_CHECK_THREADS`, where it is set
    pub threads: Option<u32>,
}

impl Limits {
    /// a unit's check (T1): one graph, so one thread (check.rs `check_threads`)
    pub fn unit(&self) -> Limit {
        Limit { memory_mb: self.unit_memory_mb, setting: UNIT_MEMORY_SETTING, threads: None }
    }

    /// the whole folder's check (T2)
    pub fn folder(&self) -> Limit {
        Limit { memory_mb: self.folder_memory_mb, setting: FOLDER_MEMORY_SETTING, threads: Some(self.folder_threads) }
    }
}

/// the program a check child runs: a binary, and the arguments before the request (`delurio __check`)
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Program {
    pub path: PathBuf,
    pub args: Vec<String>,
}

impl Program {
    /// this binary's own `__check`: the CLI's, or an app's that answers it the same way
    pub fn this() -> io::Result<Program> {
        Ok(Program { path: std::env::current_exe()?, args: vec!["__check".to_string()] })
    }
}

/// another release, whose own `delurio check` a child runs: what a folder pinned to it is held to when the release came
/// before `delurio lsp` (the plan's §5.3, `pinBeforeLsp`)
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Release {
    pub version: String,
    pub binary: PathBuf,
    /// the arguments before its own: none for its binary; its script where Node runs its npm package
    pub args: Vec<String>,
}

/// how a check child ended
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    /// the check ran: what `delurio check --format sarif` prints, and its exit code
    Found { sarif: String, exit: i32 },
    /// it ran out of the memory it was given (CHECK_TOO_LARGE): the same texts need the same memory
    TooLarge { limit_mb: u64, setting: &'static str },
    /// the check panicked: the CLI's own failure, the same for the same texts (CHECK_FAILED); the end of its stderr
    Panicked { said: String },
    /// it ended otherwise: a request it could not read, a signal it was not sent here (the kernel's out-of-memory
    /// killer, a shutdown), no SARIF (CHECK_FAILED); how it ended and the end of its stderr
    Failed { said: String },
    /// it was killed here: its buffers changed, or a newer check took its place
    Killed,
}

impl Outcome {
    /// the refusal's code, as the panel names it; None for a check that ran, or was killed here
    pub fn code(&self) -> Option<&'static str> {
        match self {
            Outcome::TooLarge { .. } => Some("CHECK_TOO_LARGE"),
            Outcome::Panicked { .. } | Outcome::Failed { .. } => Some("CHECK_FAILED"),
            Outcome::Found { .. } | Outcome::Killed => None,
        }
    }

    /// what an editor says of a check that gave no findings; None for one that ran, or was killed here
    pub fn message(&self) -> Option<String> {
        match self {
            Outcome::TooLarge { limit_mb, setting } => Some(format!(
                "CHECK_TOO_LARGE: this check needs more memory than its {} MB: raise the setting {setting}",
                thousands(*limit_mb)
            )),
            Outcome::Panicked { said } => Some(format!("CHECK_FAILED: the check panicked: {said}")),
            Outcome::Failed { said } => Some(format!("CHECK_FAILED: {said}")),
            Outcome::Found { .. } | Outcome::Killed => None,
        }
    }
}

/// a check child running
pub struct Child {
    process: Arc<Mutex<std::process::Child>>,
    killed: Arc<AtomicBool>,
    started: Instant,
}

impl Child {
    /// kills it; its outcome is then `Killed`
    pub fn kill(&self) {
        self.killed.store(true, Ordering::SeqCst);
        // a child already waited for is not signalled: std knows it is gone
        if let Ok(mut process) = self.process.lock() {
            let _ = process.kill();
        }
    }

    /// how long it has run
    pub fn running_for(&self) -> Duration {
        self.started.elapsed()
    }
}

/// what the end of a child's stderr is kept to
const STDERR_KEPT: usize = 16 * 1024;
/// the words an abort for want of memory is printed with: Rust's failed allocation (the panel's run.ts reads the same)
const OUT_OF_MEMORY_WORDS: [&str; 2] = ["memory allocation of ", "out of memory"];
/// the words a Rust panic is printed with
const PANIC_WORDS: &str = "panicked at ";

/// starts `program` on `request`, held to `limit`; `done` is called once, on a thread of its own, with how it ended
/// and how long it ran
pub fn spawn(
    program: &Program,
    request: &Request,
    limit: &Limit,
    done: impl FnOnce(Outcome, Duration) + Send + 'static,
) -> io::Result<Child> {
    start(&program.path, &program.args, request.to_json(), limit, done)
}

/// The same with a release's own check, which reads the saved files alone: no buffer of the request reaches it, and the
/// files of no unit are no check of its own.
pub fn spawn_release(
    release: &Release,
    request: &Request,
    limit: &Limit,
    done: impl FnOnce(Outcome, Duration) + Send + 'static,
) -> io::Result<Child> {
    let (Run::Check { folder } | Run::Unit { folder }) = &request.run else {
        return Err(io::Error::other("a release checks a folder, not the files of no unit"));
    };
    let mut args = release.args.clone();
    args.push("check".to_string());
    args.extend(request.check_args(folder));
    // one that reads the pin on the disk would fetch and run another where an unsaved edit pins this one
    if numbers(&release.version).is_some_and(|n| n >= READS_FILE_SINCE) {
        args.push("--no-switch".to_string());
    }
    start(&release.binary, &args, Vec::new(), limit, done)
}

fn start(
    binary: &Path,
    args: &[String],
    input: Vec<u8>,
    limit: &Limit,
    done: impl FnOnce(Outcome, Duration) + Send + 'static,
) -> io::Result<Child> {
    let mut command = Command::new(binary);
    command.args(args).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped());
    match limit.threads {
        Some(threads) => command.env("DELURIO_CHECK_THREADS", threads.to_string()),
        None => command.env_remove("DELURIO_CHECK_THREADS"),
    };
    hold(&mut command, limit.memory_mb, true);
    let started = Instant::now();
    let mut process = command.spawn()?;
    let (stdin, stdout, stderr) = (process.stdin.take(), process.stdout.take(), process.stderr.take());
    let process = Arc::new(Mutex::new(process));
    let killed = Arc::new(AtomicBool::new(false));
    let child = Child { process: process.clone(), killed: killed.clone(), started };
    let (memory_mb, setting) = (limit.memory_mb, limit.setting);
    std::thread::Builder::new().name("delurio-check".to_string()).spawn(move || {
        // stderr on a thread of its own, so a child that writes much there never waits on a full pipe
        let said = std::thread::spawn(move || {
            let mut kept = Vec::new();
            if let Some(mut stderr) = stderr {
                let mut chunk = [0u8; 8192];
                while let Ok(n) = stderr.read(&mut chunk) {
                    if n == 0 {
                        break;
                    }
                    kept.extend_from_slice(&chunk[..n]);
                    if kept.len() > 2 * STDERR_KEPT {
                        kept.drain(..kept.len() - STDERR_KEPT);
                    }
                }
            }
            kept
        });
        // the child reads its whole request before it writes anything; one that ends first breaks the pipe
        if let Some(mut stdin) = stdin {
            let _ = stdin.write_all(&input);
        }
        drop(input);
        let mut out = Vec::new();
        if let Some(mut stdout) = stdout {
            let _ = stdout.read_to_end(&mut out);
        }
        let said = said.join().unwrap_or_default();
        let status = process.lock().map_err(|_| io::Error::other("lock")).and_then(|mut p| p.wait());
        let took = started.elapsed();
        let outcome =
            if killed.load(Ordering::SeqCst) { Outcome::Killed } else { ended(status, out, &said, memory_mb, setting) };
        done(outcome, took);
    })?;
    Ok(child)
}

/// how a child that was not killed here ended: a panic first (its message may hold any text), then running out of
/// memory, then a check that printed its SARIF and exited as `delurio check` exits
fn ended(status: io::Result<ExitStatus>, out: Vec<u8>, said: &[u8], memory_mb: u64, setting: &'static str) -> Outcome {
    let said = String::from_utf8_lossy(said);
    let said = said.trim();
    let tail = |words: &str| -> String {
        let last: Vec<&str> = said.lines().rev().take(20).collect();
        let lines: Vec<&str> = last.into_iter().rev().collect();
        if lines.is_empty() { words.to_string() } else { format!("{words}: {}", lines.join("\n")) }
    };
    let status = match status {
        Ok(status) => status,
        Err(e) => return Outcome::Failed { said: tail(&format!("the check could not be waited for: {e}")) },
    };
    if said.contains(PANIC_WORDS) {
        return Outcome::Panicked { said: tail("it panicked") };
    }
    if OUT_OF_MEMORY_WORDS.iter().any(|w| said.contains(w)) {
        return Outcome::TooLarge { limit_mb: memory_mb, setting };
    }
    match status.code() {
        Some(exit @ 0..=2) if !out.is_empty() => match String::from_utf8(out) {
            Ok(sarif) => Outcome::Found { sarif, exit },
            Err(_) => Outcome::Failed { said: tail("its SARIF is not UTF-8") },
        },
        Some(exit) => Outcome::Failed { said: tail(&format!("the check exited with {exit} and no SARIF")) },
        None => Outcome::Failed { said: tail(&format!("the check ended on {}", signal_of(&status))) },
    }
}

#[cfg(unix)]
fn signal_of(status: &ExitStatus) -> String {
    use std::os::unix::process::ExitStatusExt;
    status.signal().map_or_else(|| "a signal".to_string(), |s| format!("signal {s}"))
}

#[cfg(not(unix))]
fn signal_of(_: &ExitStatus) -> String {
    "a signal".to_string()
}

/// `n` with a comma between each three digits, as the messages write numbers
pub fn thousands(n: u64) -> String {
    let digits = n.to_string();
    let mut out = String::new();
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    out
}

/// Holds another long-lived child of an editor, a language server, to its memory as a check is held to its own, and has
/// the kernel kill it before the editor. The checks the server starts are each held to theirs, which may be more.
pub fn hold_server(command: &mut Command, memory_mb: u64) {
    hold(command, memory_mb, false);
}

/// the child's limits, set between fork and exec; `for_good`: neither it nor what it starts can raise them
#[cfg(target_os = "linux")]
fn hold(command: &mut Command, memory_mb: u64, for_good: bool) {
    use std::os::unix::process::CommandExt;
    let bytes = memory_mb.saturating_mul(1024 * 1024);
    // SAFETY: the closure runs in the child between fork and exec, so it may call only async-signal-safe functions:
    // getrlimit, setrlimit, open, write and close are, and it allocates nothing (an io::Error of an OS code holds the
    // code alone)
    unsafe {
        command.pre_exec(move || {
            macro_rules! limit {
                ($resource:expr, $value:expr, $for_good:expr) => {{
                    let mut now = libc::rlimit { rlim_cur: 0, rlim_max: 0 };
                    if libc::getrlimit($resource, &mut now) != 0 {
                        return Err(io::Error::last_os_error());
                    }
                    // never above the hard limit the editor itself is held to
                    let value = ($value as libc::rlim_t).min(now.rlim_max);
                    let most = if $for_good { value } else { now.rlim_max };
                    if libc::setrlimit($resource, &libc::rlimit { rlim_cur: value, rlim_max: most }) != 0 {
                        return Err(io::Error::last_os_error());
                    }
                }};
            }
            limit!(libc::RLIMIT_DATA, bytes, for_good);
            limit!(libc::RLIMIT_CORE, 0, true);
            // the first the kernel kills when memory runs out; a kernel without the file leaves it as it is
            let fd = libc::open(c"/proc/self/oom_score_adj".as_ptr(), libc::O_WRONLY | libc::O_CLOEXEC);
            if fd >= 0 {
                let _ = libc::write(fd, b"1000".as_ptr().cast(), 4);
                libc::close(fd);
            }
            Ok(())
        });
    }
}

#[cfg(not(target_os = "linux"))]
fn hold(_: &mut Command, _: u64, _: bool) {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_are_written_by_threes() {
        assert_eq!(thousands(2048), "2,048");
        assert_eq!(thousands(512), "512");
        assert_eq!(thousands(1_234_567), "1,234,567");
    }

    #[test]
    fn a_panic_is_told_before_memory() {
        #[cfg(unix)]
        {
            use std::os::unix::process::ExitStatusExt;
            let aborted = ExitStatus::from_raw(6); // SIGABRT
            let both = b"thread 'main' panicked at x.rs:1:1:\nmemory allocation of 8 bytes failed\n";
            assert!(matches!(
                ended(Ok(aborted), Vec::new(), both, 2048, UNIT_MEMORY_SETTING),
                Outcome::Panicked { .. }
            ));
            let oom = b"memory allocation of 1073741824 bytes failed\n";
            assert_eq!(
                ended(Ok(aborted), Vec::new(), oom, 2048, UNIT_MEMORY_SETTING),
                Outcome::TooLarge { limit_mb: 2048, setting: UNIT_MEMORY_SETTING }
            );
            let killed = ExitStatus::from_raw(9);
            assert!(matches!(
                ended(Ok(killed), Vec::new(), b"", 2048, UNIT_MEMORY_SETTING),
                Outcome::Failed { said } if said == "the check ended on signal 9"
            ));
            let ran = ExitStatus::from_raw(2 << 8);
            assert_eq!(
                ended(Ok(ran), b"{}\n".to_vec(), b"", 2048, UNIT_MEMORY_SETTING),
                Outcome::Found { sarif: "{}\n".to_string(), exit: 2 }
            );
            let refused = ExitStatus::from_raw(1 << 8);
            assert!(matches!(
                ended(Ok(refused), Vec::new(), b"delurio __check: the request is not one\n", 2048, UNIT_MEMORY_SETTING),
                Outcome::Failed { said } if said.contains("exited with 1") && said.contains("is not one")
            ));
        }
    }

    #[test]
    fn too_large_names_the_limit_and_the_setting() {
        let o = Outcome::TooLarge { limit_mb: 2048, setting: UNIT_MEMORY_SETTING };
        assert_eq!(o.code(), Some("CHECK_TOO_LARGE"));
        assert_eq!(
            o.message().as_deref(),
            Some(
                "CHECK_TOO_LARGE: this check needs more memory than its 2,048 MB: raise the setting check.unitMemoryMb"
            )
        );
    }
}
