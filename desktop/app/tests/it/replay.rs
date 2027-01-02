//! A flow is walked on this computer, by the pinned release, only after a yes to all that it does (F(desktop.replay.here)
//! `nothing-runs-before-a-yes`), and what it found is said in words, at the steps and beside them. A script stands for
//! the release (`release.sh`): what it does for each command is another one, beside it.

#![cfg(unix)]

use std::{fs, path::PathBuf};

use delurio_core::{check::VERSION, release};
use delurio_desktop::replay;
use delurio_desktop_source::NotFetched;
use gpui_kit::{TestAppContext, accesskit::Action};

use crate::{
    judges::{Cache, Releases},
    support::{Desk, main_key},
};

const FLOW: &str = "schema: delurio-graph/0
kind: flow
id: shop.pay
title: Pay for an order
initial: cart
states:
  cart: { title: Choose a card, by: human, on: { PAY: paying } }
  paying: { title: Take the payment, by: human, on: { DONE: paid, NO: refused } }
  paid: { title: Paid, type: final }
  refused: { title: Refused, type: final }
";
const BINDING: &str = "kind: binding
flow: shop.pay
apps: { web: 'http://localhost:5173' }
states:
  cart: { before: [{ run: [node, seed.mjs, --basket, '2'] }, { fill: { label: Password, value: '{env.SHOP_PASSWORD}' } }] }
";
const ID: &str = "0b9f8f0e-52b1-4b2c-9d3e-0a1b2c3d4e5f";
const PAGE: &str = "https://app.delur.io/w/shop/p/0b9f8f0e-52b1-4b2c-9d3e-0a1b2c3d4e5f/replays/1";
const FILE: &str = "graphs/pay/flow.yaml";
const BOUND: &str = "graphs/pay/binding.yaml";
const HERE: &str = "Replay on this computer";
const AGAIN: &str = "Replay again";
const CHANGE: &str = "Change the replay's settings…";
const DONT: &str = "Don't replay";

/// What the release does for `replay`: it writes the report of a walk whose second step differs.
const DIFFERS: &str = r#"mkdir -p .delurio/replay/shop.pay
cat > .delurio/replay/shop.pay/replay.json <<'END'
{"walks":[{"id":"main","title":"The main story","status":"mismatch","steps":[
  {"n":1,"state":"cart","title":"Choose a card","status":"pass"},
  {"n":2,"state":"paying","title":"Take the payment","status":"mismatch","checks":[
    {"node":"pay","expect":"a button named Pay","status":"not found","saw":"no button of that name"}]},
  {"n":3,"state":"paid","title":"Paid","status":"not reached"}]},
 {"id":"exit-1","title":"The card is refused","status":"not bound","detail":"no scenario reaches it","steps":[]}]}
END
echo "shop.pay: does not match"
echo PAGE
echo "the app does not match the graphs"
exit 1"#;

struct Shop {
    cache: Cache,
    desk: Desk,
}

impl Shop {
    /// A folder with the flow and its binding, the flow's graph in front, in an app that has the release it pins: none,
    /// so this app's own.
    async fn open(cx: &mut TestAppContext) -> Self {
        Self::with(&[VERSION], &[(FILE, FLOW), (BOUND, BINDING)], cx).await
    }

    async fn with(releases: &[&str], files: &[(&str, &str)], cx: &mut TestAppContext) -> Self {
        let cache = Cache::of(releases, cx);
        cx.update(|cx| replay::fits(true, cx));
        let cache_folder = cache.0.path().join("shop/.git");
        fs::create_dir_all(cache_folder).expect("a folder in it");
        let desk = cache.open(files, cx).await;
        let mut shop = Self { cache, desk };
        shop.does("replay", &DIFFERS.replace("PAGE", PAGE));
        shop.desk.open_path(FILE).await;
        shop.desk.press(&main_key("shift-g"));
        shop
    }

    fn release(&self) -> PathBuf {
        release::release_dir(self.cache.0.path().to_str().expect("a path in Unicode"), VERSION).into()
    }

    /// Has the release do this for a command.
    fn does(&self, command: &str, script: &str) {
        fs::create_dir_all(self.release()).expect("its folder");
        fs::write(self.release().join(format!("{command}.sh")), script).expect("a file in it");
    }

