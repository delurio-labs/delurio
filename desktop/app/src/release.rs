//! The language server of a release a folder pins, when that is not this app's version: that release's own `delurio
//! lsp`, or that of the folder's own copy, in a process of its own (F(desktop.local.edit) `readingPin`). It is held to its memory, and its end, however it
//! comes, is told as the end of its news.

use std::{
    io::{self, BufReader, BufWriter},
    process::{Child, Command, Stdio},
    sync::mpsc::{Receiver, Sender, channel},
    thread,
    time::{Duration, Instant},
};

use delurio_check::child::{Release, hold_server};
use delurio_desktop_source::start_program;
use futures::channel::mpsc::UnboundedSender;
use lsp_server::Message;

/// What a server may reserve, in MB. On delurio's own graphs 0.28.0 reserves under 600; each check it starts is a
/// process of its own, held to its own memory.
const MEMORY_MB: u64 = 2048;

/// How long a server that was told to end may take to.
const END: Duration = Duration::from_secs(2);

/// Starts the server of a release. What it says goes to `tell`, which is closed when it ends. It ends
/// once the sender this gives is dropped.
///
/// # Errors
///
/// The system's error when it does not start.
pub(crate) fn serve(release: &Release, tell: UnboundedSender<Message>) -> io::Result<Sender<Message>> {
    let mut command = Command::new(&release.binary);
    command.args(&release.args).arg("lsp").stdin(Stdio::piped()).stdout(Stdio::piped());
    hold_server(&mut command, MEMORY_MB);
    let mut server = start_program(&mut command)?;
    let (stdin, stdout) = (server.stdin.take(), server.stdout.take());
    // whichever of the two ends first has the process end
    let (ending, ended) = channel::<()>();
    let started = thread::Builder::new().name("release-end".to_owned()).spawn(move || end(server, &ended));
    started?;

    let (sender, messages) = channel::<Message>();
    let (forward, asked) = channel::<Message>();
    let over = ending.clone();
    thread::Builder::new().name("release-ask".to_owned()).spawn(move || {
        // apart from the writing, which waits for as long as a server reads nothing
        for message in messages {
            if forward.send(message).is_err() {
                break;
            }
        }
        let _ = over.send(());
    })?;
    thread::Builder::new().name("release-write".to_owned()).spawn(move || {
        let Some(mut stdin) = stdin.map(BufWriter::new) else { return };
        // it reads the end of its input as its own
        while let Ok(message) = asked.recv()
            && message.write(&mut stdin).is_ok()
        {}
    })?;
    thread::Builder::new().name("release-read".to_owned()).spawn(move || {
        let mut stdout = stdout.map(BufReader::new);
        while let Some(Ok(Some(message))) = stdout.as_mut().map(Message::read) {
            if tell.unbounded_send(message).is_err() {
                break;
            }
        }
        let _ = ending.send(());
    })?;
    Ok(sender)
}

/// Waits until the server is to end, and sees that it does.
fn end(mut server: Child, ended: &Receiver<()>) {
    let _ = ended.recv();
    let latest = Instant::now() + END;
    while Instant::now() < latest {
        if !matches!(server.try_wait(), Ok(None)) {
            return;
        }
        thread::sleep(Duration::from_millis(20));
    }
    let _ = server.kill();
    let _ = server.wait();
}
