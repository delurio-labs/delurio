//! The Agents screen, F(desktop.agents.watch): who works in the folder's repository, in whichever worktree, and who
//! has; of the one chosen its job, the graph it works on ([`AgentGraph`]) and what it did ([`ActView`]). It reads the record and writes nothing,
//! and it follows the record for as long as it is shown.

use std::time::Duration;

use delurio_desktop_source::Place;
use delurio_record::Kind;
use gpui_kit::{
    AnyElement, AnyWindowHandle, App, AppContext as _, Context, Div, Empty, Entity, FocusHandle, FontWeight,
    InteractiveElement as _, IntoElement, ParentElement, Render, Role, SharedString, Stateful,
    StatefulInteractiveElement as _, Styled, Task, Window,
    base::{self, TestSupportExt as _},
    component::{ActiveTheme as _, button::Button, live_region::LiveRegion},
    div,
    prelude::FluentBuilder,
    px, relative,
};

use crate::{
    act_view::{self, ActView, Said},
    acts::Line,
    agent_graph::{AgentGraph, Opened, Titled},
    agents::{self, Agent, Agents, Following, Status, Work},
    lists::{self, Lists, Shown},
    moments,
    rows::Row,
    scrolled::Scrolled,
    tongue,
    words::words,
};

/// How often the record is looked at.
const LOOKS: Duration = Duration::from_secs(1);

/// Where the flow stands.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Step {
    /// F(desktop.agents.watch) `reading`.
    Reading,
    /// F(desktop.agents.watch) `graphTab`: the agents, and the one chosen with its graph.
    Listed,
    /// F(desktop.agents.watch) `nobody`.
    Nobody,
    /// F(desktop.agents.watch) `unreadable`.
    Unreadable,
}

/// One of the lists.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Which {
    AtWork,
    Finished,
    /// The graphs the agent chosen works on, when they are several.
    Graphs,
    /// What the agent chosen did.
    Acts,
}

/// What is shown of the agent chosen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Tab {
    /// F(desktop.agents.watch) `graphTab`.
    Graph,
    /// F(desktop.agents.watch) `actsTab`.
    Acts,
}

impl Which {
    /// The agents' own.
    const BOTH: [Self; 2] = [Self::AtWork, Self::Finished];

    fn id(self) -> &'static str {
        match self {
            Self::AtWork => "agents-at-work",
            Self::Finished => "agents-finished",
            Self::Graphs => "agent-graphs",
            Self::Acts => "agent-acts",
        }
    }

    fn name(self) -> SharedString {
        match self {
            Self::AtWork => words!("Agents.atWork"),
            Self::Finished => words!("Agents.finished"),
            Self::Graphs => words!("Graph.several"),
            Self::Acts => words!("Acts.list"),
        }
    }

    /// What it says while nobody is in it.
    fn empty(self) -> SharedString {
        match self {
            Self::AtWork => words!("Agents.noneAtWork"),
            Self::Finished => words!("Agents.noneFinished"),
            // they are there only with some in them
            Self::Graphs | Self::Acts => SharedString::default(),
        }
    }

    fn of(self, agents: &Agents) -> &[Agent] {
        match self {
            Self::AtWork => &agents.at_work,
            Self::Finished => &agents.finished,
            Self::Graphs | Self::Acts => &[],
        }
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
    /// The graph shown of that agent, by its flow's id. It stays when the agent goes on to another.
    flow: Option<SharedString>,
    graph: Entity<AgentGraph>,
    /// It stays when another agent is chosen.
    tab: Tab,
    /// The act picked. Until one is, it is the newest, and then that one stays.
    picked: Option<SharedString>,
    act: Entity<ActView>,
    title: FocusHandle,
    /// What is said of the agent chosen, as it is scrolled.
    head: Scrolled,
    lists: [Shown; 4],
    try_again: FocusHandle,
    /// Reads the record, for as long as the screen is shown.
    following: Option<Task<()>>,
}

