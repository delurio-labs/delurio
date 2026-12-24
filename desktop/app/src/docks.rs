//! How the docks look: gpui-kit's dock does the layout, the resizing and which tab is shown, and its own look draws
//! the edges one drags. The tabs are drawn here, because gpui-kit's dock gives its tabs no name in the accessibility
//! tree. A side panel draws its own heading, so it gets no tab.

use std::{cell::Cell, rc::Rc, sync::Arc};

use gpui_kit::{
    AnyElement, AnyView, App, Axis, Div, Empty, Entity, InteractiveElement as _, IntoElement, ParentElement as _,
    Pixels, Role, ScrollHandle, Stateful, StatefulInteractiveElement as _, StyleRefinement, Styled as _, WeakEntity,
    Window,
    base::{
        ResizeHandleContext,
        dock::{
            DockAreaRenderer, DockContext, DockPlacement, NodeId, PanelState, PanelView, TabGroupContext,
            TabGroupRenderer,
        },
    },
    component::{
        ActiveTheme as _, IconName, Selectable as _, Sizable as _,
        button::{Button, ButtonVariants as _},
        dock::DockSkin,
        tab::{Tab, TabBar},
    },
    div,
    prelude::FluentBuilder as _,
    px,
};

use crate::{panels::FilePanel, window::MainView};

/// The window's docks.
pub(crate) struct Docks {
    /// gpui-kit's look, for the edges one drags.
    pub(crate) edges: Rc<DockSkin>,
    pub(crate) view: WeakEntity<MainView>,
    /// Whether no file is open, which the space for the files then says.
    pub(crate) no_file: Rc<Cell<bool>>,
}

impl DockAreaRenderer for Docks {
    fn frame(&self, window: &mut Window, cx: &mut App) -> Stateful<Div> {
        self.edges.frame(window, cx)
    }

    fn split_frame(&self, node: NodeId, axis: Axis, window: &mut Window, cx: &mut App) -> Stateful<Div> {
        self.edges.split_frame(node, axis, window, cx)
    }

    fn center_frame(&self, window: &mut Window, cx: &mut App) -> Stateful<Div> {
        self.edges.center_frame(window, cx).relative().when(self.no_file.get(), |this| {
            this.child(
                div()
                    .id("no-file")
                    .role(Role::Label)
                    .aria_label("No file is open.")
                    .absolute()
                    .inset_0()
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_color(cx.theme().muted_foreground)
                    .child("No file is open."),
            )
        })
    }

    fn render_split_handle(
        &self,
        handle: &ResizeHandleContext,
        window: &mut Window,
        cx: &mut App,
    ) -> Option<AnyElement> {
        self.edges.render_split_handle(handle, window, cx)
    }

    /// A closed dock leaves nothing behind: the View menu brings its panels back.
    fn closed_dock_extent(&self, _: DockPlacement) -> Pixels {
        px(0.)
    }

    fn render_dock(&self, dock: &DockContext, content: AnyElement, window: &mut Window, cx: &mut App) -> AnyElement {
        self.edges.render_dock(dock, content, window, cx)
    }

    fn build_placeholder(&self, state: &PanelState, window: &mut Window, cx: &mut App) -> Option<Arc<dyn PanelView>> {
        self.edges.build_placeholder(state, window, cx)
    }

    fn tab_group_renderer(&self) -> Rc<dyn TabGroupRenderer> {
        Rc::new(Files { view: self.view.clone(), scroll: ScrollHandle::default(), shown: Cell::new(None) })
    }
}

/// The open files' tabs.
struct Files {
    view: WeakEntity<MainView>,
    scroll: ScrollHandle,
    /// The tab the last frame showed, so that another one is scrolled into view.
    shown: Cell<Option<usize>>,
}

impl TabGroupRenderer for Files {
    fn frame(&self, _: &TabGroupContext, _: &mut Window, cx: &mut App) -> Stateful<Div> {
        div().id("panel").bg(cx.theme().background)
    }

    fn render_tab_bar(&self, group: &TabGroupContext, _: &mut Window, cx: &mut App) -> AnyElement {
        let files: Vec<&Entity<FilePanel>> =
            group.panels().iter().filter_map(|panel| panel.as_any().downcast_ref()).collect();
        if files.is_empty() {
            return Empty.into_any_element();
        }
        let shown = group.active_ix();
        if self.shown.replace(Some(shown)) != Some(shown) {
            self.scroll.scroll_to_item(shown);
        }

        TabBar::new("open-files")
            .track_scroll(&self.scroll)
            .children(files.into_iter().enumerate().map(|(ix, file)| {
                let (name, path) = (file.read(cx).tab_name(), file.read(cx).path().clone());
                let edited = file.read(cx).is_edited(cx);
                let close = {
                    let (view, file) = (self.view.clone(), file.downgrade());
                    move |window: &mut Window, cx: &mut App| {
                        cx.stop_propagation();
                        if let (Some(view), Some(file)) = (view.upgrade(), file.upgrade()) {
                            view.update(cx, |view, cx| view.close_file(&file, window, cx));
                        }
                    }
                };
                Tab::new()
                    .label(name)
                    .aria_label(if edited { format!("{path}, changed, not saved") } else { path.to_string() })
                    .when(edited, |tab| {
                        tab.prefix(div().ml_2().size_2().flex_none().rounded_full().bg(cx.theme().foreground))
                    })
                    .selected(ix == shown)
                    .on_click({
                        let (view, file) = (self.view.clone(), file.downgrade());
                        move |_, window, cx| {
                            if let (Some(view), Some(file)) = (view.upgrade(), file.upgrade()) {
                                view.update(cx, |view, cx| view.show_file(&file, window, cx));
                            }
                        }
                    })
                    .on_aux_click({
                        let close = close.clone();
                        move |click, window, cx| {
                            if click.is_middle_click() {
                                close(window, cx);
                            }
                        }
                    })
                    .suffix(
                        Button::new(("close", ix))
                            .icon(IconName::Close)
                            .accessibility_label(format!("Close {path}"))
                            .xsmall()
                            .ghost()
                            .mr_1()
                            // the keyboard closes the file in front (CloseFile); a stop per tab would be in its way
                            .tab_stop(false)
                            .on_click(move |_, window, cx| close(window, cx)),
                    )
            }))
            .into_any_element()
    }

    fn render_active_panel(&self, panel: AnyView, _: &TabGroupContext, window: &mut Window, _: &mut App) -> AnyElement {
        let panel = if window.is_a11y_active() {
            // GPUI 0.3 leaves a cached view it does not draw again out of the accessibility tree, and the keyboard's
            // place with it: while someone reads the tree, every panel is drawn in every frame
            div().absolute().size_full().child(panel).into_any_element()
        } else {
            panel.cached(StyleRefinement::default().absolute().size_full()).into_any_element()
        };
        div().relative().flex_1().child(panel).into_any_element()
    }
}
