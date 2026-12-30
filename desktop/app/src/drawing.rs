//! Where the graph view draws each state and transition of a flow (F(desktop.local.edit) `showGraph`). The places are
//! worked out in the background, and kept for as long as the app runs: a flow that is shown again, in any window, has
//! its places at once.

use std::sync::Arc;

use delurio_desktop_layout::{Graph, Layout, Layouts, NotLaid};
use gpui_kit::{App, AppContext as _, Global, Task};

#[derive(Default)]
struct Kept(Arc<Layouts>);

impl Global for Kept {}

/// The places of a graph: ready when it was laid out before. A layout that is no longer waited for is still kept.
pub fn lay(graph: Arc<Graph>, cx: &mut App) -> Task<Result<Arc<Layout>, NotLaid>> {
    let layouts = Arc::clone(&cx.default_global::<Kept>().0);
    match layouts.kept(&graph) {
        Some(layout) => Task::ready(Ok(layout)),
        None => cx.background_spawn(async move { layouts.lay(&graph) }),
    }
}
