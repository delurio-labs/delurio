//! The lists of the folder's screens: one stop of Tab's each, gone through by the arrows, with every row in the
//! accessibility tree and only those on screen drawn.

use std::{cell::RefCell, rc::Rc};

use gpui_kit::{
    A11ySubtreeBuilder, AnyElement, App, Context, FocusHandle, InteractiveElement as _, IntoElement, KeyBinding,
    ListAlignment, ListSizingBehavior, ListState, ParentElement, Role, SharedString, StatefulInteractiveElement as _,
    Styled, Window, accesskit,
    base::{
        TestSupportExt as _,
        actions::{Confirm, SelectDown, SelectFirst, SelectLast, SelectUp},
    },
    component::ActiveTheme as _,
    div,
    prelude::FluentBuilder,
    px,
};

use crate::{
    listed::{self, Listed},
    rows::{self, Row},
};

/// The key context of the lists.
const CONTEXT: &str = "DelurioList";

pub(crate) fn init(cx: &mut App) {
    let here = Some(CONTEXT);
    cx.bind_keys([
        KeyBinding::new("up", SelectUp, here),
        KeyBinding::new("down", SelectDown, here),
        KeyBinding::new("home", SelectFirst, here),
        KeyBinding::new("end", SelectLast, here),
        KeyBinding::new("enter", Confirm { secondary: false }, here),
        KeyBinding::new("space", Confirm { secondary: false }, here),
    ]);
}

/// A list as it is drawn. Its rows are in the order of what it lists.
pub(crate) struct Shown {
    /// The one stop of Tab's in it.
    pub(crate) keyboard: FocusHandle,
    pub(crate) rows: Rc<Vec<Row>>,
    /// The row the keyboard is on.
    pub(crate) current: usize,
    pub(crate) scroll: ListState,
    /// The rows as the accessibility tree has them, while somebody reads that.
    listed: Rc<RefCell<Listed>>,
}

impl Shown {
    pub(crate) fn new(cx: &App) -> Self {
        Self {
            keyboard: cx.focus_handle().tab_stop(true),
            rows: Rc::default(),
            current: 0,
            scroll: ListState::new(0, ListAlignment::Top, px(200.)),
            listed: Rc::default(),
        }
    }

    /// What the row at this place is about.
    pub(crate) fn about(&self, at: usize) -> Option<&SharedString> {
        self.rows.get(at).map(|row| &row.about)
    }

    /// Lists these rows. The keyboard and what is on screen stay where they are. False when nothing is new in them.
    pub(crate) fn list(&mut self, rows: Vec<Row>) -> bool {
        let is_new = *self.rows != rows;
        if is_new {
            self.current = rows::stay(&self.rows, self.current, &rows);
            listed::follow(&self.scroll, &self.rows, &rows);
            self.rows = Rc::new(rows);
        }
        is_new
    }

    pub(crate) fn place_of(&self, about: &str) -> Option<usize> {
        self.rows.iter().position(|row| row.about == about)
    }
}

