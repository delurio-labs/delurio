//! Commands on this machine: a binding's, and the one `--start` gives. Each runs in a process group of its own and is
//! ended with everything it started: SIGTERM, then SIGKILL after five seconds.

use std::path::Path;
use std::process::Stdio;
use std::time::Duration;

use tokio::io::{AsyncRead, AsyncReadExt};
use tokio::process::{Child, Command};
use tokio_util::sync::CancellationToken;

/// how long a group is given between SIGTERM and SIGKILL
const GRACE: Duration = Duration::from_secs(5);
/// the most of its error output kept: enough to say what went wrong
const MAX_SAID: usize = 1024 * 1024;

/// How a command ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Ended {
    /// it exited 0, and wrote this
    Done(Vec<u8>),
    /// it did not, and why, in a line
    Failed(String),
}

/// A command and everything it started, ended when it is dropped.
pub struct Group {
    child: Child,
    id: Option<u32>,
    over: bool,
}

#[derive(Clone, Copy)]
enum Signal {
    Term,
    Kill,
}

#[cfg(unix)]
fn signal(id: u32, signal: Signal) -> bool {
    use rustix::process::{Pid, Signal as S, kill_process_group};
    let Some(pid) = i32::try_from(id).ok().and_then(Pid::from_raw) else { return false };
    kill_process_group(
        pid,
        match signal {
            Signal::Term => S::TERM,
            Signal::Kill => S::KILL,
        },
    )
    .is_ok()
}

#[cfg(windows)]
fn signal(id: u32, _: Signal) -> bool {
    // Windows has no process groups to signal: the tree is ended at once
    let ended = std::process::Command::new("taskkill")
        .args(["/T", "/F", "/PID", &id.to_string()])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
    ended.is_ok_and(|s| s.success())
}

#[cfg(unix)]
fn alive(id: u32) -> bool {
    use rustix::process::{Pid, test_kill_process_group};
    i32::try_from(id).ok().and_then(Pid::from_raw).is_some_and(|p| test_kill_process_group(p).is_ok())
}

#[cfg(windows)]
fn alive(_: u32) -> bool {
    false
}

impl Group {
    /// Starts `command` in a group of its own.
    ///
    /// # Errors
    /// When it cannot be started.
    pub fn start(mut command: Command) -> std::io::Result<Self> {
        #[cfg(unix)]
        command.process_group(0);
        let child = command.kill_on_drop(true).spawn()?;
        let id = child.id();
        Ok(Self { child, id, over: false })
    }

    /// Its standard output, once, where it was piped.
    pub fn output(&mut self) -> Option<tokio::process::ChildStdout> {
        self.child.stdout.take()
    }

    /// Waits for the command itself to exit.
    pub async fn exited(&mut self) -> std::io::Result<std::process::ExitStatus> {
        self.child.wait().await
    }

    /// Ends the group: SIGTERM, then SIGKILL to what is left after GRACE.
    pub async fn end(&mut self) {
        if std::mem::replace(&mut self.over, true) {
            return;
        }
        let Some(id) = self.id else { return };
        if signal(id, Signal::Term) {
            let until = tokio::time::Instant::now() + GRACE;
            while tokio::time::Instant::now() < until {
                // the leader is reaped here, or its own zombie would keep the group alive
                let _ = self.child.try_wait();
                if !alive(id) {
                    return;
                }
                tokio::time::sleep(Duration::from_millis(50)).await;
            }
            signal(id, Signal::Kill);
        }
        let _ = tokio::time::timeout(Duration::from_secs(2), self.child.wait()).await;
    }
}

impl Drop for Group {
    fn drop(&mut self) {
        // left without its end (a panic, a task cut): nothing it started stays
        if let (false, Some(id)) = (self.over, self.id) {
            signal(id, Signal::Kill);
        }
    }
}

/// all a stream gives, `most` bytes kept; whether there was more
async fn read(stream: Option<impl AsyncRead + Unpin>, most: usize) -> (Vec<u8>, bool) {
    let mut kept = Vec::new();
    let Some(mut stream) = stream else { return (kept, false) };
    let mut chunk = vec![0; 64 * 1024];
    while let Ok(n) = stream.read(&mut chunk).await {
        if n == 0 {
            return (kept, false);
        }
        if kept.len() + n > most {
            return (kept, true);
        }
        kept.extend_from_slice(&chunk[..n]);
    }
    (kept, false)
}

/// The line of a command's error output that says most, as the engine picks it.
fn said(stderr: &[u8]) -> Option<String> {
    let text = String::from_utf8_lossy(stderr);
    let lines: Vec<&str> = text.lines().map(str::trim).filter(|l| !l.is_empty() && !l.starts_with("at ")).collect();
    let telling = ["error", "exceeded", "failed", "refused", "cannot", "denied", "not found"];
    let one = lines.iter().find(|l| telling.iter().any(|t| l.to_lowercase().contains(t))).or(lines.last())?;
    Some(one.chars().take(500).collect())
}

