//! The act picked of an agent's (F(desktop.agents.watch) `actsTab`): its end in the repository beside its other end,
//! whether the evidence holds, what a review did not look at, and what else rests on the same clause. It marks and stops
//! nothing. What it says is read by [`crate::acts`], again and again while it is shown.

use std::{path::PathBuf, rc::Rc, sync::Arc, time::Duration};

use delurio_desktop_source::Place as Folder;
use delurio_record::{Act, Answer, Found, Judge, Kind, Known, Link, Verdict};
use gpui_kit::{
    AnyElement, App, AppContext as _, Context, Div, EventEmitter, FocusHandle, FontWeight, InteractiveElement as _,
    IntoElement, KeyBinding, ParentElement as _, Pixels, Render, Role, ScrollHandle, SharedString, Stateful,
    StatefulInteractiveElement as _, Styled as _, Task, Window, accesskit, actions,
    base::TestSupportExt as _,
    component::{ActiveTheme as _, Sizable as _, button::Button, live_region::LiveRegion},
    div,
    prelude::FluentBuilder as _,
    px,
};

use crate::{
    acts::{self, Ask, Basis, Cited, Done, Guards, Line, On, Piece, Resting, Shown, Spot, Step, Text, Told},
    agent_graph::{text, warning},
    agents,
    agents_view::heading,
    moments,
    settings_window::Reached,
    tongue,
    words::words,
};

actions!(
    agent_act,
    [
        /// Shows what is above in the act.
        ScrollUp,
        /// Shows what is under it.
        ScrollDown,
    ]
);

const CONTEXT: &str = "DelurioAct";
/// How far one press of an arrow scrolls it.
const LINE: Pixels = px(40.);
/// How often the files it was read from are looked at.
const LOOKS: Duration = Duration::from_secs(1);
/// After how many looks all of it is read anew when they are as they were: the evidence of the other acts is of other
/// files.
const QUIET_LOOKS: u32 = 10;
/// How many of the acts that rest on a clause are listed at first, and how many more each time.
const RESTING: usize = 100;

pub(crate) fn init(cx: &mut App) {
    let here = Some(CONTEXT);
    cx.bind_keys([KeyBinding::new("up", ScrollUp, here), KeyBinding::new("down", ScrollDown, here)]);
}

/// What the acts' view tells the screen.
#[derive(Clone, Debug)]
pub(crate) enum Said {
    /// The acts, or whether their evidence holds, are others now.
    Told,
    /// F(desktop.agents.watch) `GO_TO_STEP`.
    GoTo { flow: SharedString, step: SharedString },
}

pub(crate) struct ActView {
    /// The folder of the window.
    folder: PathBuf,
    ask: Option<Ask>,
    told: Option<Arc<Told>>,
    /// What its clauses were when they were last read.
    known: Known,
    /// Reads what is asked, and whether it is asked anew before the answer.
    telling: Option<Task<()>>,
    again: bool,
    /// Looks at the files, for as long as it is shown.
    following: Option<Task<()>>,
    frame: FocusHandle,
    title: FocusHandle,
    /// The keyboard goes to the title once the act picked is there.
    to_focus: bool,
    /// The buttons in it, in their order, and the one last brought into view.
    buttons: Vec<FocusHandle>,
    brought: Option<usize>,
    scroll: ScrollHandle,
    /// How many acts that rest on a clause are listed.
    resting: usize,
}

impl EventEmitter<Said> for ActView {}

impl ActView {
    pub(crate) fn new(folder: &Folder, cx: &mut Context<'_, Self>) -> Self {
        Self {
            folder: folder.path().to_owned(),
            ask: None,
            told: None,
            known: Known::default(),
            telling: None,
            again: false,
            following: None,
            frame: cx.focus_handle(),
            title: cx.focus_handle(),
            to_focus: false,
            buttons: Vec::new(),
            brought: None,
            scroll: ScrollHandle::new(),
            resting: RESTING,
        }
    }

