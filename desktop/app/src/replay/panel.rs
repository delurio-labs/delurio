//! What is said of a replay beside the files: what goes on, and then what it found. It comes and changes without taking
//! the keyboard, and each change is announced once.

use gpui_kit::{
    AnyElement, App, Context, FontWeight, InteractiveElement as _, IntoElement, ParentElement as _, Render, Role,
    SharedString, Stateful, StatefulInteractiveElement, Styled as _, Window, accesskit,
    base::{A11yDisabledExt as _, TestSupportExt as _},
    component::{
        ActiveTheme as _, Disableable as _, Sizable as _,
        button::{Button, ButtonVariants},
        live_region::LiveRegion,
    },
    div,
    prelude::FluentBuilder as _,
    px, relative,
};

use delurio_desktop_source::replay::{Differs, Found, SINCE};

use super::{Did, Replay, Stage, Told, Why, one_line};
use crate::{settings_window::Reached, tongue, trust::plain, words::words};

/// Something the panel says.
enum Item {
    /// What goes on, announced as it changes.
    Status(SharedString),
    /// What is wrong, announced as it comes.
    Alert(SharedString),
    /// What is so besides, announced too.
    Note(SharedString),
    Text(SharedString),
    Heading(SharedString),
    /// Each step that differs, as a button to it.
    Differing(SharedString, Vec<(SharedString, Option<String>)>),
    NotMade(SharedString, Vec<SharedString>),
    Do(Act),
}

/// What a button of the panel does.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Act {
    Stop,
    SignIn,
    OpenReport,
    Again,
    Change,
    Close,
}

impl Act {
    fn id(self) -> &'static str {
        match self {
            Self::Stop => "replay-stop",
            Self::SignIn => "replay-sign-in",
            Self::OpenReport => "replay-open",
            Self::Again => "replay-again",
            Self::Change => "replay-change",
            Self::Close => "replay-close",
        }
    }

    fn words(self) -> SharedString {
        match self {
            Self::Stop => words!("Run.stop"),
            Self::SignIn => words!("SignIn.button"),
            Self::OpenReport => words!("Sent.open"),
            Self::Again => words!("Result.again"),
            Self::Change => words!("Result.change"),
            Self::Close => words!("Panel.close"),
        }
    }
}

fn differs(at: usize) -> SharedString {
    format!("replay-differs {at}").into()
}

fn said_of_why(why: &Why) -> SharedString {
    let since = || format!("{}.{}.{}", SINCE.0, SINCE.1, SINCE.2);
    match why {
        Why::Machine => words!("Why.machine"),
        Why::Unbound => words!("Why.unbound"),
        Why::TooOld(version) => words!("Why.tooOld", version = plain(version), since = since()),
        Why::NoCli(version) => words!("Why.noCli", version = plain(version)),
        Why::Refused => words!("Why.refused"),
        Why::Offline => words!("Why.offline"),
        Why::Other(reason) => words!("Why.other", reason = one_line(reason)),
    }
}

impl Replay {
    fn items(&self) -> Vec<Item> {
        let doing = |words| vec![Item::Status(words), Item::Do(Act::Stop)];
        match self.stage {
            Stage::Saving => vec![Item::Status(words!("Run.saving"))],
            Stage::FetchingCli => doing(words!("Run.fetching", version = plain(&self.version))),
            Stage::CheckingSignIn => doing(words!("Run.checking")),
            Stage::SignInNeeded { has_failed } => {
                let failed = has_failed.then(|| Item::Alert(words!("SignIn.failed")));
                let needed = [Item::Status(words!("SignIn.needed")), Item::Do(Act::SignIn), Item::Do(Act::Stop)];
                failed.into_iter().chain(needed).collect()
            }
            Stage::SigningIn => doing(words!("SignIn.waiting")),
            Stage::Walking => {
                vec![Item::Status(words!("Run.walking")), Item::Text(words!("Run.note")), Item::Do(Act::Stop)]
            }
            Stage::Stopping => doing(words!("Run.stopping")),
            Stage::Reading | Stage::Setup | Stage::Told => self.told.as_ref().map_or_default(|told| self.result(told)),
        }
    }

    fn result(&self, told: &Told) -> Vec<Item> {
        let mut items = match told {
            Told::Walked { found, is_match, at } => self.said_of_walk(found, *is_match, at),
            Told::Stopped { was_killed } => {
                let killed = was_killed.then(|| Item::Alert(words!("Result.mayStillRun")));
                std::iter::once(Item::Status(words!("Result.stopped"))).chain(killed).collect()
            }
            Told::Not(why) => vec![Item::Alert(said_of_why(why))],
        };
        items.push(Item::Do(Act::Again));
        let has_setup = !matches!(told, Told::Not(Why::Machine | Why::Unbound | Why::TooOld(_) | Why::NoCli(_)));
        items.extend(has_setup.then_some(Item::Do(Act::Change)));
        items.push(Item::Do(Act::Close));
        items
    }

