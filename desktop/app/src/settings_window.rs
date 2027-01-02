//! N:desktop/settings: a small window with the settings, each applied as it is chosen.

use std::{collections::BTreeSet, path::Path, rc::Rc};

use delurio_desktop_source::{Downloads, Language, Origin, Settings, Theme};
use gpui_kit::{
    AnyWindowHandle, App, AppContext as _, Context, FocusHandle, FontWeight, Global, InteractiveElement, Interactivity,
    IntoElement, KeyBinding, ParentElement as _, Render, Role, SharedString, StatefulInteractiveElement, Styled as _,
    Subscription, Window, accesskit,
    base::TestSupportExt as _,
    component::{
        ActiveTheme as _,
        button::Button,
        live_region::LiveRegion,
        radio::{Radio, RadioGroup},
    },
    div, px, size,
};

use crate::{
    commands::{self, CloseWindow},
    replay,
    settings::{self, Known},
    start::shown,
    theme, tongue, window,
    words::words,
};

const CONTEXT: &str = "DelurioSettings";

/// The settings' window, while there is one.
#[derive(Default)]
struct Shown(Option<AnyWindowHandle>);

impl Global for Shown {}

/// The window's content.
pub struct SettingsView {
    title: FocusHandle,
    _settings: Subscription,
    _system_theme: Subscription,
}

pub(crate) fn init(cx: &mut App) {
    cx.set_global(Shown::default());
    cx.bind_keys([KeyBinding::new("escape", CloseWindow, Some(CONTEXT))]);
}

/// Opens the window, or brings it to the front.
pub(crate) fn show(cx: &mut App) {
    // the window the command came from is busy until later
    cx.defer(|cx| {
        if let Some(window) = cx.global::<Shown>().0
            && window.update(cx, |_, window, _| window.activate_window()).is_ok()
        {
            return;
        }
        let opened = window::open_window(words!("Nav.settings"), size(px(520.), px(560.)), cx, |window, cx| {
            cx.new(|cx| SettingsView::new(window, cx))
        });
        cx.spawn(async move |cx| match opened.await {
            Ok((window, _)) => cx.update(|cx| cx.set_global(Shown(Some(window)))),
            Err(error) => log::error!("the settings' window did not open: {error:#}"),
        })
        .detach();
    });
}

impl SettingsView {
    fn new(window: &mut Window, cx: &mut Context<'_, Self>) -> Self {
        let title = cx.focus_handle();
        title.focus(window, cx);
        Self {
            title,
            _settings: cx.observe_global_in::<Known>(window, |_, window, cx| {
                window.set_window_title(&words!("Nav.settings"));
                cx.notify();
            }),
            _system_theme: cx.observe_window_appearance(window, |_, window, cx| theme::follow_system(window, cx)),
        }
    }
}

