use std::io::Read as _;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use delurio_desktop::instance::{self, Instance};
use futures::{StreamExt as _, executor::block_on};

#[test]
fn exits_1_and_says_why_when_there_is_no_display() -> std::io::Result<()> {
    // an app this person has open must not be the one that answers
    let runtime = tempfile::tempdir()?;
    let mut app = Command::new(env!("CARGO_BIN_EXE_delurio-desktop"))
        .env_remove("WAYLAND_DISPLAY")
        .env_remove("WAYLAND_SOCKET")
        .env_remove("DISPLAY")
        .env("XDG_RUNTIME_DIR", runtime.path())
        .env("XDG_STATE_HOME", runtime.path())
        .stderr(Stdio::piped())
        .spawn()?;

    let deadline = Instant::now() + Duration::from_secs(60);
    let status = loop {
        if let Some(status) = app.try_wait()? {
            break status;
        }
        if Instant::now() > deadline {
            app.kill()?;
            app.wait()?;
            panic!("it still runs after a minute, with no window to close");
        }
        std::thread::sleep(Duration::from_millis(50));
    };

    let mut said = String::new();
    app.stderr.take().expect("stderr is piped").read_to_string(&mut said)?;
    assert_eq!(status.code(), Some(1), "{said}");
    assert!(said.contains("the window did not open: there is no display"), "{said}");
    Ok(())
}

/// The app this binary finds running is this test.
#[test]
fn a_second_start_hands_its_folder_to_the_app_that_runs() -> Result<(), Box<dyn std::error::Error>> {
    let dir = tempfile::tempdir()?;
    let shop = dir.path().join("shop");
    std::fs::create_dir(&shop)?;
    let Instance::First(mut requests) = instance::claim(&dir.path().join("delurio"), None)? else {
        panic!("nothing else runs in a folder of the test's own");
    };

    for (refusal, code) in [(None, 0), (Some("the window did not open"), 1)] {
        let app = Command::new(env!("CARGO_BIN_EXE_delurio-desktop"))
            .arg("shop")
            .current_dir(dir.path())
            .env("XDG_RUNTIME_DIR", dir.path())
            .stderr(Stdio::piped())
            .spawn()?;
        let request = block_on(requests.next()).ok_or("the app asks")?;
        assert_eq!(request.folder(), Some(&*shop), "absolute, since this app may run elsewhere");
        request.answer(refusal.map_or(Ok(()), |why| Err(why.to_owned())));

        let ended = app.wait_with_output()?;
        let said = String::from_utf8(ended.stderr)?;
        assert_eq!(ended.status.code(), Some(code), "{said}");
        assert!(said.contains(refusal.unwrap_or_default()), "{said}");
    }
    Ok(())
}

#[test]
fn what_cannot_start_says_why() -> Result<(), Box<dyn std::error::Error>> {
    let dir = tempfile::tempdir()?;
    for (arguments, why) in [
        // the start window would say that it is gone
        (vec!["gone"], "the window did not open: there is no display"),
        (vec!["--help"], "usage: delurio-desktop [folder]"),
        (vec![".", "."], "usage: delurio-desktop [folder]"),
    ] {
        let ended = Command::new(env!("CARGO_BIN_EXE_delurio-desktop"))
            .args(&arguments)
            .current_dir(dir.path())
            .env_remove("WAYLAND_DISPLAY")
            .env_remove("WAYLAND_SOCKET")
            .env_remove("DISPLAY")
            .env("XDG_RUNTIME_DIR", dir.path())
            .env("XDG_STATE_HOME", dir.path())
            .output()?;
        let said = String::from_utf8(ended.stderr)?;
        assert_eq!(ended.status.code(), Some(1), "{arguments:?}: {said}");
        assert!(said.contains(why), "{arguments:?}: {said}");
    }
    Ok(())
}