    /// The commands it was given, but those of the language server.
    fn asked(&self) -> Vec<String> {
        let asked = fs::read_to_string(self.release().join("asked")).unwrap_or_default();
        asked.lines().map(str::to_owned).collect()
    }

    fn write(&self, file: &str, text: &str) {
        fs::write(self.cache.0.path().join("shop").join(file), text).expect("a file in the folder");
    }

    #[track_caller]
    fn press(&mut self, button: &str) {
        self.sees(&format!("Button \"{button}\""));
        let button = self.desk.node("Button", button);
        self.desk.ask(Action::Click, button);
    }

    /// Waits until the tree has this.
    #[track_caller]
    fn sees(&mut self, words: &str) -> String {
        self.desk.when(Desk::tree, |tree| tree.contains(words))
    }

    /// Goes on with Tab until the keyboard is there.
    #[track_caller]
    fn tab_to(&mut self, place: &str) {
        for _ in 0..40 {
            if self.desk.keyboard().starts_with(place) {
                return;
            }
            self.desk.press("tab");
        }
        panic!("Tab never comes to {place}, it is at {}", self.desk.keyboard());
    }

    fn asks(&mut self) -> String {
        self.sees(DONT);
        self.desk.tree_of("Dialog")
    }

    /// Gives the project in the question on screen, and says yes.
    fn agree(&mut self, project: &str) {
        self.asks();
        let field = self.desk.node("TextInput", "Project on delurio");
        self.desk.ask(Action::Focus, field);
        self.desk.press(&main_key("a"));
        self.desk.cx.simulate_input(project);
        self.press("Agree and replay");
    }

    /// The panel once it says this.
    #[track_caller]
    fn told(&mut self, words: &str) -> String {
        self.sees(words);
        self.desk.tree_of("Region \"Replay")
    }

    async fn differed(cx: &mut TestAppContext) -> Self {
        let mut shop = Self::open(cx).await;
        shop.press(HERE);
        shop.agree(ID);
        shop.told("The app does not match the graph");
        shop
    }
}

fn arguments(more: &str) -> String {
    format!("replay shop.pay --here --project {ID}{more}")
}

#[gpui_kit::test]
async fn nothing_runs_before_a_yes_to_all_that_it_does(cx: &mut TestAppContext) {
    let mut shop = Shop::open(cx).await;
    shop.press(HERE);
    let asked = shop.asks();
    for whole in [
        "Replay Pay for an order on this computer?",
        "New: runs cd graphs/pay && node seed.mjs --basket 2",
        "New: the browser opens localhost:5173",
        "New: reads $SHOP_PASSWORD from this computer and gives it to the app",
        "No picture of your app is sent.",
    ] {
        assert!(asked.contains(whole), "{whole} is not in\n{asked}");
    }
    assert!(asked.contains(shop.cache.0.path().join("shop").to_str().expect("a path in Unicode")));
    assert_eq!(shop.desk.keyboard(), format!("Button \"{DONT}\""));

    // Enter does what the keyboard is on, and Escape the same
    shop.desk.press("enter");
    assert!(!shop.desk.tree().contains(DONT));
    shop.press(HERE);
    shop.asks();
    shop.desk.press("escape");
    let tree = shop.desk.tree();
    assert!(!tree.contains(DONT) && !tree.contains("Replay of"), "{tree}");
    assert_eq!(shop.asked(), Vec::<String>::new());
    // and nothing was kept of it
    shop.press(HERE);
    assert!(shop.asks().contains("New: runs"));
}

#[gpui_kit::test]
async fn the_release_walks_it_for_the_project_that_is_given(cx: &mut TestAppContext) {
    let mut shop = Shop::open(cx).await;
    shop.press(HERE);
    shop.agree("my shop");
    assert!(shop.sees("Alert \"That is not a project.").contains("Agree and replay"));
    assert!(shop.desk.keyboard().starts_with("TextInput"), "{}", shop.desk.keyboard());
    assert_eq!(shop.asked(), Vec::<String>::new());

    let start = shop.desk.node("TextInput", "Command that starts your app (optional)");
    shop.desk.ask(Action::Focus, start);
    shop.desk.cx.simulate_input("npm run dev");
    let pictures = shop.desk.node("CheckBox", "Also send pictures of the steps that differ");
    shop.desk.ask(Action::Click, pictures);
    shop.agree(&format!("https://app.delur.io/w/shop/p/{ID}/flows"));
    let told = shop.told("The app does not match the graph");
    assert!(told.contains("The report and the pictures of the steps that differ were sent to delurio."), "{told}");
    assert_eq!(shop.asked(), ["whoami", &arguments(" --start npm run dev --pictures")]);
}