impl AgentsView {
    pub(crate) fn new(folder: Place, window: AnyWindowHandle, cx: &mut Context<'_, Self>) -> Self {
        let graph = cx.new(|cx| AgentGraph::new(&folder, cx));
        // what the graphs are called is read after the record
        cx.subscribe(&graph, |this, _, _: &Titled, cx| this.relist(cx)).detach();
        cx.subscribe(&graph, |this, _, Opened(act): &Opened, cx| this.open_act(act.clone(), cx)).detach();
        let act = cx.new(|cx| ActView::new(&folder, cx));
        cx.subscribe(&act, |this, act, said: &Said, cx| match said {
            Said::Told => {
                // an act that is gone from the record is picked no more
                this.picked = act.read(cx).shown().cloned();
                this.relist(cx);
            }
            Said::GoTo { flow, step } => this.go_to_step(flow.clone(), step.clone(), cx),
        })
        .detach();
        Self {
            folder,
            window,
            step: Step::Reading,
            agents: Agents::default(),
            chosen: None,
            flow: None,
            graph,
            tab: Tab::Graph,
            picked: None,
            act,
            title: cx.focus_handle(),
            head: Scrolled::new(cx),
            lists: std::array::from_fn(|_| Shown::new(cx)),
            try_again: cx.focus_handle(),
            following: None,
        }
    }

    /// The screen is shown: what it had stays on it until the record was read again.
    pub(crate) fn show(&mut self, cx: &mut Context<'_, Self>) {
        self.read(cx);
    }

    /// The screen is opened on an agent, by its session, with a graph it is on (F(desktop.graphs.overview) `OPEN_AGENT`).
    pub(crate) fn open(&mut self, session: SharedString, flow: SharedString, cx: &mut Context<'_, Self>) {
        (self.chosen, self.flow, self.picked, self.tab) = (Some(session), Some(flow), None, Tab::Graph);
        // it may be one that the last look had not
        if self.step == Step::Listed && self.agent().is_some() {
            self.show_work(cx);
        }
        self.relist(cx);
        cx.notify();
    }

    /// Where the keyboard goes as the screen is shown.
    pub(crate) fn title(&self) -> &FocusHandle {
        &self.title
    }

    /// The screen is left: nothing is read for it any more.
    pub(crate) fn hide(&mut self, cx: &mut Context<'_, Self>) {
        self.following = None;
        self.graph.update(cx, |graph, _| graph.hide());
        self.act.update(cx, |act, _| act.hide());
    }

    /// The places the keyboard goes to, one after the other, each with what takes it there.
    pub(crate) fn places(&self, cx: &App) -> Vec<(FocusHandle, FocusHandle)> {
        let alone = |place: &FocusHandle| (place.clone(), place.clone());
        match self.step {
            Step::Listed => {
                let (agents, rest) = self.lists.split_at(Which::BOTH.len());
                let [graphs, acts] = rest else { unreachable!("there are four lists") };
                let agents = agents.iter().map(|list| alone(&list.keyboard)).chain(self.head.place());
                match self.tab {
                    Tab::Graph => {
                        let graphs = self.has_choice().then(|| alone(&graphs.keyboard));
                        agents.chain(graphs).chain(self.graph.read(cx).places(cx)).collect()
                    }
                    Tab::Acts => agents.chain([alone(&acts.keyboard), self.act.read(cx).place()]).collect(),
                }
            }
            Step::Unreadable => vec![alone(&self.try_again)],
            Step::Reading | Step::Nobody => vec![alone(&self.title)],
        }
    }

    fn agent(&self) -> Option<&Agent> {
        self.agents.get(self.chosen.as_ref()?)
    }

    /// Whether the agent chosen works on several graphs.
    fn has_choice(&self) -> bool {
        self.agent().is_some_and(|agent| agent.works.len() > 1)
    }

    /// Has the work of the agent chosen shown, in the tab that is open.
    fn show_work(&mut self, cx: &mut Context<'_, Self>) {
        match self.tab {
            Tab::Graph => {
                self.act.update(cx, |act, _| act.hide());
                self.show_graph(cx);
            }
            Tab::Acts => {
                self.graph.update(cx, |graph, _| graph.hide());
                let (Some(session), all) = (&self.chosen, &self.agents.acts) else { return };
                self.act.update(cx, |act, cx| act.show(session, all, self.picked.as_ref(), cx));
            }
        }
    }

    /// F(desktop.agents.watch) `SHOW_GRAPH`, or `SHOW_ACTS`: then the newest act is picked.
    fn show_tab(&mut self, tab: Tab, cx: &mut Context<'_, Self>) {
        if self.tab != tab {
            (self.tab, self.picked) = (tab, None);
            self.show_work(cx);
            self.relist(cx);
            cx.notify();
        }
    }

