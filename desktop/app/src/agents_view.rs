//! The Agents screen, F(desktop.agents.watch): who works in the folder's repository, in whichever worktree, and who
//! has. It reads the record and writes nothing, and it follows the record for as long as it is shown.

use std::{cell::RefCell, rc::Rc, time::Duration};

use delurio_desktop_source::Place;
use delurio_record::Kind;
use gpui_kit::{
    A11ySubtreeBuilder, AnyElement, AnyWindowHandle, App, AppContext as _, Context, Div, Empty, FocusHandle,
    FontWeight, InteractiveElement as _, IntoElement, KeyBinding, ListAlignment, ListSizingBehavior, ListState,
    ParentElement as _, Render, Role, SharedString, Stateful, StatefulInteractiveElement as _, Styled as _, Task,
    Window, accesskit,
    base::{
        TestSupportExt as _,
        actions::{Confirm, SelectDown, SelectFirst, SelectLast, SelectUp},
    },
    component::{ActiveTheme as _, button::Button, live_region::LiveRegion},
    div,
    prelude::FluentBuilder as _,
    px, relative,
};

use crate::{
    agents::{self, Agent, Agents, Following, Status},
    listed::{self, Listed},
    moments,
    rows::{self, Row},
    tongue,
    words::words,
};

/// The key context of the agents' lists.
const LISTS: &str = "DelurioAgents";

/// How often the record is looked at.
const LOOKS: Duration = Duration::from_secs(1);

pub(crate) fn init(cx: &mut App) {
    let here = Some(LISTS);
    cx.bind_keys([
        KeyBinding::new("up", SelectUp, here),
        KeyBinding::new("down", SelectDown, here),
        KeyBinding::new("home", SelectFirst, here),
        KeyBinding::new("end", SelectLast, here),
        KeyBinding::new("enter", Confirm { secondary: false }, here),
        KeyBinding::new("space", Confirm { secondary: false }, here),
    ]);
}

/// Where the flow stands.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Step {
    /// F(desktop.agents.watch) `reading`.
    Reading,
    /// F(desktop.agents.watch) `graphTab`, so far without the graph: the agents, and the one chosen.
    Listed,
    /// F(desktop.agents.watch) `nobody`.
    Nobody,
    /// F(desktop.agents.watch) `unreadable`.
    Unreadable,
}

/// One of the two lists.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Which {
    AtWork,
    Finished,
}

impl Which {
    const BOTH: [Self; 2] = [Self::AtWork, Self::Finished];

    fn id(self) -> &'static str {
        match self {
            Self::AtWork => "agents-at-work",
            Self::Finished => "agents-finished",
        }
    }

    fn name(self) -> SharedString {
        match self {
            Self::AtWork => words!("Agents.atWork"),
            Self::Finished => words!("Agents.finished"),
        }
    }

    /// What it says while nobody is in it.
    fn empty(self) -> SharedString {
        match self {
            Self::AtWork => words!("Agents.noneAtWork"),
            Self::Finished => words!("Agents.noneFinished"),
        }
    }

    fn of(self, agents: &Agents) -> &[Agent] {
        match self {
            Self::AtWork => &agents.at_work,
            Self::Finished => &agents.finished,
        }
    }
}

/// A list as it is drawn. Its rows are in the order of its agents.
struct Shown {
    /// The one stop of Tab's in it.
    keyboard: FocusHandle,
    rows: Rc<Vec<Row>>,
    /// The row the keyboard is on.
    current: usize,
    scroll: ListState,
    /// The rows as the accessibility tree has them, while somebody reads that.
    listed: Rc<RefCell<Listed>>,
}

impl Shown {
    fn new(cx: &App) -> Self {
        Self {
            keyboard: cx.focus_handle().tab_stop(true),
            rows: Rc::default(),
            current: 0,
            scroll: ListState::new(0, ListAlignment::Top, px(200.)),
            listed: Rc::default(),
        }
    }

