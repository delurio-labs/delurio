//! A process killed in the middle of a save leaves the old file or the new one, never a part.

use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::thread::sleep;
use std::time::{Duration, Instant};
use std::{env, fs, io};

use delurio_desktop_source::Place;

type Outcome = Result<(), Box<dyn std::error::Error>>;

/// Names the folder to the process that saves in it.
const FOLDER: &str = "DELURIO_TEST_SAVES_IN";
const FLOW: &str = "flow.yaml";

/// One of the two texts the file has in turn: large, so that writing it takes a while. They differ at both ends.
fn text(which: char) -> String {
    let line = "id: ğüş 日本語\n";
    format!("{which}\n{}{which}\n", line.repeat((256 << 10) / line.len()))
}

/// Not a test but the process that is killed: it saves one text after the other for as long as it lives.
#[test]
#[ignore = "started by `a_save_cut_short_leaves_a_whole_file`"]
fn saves_until_it_is_killed() -> Outcome {
    let Some(folder) = env::var_os(FOLDER) else { return Ok(()) };
    let place = Place::of(Path::new(&folder))?;
    let (one, two) = (text('a'), text('b'));
    loop {
        let file = place.read(FLOW)?;
        place.save(FLOW, &file, if file.text() == one { &two } else { &one })?;
    }
}

/// Ends the process however the test ends.
struct Saver(Child);

impl Drop for Saver {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn being_written(folder: &Path) -> io::Result<Option<PathBuf>> {
    for entry in fs::read_dir(folder)? {
        let entry = entry?;
        if entry.file_name() != FLOW {
            return Ok(Some(entry.path()));
        }
    }
    Ok(None)
}

#[test]
fn a_save_cut_short_leaves_a_whole_file() -> Outcome {
    let dir = tempfile::tempdir()?;
    // as the file is on disk: with its own line endings
    let whole = ['a', 'b'].map(|which| text(which).replace('\n', "\r\n").into_bytes());
    fs::write(dir.path().join(FLOW), &whole[0])?;

    let until = Instant::now() + Duration::from_secs(180);
    let mut cut_short = 0;
    let mut round = 0;
    while cut_short < 8 {
        assert!(Instant::now() < until, "only {cut_short} of {round} saves were cut short in three minutes");
        let mut saver = Saver(
            Command::new(env::current_exe()?)
                .args(["--exact", "saves_until_it_is_killed", "--ignored"])
                .env(FOLDER, dir.path())
                .stdout(Stdio::null())
                .spawn()?,
        );
        while being_written(dir.path())?.is_none() {
            assert!(saver.0.try_wait()?.is_none(), "it ended by itself");
            assert!(Instant::now() < until, "it saves nothing in round {round}");
        }
        // at another moment of the save each time
        sleep(Duration::from_micros(400) * (round % 8));
        drop(saver);

        let left = fs::read(dir.path().join(FLOW))?;
        assert!(whole.contains(&left), "round {round}: {} bytes are neither text", left.len());
        if let Some(unfinished) = being_written(dir.path())? {
            cut_short += 1;
            fs::remove_file(unfinished)?;
        }
        round += 1;
    }
    Ok(())
}