    fn said_of_walk(&self, found: &Found, is_match: bool, at: &SharedString) -> Vec<Item> {
        let mut items = vec![if is_match {
            Item::Status(words!("Result.matched", at = at))
        } else {
            Item::Alert(words!("Result.mismatch", at = at))
        }];
        items.extend(self.is_earlier.then(|| Item::Note(words!("Result.earlier"))));
        if !found.differs.is_empty() {
            let row = |Differs { step, title, expected, seen }: &Differs| {
                let (title, expected, seen) = (one_line(title), one_line(expected), one_line(seen));
                (words!("Differs.item", step = title, expected = expected, seen = seen), step.clone())
            };
            items.push(Item::Heading(words!("Differs.title")));
            items.push(Item::Differing(words!("Differs.title"), found.differs.iter().map(row).collect()));
        }
        if !found.not_made.is_empty() {
            let row = |walk: &delurio_desktop_source::replay::NotMade| {
                words!("NotMade.item", walk = one_line(&walk.walk), why = one_line(&walk.why))
            };
            items.push(Item::Heading(words!("NotMade.title")));
            items.push(Item::NotMade(words!("NotMade.title"), found.not_made.iter().map(row).collect()));
        }
        if !found.has_arrived {
            items.push(Item::Note(words!("Sent.notArrived")));
            return items;
        }
        match (self.sends_pictures, found.has_pictures) {
            (false, _) => items.push(Item::Text(words!("Sent.report"))),
            (true, true) => items.push(Item::Text(words!("Sent.pictures"))),
            // some came and some did not, which neither sentence says
            (true, false) => {}
        }
        items.extend(found.page.is_some().then_some(Item::Do(Act::OpenReport)));
        items
    }

    fn act(&mut self, act: Act, cx: &mut Context<'_, Self>) {
        match act {
            Act::Stop => self.stop(cx),
            Act::SignIn => self.sign_in(cx),
            Act::OpenReport => {
                if let Some(Told::Walked { found: super::Found { page: Some(page), .. }, .. }) = &self.told {
                    let page = page.clone();
                    #[expect(
                        clippy::disallowed_methods,
                        reason = "the person presses the link to the report; it is an https address that the release gave"
                    )]
                    cx.open_url(&page);
                }
            }
            // once this is free again: it may read and save the window's files
            Act::Again => {
                let replay = cx.entity();
                cx.defer(move |cx| replay.update(cx, Self::begin));
            }
            Act::Change => self.read(true, cx),
            Act::Close => self.close(cx),
        }
    }

    fn go_to_step(&mut self, step: &str, cx: &mut Context<'_, Self>) {
        if !self.is_earlier {
            self.step = Some(step.to_owned());
            cx.emit(Did::WentToStep);
        }
    }

    fn drawn(&self, at: usize, item: Item, cx: &Context<'_, Self>) -> AnyElement {
        let text = |role: Role, words: &SharedString| {
            let text = div().id(("replay-text", at)).role(role).test_support().flex_none();
            if role == Role::Label { text.aria_value(words.clone()) } else { text.aria_label(words.clone()) }
        };
        let list = |name: SharedString| {
            let list = div().id(("replay-list", at)).role(Role::List).aria_label(name).test_support();
            list.flex().flex_none().flex_col().gap_1()
        };
        match item {
            // each keeps its id as the words change, so that a change is announced and not a new node
            Item::Status(words) => LiveRegion::new("replay-status", words).flex_none().into_any_element(),
            Item::Note(words) => LiveRegion::new(("replay-note", at), words).flex_none().into_any_element(),
            Item::Alert(words) => {
                text(Role::Alert, &words).text_color(cx.theme().danger).child(words).into_any_element()
            }
            Item::Text(words) => {
                text(Role::Label, &words).text_color(cx.theme().muted_foreground).child(words).into_any_element()
            }
            Item::Heading(words) => {
                let heading = text(Role::Heading, &words).aria_level(3).pt_2().font_weight(FontWeight::MEDIUM);
                heading.child(words).into_any_element()
            }
            Item::NotMade(name, rows) => {
                let row = |(at, words): (usize, SharedString)| {
                    div().id(("replay-not-made", at)).role(Role::ListItem).aria_label(words.clone()).child(words)
                };
                list(name).children(rows.into_iter().enumerate().map(row)).into_any_element()
            }
            Item::Differing(name, rows) => {
                let rows = rows.into_iter().enumerate();
                list(name).children(rows.map(|(at, (words, step))| self.row(at, words, step, cx))).into_any_element()
            }
            Item::Do(act) => self.button(act, cx),
        }
    }

    /// A step that differs, as a button to it.
    fn row(&self, at: usize, words: SharedString, step: Option<String>, cx: &Context<'_, Self>) -> AnyElement {
        let name = differs(at);
        let Some(place) = self.scrolled.button(&name) else { return div().into_any_element() };
        let row = div().id(name).role(Role::Button).aria_label(words.clone()).track_focus(place);
        let row = row
            .w_full()
            .px_2()
            .py_1()
            .rounded(cx.theme().radius)
            .border_1()
            .border_color(cx.theme().border)
            .focus(|style| style.border_color(cx.theme().ring))
            .child(words);
        let step = step.filter(|_| !self.is_earlier);
        let is_off = step.is_none();
        let row = match step {
            None => row.text_color(cx.theme().muted_foreground),
            Some(step) => pressed(row, cx.listener(move |replay, (), _, cx| replay.go_to_step(&step, cx)))
                .cursor_pointer()
                .hover(|style| style.bg(cx.theme().accent)),
        };
        let row = row.a11y_disabled(is_off);
        self.scrolled.around(row, place).into_any_element()
    }

    fn button(&self, act: Act, cx: &Context<'_, Self>) -> AnyElement {
        let Some(place) = self.scrolled.button(act.id()) else { return div().into_any_element() };
        let button = Button::new(act.id()).small().label(act.words()).track_focus(place);
        let button = button
            .disabled(act == Act::Stop && self.stage == Stage::Stopping)
            .when(act == Act::SignIn, ButtonVariants::primary)
            .when(act == Act::OpenReport, |button| button.link().role(Role::Link));
        let Reached(button) = pressed(Reached(button), cx.listener(move |replay, (), _, cx| replay.act(act, cx)));
        div().flex().flex_none().child(self.scrolled.around(button, place)).into_any_element()
    }
}