#[gpui_kit::test]
async fn what_it_found_is_said_at_the_steps_and_beside_them(cx: &mut TestAppContext) {
    let mut shop = Shop::differed(cx).await;
    let told = shop.desk.tree_of("Region \"Replay");
    for words in [
        "Replay of Pay for an order",
        "Take the payment: expected pay: a button named Pay; the app showed no button of that name",
        "The card is refused: no scenario reaches it",
        "The report was sent to delurio, with no pictures.",
    ] {
        assert!(told.contains(words), "{words} is not in\n{told}");
    }
    let tree = shop.sees("Choose a card, start, human. Matched in the replay at");
    for words in ["Take the payment, human. Differed in the replay at", "Refused, final. Not reached in the replay at"]
    {
        assert!(tree.contains(words), "{words} is not in\n{tree}");
    }
    // the panel took no keyboard, and is a stop on the way round
    assert!(!told.contains("<- keyboard"));
    shop.desk.press("f6");
    let mut stops = 0;
    while shop.desk.keyboard() != "Heading \"Replay of Pay for an order\"" {
        stops += 1;
        assert!(stops < 9, "F6 never comes to the panel: {}", shop.desk.keyboard());
        shop.desk.press("f6");
    }

    shop.press("Take the payment: expected pay: a button named Pay; the app showed no button of that name");
    assert!(shop.sees("Complementary").contains("Take the payment"));
    let link = shop.desk.node("Link", "Open the report in delurio");
    shop.desk.ask(Action::Click, link);
    assert_eq!(shop.desk.cx.opened_url().as_deref(), Some(PAGE));
}

#[gpui_kit::test]
async fn the_keyboard_alone_has_it_replayed(cx: &mut TestAppContext) {
    let mut shop = Shop::open(cx).await;
    shop.sees(HERE);
    shop.tab_to(&format!("Button \"{HERE}\""));
    shop.desk.press("enter");
    shop.asks();
    shop.tab_to("TextInput \"Project on delurio\"");
    shop.desk.cx.simulate_input(ID);
    // in a field it says yes to nothing
    shop.desk.press("enter");
    assert!(shop.asks().contains("Agree and replay"));
    shop.tab_to("CheckBox \"Also send pictures of the steps that differ\"");
    shop.tab_to("Button \"Agree and replay\"");
    shop.desk.press("enter");
    shop.told("The app does not match the graph");
    while !shop.desk.keyboard().starts_with("Heading \"Replay of") {
        shop.desk.press("f6");
    }
    shop.tab_to("Button \"Take the payment: expected");
    shop.tab_to("Link \"Open the report in delurio\"");
    shop.tab_to("Button \"Close\"");
    shop.desk.press("enter");
    let tree = shop.desk.tree();
    assert!(!tree.contains("Replay of") && tree.contains("<- keyboard"), "{tree}");
}

#[gpui_kit::test]
async fn a_long_list_is_whole_and_read_by_the_arrows(cx: &mut TestAppContext) {
    let runs: Vec<_> = (0..40).map(|at| format!("{{ run: [node, seed.mjs, '{at}'] }}")).collect();
    let runs = runs.join(", ");
    let binding = format!("kind: binding\nflow: shop.pay\nstates:\n  cart: {{ before: [{runs}] }}\n");
    let mut shop = Shop::with(&[VERSION], &[(FILE, FLOW), (BOUND, &binding)], cx).await;
    shop.press(HERE);
    let asked = shop.asks();
    for at in 0..40 {
        assert!(asked.contains(&format!("node seed.mjs {at}\"")), "{asked}");
    }
    let first = |desk: &mut Desk| desk.heights_of("ListItem")[0].0;
    let before = first(&mut shop.desk);
    shop.tab_to("List \"What the replay does on this computer\"");
    shop.desk.press("down down");
    assert!(first(&mut shop.desk) < before);
}

