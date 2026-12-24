//! One app, and one window a folder.

use std::{path::Path, thread, time::Duration, time::Instant};

use delurio_desktop::{
    folders,
    instance::{self, Instance, InstanceError},
};
use gpui_kit::TestAppContext;

use crate::support::Desk;

fn folder(parent: &Path, name: &str) -> std::path::PathBuf {
    let folder = parent.join(name);
    std::fs::create_dir(&folder).expect("a new folder");
    folder
}

#[gpui_kit::test]
async fn a_folder_opened_again_comes_to_the_front_in_its_own_window(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().expect("a folder");
    let (shop, notes) = (folder(dir.path(), "shop"), folder(dir.path(), "notes"));
    cx.update(delurio_desktop::init);

    let first = Desk::open_folder(&shop, cx).await;
    let other = Desk::open_folder(&notes, cx).await;
    assert_ne!(first.view, other.view);
    assert_eq!(cx.update(|cx| cx.active_window()), Some(other.window));

    // `open_folder` activates what it opens, so this asks the app alone
    let place = delurio_desktop_source::Place::of(&shop.join("../shop")).expect("the same folder");
    let (window, view) = cx.update(|cx| folders::open(place, cx)).await.expect("it is open");
    assert_eq!(view, first.view);
    assert_eq!(cx.update(|cx| cx.active_window()), Some(window));
    assert_eq!(cx.windows().len(), 2);
}

#[gpui_kit::test]
async fn a_folder_asked_for_twice_at_once_opens_once(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().expect("a folder");
    let place = delurio_desktop_source::Place::of(dir.path()).expect("the folder is there");
    cx.update(delurio_desktop::init);

    let (one, two) = cx.update(|cx| (folders::open(place.clone(), cx), folders::open(place, cx)));
    let (one, two) = (one.await.expect("it opens"), two.await.expect("it is open"));
    assert_eq!(one.1, two.1);
    assert_eq!(cx.windows().len(), 1);
}

#[gpui_kit::test]
async fn a_folder_closed_opens_again_in_a_new_window(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().expect("a folder");
    cx.update(delurio_desktop::init);
    let mut first = Desk::open_folder(dir.path(), cx).await;
    first.cx.simulate_keystrokes(&crate::support::main_key("shift-w"));
    assert!(!first.is_open());

    let again = Desk::open_folder(dir.path(), cx).await;
    assert_ne!(again.view, first.view);
    assert_eq!(cx.windows().len(), 1);
}

/// What another process gets, while this one's app runs.
fn ask(meeting: &Path, folder: &Path, cx: &mut TestAppContext) -> Result<Instance, InstanceError> {
    let (meeting, folder) = (meeting.to_owned(), folder.to_owned());
    let asking = thread::spawn(move || instance::claim(&meeting, Some(&folder)));
    let deadline = Instant::now() + Duration::from_secs(30);
    while !asking.is_finished() {
        assert!(Instant::now() < deadline, "it has no answer");
        cx.run_until_parked();
        thread::sleep(Duration::from_millis(5));
    }
    asking.join().expect("asking does not panic")
}

#[gpui_kit::test]
async fn a_folder_another_process_opens_comes_to_this_app(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let dir = tempfile::tempdir().expect("a folder");
    let (shop, notes) = (folder(dir.path(), "shop"), folder(dir.path(), "notes"));
    let meeting = dir.path().join("delurio");
    let Ok(Instance::First(requests)) = instance::claim(&meeting, None) else { panic!("it is the first one") };

    cx.update(delurio_desktop::init);
    let first = Desk::open_folder(&shop, cx).await;
    Desk::open_folder(&notes, cx).await;
    cx.update(|cx| folders::serve(requests, cx));

    std::assert_matches!(ask(&meeting, &shop, cx), Ok(Instance::Told));
    assert_eq!(cx.windows().len(), 2);
    assert_eq!(cx.update(|cx| cx.active_window()), Some(first.window));

    let new = folder(dir.path(), "new");
    std::assert_matches!(ask(&meeting, &new, cx), Ok(Instance::Told));
    assert_eq!(cx.windows().len(), 3);

    std::fs::remove_dir(&new).expect("it is empty");
    let gone = dir.path().join("gone");
    std::assert_matches!(ask(&meeting, &gone, cx), Err(InstanceError::Refused(why)) if why.contains("gone"));
    assert_eq!(cx.windows().len(), 4, "the start window says it too");
}

#[test]
#[cfg(unix)]
fn a_socket_a_killed_process_left_is_taken_over() {
    let dir = tempfile::tempdir().expect("a folder");
    // a socket file whose listener is gone, and no lock
    drop(std::os::unix::net::UnixListener::bind(dir.path().join("desktop.sock")).expect("a socket"));
    std::assert_matches!(instance::claim(dir.path(), None), Ok(Instance::First(_)));
}

#[test]
fn an_app_that_ends_leaves_its_place_to_the_one_that_waits() {
    let dir = tempfile::tempdir().expect("a folder");
    // what an app holds while it ends: the lock, with nothing listening
    let lock = std::fs::File::create(dir.path().join("desktop.lock")).expect("the lock's file");
    lock.lock().expect("nobody has it");

    let meeting = dir.path().to_owned();
    let waiting = thread::spawn(move || instance::claim(&meeting, None));
    drop(lock);
    std::assert_matches!(waiting.join().expect("it does not panic"), Ok(Instance::First(_)));
}