/// Runs `argv` in `root` with no shell and nothing on its input, for `time` at most, or until `stop`.
pub async fn run(argv: &[String], root: &Path, time: Duration, most: usize, stop: &CancellationToken) -> Ended {
    let Some((program, args)) = argv.split_first() else { return Ended::Failed("no command".into()) };
    let mut command = Command::new(program);
    command.args(args).current_dir(root).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
    let mut group = match Group::start(command) {
        Ok(g) => g,
        Err(e) => return Ended::Failed(format!("it could not be started: {e}")),
    };
    let (stdout, stderr) = (group.child.stdout.take(), group.child.stderr.take());
    let work = async {
        let errors = async {
            // past what is kept it is still read, or the command would wait on a full pipe
            let mut stderr = stderr;
            let (kept, more) = read(stderr.as_mut(), MAX_SAID).await;
            if more && let Some(rest) = stderr.as_mut() {
                let _ = tokio::io::copy(rest, &mut tokio::io::sink()).await;
            }
            kept
        };
        let ((out, more), errors) = tokio::join!(read(stdout, most), errors);
        (out, more, errors)
    };
    tokio::pin!(work);
    let (out, more, errors) = tokio::select! {
        done = &mut work => done,
        () = tokio::time::sleep(time) => {
            group.end().await;
            return Ended::Failed(format!("it ran over its {} s and was stopped, with what it started", time.as_secs_f64()));
        }
        () = stop.cancelled() => {
            group.end().await;
            return Ended::Failed("it was stopped with the replay".into());
        }
    };
    if more {
        group.end().await;
        return Ended::Failed(format!("it wrote more than {most} bytes and was stopped"));
    }
    match group.exited().await {
        Ok(status) if status.success() => {
            // what it left running behind it (a server a setup starts) is its own, as it is for a local replay
            group.over = true;
            Ended::Done(out)
        }
        Ok(status) => {
            group.over = true;
            Ended::Failed(said(&errors).unwrap_or_else(|| status.to_string()))
        }
        Err(e) => Ended::Failed(e.to_string()),
    }
}

/// The caller's own command line (`--start`), as their shell runs it.
pub fn shell(line: &str) -> Command {
    #[cfg(unix)]
    let (program, flag) = ("sh", "-c");
    #[cfg(windows)]
    let (program, flag) = ("cmd", "/C");
    let mut command = Command::new(program);
    command.arg(flag).arg(line);
    command
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use crate::testing::Folder;

    fn argv(words: &[&str]) -> Vec<String> {
        words.iter().map(ToString::to_string).collect()
    }
    const LONG: Duration = Duration::from_secs(60);

    #[tokio::test]
    async fn output_and_failure_are_told_apart() {
        let stop = CancellationToken::new();
        let here = std::env::temp_dir();
        assert_eq!(
            run(&argv(&["echo", "$HOME; ls"]), &here, LONG, 100, &stop).await,
            Ended::Done(b"$HOME; ls\n".to_vec())
        );
        let failed = run(
            &argv(&["sh", "-c", "echo one >&2; echo 'Error: two' >&2; echo three >&2; exit 3"]),
            &here,
            LONG,
            100,
            &stop,
        )
        .await;
        assert_eq!(failed, Ended::Failed("Error: two".into()));
        assert!(matches!(run(&argv(&["/no/such/program"]), &here, LONG, 100, &stop).await, Ended::Failed(_)));
        let Ended::Failed(more) = run(&argv(&["sh", "-c", "yes"]), &here, LONG, 1000, &stop).await else {
            panic!("it ends")
        };
        assert!(more.contains("more than 1000 bytes"), "{more}");
    }

    #[tokio::test]
    async fn a_command_over_its_time_ends_with_what_it_started() {
        let f = Folder::with(&[]);
        let script = "sleep 300 & echo $! > child; wait";
        let time = Duration::from_millis(700);
        let ended = run(&argv(&["sh", "-c", script]), &f.path(""), time, 100, &CancellationToken::new()).await;
        assert!(matches!(&ended, Ended::Failed(s) if s.contains("ran over")), "{ended:?}");
        let child: i32 = std::fs::read_to_string(f.path("child")).unwrap().trim().parse().unwrap();
        // killed: gone, or a zombie nobody has reaped yet
        let state = std::fs::read_to_string(format!("/proc/{child}/stat")).unwrap_or_default();
        assert!(state.is_empty() || state.contains(") Z"), "{state}");
    }
}