#[gpui_kit::test]
async fn a_result_of_an_earlier_text_marks_no_step(cx: &mut TestAppContext) {
    const EARLIER: &str = "The flow has changed since.";
    let mut shop = Shop::differed(cx).await;
    shop.sees("Matched in the replay at");
    shop.desk.press(&main_key("shift-t"));
    shop.desk.cx.simulate_input("# ");
    shop.sees(EARLIER);
    shop.desk.press(&main_key("shift-g"));
    let tree = shop.sees("Save and replay on this computer");
    assert!(!tree.contains("Matched in the replay at"), "{tree}");
    shop.desk.press(&main_key("shift-t"));
    shop.desk.press(&main_key("z"));
    shop.desk.when(Desk::tree, |tree| !tree.contains(EARLIER));
    shop.desk.press(&main_key("shift-g"));
    shop.sees("Matched in the replay at");

    // the binding is as much of it, on disk
    shop.write(BOUND, &format!("{BINDING}# more\n"));
    shop.desk.come_back();
    shop.sees(EARLIER);
}

#[gpui_kit::test]
async fn only_what_is_new_asks_again(cx: &mut TestAppContext) {
    let mut shop = Shop::differed(cx).await;
    shop.press(AGAIN);
    let asked = shop.release().join("asked");
    let count = move |_: &mut Desk| fs::read_to_string(&asked).unwrap_or_default().lines().count();
    shop.desk.when(count, |count| *count == 4);
    shop.told("The app does not match the graph");
    let twice = ["whoami".to_owned(), arguments(""), "whoami".to_owned(), arguments("")];
    assert_eq!(shop.asked(), twice);

    // a pull brings another command
    shop.write(BOUND, &BINDING.replace("'2'", "'3'"));
    shop.press(AGAIN);
    let asked = shop.asks();
    assert!(asked.contains("New: runs cd graphs/pay && node seed.mjs --basket 3"), "{asked}");
    assert!(asked.contains("\"The browser opens localhost:5173\""), "{asked}");
    shop.desk.press("escape");
    assert_eq!(shop.asked(), twice);
    // the panel that had the keyboard is gone
    assert!(!shop.desk.keyboard().starts_with("nothing"), "{}", shop.desk.keyboard());
}

#[gpui_kit::test]
async fn a_command_that_comes_while_it_gets_ready_asks_too(cx: &mut TestAppContext) {
    let mut shop = Shop::open(cx).await;
    // the last moment before the walk
    let other = BINDING.replace("'2'", "'3'");
    shop.does("whoami", &format!("cat > {BOUND} <<'END'\n{other}END\n"));
    shop.press(HERE);
    shop.agree(ID);
    shop.sees("New: runs cd graphs/pay && node seed.mjs --basket 3");
    assert_eq!(shop.asked(), ["whoami"]);
}

#[gpui_kit::test]
async fn edits_are_saved_before_what_it_does_is_read(cx: &mut TestAppContext) {
    let mut shop = Shop::open(cx).await;
    shop.desk.open_path(BOUND).await;
    shop.desk.press(&main_key("shift-t"));
    shop.desk.press("down down down down");
    shop.desk.cx.simulate_input("  paying: { before: [{ run: [./late] }] }\n");
    shop.desk.open_path(FILE).await;
    shop.desk.press(&main_key("shift-g"));
    shop.press("Save and replay on this computer");
    assert!(shop.asks().contains("New: runs cd graphs/pay && ./late"));
    let on_disk = fs::read_to_string(shop.cache.0.path().join("shop").join(BOUND)).expect("it is there");
    assert!(on_disk.contains("./late"));
}

#[gpui_kit::test]
async fn nobody_signed_in_signs_in_from_the_panel(cx: &mut TestAppContext) {
    let mut shop = Shop::open(cx).await;
    let nobody = "echo 'delurio whoami: nobody is signed in: run delurio login' >&2; exit 1";
    shop.does("whoami", nobody);
    shop.does("login", "exit 1");
    shop.press(HERE);
    shop.agree(ID);
    shop.told("A replay needs a delurio account.");
    shop.press("Sign in");
    shop.told("Alert \"You are not signed in yet");
    shop.does("login", "exit 0");
    shop.press("Sign in");
    shop.told("The app does not match the graph");
    assert_eq!(shop.asked(), ["whoami", "login", "login", &arguments("")]);
}