    /// Lists these rows. The keyboard and what is on screen stay where they are. False when nothing is new in them.
    fn list(&mut self, rows: Vec<Row>) -> bool {
        let is_new = *self.rows != rows;
        if is_new {
            self.current = rows::stay(&self.rows, self.current, &rows);
            listed::follow(&self.scroll, &self.rows, &rows);
            self.rows = Rc::new(rows);
        }
        is_new
    }

    fn place_of(&self, session: &str) -> Option<usize> {
        self.rows.iter().position(|row| row.about == session)
    }
}

/// The Agents screen's content.
pub(crate) struct AgentsView {
    folder: Place,
    window: AnyWindowHandle,
    step: Step,
    agents: Agents,
    /// The session of the agent chosen.
    chosen: Option<SharedString>,
    title: FocusHandle,
    lists: [Shown; 2],
    try_again: FocusHandle,
    /// Reads the record, for as long as the screen is shown.
    following: Option<Task<()>>,
}

impl AgentsView {
    pub(crate) fn new(folder: Place, window: AnyWindowHandle, cx: &Context<'_, Self>) -> Self {
        Self {
            folder,
            window,
            step: Step::Reading,
            agents: Agents::default(),
            chosen: None,
            title: cx.focus_handle(),
            lists: [Shown::new(cx), Shown::new(cx)],
            try_again: cx.focus_handle(),
            following: None,
        }
    }

    /// The screen is shown: what it had stays on it until the record was read again.
    pub(crate) fn show(&mut self, cx: &mut Context<'_, Self>) {
        self.read(cx);
    }

    /// Where the keyboard goes as the screen is shown.
    pub(crate) fn title(&self) -> &FocusHandle {
        &self.title
    }

    /// The screen is left: nothing is read for it any more.
    pub(crate) fn hide(&mut self) {
        self.following = None;
    }

    /// The places the keyboard goes to, one after the other.
    pub(crate) fn places(&self) -> Vec<FocusHandle> {
        match self.step {
            Step::Listed => self.lists.iter().map(|list| list.keyboard.clone()).collect(),
            Step::Unreadable => vec![self.try_again.clone()],
            Step::Reading | Step::Nobody => vec![self.title.clone()],
        }
    }

    /// Says all of it in the language the app speaks now.
    pub(crate) fn speak_anew(&mut self, cx: &mut Context<'_, Self>) {
        self.list(cx);
        cx.notify();
    }

    /// Reads the record, and then looks at it again and again until the screen is left or it cannot be read.
    fn read(&mut self, cx: &mut Context<'_, Self>) {
        if self.step != Step::Listed {
            self.step = Step::Reading;
        }
        cx.notify();
        let Some(record) = agents::record(cx) else {
            self.step = Step::Unreadable;
            return;
        };
        let (folder, window) = (self.folder.path().to_owned(), self.window);
        self.following = Some(cx.spawn(async move |view, cx| {
            let started = cx.background_spawn(async move { Following::start(&record, &folder) });
            let Ok(mut following) = started.await else {
                // a window closed meanwhile shows no record
                let _ = window.update(cx, |_, window, cx| view.update(cx, |view, cx| view.lose(window, cx)));
                return;
            };
            loop {
                let (next, seen) = cx
                    .background_spawn(async move {
                        let seen = following.look();
                        (following, seen)
                    })
                    .await;
                following = next;
                let is_over = seen.is_err();
                let taken = window.update(cx, |_, window, cx| {
                    view.update(cx, |view, cx| match seen {
                        Ok(agents) => view.take(agents, window, cx),
                        Err(_) => view.lose(window, cx),
                    })
                });
                // a window closed meanwhile shows nobody
                if is_over || !matches!(taken, Ok(Ok(()))) {
                    return;
                }
                cx.background_executor().timer(LOOKS).await;
            }
        }));
    }

    /// F(desktop.agents.watch) `RECORD_LOST`, or `FAIL.unreadable`.
    fn lose(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) {
        self.move_on(Step::Unreadable, window, cx);
    }