    /// The acts of the session shown, once they are read.
    pub(crate) fn lines(&self) -> &[Line] {
        self.told.as_ref().map_or(&[], |told| &told.lines)
    }

    /// The act shown.
    pub(crate) fn shown(&self) -> Option<&SharedString> {
        self.told.as_ref()?.shown.as_ref().map(|shown| &shown.id)
    }

    /// Where the keyboard goes: all of it, and its title.
    pub(crate) fn place(&self) -> (FocusHandle, FocusHandle) {
        (self.frame.clone(), self.title.clone())
    }

    /// Takes the keyboard to the act's title, once the act is there.
    pub(crate) fn take_keyboard(&mut self, cx: &mut Context<'_, Self>) {
        self.to_focus = true;
        cx.notify();
    }

    /// Shows an act of a session among all of the repository's: the one picked, or the newest.
    pub(crate) fn show(
        &mut self,
        session: &SharedString,
        all: &Arc<Vec<Act>>,
        picked: Option<&SharedString>,
        cx: &mut Context<'_, Self>,
    ) {
        let Some(record) = agents::record(cx) else { return };
        let before = self.ask.as_ref();
        let is_same_session = before.is_some_and(|ask| ask.session == *session);
        let is_same_act = is_same_session && before.is_some_and(|ask| ask.picked.as_ref() == picked);
        if self.following.is_some() && is_same_act && before.is_some_and(|ask| Arc::ptr_eq(&ask.acts, all)) {
            return;
        }
        if !is_same_session {
            // another one's acts are not left under this one's name
            self.told = None;
        }
        self.ask = Some(Ask {
            acts: all.clone(),
            session: session.clone(),
            picked: picked.cloned(),
            folder: self.folder.clone(),
            readings: record.readings(),
        });
        self.tell(cx);
        if self.following.is_none() {
            self.follow(cx);
        }
        cx.notify();
    }

    /// Nothing is read for it any more. What was told stays for when it is shown again.
    pub(crate) fn hide(&mut self) {
        self.following = None;
        self.telling = None;
        self.again = false;
        self.to_focus = false;
    }

    fn tell(&mut self, cx: &mut Context<'_, Self>) {
        let Some(ask) = self.ask.clone() else { return };
        if self.telling.is_some() {
            self.again = true;
            return;
        }
        let known = std::mem::take(&mut self.known);
        self.telling = Some(cx.spawn(async move |view, cx| {
            let (session, picked) = (ask.session.clone(), ask.picked.clone());
            let (told, known) = cx.background_spawn(async move { acts::tell(&ask, known) }).await;
            // a view that is gone shows nothing
            let _ = view.update(cx, |view, cx| {
                view.telling = None;
                view.known = known;
                // one that was asked about another act comes too late
                if view.ask.as_ref().is_some_and(|ask| ask.session == session && ask.picked == picked) {
                    view.take(told, cx);
                }
                if std::mem::take(&mut view.again) {
                    view.tell(cx);
                }
            });
        }));
    }

    fn take(&mut self, told: Told, cx: &mut Context<'_, Self>) {
        if self.told.as_deref() == Some(&told) {
            if self.ask.as_ref().is_some_and(|ask| ask.picked.as_ref() != self.shown()) {
                // the newest is picked anew, and it is the one that was there
                cx.emit(Said::Told);
            }
            return;
        }
        let before = self.shown().cloned();
        self.told = Some(Arc::new(told));
        if self.shown() != before.as_ref() {
            self.resting = RESTING;
            self.brought = None;
            self.scroll.set_offset(gpui_kit::point(px(0.), px(0.)));
        }
        cx.emit(Said::Told);
        cx.notify();
    }

