//! F2 and the window's one history: F(desktop.local.edit) `editing`, `UNDO`.

use delurio_core::check::VERSION;
use gpui_kit::TestAppContext;

use crate::support::{Desk, FILE_END, FILE_START, main_key};

const FLOW: &str = "öde/flow.yaml";
const UI: &str = "öde/ui.yaml";

const PAY: &str = "\
schema: delurio-graph/0
kind: flow
id: shop.pay
title: Öde 日本語 😀
initial: başla
states:
  başla: { title: \"日本語 😀\", on: { PAY: { target: paid } } } # 日本語 😀
  paid: { type: final, title: Ödendi }
";

const SCREENS: &str = "\
schema: delurio-graph/0
kind: ui
id: shop.pay.ui
flow: shop.pay
catalog: catalog/tr.json
nodes:
  title: { type: heading, name: { literal: \"ğşıİ 日本語 😀\" }, in: [paid, başla] }
";

async fn shop(cx: &mut TestAppContext) -> Desk {
    let pin = format!("delurio: {VERSION}\ngraphs: [.]\n");
    let files = [("delurio.yaml", &*pin), (FLOW, PAY), (UI, SCREENS), ("öde/catalog/tr.json", "{}\n")];
    let mut desk = Desk::judged(&files, cx).await;
    desk.open_path(FLOW).await;
    // into `başla` of the line that gives it
    desk.press("down down down down down down home right right right");
    desk
}

/// Asks for another name, and gives this one.
fn rename(desk: &mut Desk, name: &str) {
    desk.press("f2");
    desk.when(Desk::keyboard, |keyboard| keyboard.contains("New name"));
    desk.cx.simulate_input(name);
    desk.press("enter");
}

/// Every open file: its path and its text.
fn texts(desk: &mut Desk) -> Vec<(String, String)> {
    let view = desk.view.clone();
    desk.cx.update(|_, cx| {
        let files = view.read(cx).files().iter().map(|file| file.read(cx));
        files.map(|file| (file.path().to_string(), file.text(cx).to_string())).collect()
    })
}

fn both(name: &str) -> Vec<(String, String)> {
    let named = |path: &str, text: &str| (path.to_owned(), text.replace("başla", name));
    vec![named(FLOW, PAY), named(UI, SCREENS)]
}

#[gpui_kit::test]
#[cfg_attr(windows, ignore = "delurio-core reads no path with a drive letter yet")]
async fn f2_renames_in_every_file_and_one_undo_takes_it_back(cx: &mut TestAppContext) {
    let mut desk = shop(cx).await;
    rename(&mut desk, "asking");
    desk.when(texts, |texts| *texts == both("asking"));
    let said = "Status \"Renamed başla to asking in 2 files. Nothing is saved yet.\"";
    assert!(desk.tree().contains(said), "{}", desk.tree());
    // the person is where they were
    assert_eq!(desk.keyboard(), format!("MultilineTextInput \"{FLOW}\""));
    let edited = |path: &str| format!("{path}, changed, not saved");
    assert_eq!(desk.tabs(), [(edited(FLOW), true), (edited(UI), false)]);

    desk.press(&main_key("z"));
    assert_eq!(texts(&mut desk), both("başla"));
    assert_eq!(desk.tabs(), [(FLOW.to_owned(), true), (UI.to_owned(), false)]);
    assert!(desk.tree().contains("Status \"Undone: renaming başla to asking in 2 files.\""));

    desk.press(&main_key("shift-z"));
    assert_eq!(texts(&mut desk), both("asking"));
}

#[gpui_kit::test]
#[cfg_attr(windows, ignore = "delurio-core reads no path with a drive letter yet")]
async fn undo_goes_back_through_the_files_in_the_order_they_were_edited(cx: &mut TestAppContext) {
    let mut desk = shop(cx).await;
    desk.press(FILE_END);
    desk.press("a b");
    desk.press("up home right right right");
    // `paid`, on the line before the last
    rename(&mut desk, "odendi");
    let ui = |name: &str| SCREENS.replace("paid", name);
    let flow = |name: &str| format!("{}ab", PAY.replace("paid", name));
    let now = |flow: String, ui: String| vec![(FLOW.to_owned(), flow), (UI.to_owned(), ui)];
    desk.when(texts, |texts| *texts == now(flow("odendi"), ui("odendi")));
    desk.press("ctrl-tab");
    desk.press(FILE_END);
    desk.press("c");
    desk.press("ctrl-tab");
    assert_eq!(texts(&mut desk), now(flow("odendi"), format!("{}c", ui("odendi"))));

    // the last edit was in the other file, which comes to the front
    desk.press(&main_key("z"));
    assert_eq!(texts(&mut desk), now(flow("odendi"), ui("odendi")));
    assert_eq!(desk.keyboard(), format!("MultilineTextInput \"{UI}\""));
    desk.press(&main_key("z"));
    assert_eq!(texts(&mut desk), now(flow("paid"), ui("paid")));
    desk.press(&main_key("z"));
    assert_eq!(texts(&mut desk), now(PAY.to_owned(), ui("paid")));
    desk.press(&main_key("z"));
    assert_eq!(texts(&mut desk), now(PAY.to_owned(), ui("paid")), "nothing is left to undo");

    for _ in 0..3 {
        desk.press(&main_key("shift-z"));
    }
    assert_eq!(texts(&mut desk), now(flow("odendi"), format!("{}c", ui("odendi"))));
}

#[gpui_kit::test]
#[cfg_attr(windows, ignore = "delurio-core reads no path with a drive letter yet")]
async fn a_rename_is_undone_in_a_file_that_was_saved_and_closed(cx: &mut TestAppContext) {
    let mut desk = shop(cx).await;
    rename(&mut desk, "sor");
    desk.when(texts, |texts| *texts == both("sor"));
    desk.press(&main_key("s"));
    desk.when(Desk::tabs, |tabs| tabs.iter().all(|(name, _)| !name.contains("not saved")));
    desk.press("ctrl-tab");
    desk.press(&main_key("w"));
    assert_eq!(texts(&mut desk).len(), 1);

    desk.press(&main_key("z"));
    desk.when(texts, |texts| *texts == both("başla"));

    // one that another program wrote since is not written over, and then no file is
    desk.press(&main_key("shift-z"));
    desk.press(&main_key("s"));
    desk.when(Desk::tabs, |tabs| tabs.iter().all(|(name, _)| !name.contains("not saved")));
    desk.press("ctrl-tab");
    desk.press(&main_key("w"));
    std::fs::write(desk.path(UI), "a: 1\n").expect("the file can be written");
    desk.press(&main_key("z"));
    let said = format!("Status \"That can't be undone: {UI} changed since.\"");
    // the sentence starts with the file's own name, as it is written
    desk.when(Desk::tree, |tree| tree.to_lowercase().contains(&said.to_lowercase()));
    assert_eq!(texts(&mut desk), both("sor")[..1]);
}

#[gpui_kit::test]
#[cfg_attr(windows, ignore = "delurio-core reads no path with a drive letter yet")]
async fn a_name_that_cannot_be_given_is_refused_in_the_dialog(cx: &mut TestAppContext) {
    let mut desk = shop(cx).await;
    rename(&mut desk, "paid");
    let taken = format!("Alert \"Not renamed: the new name is given already: {FLOW}:8.\"");
    desk.when(Desk::tree, |tree| tree.contains(&taken));
    insta::assert_snapshot!(desk.tree_of("Dialog"));
    assert_eq!(texts(&mut desk), both("başla")[..1]);

    desk.press("escape");
    assert_eq!(desk.keyboard(), format!("MultilineTextInput \"{FLOW}\""));
    // on `schema`, which is no name of the graph
    desk.press(FILE_START);
    desk.press("f2");
    desk.when(Desk::tree, |tree| tree.contains("Status \"Nothing that can be renamed stands here.\""));
}

#[cfg(unix)]
#[gpui_kit::test]
async fn a_name_in_a_read_only_file_is_not_renamed_anywhere(cx: &mut TestAppContext) {
    use std::os::unix::fs::PermissionsExt as _;

    let mut desk = shop(cx).await;
    let ui = desk.path(UI);
    std::fs::set_permissions(&ui, std::fs::Permissions::from_mode(0o444)).expect("its mode can be set");
    desk.press("f2");
    let said = format!("Status \"Not renamed: a generated or read-only file names it: {UI}:7.\"");
    desk.when(Desk::tree, |tree| tree.contains(&said));
    assert_eq!(texts(&mut desk), both("başla")[..1]);
}

#[cfg(unix)]
#[gpui_kit::test]
async fn a_name_in_a_file_a_link_leads_to_from_outside_is_not_renamed_anywhere(cx: &mut TestAppContext) {
    let mut desk = shop(cx).await;
    let (ui, outside) = (desk.path(UI), tempfile::tempdir().expect("a folder"));
    let real = outside.path().join("ui.yaml");
    std::fs::rename(&ui, &real).expect("it can be moved");
    std::os::unix::fs::symlink(&real, &ui).expect("a link in its place");
    rename(&mut desk, "sor");
    desk.when(Desk::tree, |tree| tree.contains("Alert \"") && tree.contains("is read-only"));
    assert_eq!(texts(&mut desk), both("başla")[..1]);
    assert_eq!(std::fs::read_to_string(&real).expect("it is there"), SCREENS);
}
