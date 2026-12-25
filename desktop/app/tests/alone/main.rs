//! What is one for the whole process, in a process of its own: the language.

#[path = "../it/support.rs"]
#[expect(dead_code, reason = "the other tests use the rest of it")]
mod support;

use std::collections::BTreeMap;

use delurio_desktop::settings;
use gpui_kit::TestAppContext;

use support::Desk;

/// The words of the English catalog that Turkish has others for, but those with a value in them.
fn english() -> Vec<String> {
    let read = |text: &str| -> BTreeMap<String, String> { serde_json::from_str(text).expect("a catalog") };
    let (english, turkish) = (read(include_str!("../../catalog/en.json")), read(include_str!("../../catalog/tr.json")));
    english
        .into_iter()
        .filter(|(key, text)| turkish[key] != *text && !text.contains('{'))
        .map(|(_, text)| text)
        .collect()
}

/// Every name, value and description in the tree.
fn words(tree: &str) -> Vec<&str> {
    tree.split('"').skip(1).step_by(2).collect()
}

fn assert_turkish(tree: &str, english: &[String]) {
    let left: Vec<_> = words(tree).into_iter().filter(|word| english.iter().any(|text| text == word)).collect();
    assert!(left.is_empty(), "{left:?} in\n{tree}");
}

#[gpui_kit::test]
async fn the_app_is_read_in_turkish_from_the_moment_it_is_chosen(cx: &mut TestAppContext) {
    let english = english();
    let dir = tempfile::tempdir().expect("a folder");
    let path = dir.path().join("desktop.toml");
    cx.update(delurio_desktop::init);
    cx.update(|cx| settings::keep_in(path.clone(), cx));

    let mut start = Desk::start(None, cx).await;
    assert!(start.tree().contains("Heading \"Open a folder\""));
    let mut window = Desk::settings(&mut start, cx);
    window.click("language-tr");
    window.draw();
    assert!(window.tree().contains("Heading \"Ayarlar\""), "{}", window.tree());
    assert_turkish(&window.tree(), &english);
    start.draw();
    assert!(start.tree().contains("Heading \"Bir klasör açın\""), "{}", start.tree());
    assert_turkish(&start.tree(), &english);

    let shop = dir.path().join("shop");
    std::fs::create_dir(&shop).expect("a folder in it");
    let mut desk = Desk::open_folder(&shop, cx).await;
    assert_turkish(&desk.tree(), &english);
    desk.open_file("flow.yaml");
    desk.press("x f2");
    assert_turkish(&desk.tree(), &english);
    #[cfg(not(target_os = "macos"))]
    {
        desk.press("f10 down");
        for menu in ["Dosya", "Düzen", "Görünüm"] {
            let tree = desk.tree();
            assert!(tree.contains(&format!("MenuItem \"{menu}\"")), "{tree}");
            assert_turkish(&tree, &english);
            desk.press("right");
        }
        desk.press("escape");
    }
    // the question before edits are lost
    desk.press(&support::main_key("w"));
    assert!(desk.tree().contains("Kapatmadan önce değişiklikler kaydedilsin mi?"), "{}", desk.tree());
    assert_turkish(&desk.tree(), &english);
    desk.press("escape");

    // and back, with the window open
    window.click("language-en");
    window.draw();
    desk.draw();
    let tree = desk.tree();
    assert!(tree.contains("Region \"Problems\"") && tree.contains("\"This folder isn't checked.\""), "{tree}");
    assert_eq!(std::fs::read_to_string(path).expect("it was written"), "version = 1\nlanguage = \"en\"\n");
}