#[gpui_kit::test]
async fn one_that_runs_is_stopped_and_takes_down_what_it_started(cx: &mut TestAppContext) {
    let mut shop = Shop::open(cx).await;
    shop.does(
        "replay",
        "trap 'echo down >> \"$here/asked\"; exit 130' TERM\ntouch \"$here/up\"\nwhile :; do sleep 0.01; done",
    );
    shop.press(HERE);
    shop.agree(ID);
    shop.told("Walking the flow on this computer");
    let up = shop.release().join("up");
    shop.desk.when(|_| up.exists(), |is_up| *is_up);
    shop.press("Stop");
    shop.told("The replay was stopped. There is no result.");
    assert_eq!(shop.asked().last().map(String::as_str), Some("down"));
}

#[gpui_kit::test]
async fn a_window_that_closes_stops_it_first(cx: &mut TestAppContext) {
    let mut shop = Shop::open(cx).await;
    shop.does(
        "replay",
        "trap 'echo down >> \"$here/asked\"; exit 130' TERM\ntouch \"$here/up\"\nwhile :; do sleep 0.01; done",
    );
    shop.press(HERE);
    shop.agree(ID);
    let up = shop.release().join("up");
    shop.desk.when(|_| up.exists(), |is_up| *is_up);
    assert!(!shop.desk.cx.simulate_close(), "it stays until the replay has stopped");
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
    while shop.desk.is_open() {
        assert!(std::time::Instant::now() < deadline, "it never closes");
        shop.desk.cx.run_until_parked();
        std::thread::yield_now();
    }
    assert_eq!(shop.asked().last().map(String::as_str), Some("down"));
}

#[gpui_kit::test]
async fn what_is_typed_while_a_closing_window_waits_is_asked_about(cx: &mut TestAppContext) {
    let mut shop = Shop::open(cx).await;
    shop.does(
        "replay",
        "trap 'while [ ! -e \"$here/go\" ]; do sleep 0.01; done; exit 130' TERM\ntouch \"$here/up\"\nwhile :; do sleep 0.01; done",
    );
    shop.press(HERE);
    shop.agree(ID);
    let up = shop.release().join("up");
    shop.desk.when(|_| up.exists(), |is_up| *is_up);
    assert!(!shop.desk.cx.simulate_close(), "it stays until the replay has stopped");
    shop.desk.press(&main_key("shift-t"));
    shop.desk.cx.simulate_input("# ");
    fs::write(shop.release().join("go"), "").expect("a file in it");
    shop.sees("Dialog \"");
    assert!(shop.desk.is_open());
}

#[gpui_kit::test]
async fn what_a_replay_does_looked_at_again_leaves_its_result_an_earlier_one(cx: &mut TestAppContext) {
    let mut shop = Shop::differed(cx).await;
    shop.write(BOUND, &BINDING.replace("'2'", "'3'"));
    shop.press(CHANGE);
    shop.asks();
    shop.desk.press("escape");
    shop.desk.come_back();
    shop.sees("The flow has changed since.");
}

#[gpui_kit::test]
async fn one_replay_runs_at_a_time(cx: &mut TestAppContext) {
    let mut shop = Shop::differed(cx).await;
    let other = shop.cache.0.path().join("other");
    for (file, text) in [(FILE, FLOW), (BOUND, BINDING)] {
        fs::create_dir_all(other.join("graphs/pay")).expect("a folder in it");
        fs::write(other.join(file), text).expect("a file in it");
    }
    let desk = Desk::open_folder(&other, cx).await;
    let first = std::mem::replace(&mut shop.desk, desk);
    shop.desk.open_path(FILE).await;
    shop.desk.press(&main_key("shift-g"));
    shop.does("replay", "touch \"$here/up\"\nwhile [ ! -e \"$here/go\" ]; do sleep 0.01; done; exit 2");
    shop.press(HERE);
    shop.agree(ID);
    let up = shop.release().join("up");
    shop.desk.when(|_| up.exists(), |is_up| *is_up);
    let asked = shop.asked();

    let second = std::mem::replace(&mut shop.desk, first);
    shop.press(AGAIN);
    shop.desk.cx.run_until_parked();
    shop.told("The app does not match the graph");
    assert_eq!(shop.asked(), asked, "nothing more is started");

    shop.desk = second;
    fs::write(shop.release().join("go"), "").expect("a file in it");
    shop.sees("Button \"Replay again\"");
}

