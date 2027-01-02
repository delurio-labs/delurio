//! What is scrolled within a screen and is no list of rows: read by the arrows where it does not fit, with each button
//! in it brought into view as the keyboard comes to it.

use std::{cell::RefCell, collections::BTreeMap, rc::Rc};

use gpui_kit::{
    App, Div, FocusHandle, InteractiveElement as _, IntoElement, KeyBinding, ParentElement as _, Pixels, ScrollHandle,
    SharedString, Stateful, StatefulInteractiveElement as _, Styled as _, Window, actions, canvas,
    component::ActiveTheme as _, div, point, prelude::FluentBuilder as _, px,
};

actions!(
    scrolled,
    [
        /// Shows what is above.
        LineUp,
        /// Shows what is under it.
        LineDown,
    ]
);

const CONTEXT: &str = "DelurioScrolled";
/// How far one press of an arrow scrolls it.
const LINE: Pixels = px(40.);

pub(crate) fn init(cx: &mut App) {
    let here = Some(CONTEXT);
    cx.bind_keys([KeyBinding::new("up", LineUp, here), KeyBinding::new("down", LineDown, here)]);
}

pub(crate) struct Scrolled {
    /// All of it: a stop of Tab's only while some of it is out of sight.
    keyboard: FocusHandle,
    scroll: ScrollHandle,
    /// The keyboard's place at each button, by what the button is about and not by where it stands: another may come
    /// before it.
    buttons: BTreeMap<SharedString, FocusHandle>,
    /// The button that was last brought into view.
    brought: Rc<RefCell<Option<FocusHandle>>>,
}

impl Scrolled {
    pub(crate) fn new(cx: &App) -> Self {
        Self {
            keyboard: cx.focus_handle(),
            scroll: ScrollHandle::new(),
            buttons: BTreeMap::new(),
            brought: Rc::default(),
        }
    }

    /// Where the keyboard goes: all of it, by its first button, or none when there is nothing to do in it.
    pub(crate) fn place(&self) -> Option<(FocusHandle, FocusHandle)> {
        (self.is_cut() || !self.buttons.is_empty()).then(|| (self.keyboard.clone(), self.keyboard.clone()))
    }

    /// Whether some of it was out of sight when it was last drawn.
    fn is_cut(&self) -> bool {
        self.scroll.max_offset().y > px(0.)
    }

    /// Whether the keyboard is on a button that is none of these.
    pub(crate) fn loses_keyboard(&self, buttons: &[SharedString], window: &Window) -> bool {
        self.buttons.iter().any(|(name, button)| button.is_focused(window) && !buttons.contains(name))
    }

    /// Has these buttons, and no other. With none it is not drawn. The keyboard goes from one that is gone to what is
    /// around it, or to `or_else` once that is gone too.
    pub(crate) fn hold(&mut self, buttons: &[SharedString], or_else: &FocusHandle, window: &mut Window, cx: &mut App) {
        let mut before = std::mem::take(&mut self.buttons);
        let kept = |name: &SharedString| {
            let button = before.remove(name).unwrap_or_else(|| cx.focus_handle().tab_stop(true));
            (name.clone(), button)
        };
        self.buttons = buttons.iter().map(kept).collect();
        let is_gone = before.values().any(|button| button.is_focused(window));
        if self.buttons.is_empty() {
            self.scroll = ScrollHandle::new();
            if is_gone || self.keyboard.is_focused(window) {
                or_else.focus(window, cx);
            }
        } else if is_gone {
            self.keyboard.focus(window, cx);
        }
    }

    /// The keyboard's place at a button it holds.
    pub(crate) fn button(&self, name: &str) -> Option<&FocusHandle> {
        self.buttons.get(name)
    }

    /// What is scrolled, in its frame.
    pub(crate) fn frame(&self, whole: Stateful<Div>, window: &Window, cx: &App) -> Stateful<Div> {
        let turn = |by: Pixels| {
            let scroll = self.scroll.clone();
            move |window: &mut Window| {
                let (at, most) = (scroll.offset(), scroll.max_offset().y);
                scroll.set_offset(point(at.x, (at.y + by).clamp(-most, px(0.))));
                window.refresh();
            }
        };
        let (up, down) = (turn(LINE), turn(-LINE));
        let is_place = self.place().is_some() || self.keyboard.is_focused(window);
        whole
            .key_context(CONTEXT)
            .when(is_place, |whole| whole.track_focus(&self.keyboard.clone().tab_stop(self.is_cut())))
            .track_scroll(&self.scroll)
            .overflow_y_scroll()
            .border_1()
            .border_color(cx.theme().transparent)
            .focus(|style| style.border_color(cx.theme().ring))
            .on_action(move |_: &LineUp, window, _| up(window))
            .on_action(move |_: &LineDown, window, _| down(window))
    }

    /// A button in it, which is brought into view once the keyboard comes to it.
    pub(crate) fn around(&self, button: impl IntoElement, place: &FocusHandle) -> Div {
        let (scroll, brought, place) = (self.scroll.clone(), self.brought.clone(), place.clone());
        let follow = move |bounds: gpui_kit::Bounds<Pixels>, window: &mut Window, _: &mut App| {
            let was_brought = brought.borrow().as_ref() == Some(&place);
            if !place.is_focused(window) {
                if was_brought {
                    brought.take();
                }
                return;
            }
            if was_brought {
                return;
            }
            brought.replace(Some(place.clone()));
            let (seen, at) = (scroll.bounds(), scroll.offset());
            let above = seen.top() - bounds.top();
            let under = bounds.bottom() - seen.bottom();
            let by = if above > px(0.) { above } else { -under.max(px(0.)) };
            if by != px(0.) {
                scroll.set_offset(point(at.x, at.y + by));
                window.on_next_frame(|window, _| window.refresh());
            }
        };
        let follow = canvas(follow, |_, (), _, _| {}).absolute().top_0().left_0().size_full();
        div().relative().flex_none().child(button).child(follow)
    }
}