    /// Looks at the files again and again, until it is hidden.
    fn follow(&mut self, cx: &mut Context<'_, Self>) {
        self.following = Some(cx.spawn(async move |view, cx| {
            let mut quiet = 1;
            loop {
                cx.background_executor().timer(LOOKS).await;
                let Ok(told) = view.update(cx, |view, _| view.told.clone()) else { return };
                let is_old = cx.background_spawn(async move { told.is_some_and(|told| told.is_old()) }).await;
                quiet = if is_old || quiet >= QUIET_LOOKS { 0 } else { quiet } + 1;
                if quiet == 1 && view.update(cx, Self::tell).is_err() {
                    return;
                }
            }
        }));
    }

    fn turn(&self, by: Pixels) {
        let (at, most) = (self.scroll.offset(), self.scroll.max_offset().y);
        self.scroll.set_offset(gpui_kit::point(at.x, (at.y + by).clamp(-most, px(0.))));
    }

    /// Whether the act shown is the one asked for.
    fn is_there(&self) -> bool {
        let picked = self.ask.as_ref().and_then(|ask| ask.picked.as_ref());
        self.shown().is_some() && (picked.is_none() || picked == self.shown() || self.telling.is_none())
    }

    /// A button in it that is pressed out of sight too. `at` is its place among them.
    fn button(
        &self,
        at: usize,
        words: SharedString,
        press: impl Fn(&mut Self, &mut Context<'_, Self>) + 'static,
        cx: &Context<'_, Self>,
    ) -> AnyElement {
        let press = Rc::new(press);
        let again = press.clone();
        let view = cx.entity();
        let button = Button::new(("act-button", at)).small().label(words).track_focus(&self.buttons[at]);
        let button = button.on_click(cx.listener(move |view, _, _, cx| press(view, cx)));
        // GPUI would click where it was drawn, and out of sight that is on nothing
        let button = Reached(button).on_a11y_action(accesskit::Action::Click, move |_, _, cx| {
            view.update(cx, |view, cx| again(view, cx));
        });
        div().flex().flex_none().child(button.0).into_any_element()
    }

    /// Lists what else rests on each clause of the act, with the place among the items of each button that shows more.
    fn list_resting(&self, shown: &Shown, items: &mut Vec<AnyElement>, at: &mut Vec<usize>, cx: &Context<'_, Self>) {
        let is_one = clauses(shown).count() == 1;
        for (which, cited) in clauses(shown).enumerate() {
            if cited.resting.is_empty() {
                let none =
                    if is_one { words!("Resting.none") } else { words!("Resting.noneOf", clause = clause_of(cited)) };
                let said = div().id(("resting-none", which)).role(Role::Label).aria_value(none.clone());
                items.push(said.flex_none().child(none).into_any_element());
                continue;
            }
            let name = if is_one { words!("Resting.name") } else { words!("Resting.of", clause = clause_of(cited)) };
            let rows = cited.resting.iter().take(self.resting).enumerate();
            let rows = rows.map(|(at, resting)| listed(("resting", at), rests(resting)));
            items.push(list(("resting-list", which), name, rows).into_any_element());
            let left = cited.resting.len().saturating_sub(self.resting);
            if left > 0 {
                let next = at.len();
                at.push(items.len());
                let words = words!("Resting.more", count = left.min(RESTING));
                let more = |view: &mut Self, cx: &mut Context<'_, Self>| {
                    view.resting += RESTING;
                    cx.notify();
                };
                items.push(self.button(next, words, more, cx));
            }
        }
    }
}

impl Render for ActView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) -> impl IntoElement {
        let frame = div().id("act").size_full().key_context(CONTEXT).track_focus(&self.frame);
        let Some(told) = self.told.clone() else {
            return frame.px_4().py_3().child(LiveRegion::new("acts-reading", words!("Agents.reading")));
        };
        let Some(shown) = &told.shown else { return frame };

        let groups = clauses(shown).filter(|_| lists_resting(shown));
        let more = groups.filter(|cited| cited.resting.len() > self.resting).count();
        let buttons = shown.steps.len() + more;
        if self.buttons.iter().skip(buttons).any(|button| button.is_focused(window)) || self.to_focus && self.is_there()
        {
            self.to_focus = false;
            self.title.focus(window, cx);
        }
        while self.buttons.len() < buttons {
            self.buttons.push(cx.focus_handle().tab_stop(true));
        }