    /// F(desktop.agents.watch) `OPEN_ACT`.
    fn open_act(&mut self, act: SharedString, cx: &mut Context<'_, Self>) {
        (self.tab, self.picked) = (Tab::Acts, Some(act));
        self.show_work(cx);
        self.relist(cx);
        self.act.update(cx, ActView::take_keyboard);
        cx.notify();
    }

    /// F(desktop.agents.watch) `GO_TO_STEP`.
    fn go_to_step(&mut self, flow: SharedString, step: SharedString, cx: &mut Context<'_, Self>) {
        (self.tab, self.flow) = (Tab::Graph, Some(flow));
        self.show_work(cx);
        self.relist(cx);
        self.graph.update(cx, |graph, cx| graph.open(step, cx));
        cx.notify();
    }

    /// Has the graph of the agent chosen shown: the one it was at last, unless another was shown of it.
    fn show_graph(&mut self, cx: &mut Context<'_, Self>) {
        let Some(agent) = self.agent().cloned() else { return };
        let shown = self.flow.as_ref().and_then(|flow| agent.work_on(flow)).or_else(|| agent.last_work());
        self.flow = shown.map(|work| work.flow.clone());
        self.graph.update(cx, |graph, cx| graph.show(&agent.session, name(&agent), shown, cx));
    }

    /// Says all of it in the language the app speaks now.
    pub(crate) fn speak_anew(&mut self, cx: &mut Context<'_, Self>) {
        self.relist(cx);
        if let Some(name) = self.agent().map(name) {
            self.graph.update(cx, |graph, cx| graph.speak_anew(name, cx));
        }
        self.act.update(cx, |_, cx| cx.notify());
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
        match agents {
            Some(agents) => self.agents = agents,
            None if self.step == Step::Listed => return,
            None => {}
        }
        cx.notify();
        let Some(first) = self.agents.first().map(|agent| agent.session.clone()) else {
            (self.chosen, self.flow, self.picked) = (None, None, None);
            self.relist(cx);
            return self.move_on(Step::Nobody, window, cx);
        };
        // the one chosen stays chosen, also once it has finished
        if self.chosen.as_ref().is_none_or(|chosen| self.agents.get(chosen).is_none()) {
            (self.chosen, self.flow, self.picked) = (Some(first), None, None);
        }
        let was_in_work = self.places(cx).iter().skip(2).any(|(place, _)| place.contains_focused(window, cx));
        self.show_work(cx);
        let on = self.lists.iter().take(2).position(|list| list.keyboard.is_focused(window));
        let was_on = on.and_then(|on| self.lists[on].about(self.lists[on].current).cloned());
        self.relist(cx);
        // the keyboard goes along with an agent that is in the other list now
        if let (Some(on), Some(session)) = (on, was_on)
            && self.lists[on].place_of(&session).is_none()
            && let Some(there) = self.lists[1 - on].place_of(&session)
        {
            lists::go_to(self, Which::BOTH[1 - on], there, cx);
            self.lists[1 - on].keyboard.focus(window, cx);
        }
        // an erased record may have taken what it was on
        if was_in_work && !self.places(cx).iter().any(|(place, _)| place.contains_focused(window, cx)) {
            self.title.focus(window, cx);
        }
        self.move_on(Step::Listed, window, cx);
    }

    /// Goes to another state of the flow. The keyboard goes to the title from what is no longer there.
    fn move_on(&mut self, step: Step, window: &mut Window, cx: &mut Context<'_, Self>) {
        if self.step != step {
            let was_there = self.places(cx).iter().any(|(place, _)| place.contains_focused(window, cx));
            self.step = step;
            if was_there {
                self.title.focus(window, cx);
            }
            cx.notify();
        }
    }

    /// Makes the rows of the agents anew.
    fn relist(&mut self, cx: &mut Context<'_, Self>) {
        for (list, which) in self.lists.iter_mut().zip(Which::BOTH) {
            // as time goes by the same agents are told again and again, and mostly in the same words
            if list.list(which.of(&self.agents).iter().map(row).collect()) {
                cx.notify();
            }
        }
        let graph = self.graph.read(cx);
        let works = self.agent().map_or_default(|agent| agent.works.clone());
        let rows = works.iter().map(|work| row_of(work, graph.title_of(&work.flow))).collect();
        let is_other = self.lists[Which::Graphs as usize].list(rows);
        let acts = self.act.read(cx).lines().iter().map(row_of_act).collect();
        if self.lists[Which::Acts as usize].list(acts) || is_other {
            cx.notify();
        }
    }