/// Presses it by the pointer, by a key, and by a screen reader, for which GPUI would click where it was drawn: out of
/// sight that is on nothing.
fn pressed<E: StatefulInteractiveElement>(element: E, press: impl Fn(&(), &mut Window, &mut App) + 'static) -> E {
    let press = std::rc::Rc::new(press);
    let again = press.clone();
    element
        .on_click(move |_, window, cx| press(&(), window, cx))
        .on_a11y_action(accesskit::Action::Click, move |_, window, cx| again(&(), window, cx))
}

impl Render for Replay {
    fn render(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) -> impl IntoElement {
        let items = self.items();
        let names = items.iter().flat_map(|item| match item {
            Item::Do(act) => vec![SharedString::from(act.id())],
            Item::Differing(_, rows) => (0..rows.len()).map(differs).collect(),
            _ => Vec::new(),
        });
        let names: Vec<_> = names.collect();
        // from a button that is gone the keyboard goes to the title
        if self.scrolled.loses_keyboard(&names, window) {
            self.title_place.focus(window, cx);
        }
        self.scrolled.hold(&names, &self.title_place, window, cx);

        let title = words!("Panel.title", flow = one_line(&self.title));
        let heading =
            div().id("replay-title").role(Role::Heading).aria_level(2).aria_label(title.clone()).test_support();
        let heading = heading
            .track_focus(&self.title_place)
            .flex_none()
            .m_2()
            .px_1()
            .rounded(cx.theme().radius)
            .border_1()
            .border_color(cx.theme().transparent)
            .focus(|style| style.border_color(cx.theme().ring))
            .font_weight(FontWeight::SEMIBOLD)
            .child(title.clone());
        let items: Vec<_> = items.into_iter().enumerate().map(|(at, item)| self.drawn(at, item, cx)).collect();
        let content: Stateful<_> = div().id("replay-content").flex_1().min_h(px(0.)).flex().flex_col().gap_2().px_3();
        let content = self.scrolled.frame(content.pb_3().children(items), window, cx);
        let panel = div().id("replay").role(Role::Region).aria_label(title).test_support().track_focus(&self.frame);
        let panel = panel
            .flex_none()
            .h_full()
            .w(px(320.))
            .max_w(relative(0.5))
            .flex()
            .flex_col()
            .border_l_1()
            .border_color(cx.theme().border)
            .text_sm()
            .child(heading)
            .child(content);
        tongue::within(tongue::own(), panel)
    }
}