        let title = heading("act-title", 2, title_of(&shown.done));
        let title = title.test_support().track_focus(&self.title).flex_none().rounded(cx.theme().radius).border_1();
        let title = title.border_color(cx.theme().transparent).focus(|style| style.border_color(cx.theme().ring));
        let mut items = vec![title.into_any_element()];
        if shown.rests.is_empty() {
            items.push(warning("no-evidence", words!("Acts.noEvidence"), cx));
        }
        items.push(ends(shown, cx));
        if shown.done.kind == Kind::Reviews && !shown.rests.is_empty() {
            items.extend(review(shown, cx));
        } else {
            items.extend(answers(shown, cx));
        }

        // where each button is among the items, so that the one the keyboard comes to is brought into view
        let mut at = Vec::new();
        if shown.steps.is_empty() {
            items.push(warning("act-step-unknown", words!("Acts.stepUnknown"), cx));
        } else {
            at.resize(shown.steps.len(), items.len());
            let steps = shown.steps.iter().enumerate().map(|(at, step)| {
                let (Step { flow, id, title }, one) = (step.clone(), div().id(("act-step", at)).role(Role::ListItem));
                let words = words!("Acts.step", step = title.as_ref().unwrap_or(&id));
                let go = move |_: &mut Self, cx: &mut Context<'_, Self>| {
                    cx.emit(Said::GoTo { flow: flow.clone(), step: id.clone() });
                };
                one.child(self.button(at, words, go, cx))
            });
            items.push(list("act-steps", words!("Acts.steps"), steps).into_any_element());
        }
        if lists_resting(shown) {
            self.list_resting(shown, &mut items, &mut at, cx);
        }

        let now = self.buttons.iter().take(buttons).position(|button| button.is_focused(window));
        if self.brought != now {
            self.brought = now;
            if let Some(item) = now.and_then(|now| at.get(now)) {
                self.scroll.scroll_to_item(*item);
            }
        }
        frame
            .on_action(cx.listener(|view, _: &ScrollUp, _, cx| {
                view.turn(LINE);
                cx.notify();
            }))
            .on_action(cx.listener(|view, _: &ScrollDown, _, cx| {
                view.turn(-LINE);
                cx.notify();
            }))
            .child(
                div()
                    .id("act-content")
                    .track_scroll(&self.scroll)
                    .overflow_y_scroll()
                    .size_full()
                    .flex()
                    .flex_col()
                    .gap_3()
                    .p_4()
                    .text_sm()
                    .children(items),
            )
    }
}

/// What an act rests on that is a clause, each once.
fn clauses(shown: &Shown) -> impl Iterator<Item = &Cited> {
    let mut told = Vec::new();
    shown.rests.iter().filter_map(move |basis| match &basis.on {
        On::Clause(cited) => {
            let name = (&cited.graph, &cited.kind, &cited.name);
            let is_new = !told.contains(&name);
            told.push(name);
            is_new.then_some(&**cited)
        }
        On::Word { .. } | On::App(_) => None,
    })
}

/// A graph's edit rests on a need, and what else does is no matter of the graph's.
fn lists_resting(shown: &Shown) -> bool {
    shown.done.kind != Kind::EditsGraph
}

fn bold(words: SharedString) -> Div {
    div().font_weight(FontWeight::SEMIBOLD).child(words)
}

/// A list with its name over it, which a screen reader has as the list's.
fn list(
    id: impl Into<gpui_kit::ElementId>,
    name: SharedString,
    rows: impl Iterator<Item = Stateful<Div>>,
) -> impl IntoElement {
    let list = div().id(id).role(Role::List).aria_label(name.clone()).test_support();
    div().flex_none().flex().flex_col().gap_1().child(bold(name)).child(list.flex().flex_col().gap_1().children(rows))
}