    /// F(desktop.agents.watch) `TRY_AGAIN`.
    fn try_again(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) {
        self.title.focus(window, cx);
        self.read(cx);
    }

    fn drawn_list(&self, which: Which, window: &Window, cx: &Context<'_, Self>) -> impl IntoElement + use<> {
        let drawn = match which {
            Which::AtWork => div().flex_none().max_h(relative(0.6)),
            // these have the room that is left, and the others take what they need
            Which::Finished | Which::Acts => div().flex_1(),
            Which::Graphs => div().flex_none().max_h(relative(0.25)),
        };
        let takes_rest = matches!(which, Which::Finished | Which::Acts);
        let name = which.name();
        // a screen reader has these words as the list's name
        let title = div().flex_none().px_3().pt_3().pb_1().text_sm().font_weight(FontWeight::SEMIBOLD);
        let list = lists::drawn(self, which, which.id(), name.clone(), which.empty(), takes_rest, window, cx);
        drawn.flex().flex_col().min_h(px(0.)).child(title.child(name)).child(list)
    }

    /// The agent chosen: what it does, for whom and why, as it said, and where.
    fn head(&self, window: &Window, cx: &Context<'_, Self>) -> Option<impl IntoElement + use<>> {
        let agent = self.agent()?;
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
        let head = div().id("agent").role(Role::Group).aria_label(name(agent));
        let head = self.head.frame(head, window, cx).flex_none().max_h(relative(0.35)).px_4().py_3().text_sm();
        let head = head.flex().flex_col().gap_1();
        let head = head.child(title).child(text("job-for", whose)).child(text("job-why", why)).child(stands);
        let place = text("job-worktree", words!("Job.worktree", worktree = agent.worktree));
        Some(head.child(place.text_color(cx.theme().muted_foreground)))
    }

    /// The tabs of the agent chosen: its graph, and what it did.
    fn tabs(&self, cx: &Context<'_, Self>) -> impl IntoElement + use<> {
        let acts = self.agent().map_or(0, |agent| agent.acts);
        let all = [(Tab::Graph, words!("Tabs.graph")), (Tab::Acts, words!("Tabs.acts", count = acts))];
        let count = all.len();
        let tab = |(at, (tab, name)): (usize, (Tab, SharedString))| {
            let is_shown = tab == self.tab;
            base::Tab::new(("agent-tab", at))
                .selected(is_shown)
                .set_position(at + 1, count)
                .accessibility_label(name.clone())
                .px_2()
                .py(px(3.))
                .rounded(cx.theme().radius)
                .border_1()
                .border_color(cx.theme().transparent)
                .text_sm()
                // which one is shown is not said by colour alone
                .when(is_shown, |tab| tab.bg(cx.theme().accent).border_color(cx.theme().foreground))
                .hover(|style| style.bg(cx.theme().accent))
                .focus(|style| style.border_color(cx.theme().ring))
                .child(name)
                .on_click(cx.listener(move |this, _, _, cx| this.show_tab(tab, cx)))
        };
        let tabs = base::Tabs::new("agent-tabs").aria_label(words!("Tabs.name"));
        tabs.flex().flex_none().gap_1().px_4().pb_2().children(all.into_iter().enumerate().map(tab))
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
                let chosen = div().flex_1().min_w(px(0.)).h_full().flex().flex_col();
                let chosen = chosen.children(self.head(window, cx)).child(self.tabs(cx));
                let chosen = match self.tab {
                    Tab::Graph => {
                        let graphs = self.has_choice().then(|| self.drawn_list(Which::Graphs, window, cx));
                        chosen.children(graphs).child(div().flex_1().min_h(px(0.)).child(self.graph.clone()))
                    }
                    Tab::Acts => {
                        let acts = div().w(px(260.)).flex_none().h_full().flex().flex_col().border_r_1();
                        let acts = acts.border_color(cx.theme().border).child(self.drawn_list(Which::Acts, window, cx));
                        let act = div().flex_1().min_w(px(0.)).h_full().child(self.act.clone());
                        let both = div().flex_1().min_h(px(0.)).flex().border_t_1().border_color(cx.theme().border);
                        chosen.child(both.child(acts).child(act))
                    }
                };
                let both = div().flex_1().min_h(px(0.)).flex().border_t_1().border_color(cx.theme().border);
                both.child(side.children(lists)).child(chosen).into_any_element()
            }
        }
    }
}

