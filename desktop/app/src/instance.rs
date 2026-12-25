//! One app a person: the first process holds a lock for as long as it runs, and a later one hands it the folder it was
//! started with, then ends. So a folder opened again, from a terminal or a file manager, comes to the window it is
//! already in.

use std::{
    fs::{DirBuilder, File, TryLockError},
    io::{self, BufRead as _, BufReader, Read as _, Write as _},
    path::{Path, PathBuf},
    sync::mpsc as replies,
    thread,
    time::{Duration, Instant},
};

use futures::channel::mpsc;
use interprocess::local_socket::{Listener, ListenerOptions, Name, Stream, prelude::*};
use serde::{Deserialize, Serialize};

/// How long a later process waits for the first one, which may still be starting, or ending.
const PATIENCE: Duration = Duration::from_secs(10);

/// The longest message: a path, and the JSON around it.
const LONGEST: u64 = 64 * 1024;

/// Why the app can neither be the first one nor reach it.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum InstanceError {
    /// The place that the processes meet at cannot be used.
    #[error("{} cannot be used", path.display())]
    Place {
        /// The file or folder.
        path: PathBuf,
        /// What the system said.
        source: io::Error,
    },
    /// The first process holds the lock and does not answer.
    #[error("delurio is already running, and does not answer")]
    Silent,
    /// The first process could not open the folder.
    #[error("{0}")]
    Refused(String),
}

/// What this process is.
#[derive(Debug)]
pub enum Instance {
    /// The first one: it opens its own folder, then those of [`Requests`].
    First(Requests),
    /// A later one: the first has opened its folder, and there is nothing left to do.
    Told,
}

/// The folders that later processes ask for.
pub type Requests = mpsc::Receiver<Request>;

/// What a later process asks of the first one. Dropped with no answer, it is asked again.
#[derive(Debug)]
pub struct Request {
    folder: Option<PathBuf>,
    reply: replies::Sender<Reply>,
}

impl Request {
    /// The folder to open, absolute; none for the app alone.
    #[must_use]
    pub fn folder(&self) -> Option<&Path> {
        self.folder.as_deref()
    }

    /// Says that the folder's window is in front, or why it is not.
    pub fn answer(self, outcome: Result<(), String>) {
        // a process that no longer waits has nobody to tell
        let _ = self.reply.send(Reply { error: outcome.err() });
    }
}

#[derive(Serialize, Deserialize)]
struct Ask {
    folder: Option<PathBuf>,
}

#[derive(Debug, Serialize, Deserialize)]
struct Reply {
    error: Option<String>,
}

/// The folder this person's processes meet in, by the environment.
#[must_use]
pub fn meeting_place() -> Option<PathBuf> {
    let runtime = if cfg!(any(windows, target_os = "macos")) { None } else { set("XDG_RUNTIME_DIR") };
    runtime.map(|base| base.join("delurio")).or_else(state_folder)
}

/// The folder for what the app keeps from one run to the next, by the environment.
pub(crate) fn state_folder() -> Option<PathBuf> {
    let home = |folder: &str| std::env::home_dir().map(|home| home.join(folder));
    let base = if cfg!(windows) {
        set("LOCALAPPDATA")
    } else if cfg!(target_os = "macos") {
        home("Library/Application Support")
    } else {
        set("XDG_STATE_HOME").or_else(|| home(".local/state"))
    };
    base.map(|base| base.join("delurio"))
}

/// The folder for what the person sets, by the environment.
pub(crate) fn config_folder() -> Option<PathBuf> {
    if cfg!(any(windows, target_os = "macos")) {
        // where the state is: neither has another place for it that people look in
        return state_folder();
    }
    let base = set("XDG_CONFIG_HOME").or_else(|| std::env::home_dir().map(|home| home.join(".config")));
    base.map(|base| base.join("delurio"))
}

/// A folder that the environment names.
fn set(name: &str) -> Option<PathBuf> {
    std::env::var_os(name).map(PathBuf::from).filter(|path| path.is_absolute())
}