/// One setting: its name, and its choices, the one in use marked.
fn setting<T: Copy + PartialEq + 'static, const N: usize>(
    id: &'static str,
    name: SharedString,
    now: T,
    choices: [(&'static str, SharedString, T); N],
    set: fn(&mut Settings, T),
) -> impl IntoElement {
    let values = choices.each_ref().map(|(_, _, value)| *value);
    let radios = choices.map(|(id, label, _)| Radio::new(id).label(label));
    div()
        .id(id)
        .role(Role::Group)
        .aria_label(name.clone())
        .test_support()
        .flex()
        .flex_col()
        .gap_3()
        .child(div().font_weight(FontWeight::MEDIUM).child(name))
        .child(
            RadioGroup::vertical(SharedString::from(format!("{id}-choices")))
                .children(radios)
                .selected_index(values.iter().position(|value| *value == now))
                .on_change(move |chosen, _, cx| {
                    if let Some(value) = values.get(*chosen) {
                        settings::change(|settings| set(settings, *value), cx);
                    }
                }),
        )
}

/// Whether other versions of delurio are downloaded, and where from.
fn downloads(now: &Settings, cx: &App) -> impl IntoElement + use<> {
    let choices = [
        ("downloads-on", words!("Settings.downloadsOn"), Downloads::On),
        ("downloads-off", words!("Settings.downloadsOff"), Downloads::Off),
    ];
    let from = match &now.releases {
        Origin::GitHub => "github.com".to_owned(),
        Origin::Web(address) => address.clone(),
        Origin::Folder(folder) => shown(folder),
    };
    let about = words!("Settings.downloadsAbout", from = from);
    let name = words!("Settings.downloads");
    let choice = setting("downloads", name, now.downloads, choices, |settings, downloads| {
        settings.downloads = downloads;
    });
    let drawn = div().id("downloads-about").role(Role::Label).aria_value(about.clone()).test_support();
    let drawn = drawn.text_sm().text_color(cx.theme().muted_foreground).child(about);
    div().flex().flex_col().gap_3().child(choice).child(drawn)
}

/// A button that can be given an accessibility action, which gpui-kit's own cannot.
pub(crate) struct Reached(pub(crate) Button);

impl InteractiveElement for Reached {
    fn interactivity(&mut self) -> &mut Interactivity {
        self.0.interactivity()
    }
}

impl StatefulInteractiveElement for Reached {}

/// A list of folders, each with a button that takes back what the person said of it.
struct Folders {
    id: &'static str,
    name: SharedString,
    about: SharedString,
    paths: Vec<String>,
    /// What each button says, and is called for its folder.
    stop: SharedString,
    stop_of: fn(&str) -> SharedString,
    take_back: fn(&str, &mut App),
}

impl Folders {
    /// The folders whose own copy of delurio may run.
    fn trusted(folders: &BTreeSet<String>) -> Self {
        Self {
            id: "trusted",
            name: words!("Settings.trusted"),
            about: if folders.is_empty() { words!("Settings.trustedNone") } else { words!("Settings.trustedAbout") },
            paths: folders.iter().cloned().collect(),
            stop: words!("Settings.stopTrusting"),
            stop_of: |folder| words!("Settings.stopTrustingOf", folder = folder),
            take_back: |folder, cx| settings::change(|settings| _ = settings.trusted.remove(folder), cx),
        }
    }

    /// The folders whose replays were agreed to.
    fn replays(cx: &App) -> Self {
        let folders = replay::folders(cx);
        Self {
            id: "replays",
            name: words!("Settings.replays"),
            about: if folders.is_empty() { words!("Settings.replaysNone") } else { words!("Settings.replaysAbout") },
            paths: folders,
            stop: words!("Settings.replaysStop"),
            stop_of: |folder| words!("Settings.replaysStopOf", folder = folder),
            take_back: replay::take_back,
        }
    }

    fn drawn(self, title: &FocusHandle, cx: &App) -> impl IntoElement + use<> {
        let Self { id, name, about, paths, stop, stop_of, take_back } = self;
        let muted = cx.theme().muted_foreground;
        let rows = paths.into_iter().enumerate().map(|(at, folder)| {
            let (path, title) = (shown(Path::new(&folder)), title.clone());
            let press = Rc::new(move |window: &mut Window, cx: &mut App| {
                take_back(&folder, cx);
                // the button is gone
                title.focus(window, cx);
                window.refresh();
            });
            let again = Rc::clone(&press);
            let button = Button::new((SharedString::from(format!("{id}-stop")), at))
                .label(stop.clone())
                .accessibility_label(stop_of(&path))
                .on_click(move |_, window, cx| press(window, cx));
            // GPUI would click where the button was drawn, and out of sight that is on nothing
            let button =
                Reached(button).on_a11y_action(accesskit::Action::Click, move |_, window, cx| again(window, cx)).0;
            let row = div().id((id, at)).role(Role::ListItem).aria_label(path.clone()).test_support();
            row.flex().items_center().gap_3().child(div().flex_1().min_w_0().child(path)).child(button)
        });
        let rows: Vec<_> = rows.collect();
        let part = |of: &str| SharedString::from(format!("{id}-{of}"));
        div()
            .id(part("folders"))
            .role(Role::Group)
            .aria_label(name.clone())
            .test_support()
            .flex()
            .flex_col()
            .gap_3()
            .child(div().font_weight(FontWeight::MEDIUM).child(name.clone()))
            .child(
                div()
                    .id(part("about"))
                    .role(Role::Label)
                    .aria_value(about.clone())
                    .test_support()
                    .text_sm()
                    .text_color(muted)
                    .child(about),
            )
            .children((!rows.is_empty()).then(|| {
                let list = div().id(part("list")).role(Role::List).aria_label(name).test_support();
                list.flex().flex_col().gap_2().children(rows)
            }))
    }
}

impl Render for SettingsView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<'_, Self>) -> impl IntoElement {
        let (now, title) = (settings::now(cx), words!("Nav.settings"));
        let languages = [
            ("language-system", words!("Settings.languageSystem"), Language::System),
            ("language-en", words!("Settings.languageEnglish"), Language::English),
            ("language-tr", words!("Settings.languageTurkish"), Language::Turkish),
        ];
        let themes = [
            ("theme-system", words!("Settings.themeSystem"), Theme::System),
            ("theme-light", words!("Settings.themeLight"), Theme::Light),
            ("theme-dark", words!("Settings.themeDark"), Theme::Dark),
        ];
        let kept = settings::file(cx).map(|file| {
            let text = words!("Settings.keptIn", file = file);
            let drawn = div().id("kept-in").role(Role::Label).aria_value(text.clone()).test_support();
            drawn.text_sm().text_color(cx.theme().muted_foreground).child(text)
        });
        let wrong = settings::said(cx);

        let main = div()
            .id("main")
            .role(Role::Main)
            .aria_label(title.clone())
            .test_support()
            .key_context(format!("{} {CONTEXT}", commands::CONTEXT).as_str())
            .on_action(|_: &CloseWindow, window, _| window.remove_window())
            .overflow_y_scroll()
            .size_full()
            .flex()
            .flex_col()
            .gap_5()
            .p_6()
            .bg(cx.theme().background)
            .text_color(cx.theme().foreground)
            .child(
                div()
                    .id("title")
                    .role(Role::Heading)
                    .aria_level(1)
                    .aria_label(title.clone())
                    .test_support()
                    .track_focus(&self.title)
                    .flex_none()
                    .text_2xl()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(title),
            )
            .child(setting("language", words!("Settings.language"), now.language, languages, |settings, language| {
                settings.language = language;
            }))
            .child(setting("theme", words!("Settings.theme"), now.theme, themes, |settings, theme| {
                settings.theme = theme;
            }))
            .child(downloads(&now, cx))
            .child(Folders::trusted(&now.trusted).drawn(&self.title, cx))
            .child(Folders::replays(cx).drawn(&self.title, cx))
            .children(kept)
            .children((!wrong.is_empty()).then(|| {
                LiveRegion::new("wrong", SharedString::from(wrong.join(" "))).text_sm().text_color(cx.theme().danger)
            }));
        tongue::within(tongue::own(), main)
    }
}