impl Lists for AgentsView {
    type Which = Which;

    fn list(&self, which: Which) -> &Shown {
        &self.lists[which as usize]
    }

    fn list_mut(&mut self, which: Which) -> &mut Shown {
        &mut self.lists[which as usize]
    }

    /// F(desktop.agents.watch) `CHOOSE_AGENT`, or `CHOOSE_GRAPH`.
    fn choose(&mut self, which: Which, at: usize, _: &mut Window, cx: &mut Context<'_, Self>) {
        lists::go_to(self, which, at, cx);
        let Some(about) = self.lists[which as usize].about(at).cloned() else { return };
        match which {
            Which::Graphs => self.flow = Some(about),
            Which::Acts => self.picked = Some(about),
            Which::AtWork | Which::Finished if self.chosen.as_ref() == Some(&about) => {}
            Which::AtWork | Which::Finished => (self.chosen, self.flow, self.picked) = (Some(about), None, None),
        }
        self.show_work(cx);
        self.relist(cx);
        cx.notify();
    }

    fn chosen_in(&self, which: Which) -> Option<usize> {
        let chosen = match which {
            Which::Graphs => &self.flow,
            Which::Acts => &self.picked,
            Which::AtWork | Which::Finished => &self.chosen,
        };
        chosen.as_ref().and_then(|chosen| self.lists[which as usize].place_of(chosen))
    }

    fn row(&self, which: Which, at: usize, window: &Window, cx: &Context<'_, Self>) -> AnyElement {
        let list = &self.lists[which as usize];
        let has_keyboard = at == list.current && list.keyboard.is_focused(window);
        let is_chosen = self.chosen_in(which) == Some(at);
        if which == Which::Graphs {
            let Some(row) = list.rows.get(at) else { return Empty.into_any_element() };
            return lists::framed(which, which.id(), at, has_keyboard, is_chosen, cx)
                .child(row.words.clone())
                .into_any_element();
        }
        let muted = || div().truncate().text_xs().text_color(cx.theme().muted_foreground);
        if which == Which::Acts {
            let Some(line) = self.act.read(cx).lines().get(at) else { return Empty.into_any_element() };
            let act = div().truncate().child(act_view::title_of(&line.done));
            let whole =
                div().flex_1().min_w(px(0.)).child(act).child(muted().child(moments::within_a_sentence(line.at)));
            let verdict = muted().when(act_view::is_bad(line.verdict), |this| this.text_color(cx.theme().danger));
            let whole = whole.child(verdict.child(act_view::verdict_of(line.verdict)));
            return lists::framed(which, which.id(), at, has_keyboard, is_chosen, cx).child(whole).into_any_element();
        }
        let Some(agent) = which.of(&self.agents).get(at) else { return Empty.into_any_element() };
        lists::framed(which, which.id(), at, has_keyboard, is_chosen, cx)
            .when(agent.is_subagent(), Styled::pl_6)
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
            )
            .into_any_element()
    }
}

impl Render for AgentsView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) -> impl IntoElement {
        if !window.is_a11y_active() {
            for list in &self.lists {
                list.forget_tree();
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

/// What a screen reader says of a graph in the list of an agent's.
fn row_of(work: &Work, title: Option<&SharedString>) -> Row {
    let words = title.map_or_else(|| work.flow.clone(), |title| words!("Graph.item", title = title, flow = work.flow));
    Row {
        words,
        about: work.flow.clone(),
        path: SharedString::default(),
        range: lsp_types::Range::default(),
        depth: 0,
        tongue: tongue::UNKNOWN,
        branch: None,
    }
}

/// What a screen reader says of an act in the list.
fn row_of_act(line: &Line) -> Row {
    Row {
        words: act_view::line_of(line),
        about: line.id.clone(),
        path: SharedString::default(),
        range: lsp_types::Range::default(),
        depth: 0,
        tongue: tongue::own(),
        branch: None,
    }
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