/// Becomes the first process, or has the first one open `folder` (absolute) and waits until it has.
///
/// # Errors
///
/// [`InstanceError`] when `meeting` cannot be used, or the first process does not answer or cannot open the folder.
pub fn claim(meeting: &Path, folder: Option<&Path>) -> Result<Instance, InstanceError> {
    let at = |path: &Path| {
        let path = path.to_owned();
        move |source| InstanceError::Place { path, source }
    };
    create_private(meeting).map_err(at(meeting))?;
    let lock_path = meeting.join("desktop.lock");
    let lock = File::options().create(true).write(true).truncate(false).open(&lock_path).map_err(at(&lock_path))?;

    let deadline = Instant::now() + PATIENCE;
    loop {
        match lock.try_lock() {
            Ok(()) => return listen(meeting, lock).map(Instance::First).map_err(at(meeting)),
            Err(TryLockError::WouldBlock) => {}
            Err(TryLockError::Error(source)) => return Err(at(&lock_path)(source)),
        }
        let left = deadline.saturating_duration_since(Instant::now());
        match ask(meeting, folder, left) {
            Some(Reply { error: None }) => return Ok(Instance::Told),
            Some(Reply { error: Some(why) }) => return Err(InstanceError::Refused(why)),
            None if left.is_zero() => return Err(InstanceError::Silent),
            // it holds the lock but does not listen yet, or is about to end
            None => thread::sleep(Duration::from_millis(50)),
        }
    }
}

pub(crate) fn create_private(folder: &Path) -> io::Result<()> {
    let mut builder = DirBuilder::new();
    builder.recursive(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt as _;
        builder.mode(0o700);
    }
    builder.create(folder)
}

/// The socket's name: a file in the meeting place, or on Windows a pipe named after it.
fn socket(meeting: &Path) -> io::Result<Name<'static>> {
    #[cfg(windows)]
    {
        use interprocess::local_socket::GenericNamespaced;
        let place = meeting.to_string_lossy().replace(['\\', '/', ':'], "-");
        format!("delurio-desktop-{place}").to_ns_name::<GenericNamespaced>()
    }
    #[cfg(not(windows))]
    {
        use interprocess::local_socket::GenericFilePath;
        meeting.join("desktop.sock").to_fs_name::<GenericFilePath>()
    }
}

/// Takes requests on threads of its own until the process ends, which lets go of the lock.
fn listen(meeting: &Path, lock: File) -> io::Result<Requests> {
    // whoever holds the lock is the only one to listen: a socket already there is one a killed process left
    let listener = ListenerOptions::new().name(socket(meeting)?).try_overwrite(true).create_sync()?;
    let (requests, received) = mpsc::channel(16);
    thread::Builder::new().name("instance".to_owned()).spawn(move || accept(&listener, &requests, &lock))?;
    Ok(received)
}

fn accept(listener: &Listener, requests: &mpsc::Sender<Request>, _lock: &File) {
    for connection in listener.incoming() {
        let Ok(connection) = connection else {
            // out of file handles, say: later is better than a busy loop
            thread::sleep(Duration::from_millis(50));
            continue;
        };
        let requests = requests.clone();
        // one that says nothing must not keep the next one waiting; one that fails is asked again
        let _ = thread::Builder::new().name("instance-request".to_owned()).spawn(move || take(connection, requests));
    }
}

fn take(connection: Stream, mut requests: mpsc::Sender<Request>) -> io::Result<()> {
    let mut connection = BufReader::new(connection);
    let ask: Ask = read(&mut connection)?;
    let (reply, answer) = replies::channel();
    requests.try_send(Request { folder: ask.folder, reply }).map_err(io::Error::other)?;
    // an app that is ending drops the request, and the connection with it
    let reply = answer.recv().map_err(io::Error::other)?;
    write(connection.get_mut(), &reply)
}

/// The first process's answer; none when it does not give one in time.
fn ask(meeting: &Path, folder: Option<&Path>, patience: Duration) -> Option<Reply> {
    let name = socket(meeting).ok()?;
    let ask = Ask { folder: folder.map(Path::to_owned) };
    let (answered, answer) = replies::channel();
    // on a thread, since a pipe's reads have no timeout on Windows
    let asking = move || -> io::Result<()> {
        let mut connection = BufReader::new(Stream::connect(name)?);
        write(connection.get_mut(), &ask)?;
        answered.send(read(&mut connection)?).map_err(io::Error::other)
    };
    thread::Builder::new().name("instance-ask".to_owned()).spawn(asking).ok()?;
    answer.recv_timeout(patience).ok()
}

/// Messages are JSON, one a line.
fn read<T: for<'a> Deserialize<'a>>(connection: &mut BufReader<Stream>) -> io::Result<T> {
    let mut line = String::new();
    connection.take(LONGEST).read_line(&mut line)?;
    Ok(serde_json::from_str(&line)?)
}

fn write(connection: &mut Stream, message: &impl Serialize) -> io::Result<()> {
    let mut line = serde_json::to_vec(message)?;
    line.push(b'\n');
    connection.write_all(&line)?;
    connection.flush()
}
