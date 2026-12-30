//! The settings: the window they are changed in, and the file they are kept in.

use std::path::{Path, PathBuf};

use delurio_desktop::{
    settings,
    theme::{Choice, choice},
};
use gpui_kit::{TestAppContext, accesskit::Action, px, size, test::TestWindowExt as _};

use crate::support::{Desk, main_key};

/// An app that keeps its settings in a file that says this, and the folder the file is in.
fn app(text: Option<&str>, cx: &mut TestAppContext) -> (tempfile::TempDir, PathBuf) {
    let dir = tempfile::tempdir().expect("a folder");
    let path = dir.path().join("desktop.toml");
    if let Some(text) = text {
        std::fs::write(&path, text).expect("a file in it");
    }
    cx.update(delurio_desktop::init);
    cx.update(|cx| settings::keep_in(path.clone(), cx));
    (dir, path)
}

fn read(path: &Path) -> String {
    std::fs::read_to_string(path).expect("the file is there")
}

async fn shop(dir: &tempfile::TempDir, cx: &mut TestAppContext) -> Desk {
    let shop = dir.path().join("shop");
    std::fs::create_dir_all(&shop).expect("a folder");
    Desk::open_folder(&shop, cx).await
}

/// The tree with the file's own path, which each run has another of, left out.
fn tree<V: 'static>(desk: &mut Desk<V>, path: &Path) -> String {
    // the tree writes a name as Rust writes a string, which doubles the `\\` of Windows
    let written = format!("{:?}", path.display().to_string());
    desk.tree().replace(written.trim_matches('"'), "desktop.toml")
}

#[gpui_kit::test]
async fn a_theme_is_chosen_by_keyboard_and_kept(cx: &mut TestAppContext) {
    let (dir, path) = app(None, cx);
    let mut desk = shop(&dir, cx).await;
    let mut window = Desk::settings(&mut desk, cx);
    insta::assert_snapshot!(tree(&mut window, &path));
    assert!(!path.exists(), "looking writes nothing");

    window.press("tab tab");
    assert_eq!(window.keyboard(), "RadioButton \"The system's theme\"");
    window.press("down down");
    assert_eq!(cx.update(|cx| choice(cx)), Choice::Dark, "{}", window.tree());
    assert_eq!(read(&path), "version = 1\ntheme = \"dark\"\n");

    // the menu says the same thing; a Mac draws it in its own bar, which no test can open
    #[cfg(not(target_os = "macos"))]
    {
        desk.press("f10 end left down");
        let menu = desk.tree_of("Menu");
        assert!(menu.lines().any(|line| line.contains("Dark theme") && line.contains("toggled=\"True\"")), "{menu}");
        desk.press("escape");
    }

    // the next run
    cx.update(|cx| settings::keep_in(path, cx));
    assert_eq!(cx.update(|cx| choice(cx)), Choice::Dark);
}

#[gpui_kit::test]
async fn there_is_one_window_and_escape_closes_it(cx: &mut TestAppContext) {
    let (dir, _) = app(None, cx);
    let mut desk = shop(&dir, cx).await;
    let mut window = Desk::settings(&mut desk, cx);
    let open = cx.windows().len();
    desk.press(&main_key(","));
    assert_eq!(cx.windows().len(), open);
    assert_eq!(cx.update(|cx| cx.active_window()), Some(window.window));

    window.cx.simulate_keystrokes("escape");
    cx.run_until_parked();
    assert_eq!(cx.windows(), [desk.window], "the folder's window stays, and the app with it");
    Desk::settings(&mut desk, cx);
}

#[gpui_kit::test]
async fn what_the_file_has_wrong_is_said_and_stays_in_it(cx: &mut TestAppContext) {
    let text = "version = 1\nlanguage = \"xx\"\ntheme = \"dark\" # mine\nfont = \"Iosevka\"\n";
    let (dir, path) = app(Some(text), cx);
    assert_eq!(cx.update(|cx| choice(cx)), Choice::Dark, "what can be used is");

    let mut desk = shop(&dir, cx).await;
    let said = "Status \"language in desktop.toml has a value this app can't use, so the default is used. Nothing was \
                changed in the file. desktop.toml has a setting this app doesn't know: font. Nothing was changed in \
                the file.\"";
    let first = tree(&mut desk, &path);
    assert!(first.contains(said), "{first}");
    assert_eq!(read(&path), text);

    let mut window = Desk::settings(&mut desk, cx);
    assert!(tree(&mut window, &path).contains(said));
    // the language that was broken is chosen
    window.click("theme-light");
    window.click("language-en");
    window.draw();
    assert_eq!(read(&path), text.replace("dark", "light").replace("xx", "en"));
    let now = tree(&mut window, &path);
    assert!(now.contains("doesn't know: font") && !now.contains("language in"), "{now}");
}

#[gpui_kit::test]
async fn a_file_that_is_no_toml_is_said_on_the_start_window_and_kept(cx: &mut TestAppContext) {
    let (dir, path) = app(Some("theme = \"dark\"\nlanguage ="), cx);
    let mut start = Desk::start(None, cx).await;
    let said = tree(&mut start, &path);
    assert!(said.contains("Status \"desktop.toml can't be read from line 2 on, so the defaults are used."), "{said}");

    let mut window = Desk::settings(&mut start, cx);
    window.click("theme-light");
    window.draw();
    assert_eq!(read(&path), "version = 1\ntheme = \"light\"\n");
    assert_eq!(read(&dir.path().join("desktop.toml.broken")), "theme = \"dark\"\nlanguage =");
    let said = tree(&mut window, &path);
    assert!(said.contains("so it was kept as desktop.toml.broken and a new one was written."), "{said}");
}

#[gpui_kit::test]
async fn a_change_that_cannot_be_written_holds_and_says_so(cx: &mut TestAppContext) {
    let (dir, path) = app(Some("version = 2\n"), cx);
    let mut desk = shop(&dir, cx).await;
    let mut window = Desk::settings(&mut desk, cx);
    window.click("theme-dark");
    window.draw();
    assert_eq!(cx.update(|cx| choice(cx)), Choice::Dark);
    assert_eq!(read(&path), "version = 2\n");
    let said = tree(&mut window, &path);
    assert!(said.contains("A later version of this app wrote desktop.toml"), "{said}");
}

#[gpui_kit::test]
async fn a_choice_out_of_sight_is_made_as_one_in_sight_is(cx: &mut TestAppContext) {
    let (dir, path) = app(None, cx);
    let mut desk = shop(&dir, cx).await;
    let mut window = Desk::settings(&mut desk, cx);
    window.cx.simulate_resize(size(px(480.), px(120.)));
    window.draw();
    let choice = window.cx.update(|window, _| window.find("downloads-off").bounds());
    assert!(choice.top() > px(120.), "it is out of sight: {choice:?}");
    let off = window.node("RadioButton", "Don't download them");
    window.ask(Action::Click, off);
    assert_eq!(read(&path), "version = 1\ndownloads = \"off\"\n");
}
