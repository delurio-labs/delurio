//! The windows that are open and the folder each one shows: a folder is open in one window at most. With no folder open
//! there is the start window, F(desktop.folder.open).

use std::{
    path::{Path, PathBuf},
    rc::Rc,
};

use delurio_desktop_source::{OpenError, Place};
use futures::{StreamExt as _, lock::Mutex};
use gpui_kit::{
    AnyWindowHandle, App, AppContext as _, AsyncApp, BorrowAppContext as _, Entity, Global, PathPromptOptions,
    QuitMode, SharedString, Task, WeakEntity,
};

use crate::{
    disk,
    instance::Requests,
    journal, recents, settings,
    start::{self, Notice, StartView},
    window::{self, MainView},
};

/// A folder's window, and what it shows.
pub type Opened = (AnyWindowHandle, Entity<MainView>);

/// The start window, and what it shows.
pub type Started = (AnyWindowHandle, Entity<StartView>);

struct Open {
    folder: Place,
    window: AnyWindowHandle,
    view: WeakEntity<MainView>,
}

#[derive(Default)]
struct Windows {
    open: Vec<Open>,
    start: Option<(AnyWindowHandle, WeakEntity<StartView>)>,
    /// Held while a window opens, so that a folder asked for twice at once finds the first one's window.
    turn: Rc<Mutex<()>>,
    ending: bool,
    /// Whether the system's folder chooser is on screen.
    choosing: bool,
    /// Whether a window says at once when its folder changes on disk.
    watching: bool,
}

impl Global for Windows {}

pub(crate) fn init(cx: &mut App) {
    cx.set_global(Windows::default());
    // a moment with no window is no end: the start window follows the last folder's
    cx.set_quit_mode(QuitMode::Explicit);
    cx.on_window_closed(|cx, closed| {
        let is_start = cx.update_global::<Windows, _>(|windows, _| {
            windows.open.retain(|open| open.window.window_id() != closed);
            windows.start.take_if(|(window, _)| window.window_id() == closed).is_some()
        });
        let windows = cx.global::<Windows>();
        if windows.ending || !windows.open.is_empty() || windows.start.is_some() {
            return;
        }
        if is_start {
            quit(cx);
        } else {
            start_after_the_last(cx);
        }
    })
    .detach();
}

/// Opens a folder in a window of its own, or brings the window it is open in to the front. The start window closes.
///
/// # Errors
///
/// The task ends with GPUI's error when the platform gives no window: no display, or no usable graphics device.
pub fn open(folder: Place, cx: &mut App) -> Task<anyhow::Result<Opened>> {
    let turn = cx.global::<Windows>().turn.clone();
    cx.spawn(async move |cx| {
        let _turn = turn.lock().await;
        if let Some(opened) = cx.update(|cx| raise(&folder, cx)) {
            cx.update(|cx| {
                recents::add(&folder, cx);
                close_start(cx);
            });
            return Ok(opened);
        }
        let kept = cx.update(|cx| journal::kept(&folder, cx)).await;
        let (window, view) = cx.update(|cx| window::open(&folder, cx)).await?;
        cx.update(|cx| {
            recents::add(&folder, cx);
            cx.update_global::<Windows, _>(|windows, _| {
                windows.open.push(Open { folder, window, view: view.downgrade() });
            });
        });
        window.update(cx, |_, window, cx| {
            view.update(cx, |view, cx| {
                view.look_at_branch(cx);
                view.look_at_files(cx);
                view.restore(kept, window, cx);
                if let Some(wrong) = settings::said_once(cx) {
                    view.say_too(&wrong, cx);
                }
            });
        })?;
        cx.update(|cx| {
            if cx.global::<Windows>().watching {
                disk::watch(&view, cx);
            }
            close_start(cx);
        });
        Ok((window, view))
    })
}

/// Opens the folder at a path, which may be anything. One that cannot be opened is said on the start window, and is the
/// inner error.
///
/// # Errors
///
/// [`open`]'s.
pub fn open_path(path: PathBuf, cx: &mut App) -> Task<anyhow::Result<Result<Opened, OpenError>>> {
    cx.spawn(async move |cx| {
        let asked = path.clone();
        match cx.background_spawn(async move { Place::of(&asked) }).await {
            Ok(place) => cx.update(|cx| open(place, cx)).await.map(Ok),
            Err(error) => {
                cx.update(|cx| start(Some(Notice::CannotOpen(path)), cx)).await?;
                Ok(Err(error))
            }
        }
    })
}

/// Opens the start window, or brings it to the front, and has it say this.
///
/// # Errors
///
/// [`open`]'s.
pub fn start(notice: Option<Notice>, cx: &mut App) -> Task<anyhow::Result<Started>> {
    let turn = cx.global::<Windows>().turn.clone();
    cx.spawn(async move |cx| {
        let _turn = turn.lock().await;
        let started = cx.update(|cx| started(cx));
        if let Some((window, view)) = started {
            window.update(cx, |_, window, cx| {
                window.activate_window();
                if let Some(notice) = notice {
                    view.update(cx, |view, cx| view.say(notice, cx));
                }
            })?;
            return Ok((window, view));
        }
        open_start(notice, cx).await
    })
}