    /// F(desktop.agents.watch) `RECORD_CHANGED`: takes the agents as they are now. With none told, only time went by.
    fn take(&mut self, agents: Option<Agents>, window: &mut Window, cx: &mut Context<'_, Self>) {
        if let Some(agents) = agents {
            self.agents = agents;
            cx.notify();
        }
        let Some(first) = self.agents.first().map(|agent| agent.session.clone()) else {
            self.chosen = None;
            self.list(cx);
            return self.move_on(Step::Nobody, window, cx);
        };
        // the one chosen stays chosen, also once it has finished
        if self.chosen.as_ref().is_none_or(|chosen| self.agents.get(chosen).is_none()) {
            self.chosen = Some(first);
        }
        let on = self.lists.iter().position(|list| list.keyboard.is_focused(window));
        let was_on = on.and_then(|on| Some(self.lists[on].rows.get(self.lists[on].current)?.about.clone()));
        self.list(cx);
        // the keyboard goes along with an agent that is in the other list now
        if let (Some(on), Some(session)) = (on, was_on)
            && self.lists[on].place_of(&session).is_none()
            && let Some(there) = self.lists[1 - on].place_of(&session)
        {
            self.go_to(Which::BOTH[1 - on], there, cx);
            self.lists[1 - on].keyboard.focus(window, cx);
        }
        self.move_on(Step::Listed, window, cx);
    }

    /// Goes to another state of the flow. The keyboard goes to the title from what is no longer there.
    fn move_on(&mut self, step: Step, window: &mut Window, cx: &mut Context<'_, Self>) {
        if self.step != step {
            let was_there = self.places().iter().any(|place| place.is_focused(window));
            self.step = step;
            if was_there {
                self.title.focus(window, cx);
            }
            cx.notify();
        }
    }

    /// Makes the rows of the agents anew.
    fn list(&mut self, cx: &mut Context<'_, Self>) {
        for (list, which) in self.lists.iter_mut().zip(Which::BOTH) {
            // as time goes by the same agents are told again and again, and mostly in the same words
            if list.list(which.of(&self.agents).iter().map(row).collect()) {
                cx.notify();
            }
        }
    }

    /// F(desktop.agents.watch) `TRY_AGAIN`.
    fn try_again(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) {
        self.title.focus(window, cx);
        self.read(cx);
    }

    /// Moves the keyboard to a row of a list, and the row into view.
    fn go_to(&mut self, which: Which, at: usize, cx: &mut Context<'_, Self>) {
        let list = &mut self.lists[which as usize];
        if at < list.rows.len() {
            list.current = at;
            listed::reveal(&list.scroll, at);
            cx.notify();
        }
    }

    /// F(desktop.agents.watch) `CHOOSE_AGENT`.
    fn choose(&mut self, which: Which, at: usize, cx: &mut Context<'_, Self>) {
        self.go_to(which, at, cx);
        if let Some(row) = self.lists[which as usize].rows.get(at) {
            self.chosen = Some(row.about.clone());
            cx.notify();
        }
    }

