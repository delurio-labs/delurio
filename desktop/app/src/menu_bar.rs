//! The menu bar the window draws on Linux and Windows, by WAI-ARIA's menu bar pattern: one stop in the Tab order,
//! Left and Right between the menus, Down or Enter to open one, Escape back to where the person was.
//!
//! gpui-kit's own bar gives its menus the role of buttons, and once it is reached by keyboard it sends a command to
//! itself instead of the view the person came from. Its popup menu does both right and is used here.

use gpui_kit::{
    App, ClickEvent, Context, DismissEvent, Entity, FocusHandle, Focusable as _, InteractiveElement as _, IntoElement,
    KeyBinding, MouseButton, ParentElement as _, Render, Role, StatefulInteractiveElement as _, Styled as _,
    Subscription, Window, anchored,
    base::{
        TestSupportExt as _,
        actions::{Cancel, SelectDown, SelectFirst, SelectLast, SelectLeft, SelectRight},
    },
    component::{
        ActiveTheme as _,
        menu::{PopupMenu, PopupMenuItem},
    },
    deferred, div,
    prelude::FluentBuilder as _,
    px,
};

use crate::{
    commands::{Entry, MenuModel},
    words::words,
};

const CONTEXT: &str = "DelurioMenuBar";

pub(crate) struct MenuBar {
    /// The window's menus as they are now.
    menus: fn(&App) -> Vec<MenuModel>,
    /// What takes the focus on each menu's name.
    names: Vec<FocusHandle>,
    /// The menu Tab stops at: the last one the keyboard was on.
    current: usize,
    open: Option<Open>,
    /// Where the person was before they came to the bar: its commands go there.
    came_from: Option<FocusHandle>,
}

struct Open {
    menu: usize,
    popup: Entity<PopupMenu>,
    _dismissed: Subscription,
}

impl MenuBar {
    pub(crate) fn new(menus: fn(&App) -> Vec<MenuModel>, cx: &mut Context<'_, Self>) -> Self {
        let here = Some(CONTEXT);
        cx.bind_keys([
            KeyBinding::new("left", SelectLeft, here),
            KeyBinding::new("right", SelectRight, here),
            KeyBinding::new("home", SelectFirst, here),
            KeyBinding::new("end", SelectLast, here),
            KeyBinding::new("down", SelectDown, here),
            KeyBinding::new("escape", Cancel, here),
        ]);
        let names = menus(cx).into_iter().map(|_| cx.focus_handle()).collect();
        Self { menus, names, current: 0, open: None, came_from: None }
    }

    /// Moves the keyboard to the first menu, unopened.
    pub(crate) fn enter(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) {
        self.remember(window, cx);
        self.move_to(0, window, cx);
    }

    /// Keeps where the person is, unless that is the bar itself.
    fn remember(&mut self, window: &Window, cx: &Context<'_, Self>) {
        if self.open.is_none() && !self.names.iter().any(|name| name.is_focused(window)) {
            self.came_from = window.focused(cx);
        }
    }

    fn move_to(&mut self, menu: usize, window: &mut Window, cx: &mut Context<'_, Self>) {
        self.current = menu;
        if self.open.is_some() {
            self.open(menu, window, cx);
        } else {
            self.names[menu].focus(window, cx);
        }
        cx.notify();
    }

    fn step(&mut self, by: usize, window: &mut Window, cx: &mut Context<'_, Self>) {
        self.move_to((self.current + by) % self.names.len(), window, cx);
    }

    /// Home and End, on the bar alone: in an open menu they are about its items, not about another menu.
    fn jump(&mut self, menu: usize, window: &mut Window, cx: &mut Context<'_, Self>) {
        if self.open.is_none() {
            self.move_to(menu, window, cx);
        }
    }

    fn open(&mut self, menu: usize, window: &mut Window, cx: &mut Context<'_, Self>) {
        let Some(model) = (self.menus)(cx).into_iter().nth(menu) else { return };
        let target = self.came_from.clone().unwrap_or_else(|| self.names[menu].clone());
        let popup = PopupMenu::build(window, cx, |popup, _, _| {
            let popup = popup.accessibility_label(model.name).action_context(target);
            model.entries.into_iter().fold(popup, |popup, entry| match entry {
                Entry::Command(name, action) => popup.item(PopupMenuItem::new(name).action(action)),
                Entry::Choice(name, checked, action) => popup.menu_with_check(name, checked, action),
                Entry::Separator => popup.separator(),
            })
        });
        let dismissed = cx.subscribe(&popup, |this, popup, _: &DismissEvent, cx| {
            // the menu that closes may already have given way to the next one
            if this.open.as_ref().is_some_and(|open| open.popup == popup) {
                this.open = None;
                cx.notify();
            }
        });
        popup.focus_handle(cx).focus(window, cx);
        self.current = menu;
        self.open = Some(Open { menu, popup, _dismissed: dismissed });
        cx.notify();
    }

