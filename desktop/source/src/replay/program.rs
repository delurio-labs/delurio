//! The pinned release's own program, run in a process of its own (F(desktop.replay.here) `walking`).

use std::io::Read;
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use crate::start_program;

/// What an agent's session leaves in the environment: a person's replay is no agent's work, and is kept as none.
const SESSION: [&str; 5] =
    ["DELURIO_SESSION", "CLAUDE_CODE_SESSION_ID", "CODEX_THREAD_ID", "DELURIO_AGENT", "DELURIO_FOR"];

/// How often it is looked whether the program ended.
const LOOK: Duration = Duration::from_millis(20);
/// How long what it wrote is waited for once it ended: something it left running may hold the other end open.
const LAST_WORDS: Duration = Duration::from_secs(2);
/// The most that is kept of each of its two outputs. The rest is read, and let go.
const MOST: usize = 4 * 1024 * 1024;

/// A command of this release, to run in this folder, as the person's own and no agent's.
#[must_use]
pub fn release(binary: &str, folder: &Path) -> Command {
    let mut command = Command::new(binary);
    command.current_dir(folder);
    for name in SESSION {
        command.env_remove(name);
    }
    command
}

/// How a program ended.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Ended {
    /// The code it exited with. None when a signal ended it.
    pub code: Option<i32>,
    /// What it wrote.
    pub said: String,
    /// What it wrote as errors.
    pub complained: String,
}

/// A program that runs. A clone is the same one.
#[derive(Clone, Debug)]
pub struct Program {
    child: Arc<Mutex<Child>>,
    outputs: Arc<Mutex<Option<[Output; 2]>>>,
    /// Whether it was told to stop.
    told: Arc<AtomicBool>,
}

#[derive(Debug)]
struct Output {
    kept: Arc<Mutex<Vec<u8>>>,
    reader: JoinHandle<()>,
}

#[derive(Clone, Copy)]
enum Signal {
    /// As Ctrl+C does.
    Stop,
    Kill,
}

fn held<T>(what: &Mutex<T>) -> MutexGuard<'_, T> {
    what.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Output {
    fn of(mut from: impl Read + Send + 'static) -> Self {
        let kept = Arc::<Mutex<Vec<u8>>>::default();
        let reader = thread::spawn({
            let kept = kept.clone();
            move || {
                let mut some = [0; 8 * 1024];
                while let Ok(read @ 1..) = from.read(&mut some) {
                    let mut kept = held(&kept);
                    let room = MOST.saturating_sub(kept.len()).min(read);
                    kept.extend_from_slice(&some[..room]);
                }
            }
        });
        Self { kept, reader }
    }
}

impl Program {
    /// Starts it, in a process group of its own.
    ///
    /// # Errors
    ///
    /// The system's error when it does not start.
    pub fn start(command: &mut Command) -> std::io::Result<Self> {
        command.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
        #[cfg(unix)]
        std::os::unix::process::CommandExt::process_group(command, 0);
        let mut child = start_program(command)?;
        let outputs = child.stdout.take().zip(child.stderr.take());
        let outputs = outputs.map(|(out, errors)| [Output::of(out), Output::of(errors)]);
        Ok(Self { child: Arc::new(Mutex::new(child)), outputs: Arc::new(Mutex::new(outputs)), told: Arc::default() })
    }

    /// Waits until it ends, on a thread that may wait, and gives how it did. Asked for twice, what it wrote is given once.
    #[must_use]
    pub fn wait(&self) -> Ended {
        let code = loop {
            match held(&self.child).try_wait() {
                Ok(Some(status)) => break status.code(),
                Ok(None) => {}
                Err(_) => break None,
            }
            thread::sleep(LOOK);
        };
        let Some(outputs) = held(&self.outputs).take() else { return Ended { code, ..Ended::default() } };
        let latest = Instant::now() + LAST_WORDS;
        while !outputs.iter().all(|output| output.reader.is_finished()) && Instant::now() < latest {
            thread::sleep(LOOK);
        }
        let [said, complained] = outputs.map(|output| String::from_utf8_lossy(&held(&output.kept)).into_owned());
        Ended { code, said, complained }
    }

