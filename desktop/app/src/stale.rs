//! What is said over a drawing that is not of the text as it is now: why, and how old it is.

use std::time::{Duration, SystemTime};

use gpui_kit::{
    App, Context, InteractiveElement as _, IntoElement, ParentElement as _, Role, SharedString,
    StatefulInteractiveElement as _, Styled as _, Task,
    component::{ActiveTheme as _, live_region::LiveRegion},
    div,
};

use crate::{language::age, tongue, words::words};

/// How often the age of a drawing is said anew.
const AGES: Duration = Duration::from_secs(30);

/// Why a drawing is not of the text as it is now.
pub(crate) struct Stale {
    why: SharedString,
    _ages: Task<()>,
}

impl Stale {
    /// The view it is said in is drawn again as the drawing grows older.
    pub(crate) fn new<V: 'static>(why: impl Into<SharedString>, cx: &Context<'_, V>) -> Self {
        let ages = cx.spawn(async move |view, cx| {
            loop {
                cx.background_executor().timer(AGES).await;
                if view.update(cx, |_, cx| cx.notify()).is_err() {
                    break;
                }
            }
        });
        Self { why: why.into(), _ages: ages }
    }

    /// The words, over a drawing last known to be of the text then.
    pub(crate) fn drawn(&self, confirmed: SystemTime, cx: &App) -> impl IntoElement + use<> {
        let old = words!("Graph.asOf", age = age(confirmed.elapsed().unwrap_or_default()));
        let why = LiveRegion::new("graph-stale", self.why.clone());
        // its age grows without a word from a screen reader
        let old_drawn = div().id("graph-age").role(Role::Label).aria_value(old.clone()).child(old);
        let both = div().flex_none().px_3().py_2().text_sm().border_b_1().border_color(cx.theme().border);
        both.child(tongue::within(tongue::CHECKER, why)).child(tongue::within(tongue::own(), old_drawn))
    }
}