    /// An agent as it is drawn. Its node in the accessibility tree is [`Listed`]'s, and says all of this in a sentence.
    fn row(&self, which: Which, at: usize, window: &Window, cx: &Context<'_, Self>) -> AnyElement {
        let Some(agent) = which.of(&self.agents).get(at) else { return Empty.into_any_element() };
        let list = &self.lists[which as usize];
        let has_keyboard = at == list.current && list.keyboard.is_focused(window);
        let is_chosen = self.chosen.as_ref() == Some(&agent.session);
        let muted = || div().truncate().text_xs().text_color(cx.theme().muted_foreground);
        div()
            .id((which.id(), at))
            .test_support()
            .w_full()
            .pr_2()
            .py_2()
            .pl(px(if agent.is_subagent() { 24. } else { 8. }))
            .rounded(cx.theme().radius)
            .border_1()
            .border_color(if has_keyboard { cx.theme().ring } else { cx.theme().transparent })
            .when(is_chosen, |this| this.bg(cx.theme().accent))
            .hover(|style| style.bg(cx.theme().accent))
            .on_click(cx.listener(move |this, _, window, cx| {
                this.lists[which as usize].keyboard.focus(window, cx);
                this.choose(which, at, cx);
            }))
            .child(
                div()
                    .flex()
                    // the one chosen is marked by more than a colour
                    .when(is_chosen, |this| this.child(div().w(px(3.)).mr_2().rounded_full().bg(cx.theme().foreground)))
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(0.))
                            .child(div().truncate().font_weight(FontWeight::SEMIBOLD).child(name(agent)))
                            // the list measures its rows before it knows its width, so none wraps:
                            // the head has the job whole
                            .child(div().truncate().child(job(agent)))
                            .child(muted().child(stands(agent)))
                            .child(muted().child(agent.worktree.clone()))
                            .when(agent.lacks_evidence, |this| {
                                let missing = div().truncate().text_xs().text_color(cx.theme().danger);
                                this.child(missing.child(words!("Agents.lacksEvidence")))
                            }),
                    ),
            )
            .into_any_element()
    }

    /// Puts the rows under the list's node, and answers what is asked of one.
    fn tree_rows(
        &self,
        which: Which,
        window: &Window,
        cx: &Context<'_, Self>,
    ) -> impl FnOnce(&mut A11ySubtreeBuilder<'_>) + use<> {
        let list = &self.lists[which as usize];
        let (listed, rows, current) = (list.listed.clone(), list.rows.clone(), list.current);
        let chosen = self.chosen.as_ref().and_then(|chosen| list.place_of(chosen));
        let (state, scale, view) = (list.scroll.clone(), window.scale_factor(), cx.weak_entity());
        move |builder| {
            listed.borrow_mut().push(&rows, current, chosen, &state, scale, builder);
            let mut on = |action, act: fn(&mut Self, Which, usize, &mut Window, &mut Context<'_, Self>)| {
                let view = view.clone();
                builder.on_child_action(action, move |node, _, window, cx| {
                    // a row outlives its screen by no frame
                    let _ = view.update(cx, |this, cx| {
                        let at = this.lists[which as usize].listed.borrow().row_of(node);
                        if let Some(at) = at {
                            act(this, which, at, window, cx);
                        }
                    });
                });
            };
            on(accesskit::Action::Click, |this, which, at, _, cx| this.choose(which, at, cx));
            on(accesskit::Action::Focus, |this, which, at, window, cx| {
                this.go_to(which, at, cx);
                this.lists[which as usize].keyboard.focus(window, cx);
            });
            on(accesskit::Action::ScrollIntoView, |this, which, at, _, cx| {
                listed::reveal(&this.lists[which as usize].scroll, at);
                cx.notify();
            });
        }
    }

    fn drawn_list(&self, which: Which, window: &Window, cx: &Context<'_, Self>) -> impl IntoElement + use<> {
        let list = &self.lists[which as usize];
        let (is_empty, current, count) = (list.rows.is_empty(), list.current, list.rows.len());
        let (name, empty) = (which.name(), which.empty());
        let row = cx.processor(move |this, at, window, cx| this.row(which, at, window, cx));
        // those at work take the room they need, and the finished what is left
        let sizing = if which == Which::AtWork { ListSizingBehavior::Infer } else { ListSizingBehavior::Auto };
        let drawn = gpui_kit::list(list.scroll.clone(), row).with_sizing_behavior(sizing).w_full();
        div()
            .flex()
            .flex_col()
            .min_h(px(0.))
            .map(|this| if which == Which::AtWork { this.flex_none().max_h(relative(0.6)) } else { this.flex_1() })
            // a screen reader has these words as the list's name
            .child(
                div().flex_none().px_3().pt_3().pb_1().text_sm().font_weight(FontWeight::SEMIBOLD).child(name.clone()),
            )
            .child(
                div()
                    .id(which.id())
                    .role(Role::ListBox)
                    .aria_label(name)
                    .test_support()
                    .key_context(LISTS)
                    .on_action(cx.listener(move |this, _: &Confirm, _, cx| this.choose(which, current, cx)))
                    .on_action(cx.listener(move |this, _: &SelectUp, _, cx| {
                        this.go_to(which, current.saturating_sub(1), cx);
                    }))
                    .on_action(cx.listener(move |this, _: &SelectDown, _, cx| this.go_to(which, current + 1, cx)))
                    .on_action(cx.listener(move |this, _: &SelectFirst, _, cx| this.go_to(which, 0, cx)))
                    .on_action(cx.listener(move |this, _: &SelectLast, _, cx| {
                        this.go_to(which, count.saturating_sub(1), cx);
                    }))
                    .track_focus(&list.keyboard)
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_h(px(0.))
                    .mx_1()
                    .border_1()
                    .border_color(cx.theme().transparent)
                    .text_sm()
                    .map(|this| {
                        if is_empty {
                            return this
                                .aria_description(empty.clone())
                                .focus(|style| style.border_color(cx.theme().ring))
                                .px_2()
                                .text_color(cx.theme().muted_foreground)
                                .child(empty);
                        }
                        this.aria_size_of_set(count)
                            .a11y_synthetic_children(self.tree_rows(which, window, cx))
                            .child(if which == Which::AtWork { drawn.min_h(px(0.)) } else { drawn.h_full() })
                    }),
            )
    }

    /// The agent chosen: what it does, for whom and why, as it said, and where.
    fn head(&self, cx: &Context<'_, Self>) -> Option<impl IntoElement + use<>> {
        let agent = self.agents.get(self.chosen.as_ref()?)?;
        let text = |id: &'static str, text: SharedString| {
            div().id(id).role(Role::Label).aria_value(text.clone()).test_support().child(text)
        };
        let whose = match &agent.person {
            Some(person) => words!("Job.for", agent = name(agent), person = person),
            None => words!("Job.forNobody", agent = name(agent)),
        };
        let why = match &agent.why {
            Some(why) => words!("Job.why", why = why),
            None => words!("Job.whyUnsaid"),
        };
        let stands = match &agent.status {
            Status::Working(..) => text("job-now", words!("Job.now", now = stands(agent))),
            Status::Finished(_) | Status::Gone(_) => text("job-ended", words!("Job.ended", at = ended(agent))),
        };
        let title = match &agent.job {
            // in whatever language the agent wrote it
            Some(job) => tongue::within(tongue::UNKNOWN, heading("job", 2, words!("Job.title", job = job))),
            None => tongue::within(tongue::own(), heading("job", 2, words!("Job.unsaid"))),
        };
        let head = div().id("agent").size_full().overflow_y_scroll().p_6().flex().flex_col().gap_2().text_sm();
        let head = head.child(title).child(text("job-for", whose)).child(text("job-why", why)).child(stands);
        let place = text("job-worktree", words!("Job.worktree", worktree = agent.worktree));
        Some(head.child(place.text_color(cx.theme().muted_foreground)))
    }

    fn content(&self, window: &Window, cx: &Context<'_, Self>) -> AnyElement {
        let beside = || div().px_6().py_2().max_w(px(640.)).flex().flex_col().items_start().gap_3();
        match self.step {
            Step::Reading => beside().child(LiveRegion::new("reading", words!("Agents.reading"))).into_any_element(),
            Step::Nobody => {
                let nobody = words!("Agents.nobody");
                let text = div().id("nobody").role(Role::Label).aria_value(nobody.clone()).test_support();
                beside().child(text.child(nobody)).into_any_element()
            }
            Step::Unreadable => {
                let why = words!("Agents.unreadable");
                let alert = div().id("unreadable").role(Role::Alert).aria_label(why.clone()).test_support();
                let again = Button::new("try-again").label(words!("Agents.tryAgain")).track_focus(&self.try_again);
                beside()
                    .child(alert.text_color(cx.theme().danger).child(why))
                    .child(again.on_click(cx.listener(|this, _, window, cx| this.try_again(window, cx))))
                    .into_any_element()
            }
            Step::Listed => {
                let lists = Which::BOTH.map(|which| self.drawn_list(which, window, cx));
                let side = div().w(px(320.)).flex_none().h_full().flex().flex_col().bg(cx.theme().sidebar);
                let side = side.text_color(cx.theme().sidebar_foreground).border_r_1().border_color(cx.theme().border);
                let chosen = div().flex_1().min_w(px(0.)).children(self.head(cx));
                let both = div().flex_1().min_h(px(0.)).flex().border_t_1().border_color(cx.theme().border);
                both.child(side.children(lists)).child(chosen).into_any_element()
            }
        }
    }
}