    /// Closes the menu, and leaves the bar for where the person was.
    fn leave(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) {
        self.open = None;
        if let Some(before) = self.came_from.clone() {
            before.focus(window, cx);
        }
        cx.notify();
    }

    fn is_open(&self, menu: usize) -> bool {
        self.open.as_ref().is_some_and(|open| open.menu == menu)
    }

    fn toggle(&mut self, menu: usize, window: &mut Window, cx: &mut Context<'_, Self>) {
        if self.is_open(menu) {
            self.leave(window, cx);
        } else {
            self.open(menu, window, cx);
        }
    }
}

impl Render for MenuBar {
    fn render(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) -> impl IntoElement {
        // every move of the keyboard draws the window again, so this sees where Tab came from
        self.remember(window, cx);

        div()
            .id("menu-bar")
            .role(Role::MenuBar)
            .aria_label(words!("Menu.name"))
            .test_support()
            .key_context(CONTEXT)
            .on_action(cx.listener(|this, _: &SelectRight, window, cx| this.step(1, window, cx)))
            .on_action(cx.listener(|this, _: &SelectLeft, window, cx| this.step(this.names.len() - 1, window, cx)))
            .on_action(cx.listener(|this, _: &SelectFirst, window, cx| this.jump(0, window, cx)))
            .on_action(cx.listener(|this, _: &SelectLast, window, cx| this.jump(this.names.len() - 1, window, cx)))
            .on_action(cx.listener(|this, _: &SelectDown, window, cx| this.open(this.current, window, cx)))
            .on_action(cx.listener(|this, _: &Cancel, window, cx| this.leave(window, cx)))
            .flex()
            .flex_none()
            .gap_1()
            .px_1()
            .py(px(2.))
            .border_b_1()
            .border_color(cx.theme().border)
            .bg(cx.theme().title_bar)
            .children((self.menus)(cx).into_iter().map(|menu| menu.name).zip(&self.names).enumerate().map(
                |(menu, (name, handle))| {
                    let is_open = self.is_open(menu);
                    let handle = handle.clone().tab_stop(menu == self.current);
                    div()
                        .id(("menu", menu))
                        .role(Role::MenuItem)
                        .aria_label(name.clone())
                        .aria_expanded(is_open)
                        // counted from 0, as AccessKit does
                        .aria_position_in_set(menu)
                        .aria_size_of_set(self.names.len())
                        .test_support()
                        .track_focus(&handle)
                        .relative()
                        .px_2()
                        .py(px(2.))
                        .rounded(cx.theme().radius)
                        .border_1()
                        .border_color(cx.theme().transparent)
                        .focus(|style| style.border_color(cx.theme().ring))
                        .hover(|style| style.bg(cx.theme().accent))
                        .when(is_open, |this| this.bg(cx.theme().accent))
                        .child(name)
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(move |this, _, window, cx| {
                                // the focus stays where it is, so the menu's commands go there
                                window.prevent_default();
                                cx.stop_propagation();
                                this.toggle(menu, window, cx);
                            }),
                        )
                        // Enter, Space and a screen reader's press; the mouse has already opened it
                        .on_click(cx.listener(move |this, click: &ClickEvent, window, cx| {
                            if !matches!(click, ClickEvent::Mouse(_)) {
                                this.toggle(menu, window, cx);
                            }
                        }))
                        .on_hover(cx.listener(move |this, hovered: &bool, window, cx| {
                            if *hovered && this.open.is_some() && !this.is_open(menu) {
                                this.open(menu, window, cx);
                            }
                        }))
                        .children(self.open.as_ref().filter(|open| open.menu == menu).map(|open| {
                            deferred(
                                anchored()
                                    .snap_to_window_with_margin(px(8.))
                                    .child(div().occlude().mt_1().child(open.popup.clone())),
                            )
                        }))
                },
            ))
    }
}