/// Opens the start window once the last folder's has closed, unless another folder opened meanwhile.
fn start_after_the_last(cx: &mut App) {
    let turn = cx.global::<Windows>().turn.clone();
    cx.spawn(async move |cx| {
        let _turn = turn.lock().await;
        let is_alone = cx.update(|cx| {
            let windows = cx.global::<Windows>();
            !windows.ending && windows.open.is_empty() && windows.start.is_none()
        });
        if is_alone && open_start(None, cx).await.is_err() {
            // with no window there is nobody to go on for
            cx.update(quit);
        }
    })
    .detach();
}

async fn open_start(notice: Option<Notice>, cx: &mut AsyncApp) -> anyhow::Result<Started> {
    let (window, view) = cx.update(|cx| start::open(notice, cx)).await?;
    cx.update_global::<Windows, _>(|windows, _| windows.start = Some((window, view.downgrade())));
    cx.update(recents::look_again);
    Ok((window, view))
}

fn started(cx: &App) -> Option<Started> {
    let (window, view) = cx.global::<Windows>().start.as_ref()?;
    Some((*window, view.upgrade()?))
}

fn close_start(cx: &mut App) {
    if let Some((window, _)) = cx.update_global::<Windows, _>(|windows, _| windows.start.take()) {
        // it may be closing by itself
        let _ = window.update(cx, |_, window, _| window.remove_window());
    }
}

/// Has the person choose a folder in the system's chooser. None when they choose nothing, or are choosing already.
pub(crate) fn ask(cx: &mut App) -> Task<anyhow::Result<Option<PathBuf>>> {
    if cx.update_global::<Windows, _>(|windows, _| std::mem::replace(&mut windows.choosing, true)) {
        return Task::ready(Ok(None));
    }
    let options = PathPromptOptions { files: false, directories: true, multiple: false, prompt: None };
    let asked = cx.prompt_for_paths(options);
    cx.spawn(async move |cx| {
        let chosen = asked.await;
        cx.update_global::<Windows, _>(|windows, _| windows.choosing = false);
        // a chooser that is let go of chose nothing
        Ok(chosen.unwrap_or(Ok(None))?.and_then(|folders| folders.into_iter().next()))
    })
}

/// File › Open folder… in a folder's window: the folder chosen opens in a window of its own.
pub(crate) fn choose(cx: &mut App) {
    let asked = ask(cx);
    cx.spawn(async move |cx| {
        let failed = match asked.await {
            Ok(None) => return,
            Ok(Some(path)) => cx.update(|cx| open_path(path, cx)).await.err(),
            Err(error) => Some(error),
        };
        if let Some(error) = failed {
            // were there no window for this either, there would be nowhere to say it
            let _ = cx.update(|cx| start(Some(Notice::failed(&error)), cx)).await;
        }
    })
    .detach();
}

/// Has every window opened from now on say at once when its folder changes on disk. A test that opens one goes without:
/// what the disk tells comes at no set time.
pub fn watch(cx: &mut App) {
    cx.update_global::<Windows, _>(|windows, _| windows.watching = true);
}

/// Brings the folder's window to the front, when it has one.
fn raise(folder: &Place, cx: &mut App) -> Option<Opened> {
    let open = cx.global::<Windows>().open.iter().find(|open| open.folder.is_same(folder))?;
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
            let outcome = match request.folder().map(Path::to_owned) {
                Some(path) => match cx.update(|cx| open_path(path, cx)).await {
                    // the start window says it here, and the one who asked says it there
                    Ok(opened) => opened.map(|_| ()).map_err(|error| error.to_string()),
                    Err(error) => Err(format!("{error:#}")),
                },
                None => cx.update(|cx| start(None, cx)).await.map(|_| ()).map_err(|error| format!("{error:#}")),
            };
            request.answer(outcome);
        }
    })
    .detach();
}

/// Has the window in front say this, or the first there is when the system says none is.
pub(crate) fn say_in_front(text: SharedString, cx: &mut App) {
    let front = cx.active_window();
    let all = all(cx);
    if let Some((_, view)) = all.iter().find(|(window, _)| Some(*window) == front).or(all.first()) {
        view.update(cx, |view, cx| view.say(text, cx));
    } else if let Some((_, view)) = started(cx) {
        view.update(cx, |view, cx| view.tell(text, cx));
    }
}

/// Every folder's window.
pub(crate) fn all(cx: &App) -> Vec<Opened> {
    let open = cx.global::<Windows>().open.iter();
    open.filter_map(|open| Some((open.window, open.view.upgrade()?))).collect()
}