/// A view that has lists.
pub(crate) trait Lists: Sized + 'static {
    /// Says which of them.
    type Which: Copy + 'static;

    fn list(&self, which: Self::Which) -> &Shown;
    fn list_mut(&mut self, which: Self::Which) -> &mut Shown;

    /// The row that is chosen.
    fn chosen_in(&self, which: Self::Which) -> Option<usize>;

    /// The person chooses a row.
    fn choose(&mut self, which: Self::Which, at: usize, window: &mut Window, cx: &mut Context<'_, Self>);

    /// A row as it is drawn, in its frame ([`framed`]). Its node in the accessibility tree is [`Listed`]'s, and says all
    /// of it in a sentence.
    fn row(&self, which: Self::Which, at: usize, window: &Window, cx: &Context<'_, Self>) -> AnyElement;
}

/// Moves the keyboard to a row of a list, and the row into view.
pub(crate) fn go_to<V: Lists>(view: &mut V, which: V::Which, at: usize, cx: &mut Context<'_, V>) {
    let list = view.list_mut(which);
    if at < list.rows.len() {
        list.current = at;
        listed::reveal(&list.scroll, at);
        cx.notify();
    }
}

/// A row's frame, which is chosen by the pointer. The one chosen is marked by more than a colour.
pub(crate) fn framed<V: Lists>(
    which: V::Which,
    id: &'static str,
    at: usize,
    has_keyboard: bool,
    is_chosen: bool,
    cx: &Context<'_, V>,
) -> impl IntoElement + ParentElement + Styled + FluentBuilder + use<V> {
    div()
        .id((id, at))
        .test_support()
        .w_full()
        .pr_2()
        .py_2()
        .pl_2()
        .flex()
        .rounded(cx.theme().radius)
        .border_1()
        .border_color(if has_keyboard { cx.theme().ring } else { cx.theme().transparent })
        .when(is_chosen, |this| this.bg(cx.theme().accent))
        .hover(|style| style.bg(cx.theme().accent))
        .on_click(cx.listener(move |this, _, window, cx| {
            this.list(which).keyboard.clone().focus(window, cx);
            this.choose(which, at, window, cx);
        }))
        .when(is_chosen, |this| this.child(div().w(px(3.)).mr_2().rounded_full().bg(cx.theme().foreground)))
}

/// Puts the rows under the list's node, and answers what is asked of one.
fn tree_rows<V: Lists>(
    view: &V,
    which: V::Which,
    window: &Window,
    cx: &Context<'_, V>,
) -> impl FnOnce(&mut A11ySubtreeBuilder<'_>) + use<V> {
    let list = view.list(which);
    let (listed, rows, current) = (list.listed.clone(), list.rows.clone(), list.current);
    let chosen = view.chosen_in(which);
    let (state, scale, view) = (list.scroll.clone(), window.scale_factor(), cx.weak_entity());
    move |builder| {
        listed.borrow_mut().push(&rows, current, chosen, &state, scale, builder);
        let mut on = |action, act: fn(&mut V, V::Which, usize, &mut Window, &mut Context<'_, V>)| {
            let view = view.clone();
            builder.on_child_action(action, move |node, _, window, cx| {
                // a row outlives its screen by no frame
                let _ = view.update(cx, |this, cx| {
                    let at = this.list(which).listed.borrow().row_of(node);
                    if let Some(at) = at {
                        act(this, which, at, window, cx);
                    }
                });
            });
        };
        on(accesskit::Action::Click, V::choose);
        on(accesskit::Action::Focus, |this, which, at, window, cx| {
            go_to(this, which, at, cx);
            this.list(which).keyboard.clone().focus(window, cx);
        });
        on(accesskit::Action::ScrollIntoView, |this, which, at, _, cx| {
            listed::reveal(&this.list(which).scroll, at);
            cx.notify();
        });
    }
}

/// A list. While nothing is in it, it says `empty`. One that `fills` has the room that is left, and another takes what
/// its rows need.
#[expect(clippy::too_many_arguments, reason = "each is said once, where a list is drawn")]
pub(crate) fn drawn<V: Lists>(
    view: &V,
    which: V::Which,
    id: &'static str,
    name: SharedString,
    empty: SharedString,
    fills: bool,
    window: &Window,
    cx: &Context<'_, V>,
) -> impl IntoElement + use<V> {
    let list = view.list(which);
    let (is_empty, current, count) = (list.rows.is_empty(), list.current, list.rows.len());
    let row = cx.processor(move |this: &mut V, at, window, cx| this.row(which, at, window, cx));
    let sizing = if fills { ListSizingBehavior::Auto } else { ListSizingBehavior::Infer };
    let drawn = gpui_kit::list(list.scroll.clone(), row).with_sizing_behavior(sizing).w_full();
    div()
        .id(id)
        .role(Role::ListBox)
        .aria_label(name)
        .test_support()
        .key_context(CONTEXT)
        .on_action(cx.listener(move |this, _: &Confirm, window, cx| this.choose(which, current, window, cx)))
        .on_action(cx.listener(move |this, _: &SelectUp, _, cx| go_to(this, which, current.saturating_sub(1), cx)))
        .on_action(cx.listener(move |this, _: &SelectDown, _, cx| go_to(this, which, current + 1, cx)))
        .on_action(cx.listener(move |this, _: &SelectFirst, _, cx| go_to(this, which, 0, cx)))
        .on_action(cx.listener(move |this, _: &SelectLast, _, cx| go_to(this, which, count.saturating_sub(1), cx)))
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
            this.aria_size_of_set(count).a11y_synthetic_children(tree_rows(view, which, window, cx)).child(if fills {
                drawn.h_full()
            } else {
                drawn.min_h(px(0.))
            })
        })
}

impl Shown {
    /// The accessibility tree is read by nobody: what was kept for it goes.
    pub(crate) fn forget_tree(&self) {
        self.listed.take();
    }
}