fn listed(id: impl Into<gpui_kit::ElementId>, words: SharedString) -> Stateful<Div> {
    div().id(id).role(Role::ListItem).aria_label(words.clone()).child(words)
}

/// Lines of a file, as they are.
fn lines(id: (&'static str, usize), text: &Text, cx: &App) -> AnyElement {
    let drawn = div().id(id).role(Role::Label).aria_value(words!("Ends.piece", piece = text.lines)).test_support();
    let drawn = drawn.p_2().rounded(cx.theme().radius).bg(cx.theme().muted).text_xs();
    let drawn = drawn.font_family(cx.theme().mono_font_family.clone()).child(text.lines.clone());
    let more = (text.more > 0).then(|| {
        let words = words!("Ends.more", count = text.more);
        div().id((id.0, id.1 + MORE)).role(Role::Label).aria_value(words.clone()).text_xs().child(words)
    });
    let drawn = tongue::within(tongue::UNKNOWN, drawn);
    div().flex().flex_col().gap_1().child(drawn).children(more).into_any_element()
}

/// What sets the id of a line under a piece apart from the piece's.
const MORE: usize = 1 << 20;

/// The two ends side by side, and the word for what ties them. In a narrow window one is under the other.
fn ends(shown: &Shown, cx: &App) -> AnyElement {
    let is_reviewed = shown.done.kind == Kind::Reviews;
    let end = || {
        let end = div().flex_1().min_w(px(240.)).flex().flex_col().gap_2().p_3().border_1();
        end.rounded(cx.theme().radius).border_color(cx.theme().border)
    };
    let here = if shown.done.kind == Kind::Tests { words!("Ends.app") } else { words!("Ends.repository") };
    let places = shown.places.iter().enumerate().map(|(at, spot)| drawn_spot(at, spot, shown, cx));
    let here = end().child(heading("act-here", 3, here).text_sm()).children(places);
    let whole = div().flex_none().flex().flex_wrap().gap_2().child(here);
    let Some(first) = shown.rests.first() else { return whole.into_any_element() };

    let link = match first.link {
        Link::TookFrom => words!("Link.tookFrom"),
        Link::ComparedWith => words!("Link.comparedWith"),
        Link::TestedAgainst => words!("Link.testedAgainst"),
    };
    let link = div().id("act-link").role(Role::Label).aria_value(link.clone()).test_support().child(link);
    let link = link.flex_none().max_w(px(112.)).self_center().px_2().pb_1().text_center().text_xs();
    let link = link.font_weight(FontWeight::SEMIBOLD).border_b_2().border_color(cx.theme().foreground);
    let there = if shown.done.kind == Kind::EditsGraph { words!("Ends.outside") } else { words!("Ends.graph") };
    let on_graphs = clauses(shown).next().is_some() && shown.is_folders;
    let stands_in = on_graphs.then(|| text("act-folders", words!("Ends.folders", worktree = shown.worktree)).px_0());
    let bases = shown.rests.iter().enumerate().map(|(at, basis)| drawn_basis(at, basis, is_reviewed, shown, cx));
    let there = end().child(heading("act-there", 3, there).text_sm()).children(stands_in).children(bases);
    whole.child(link).child(there).into_any_element()
}

fn drawn_spot(at: usize, spot: &Spot, shown: &Shown, cx: &App) -> AnyElement {
    let words = place_of(spot);
    let place = div().id(("act-place", at)).role(Role::Label).aria_value(words.clone()).test_support().child(words);
    let drawn = div().flex().flex_col().gap_1().child(place.font_weight(FontWeight::MEDIUM));
    if shown.done.kind == Kind::Reviews {
        // what it compared is told place by place, and not read again
        return drawn.into_any_element();
    }
    match &spot.piece {
        Piece::There(lines_of) => drawn.child(lines(("act-piece", at), lines_of, cx)),
        Piece::Since(lines_of) => {
            let since = words!("Ends.placeSince", place = spot.name.as_ref().unwrap_or(&spot.path));
            let since = div().id(("act-since", at)).role(Role::Label).aria_value(since.clone()).child(since);
            drawn.child(since).child(lines(("act-piece", at), lines_of, cx))
        }
        Piece::Gone => {
            let gone = words!("Ends.placeGone", worktree = shown.worktree);
            drawn
                .child(div().id(("act-gone", at)).role(Role::Label).aria_value(gone.clone()).test_support().child(gone))
        }
    }
    .into_any_element()
}

fn place_of(spot: &Spot) -> SharedString {
    match &spot.name {
        Some(name) => words!("Ends.place", path = spot.path, place = name),
        None => spot.path.clone(),
    }
}

/// A clause by its kind and its name.
fn clause_of(cited: &Cited) -> SharedString {
    let kind = if &*cited.kind == "step" { "state" } else { &*cited.kind };
    let kind = words!("Outline.kind", kind = kind.replace([' ', '-'], "_"), words = cited.kind);
    format!("{kind} {}", cited.name).into()
}

fn drawn_basis(at: usize, basis: &Basis, is_reviewed: bool, shown: &Shown, cx: &App) -> AnyElement {
    let label = |words: SharedString| div().id(("act-basis", at)).role(Role::Label).aria_value(words).test_support();
    let said = |words: SharedString| label(words.clone()).child(words).into_any_element();
    let cited = match &basis.on {
        On::Word { text, by, at, place } => {
            let at = moments::within_a_sentence(*at);
            return said(match place {
                Some(place) => words!("Ends.word", word = text, person = by, at = at, source = place),
                None => words!("Ends.wordNowhere", word = text, person = by, at = at),
            });
        }
        On::App(app) => return said(words!("Ends.appToday", source = app)),
        On::Clause(cited) => cited,
    };
    let (flow, clause) = (&cited.graph, clause_of(cited));
    let Some(text) = &cited.text else {
        return said(if cited.exists == Answer::No {
            words!("Ends.clauseGone", flow = flow, clause = clause)
        } else {
            words!("Ends.clauseUnread", flow = flow, clause = clause)
        });
    };
    if shown.done.kind == Kind::EditsGraph && &*cited.kind == "need" {
        return said(words!("Ends.need", flow = flow, word = text.lines));
    }
    let name = div().font_weight(FontWeight::MEDIUM).child(format!("{flow}, {clause}"));
    if is_reviewed {
        // several are compared as a rule: their names here, and each with what was found under this
        let words = format!("{flow}, {clause}");
        return label(words.into()).child(name).into_any_element();
    }
    let whole = words!("Ends.clause", flow = flow, clause = clause, clauseText = text.lines);
    let drawn = div().p_2().rounded(cx.theme().radius).bg(cx.theme().muted).text_xs();
    let drawn = drawn.font_family(cx.theme().mono_font_family.clone()).child(text.lines.clone());
    let more = (text.more > 0).then(|| words!("Ends.more", count = text.more));
    let whole = label(whole).flex().flex_col().gap_1().child(name).child(drawn);
    let more = more.map(|more| div().id(("act-basis-more", at)).role(Role::Label).aria_value(more.clone()).child(more));
    div().flex().flex_col().gap_1().child(tongue::within(tongue::UNKNOWN, whole)).children(more).into_any_element()
}

/// The answers about each piece of evidence. Each is told in words; the mark beside it only repeats them.
fn answers(shown: &Shown, cx: &App) -> Vec<AnyElement> {
    let is_one = shown.rests.len() == 1;
    let list_of = |(which, basis): (usize, &Basis)| {
        let name = match &basis.on {
            _ if is_one => words!("Answers.name"),
            On::Clause(cited) => words!("Answers.of", evidence = clause_of(cited)),
            On::Word { by, .. } => words!("Answers.of", evidence = by),
            On::App(app) => words!("Answers.of", evidence = app),
        };
        let rows = answers_of(shown.done.kind, basis).into_iter().enumerate().map(|(at, (answer, words))| {
            let (mark, colour) = match answer {
                Answer::Yes => ("✓", cx.theme().foreground),
                Answer::No => ("✗", cx.theme().danger),
                Answer::Unknown => ("?", cx.theme().muted_foreground),
            };
            let row = div().id(("answer", at)).role(Role::ListItem).aria_label(words.clone()).flex().gap_2();
            let mark = div().w(px(14.)).flex_none().font_weight(FontWeight::BOLD).text_color(colour).child(mark);
            row.child(mark).child(div().flex_1().min_w_0().child(words))
        });
        list(("answers", which), name, rows).into_any_element()
    };
    shown.rests.iter().enumerate().map(list_of).collect()
}

fn answers_of(kind: Kind, basis: &Basis) -> Vec<(Answer, SharedString)> {
    let mut answers = Vec::new();
    if let On::Clause(cited) = &basis.on {
        answers.push((
            cited.exists,
            match cited.exists {
                Answer::Yes => words!("Answers.there"),
                Answer::No => words!("Answers.notThere"),
                Answer::Unknown => words!("Answers.thereUnknown"),
            },
        ));
        if kind != Kind::EditsGraph {
            let read = match (cited.read_before, cited.read_at) {
                (Answer::Yes, Some(at)) => words!("Answers.readBefore", at = moments::within_a_sentence(at)),
                (Answer::Yes, None) => words!("Answers.readOnce"),
                (Answer::No | Answer::Unknown, _) => words!("Answers.notReadBefore"),
            };
            answers.push((cited.read_before, read));
            let same = match (cited.same, cited.changed_at) {
                (Answer::Yes, _) => words!("Answers.same"),
                (Answer::No, Some(at)) => words!("Answers.changed", at = moments::within_a_sentence(at)),
                (Answer::No, None) => words!("Answers.changedSince"),
                (Answer::Unknown, _) => words!("Answers.sameUnknown"),
            };
            answers.push((cited.same, same));
        }
    }
    answers.push(match basis.found {
        Some((Found::Agrees, Judge::Check)) => (Answer::Yes, words!("Answers.agreesCheck")),
        Some((Found::Agrees, Judge::Replay)) => (Answer::Yes, words!("Answers.agreesReplay")),
        Some((Found::Agrees, Judge::Agent)) => (Answer::Yes, words!("Answers.agreesAgent")),
        Some((Found::Differs, _)) => (Answer::No, words!("Answers.differs")),
        Some((Found::GraphSilent, _)) => (Answer::Unknown, words!("Answers.silent")),
        None => (Answer::Unknown, words!("Answers.unjudged")),
    });
    answers
}

/// What a review found of each clause it compared, and the guards it did not look at.
fn review(shown: &Shown, cx: &App) -> Vec<AnyElement> {
    let place = match &*shown.places {
        [one] => place_of(one),
        // which of several it is was not recorded, and they are all named above
        _ => words!("Review.repository"),
    };
    let compared = shown.rests.iter().enumerate().map(|(at, basis)| {
        let (clause, now) = match &basis.on {
            On::Clause(cited) => {
                let now = match (cited.exists, cited.same) {
                    (Answer::No, _) => Some(words!("Review.gone")),
                    (_, Answer::No) => Some(words!("Review.changed")),
                    _ => None,
                };
                (clause_of(cited), now)
            }
            On::Word { text, .. } | On::App(text) => (text.clone(), None),
        };
        let found = basis.found.map(|(found, _)| found);
        let words = match found {
            Some(Found::Agrees) => words!("Review.agrees", place = place, clause = clause),
            Some(Found::Differs) => words!("Review.differs", place = place, clause = clause),
            Some(Found::GraphSilent) => words!("Review.silent", place = place),
            None => words!("Review.unjudged", place = place, clause = clause),
        };
        let is_bad = now.is_some() || found == Some(Found::Differs);
        let words = now.map_or_else(|| words.clone(), |now| format!("{words}. {now}").into());
        listed(("compared", at), words).when(is_bad, |row| row.text_color(cx.theme().danger))
    });
    let is_one = shown.guards.len() == 1;
    let looked = shown.guards.iter().enumerate().map(|(at, Guards { flow, total, missed })| {
        let words = if missed.is_empty() {
            words!("Review.lookedAtAll", total = total)
        } else {
            words!("Review.notLooked", count = missed.len(), total = total, names = missed.join(", "))
        };
        let words = if is_one { words } else { format!("{flow}: {words}").into() };
        let said = div().id(("not-looked", at)).role(Role::Label).aria_value(words.clone()).test_support();
        said.flex_none().child(words).into_any_element()
    });
    std::iter::once(list("compared-list", words!("Review.compared"), compared).into_any_element())
        .chain(looked)
        .collect()
}

fn rests(Resting { agent, done }: &Resting) -> SharedString {
    let act = kind_of(done.kind);
    match &done.path {
        Some(path) => words!("Resting.item", agent = agent, act = act, path = path),
        None => words!("Resting.itemNowhere", agent = agent, act = act),
    }
}

fn kind_of(kind: Kind) -> SharedString {
    match kind {
        Kind::EditsGraph => words!("Did.edited"),
        Kind::ChangesCode => words!("Did.changed"),
        Kind::Reviews => words!("Did.reviewed"),
        Kind::Tests => words!("Did.tested"),
    }
}

/// What was done, with the file and the graph that are known.
pub(crate) fn title_of(Done { kind, path, flow }: &Done) -> SharedString {
    match (kind, path, flow) {
        (Kind::EditsGraph, _, Some(flow)) => words!("Act.edited", flow = flow),
        (Kind::ChangesCode, Some(path), _) => words!("Act.changed", path = path),
        (Kind::Reviews, Some(path), Some(flow)) => words!("Act.reviewed", path = path, flow = flow),
        (Kind::Tests, _, Some(flow)) => words!("Act.tested", flow = flow),
        _ => kind_of(*kind),
    }
}

/// An act in the list, as a screen reader says it.
pub(crate) fn line_of(line: &Line) -> SharedString {
    let (at, act) = (moments::within_a_sentence(line.at), title_of(&line.done));
    match line.verdict {
        Verdict::Holds => words!("Acts.holds", at = at, act = act),
        Verdict::Stale => words!("Acts.stale", at = at, act = act),
        Verdict::Differs => words!("Acts.differs", at = at, act = act),
        Verdict::NotJudged => words!("Acts.unjudged", at = at, act = act),
        Verdict::NoEvidence => words!("Acts.none", at = at, act = act),
        Verdict::GraphSilent => words!("Acts.silent", at = at, act = act),
        Verdict::NotKnown => words!("Acts.notKnown", at = at, act = act),
        Verdict::OutsideTheGraph => words!("Acts.outside", at = at, act = act),
    }
}

/// The same in few words, drawn under the act.
pub(crate) fn verdict_of(verdict: Verdict) -> SharedString {
    match verdict {
        Verdict::Holds => words!("Verdict.holds"),
        Verdict::Stale => words!("Verdict.stale"),
        Verdict::Differs => words!("Verdict.differs"),
        Verdict::NotJudged => words!("Verdict.unjudged"),
        Verdict::NoEvidence => words!("Verdict.none"),
        Verdict::GraphSilent => words!("Verdict.silent"),
        Verdict::NotKnown => words!("Verdict.notKnown"),
        Verdict::OutsideTheGraph => words!("Verdict.outside"),
    }
}

/// Whether the person should look at it.
pub(crate) fn is_bad(verdict: Verdict) -> bool {
    matches!(verdict, Verdict::Stale | Verdict::Differs | Verdict::NoEvidence)
}