    /// Tells it to stop, as Ctrl+C does, once: a second time would end it before it took down what it started.
    pub fn interrupt(&self) {
        if !self.told.swap(true, Ordering::Relaxed) {
            self.signal(Signal::Stop);
        }
    }

    /// Has it stop, as Ctrl+C does, and kills it when it has not ended after this long. Waits for either, on a thread
    /// that may wait. Whether it had to be killed.
    #[must_use]
    pub fn stop(&self, patience: Duration) -> bool {
        let latest = Instant::now() + patience;
        self.interrupt();
        while self.is_running() {
            if Instant::now() >= latest {
                self.kill();
                return true;
            }
            thread::sleep(LOOK);
        }
        false
    }

    /// Kills it, and what it has in its own process group.
    pub fn kill(&self) {
        self.signal(Signal::Kill);
    }

    fn is_running(&self) -> bool {
        matches!(held(&self.child).try_wait(), Ok(None))
    }

    fn signal(&self, signal: Signal) {
        let mut child = held(&self.child);
        // while it is held and has not been waited for, the number is this process's and no other's
        if !matches!(child.try_wait(), Ok(None)) {
            return;
        }
        #[cfg(unix)]
        {
            use rustix::process::{Pid, Signal as Sent, kill_process, kill_process_group};
            let pid = Pid::from_child(&child);
            let sent = match signal {
                // the release stops for it as for Ctrl+C, which a program started in the background may have to ignore
                Signal::Stop => kill_process(pid, Sent::TERM),
                Signal::Kill => kill_process_group(pid, Sent::KILL),
            };
            if let Err(error) = sent {
                log::warn!("the replay's program was not told to end: {error}");
            }
        }
        #[cfg(not(unix))]
        if let (Signal::Stop | Signal::Kill, Err(error)) = (signal, child.kill()) {
            log::warn!("the replay's program was not ended: {error}");
        }
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    fn shell(script: &str) -> std::io::Result<Program> {
        Program::start(Command::new("/bin/sh").args(["-c", script]))
    }

    #[test]
    fn it_says_how_it_ended() -> std::io::Result<()> {
        let ended = shell("echo a; echo b >&2; exit 3")?.wait();
        assert_eq!(ended, Ended { code: Some(3), said: "a\n".into(), complained: "b\n".into() });
        Ok(())
    }

    #[test]
    fn no_agents_session_reaches_it() {
        let command = release("/bin/sh", Path::new("/"));
        let removed: Vec<_> = command.get_envs().filter(|(_, value)| value.is_none()).map(|(name, _)| name).collect();
        for name in SESSION {
            assert!(removed.contains(&name.as_ref()), "{name}");
        }
    }

    #[test]
    fn one_that_is_told_to_stop_ends_by_itself() -> std::io::Result<()> {
        let program = shell("trap 'echo down; exit 130' TERM; echo up; while :; do sleep 0.01; done")?;
        // only once it listens does the signal reach what it does about it
        while held(&program.outputs).as_ref().is_some_and(|outputs| held(&outputs[0].kept).is_empty()) {
            thread::yield_now();
        }
        assert!(!program.stop(Duration::from_secs(20)));
        assert_eq!(program.wait(), Ended { code: Some(130), said: "up\ndown\n".into(), complained: String::new() });
        Ok(())
    }

    #[test]
    fn one_that_does_not_is_killed() -> std::io::Result<()> {
        let program = shell("trap '' TERM; echo up; while :; do sleep 0.01; done")?;
        while held(&program.outputs).as_ref().is_some_and(|outputs| held(&outputs[0].kept).is_empty()) {
            thread::yield_now();
        }
        assert!(program.stop(Duration::from_millis(50)));
        assert_eq!(program.wait().code, None);
        // one that ended is told nothing more
        assert!(!program.stop(Duration::ZERO));
        Ok(())
    }
}