impl Render for AgentsView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) -> impl IntoElement {
        if !window.is_a11y_active() {
            for list in &self.lists {
                list.listed.take();
            }
        }
        let title = heading("agents-title", 1, words!("Agents.title")).track_focus(&self.title);
        let content = self.content(window, cx);
        div().size_full().flex().flex_col().child(title.flex_none().px_6().py_3()).child(content)
    }
}

/// A heading, in the accessibility tree too.
pub(crate) fn heading(id: &'static str, level: usize, text: SharedString) -> Stateful<Div> {
    let heading = div().id(id).role(Role::Heading).aria_level(level).aria_label(text.clone());
    let heading = if level == 1 { heading.text_xl() } else { heading.text_lg() };
    heading.font_weight(FontWeight::SEMIBOLD).child(text)
}

/// What a screen reader says of an agent in its list.
fn row(agent: &Agent) -> Row {
    let (name, job, worktree) = (name(agent), job(agent), &agent.worktree);
    let words = match (&agent.status, agent.lacks_evidence) {
        (Status::Working(..), false) => {
            words!("Agents.item", agent = name, job = job, now = stands(agent), worktree = worktree)
        }
        (Status::Working(..), true) => {
            words!("Agents.itemWithoutEvidence", agent = name, job = job, now = stands(agent), worktree = worktree)
        }
        (_, false) => words!("Agents.finishedItem", agent = name, job = job, at = ended(agent), worktree = worktree),
        (_, true) => {
            words!("Agents.finishedWithoutEvidence", agent = name, job = job, at = ended(agent), worktree = worktree)
        }
    };
    Row {
        words,
        about: agent.session.clone(),
        path: SharedString::default(),
        range: lsp_types::Range::default(),
        depth: 0,
        tongue: tongue::own(),
        branch: None,
    }
}