#[gpui_kit::test]
async fn why_it_cannot_run_is_told_apart(cx: &mut TestAppContext) {
    let mut shop = Shop::open(cx).await;
    shop.does("replay", "echo 'delurio replay: you may not replay in this project: ask an owner' >&2; exit 2");
    shop.press(HERE);
    shop.agree(ID);
    assert!(shop.told("You may not replay in this project.").contains("Change the replay's settings…"));
    shop.does("replay", "echo 'delurio replay: a binding did not work' >&2; exit 2");
    shop.press(AGAIN);
    shop.told("The replay could not run: a binding did not work");
    shop.does("whoami", "echo 'delurio whoami: no answer' >&2; exit 1");
    shop.press(AGAIN);
    shop.told("delurio could not be reached.");

    // the settings of the one that is there, and back to it
    shop.press("Change the replay's settings…");
    assert!(shop.asks().contains("\"Runs cd graphs/pay && node seed.mjs --basket 2\""));
    shop.desk.press("escape");
    shop.told("delurio could not be reached.");

    fs::remove_file(shop.cache.0.path().join("shop").join(BOUND)).expect("it is there");
    shop.press(AGAIN);
    let told = shop.told("This flow has no binding");
    assert!(!told.contains("Change the replay's settings…"), "{told}");
    shop.desk.cx.update(|_, cx| replay::fits(false, cx));
    shop.press(AGAIN);
    shop.told("Replays run on Linux computers");
    shop.press("Close");
    assert!(!shop.desk.tree().contains("Replay of"));
}

#[gpui_kit::test]
async fn only_the_pinned_release_walks_it(cx: &mut TestAppContext) {
    let files = [("delurio.yaml", "delurio: 0.31.0\n"), (FILE, FLOW), (BOUND, BINDING)];
    let mut shop = Shop::with(&[], &files, cx).await;
    let releases = Releases::serve(&shop.cache, &mut shop.desk.cx);
    shop.write("delurio.yaml", &format!("delurio: {VERSION}\n"));
    shop.desk.come_back();
    shop.press(HERE);
    shop.agree(ID);
    shop.told(&format!("This replay needs delurio {VERSION}, which cannot be had."));
    releases.give(VERSION, Err(NotFetched::NotAttested));
    shop.press(AGAIN);
    shop.told(&format!("This replay needs delurio {VERSION}, which cannot be had."));
    assert_eq!(shop.asked(), Vec::<String>::new());
    releases.give(VERSION, Ok(()));
    shop.press(AGAIN);
    shop.told("The app does not match the graph");

    shop.write("delurio.yaml", "delurio: 0.31.0\n");
    shop.press(AGAIN);
    shop.told("This folder pins delurio 0.31.0, which cannot replay here. Pin 0.32.0 or later.");
}

#[gpui_kit::test]
async fn a_yes_is_kept_outside_the_folder_and_taken_back_in_the_settings(cx: &mut TestAppContext) {
    let mut shop = Shop::open(cx).await;
    let kept = shop.cache.0.path().join("state/replays.json");
    shop.desk.cx.update(|_, cx| replay::keep_in(kept.clone(), cx));
    shop.press(HERE);
    shop.agree(ID);
    shop.told("The app does not match the graph");
    assert!(fs::read_to_string(&kept).expect("it is kept").contains(ID));
    // the app starts again
    shop.desk.cx.update(|_, cx| replay::keep_in(kept.clone(), cx));

    let mut settings = Desk::settings(&mut shop.desk, cx);
    // as it is kept: every link followed
    let folder = fs::canonicalize(shop.cache.0.path().join("shop")).expect("it is there");
    let button = format!("Ask again before replays in {}", folder.display());
    let button = settings.node("Button", &button);
    settings.ask(Action::Click, button);
    assert!(settings.tree().contains("You have agreed to no folder's replays."));
    assert!(!fs::read_to_string(&kept).expect("it is there").contains(ID));
    shop.press(AGAIN);
    assert!(shop.asks().contains("New: runs"));
}
