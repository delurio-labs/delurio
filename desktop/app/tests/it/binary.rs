use std::io::Read as _;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

#[test]
fn exits_1_and_says_why_when_there_is_no_display() -> std::io::Result<()> {
    let mut app = Command::new(env!("CARGO_BIN_EXE_delurio-desktop"))
        .env_remove("WAYLAND_DISPLAY")
        .env_remove("WAYLAND_SOCKET")
        .env_remove("DISPLAY")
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
