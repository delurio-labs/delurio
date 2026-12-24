//! The windows that are open and the folder each one shows: a folder is open in one window at most.

use std::rc::Rc;

use delurio_desktop_source::Place;
use futures::{StreamExt as _, lock::Mutex};
use gpui_kit::{AnyWindowHandle, App, AppContext as _, BorrowAppContext as _, Entity, Global, Task, WeakEntity};

use crate::{
    disk,
    instance::Requests,
    journal,
    window::{self, MainView},
};

/// A window, and what it shows.
pub type Opened = (AnyWindowHandle, Entity<MainView>);

struct Open {
    folder: Option<Place>,
    window: AnyWindowHandle,
    view: WeakEntity<MainView>,
}

#[derive(Default)]
struct Windows {
    open: Vec<Open>,
    /// Held while a window opens, so that a folder asked for twice at once finds the first one's window.
    turn: Rc<Mutex<()>>,
    ending: bool,
    /// Whether a window says at once when its folder changes on disk.
    watching: bool,
}

impl Global for Windows {}

pub(crate) fn init(cx: &mut App) {
    cx.set_global(Windows::default());
    cx.on_window_closed(|cx, closed| {
        cx.update_global::<Windows, _>(|windows, _| windows.open.retain(|open| open.window.window_id() != closed));
    })
    .detach();
}

/// Opens a folder in a window of its own, or brings the window it is open in to the front. With no folder it is the
/// window that has none.
///
/// # Errors
///
/// The task ends with GPUI's error when the platform gives no window: no display, or no usable graphics device.
pub fn open(folder: Option<Place>, cx: &mut App) -> Task<anyhow::Result<Opened>> {
    let turn = cx.global::<Windows>().turn.clone();
    cx.spawn(async move |cx| {
        let _turn = turn.lock().await;
        if let Some(opened) = cx.update(|cx| raise(folder.as_ref(), cx)) {
            return Ok(opened);
        }
        let kept = cx.update(|cx| journal::kept(folder.as_ref(), cx)).await;
        let (window, view) = cx.update(|cx| window::open(folder.as_ref(), cx)).await?;
        cx.update_global::<Windows, _>(|windows, _| {
            windows.open.push(Open { folder, window, view: view.downgrade() });
        });
        window.update(cx, |_, window, cx| {
            view.update(cx, |view, cx| {
                view.look_at_branch(cx);
                view.restore(kept, window, cx);
            });
        })?;
        cx.update(|cx| {
            if cx.global::<Windows>().watching {
                disk::watch(&view, cx);
            }
        });
        Ok((window, view))
    })
}

/// Has every window opened from now on say at once when its folder changes on disk. A test that opens one goes without:
/// what the disk tells comes at no set time.
pub fn watch(cx: &mut App) {
    cx.update_global::<Windows, _>(|windows, _| windows.watching = true);
}

/// Brings the folder's window to the front, when it has one.
fn raise(folder: Option<&Place>, cx: &mut App) -> Option<Opened> {
    let same = |open: &&Open| match (&open.folder, folder) {
        (Some(open), Some(asked)) => open.is_same(asked),
        (None, None) => true,
        _ => false,
    };
    let open = cx.global::<Windows>().open.iter().find(same)?;
    let (window, view) = (open.window, open.view.upgrade()?);
    window.update(cx, |_, window, _| window.activate_window()).ok()?;
    Some((window, view))
}

/// Ends the app. What another process asks for from now on is left to the app that process becomes.
pub(crate) fn quit(cx: &mut App) {
    cx.update_global::<Windows, _>(|windows, _| windows.ending = true);
    cx.quit();
}

/// Whether the app was told to quit, and is ending.
pub fn is_ending(cx: &App) -> bool {
    cx.global::<Windows>().ending
}

/// Opens what later processes of the app ask for, until the app ends.
pub fn serve(mut requests: Requests, cx: &App) {
    cx.spawn(async move |cx| {
        while let Some(request) = requests.next().await {
            if cx.update(|cx| is_ending(cx)) {
                break;
            }
            let folder = request.folder().map(std::path::Path::to_owned);
            let place = cx.background_spawn(async move { folder.as_deref().map(Place::of).transpose() }).await;
            let outcome = match place {
                Ok(place) => cx.update(|cx| open(place, cx)).await.map(|_| ()).map_err(|error| format!("{error:#}")),
                Err(error) => Err(error.to_string()),
            };
            request.answer(outcome);
        }
    })
    .detach();
}

/// Every open window.
pub(crate) fn all(cx: &App) -> Vec<Opened> {
    let open = cx.global::<Windows>().open.iter();
    open.filter_map(|open| Some((open.window, open.view.upgrade()?))).collect()
}
