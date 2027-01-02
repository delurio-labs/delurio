//! What is one for the whole process, in a process of its own: the language, the log and the panics' files. One test
//! each, since the tests of a program run at once.

#[path = "../it/support.rs"]
#[expect(dead_code, reason = "the other tests use the rest of it")]
mod support;

use std::{collections::BTreeMap, panic, time::Duration};

use delurio_desktop::{agents, crash, diagnostics, logs, settings};
use delurio_record::{Checkout, How, Kind, NewAct, Record, Touch, Who};
use gpui_kit::{TestAppContext, accesskit::Action};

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
    // an agent at work, told in the app's words and its own
    let record = Record::in_folder(dir.path().join("record"));
    let who = Who { agent: "Codex".to_owned(), session: "a".to_owned(), ..Who::default() };
    let (kind, checkout) = (Kind::ChangesCode, Checkout::of(&shop));
    let act = NewAct { who, kind, checkout, places: Vec::new(), touches: Vec::new(), citations: Vec::new() };
    record.act(act.clone()).expect("it is kept");
    let shown = record.clone();
    cx.update(|cx| agents::read_from(shown, cx));
    desk.press(&support::main_key("shift-a"));
    let tree = desk.tree();
    let codex = "ListBoxOption \"Codex: İşinin ne olduğunu söylemedi. Bir dakikadan kısa süredir kod değiştiriyor, shop içinde. \
                 Bir eylemi delilsiz\"";
    assert!(tree.contains(codex), "{tree}");
    assert_turkish(&tree, &english);
    assert!(tree.contains("Bu ajanın işinin hangi grafla ilgili olduğu bilinmiyor."), "{tree}");
    let touch = Touch { flow: "shop.pay".to_owned(), step: Some("asked".to_owned()), how: How::Citation };
    record.act(NewAct { touches: vec![touch], ..act }).expect("it is kept");
    desk.cx.executor().advance_clock(Duration::from_secs(1));
    desk.draw();
    let step = desk.node("Button", "asked. Codex kodunu değiştiriyor");
    desk.ask(Action::Click, step);
    let tree = desk.tree();
    assert!(tree.contains("shop.pay artık depoda yok; bu yüzden çizilemiyor."), "{tree}");
    assert!(tree.contains("List \"Bu adımla ilgili yaptıkları\""), "{tree}");
    assert_turkish(&tree, &english);
    let act = tree.lines().find_map(|line| line.trim().strip_prefix("Button \"Eylemi aç: ")?.split('"').next());
    let act = desk.node("Button", &format!("Eylemi aç: {}", act.expect("the step has one")));
    desk.ask(Action::Click, act);
    let tree = desk.when(Desk::tree, |tree| tree.contains("Kod değiştirdi. Delil yok"));
    assert!(tree.contains("Heading \"Depoda\"") && tree.contains("Button \"asked adımını grafta göster\""), "{tree}");
    assert_turkish(&tree, &english);
    desk.press(&support::main_key("shift-l"));
    let tree = desk.when(Desk::tree, |tree| tree.contains("Codex kodunu değiştiriyor") || tree.contains("graf yok"));
    assert_turkish(&tree, &english);
    desk.press(&support::main_key("shift-a"));
    window.click("language-en");
    desk.draw();
    assert!(desk.tree().contains("Changing code for less than a minute, in shop."), "{}", desk.tree());
    window.click("language-tr");
    desk.draw();
    desk.press(&support::main_key("1"));
    desk.open_file("flow.yaml");
    desk.press("x f2");
    assert_turkish(&desk.tree(), &english);
    #[cfg(not(target_os = "macos"))]
    {
        desk.press("f10 down");
        for menu in ["Dosya", "Düzen", "Görünüm", "Yardım"] {
            let tree = desk.tree();
            assert!(tree.contains(&format!("MenuItem \"{menu}\"")), "{tree}");
            assert_turkish(&tree, &english);
            desk.press("right");
        }
        desk.press("escape");
    }
    // the search box is gpui-kit's own, and so are its words
    desk.press(&support::main_key("f"));
    let found = desk.node("Button", "Değiştirmeyi göster");
    desk.ask(Action::Click, found);
    let tree = desk.tree();
    let kit = ["Find", "Replace with", "Match Case", "Whole Word", "Show Replace", "Previous Match", "Next Match"];
    let kit = kit.into_iter().chain(["Close", "Replace", "Replace All"]).map(str::to_owned);
    assert_turkish(&tree, &english.iter().cloned().chain(kit).collect::<Vec<_>>());
    for name in ["Bul", "Yerine", "Tam sözcük", "Önceki eşleşme", "Sonraki eşleşme", "Kapat", "Tümünü değiştir"]
    {
        assert!(tree.contains(&format!("\"{name}\"")), "no {name} in\n{tree}");
    }
    let unnamed = |line: &&str| line.trim_start().strip_prefix("Button").is_some_and(|rest| !rest.starts_with(" \""));
    assert_eq!(tree.lines().find(unnamed), None, "a button with no name in\n{tree}");
    desk.press("escape");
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

#[test]
fn a_crash_and_the_log_are_written_and_hold_nothing_private() {
    // put together here, so that none stands in the code as a whole
    let token = format!("ghp_{}", "a1B2".repeat(9));
    let (content, home) = ("say: buy the ring", "/home/ayse/shop/graphs");
    let dir = tempfile::tempdir().expect("a folder");
    logs::keep_in(dir.path().join("log")).expect("the log is kept");
    crash::keep_in(dir.path().join("crashes"));

    log::warn!(target: "delurio_desktop", "read {home}/a.yaml with {token}: found `{content}`");
    let crashed = std::thread::Builder::new().name("crashing".to_owned()).spawn({
        let token = token.clone();
        move || {
            let text = format!("ş {content}");
            // Rust's own words quote the text
            let cut = panic::catch_unwind(|| text[..1].len());
            assert!(cut.is_err());
            panic!("no {home}/b.yaml for {token}");
        }
    });
    assert!(crashed.expect("a thread").join().is_err());

    let files = std::fs::read_dir(dir.path().join("crashes")).expect("the folder is there");
    let files: Vec<_> =
        files.map(|file| std::fs::read_to_string(file.expect("listed").path()).expect("it can be read")).collect();
    let of_this: Vec<_> = files.iter().filter(|text| text.contains("thread: crashing")).collect();
    assert_eq!(of_this.len(), 2, "{files:#?}");
    let copied = diagnostics::text();
    let log = std::fs::read_to_string(dir.path().join("log/desktop.log")).expect("the log is there");
    for text in of_this.into_iter().chain([&copied]) {
        for version in ["delurio-desktop ", "delurio-core ", "GPUI ", "gpui-kit "] {
            assert!(text.contains(version), "no {version} in {text}");
        }
    }
    for text in files.iter().chain([&copied, &log]) {
        for private in [&token, content, "ayse"] {
            assert!(!text.contains(private), "{private} in {text}");
        }
        if let Some(home) = std::env::home_dir().filter(|home| home.parent().is_some()) {
            assert!(!text.contains(&*home.to_string_lossy()), "the home folder in {text}");
        }
    }
    assert!(copied.contains("WARN delurio_desktop: read ~/shop/graphs/a.yaml with <secret>: found \"…\""), "{copied}");
    assert!(copied.contains("ERROR delurio_desktop: panicked at "), "{copied}");
}