/// The program, and that it is a subagent: with this name `Agents.item` says what the flow's `Agents.subagentItem`
/// does.
fn name(agent: &Agent) -> SharedString {
    if agent.is_subagent() { words!("Agents.subagent", agent = agent.name) } else { agent.name.clone() }
}

fn job(agent: &Agent) -> SharedString {
    agent.job.clone().unwrap_or_else(|| words!("Job.unsaid"))
}

/// What it does now and for how long, or when it finished.
fn stands(agent: &Agent) -> SharedString {
    let Status::Working(kind, since) = &agent.status else {
        return words!("Agents.ended", at = ended(agent));
    };
    let minutes = since.elapsed().unwrap_or_default().as_secs() / 60;
    let span = match minutes {
        0 => words!("Span.underAMinute"),
        1..60 => words!("Span.minutes", count = minutes),
        60..1440 => words!("Span.hours", count = minutes / 60),
        _ => words!("Span.days", count = minutes / 1440),
    };
    match kind {
        Kind::EditsGraph => words!("Now.editsGraph", span = span),
        Kind::ChangesCode => words!("Now.changesCode", span = span),
        Kind::Reviews => words!("Now.reviews", span = span),
        Kind::Tests => words!("Now.tests", span = span),
    }
}

/// When it finished. Of one that went without a word only the last thing it did is known.
fn ended(agent: &Agent) -> SharedString {
    match &agent.status {
        Status::Gone(heard) => words!("Date.after", at = moments::within_a_sentence(*heard)),
        Status::Finished(at) | Status::Working(_, at) => moments::within_a_sentence(*at),
    }
}
