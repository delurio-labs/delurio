//! What the window says of the pin that the file in front is held to (F(desktop.local.edit) `judge`): the version that
//! checks it, or why none does and what the person may do then. The words are the flow's catalog's, `Pin.*`.

use delurio_core::check::VERSION;
use gpui_kit::{
    Context, FocusHandle, InteractiveElement as _, IntoElement, ParentElement as _, Role, SharedString,
    StatefulInteractiveElement as _, Styled as _,
    component::{ActiveTheme as _, button::Button, live_region::LiveRegion},
    div,
};

use crate::window::MainView;

/// Why a release could not be fetched.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NotFetched {
    /// This computer is offline.
    Offline,
    /// The download failed: what gives the releases does not answer, or not all of it came.
    Failed,
    /// What came is not what was released.
    NotVerified,
    /// There is no such release.
    Unreleased,
    /// The person turned downloads off.
    Off,
}

/// Why a pinned release does not judge.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Why {
    NotFetched(NotFetched),
    /// It came before the releases had a binary to fetch.
    TooOld,
    /// This app was given nothing to fetch it with.
    NoFetch,
    /// It is there, and its server ended or did not start.
    Stopped,
}

impl Why {
    /// Whether to try again may help.
    fn may_pass(self) -> bool {
        use NotFetched::{Failed, NotVerified, Off, Offline, Unreleased};
        match self {
            Self::Stopped | Self::NotFetched(Offline | Failed | NotVerified) => true,
            Self::TooOld | Self::NoFetch | Self::NotFetched(Off | Unreleased) => false,
        }
    }

    fn words(self, version: &str) -> String {
        let pinned = format!("{version}, which this repository pins,");
        let until = "No findings until it runs.";
        match self {
            Self::NotFetched(NotFetched::Offline) => {
                format!("{pinned} can't be downloaded while you're offline. {until}")
            }
            Self::NotFetched(NotFetched::Failed) => format!("{pinned} couldn't be downloaded. {until}"),
            Self::NotFetched(NotFetched::NotVerified) => {
                format!("The download of {version} didn't match its release, so it wasn't run. {until}")
            }
            Self::NotFetched(NotFetched::Unreleased) => format!("{pinned} was never released. {until}"),
            Self::NotFetched(NotFetched::Off) => {
                format!("{pinned} isn't here, and downloading other versions is turned off in Settings. {until}")
            }
            Self::TooOld => {
                format!("{pinned} has no release this app can download: it is older than 0.11.0. {until}")
            }
            Self::NoFetch => format!("{pinned} isn't here, and this app can't download it. {until}"),
            Self::Stopped => format!("{pinned} stopped. No findings until it runs again."),
        }
    }
}

/// What a folder's pin comes to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Standing {
    /// It pins this app's version, or cannot be read, which its own finding says.
    Quiet,
    Unpinned,
    /// This release judges it.
    Other(String),
    Fetching(String),
    Unavailable(String, Why),
    /// This release judges it, on save alone.
    BeforeLsp(String),
    /// This app's version judges it for now, though it pins this one.
    SessionOwn(String),
}

impl Standing {
    /// The version whose findings are waited for.
    pub(crate) fn awaited(&self) -> Option<&str> {
        match self {
            Self::Fetching(version) | Self::Unavailable(version, _) => Some(version),
            _ => None,
        }
    }

    /// What the status bar says.
    fn status(&self) -> Option<String> {
        Some(match self {
            Self::Quiet | Self::Unavailable(..) => return None,
            Self::Unpinned => format!("No pin: checked with this app's {VERSION}"),
            Self::Other(version) => format!("Checked with {version}, the version this repository pins"),
            Self::Fetching(version) => {
                format!("Downloading {version}, the version this repository pins. No findings until it runs.")
            }
            Self::BeforeLsp(version) => format!(
                "{version}, which this repository pins, came before delurio's language server: it checks the folder \
                 when you save, and nothing as you type."
            ),
            Self::SessionOwn(version) => {
                format!("Checked with this app's {VERSION} for this session, not the pinned {version}")
            }
        })
    }
}

/// The bar that says why nothing is found, and what can be done. It takes no focus.
pub(crate) fn unavailable(
    standing: &Standing,
    folder: &str,
    (frame, first): &(FocusHandle, FocusHandle),
    cx: &Context<'_, MainView>,
) -> Option<impl IntoElement + use<>> {
    let Standing::Unavailable(version, why) = standing else { return None };
    let text = SharedString::from(why.words(version));
    let button = |id: &'static str, label: String, act: fn(&mut MainView, &str, &mut Context<'_, MainView>)| {
        let folder = folder.to_owned();
        Button::new(id).label(label).on_click(cx.listener(move |view, _, window, cx| {
            act(view, &folder, cx);
            // the button that had the keyboard is gone
            view.go_to_file(window, cx);
        }))
    };
    let try_again = why.may_pass().then(|| button("try-again", "Try again".to_owned(), MainView::try_again));
    let own = button("check-as-own", format!("Check with this app's {VERSION} for now"), MainView::check_as_own);
    // the keyboard comes to the first of them
    let (try_again, own) = match try_again {
        Some(try_again) => (Some(try_again.track_focus(first)), own),
        None => (None, own.track_focus(first)),
    };
    let bar = div().id("pin-unavailable").role(Role::Alert).track_focus(frame).aria_label(text.clone());
    let bar = bar.flex_none().flex().flex_wrap().items_center().gap_2().px_3().py_2().text_sm();
    let bar = bar.border_b_1().border_color(cx.theme().border);
    Some(bar.child(div().flex_1().child(text)).children(try_again).child(own))
}

/// The status bar, when there is something to say in it.
pub(crate) fn status(standing: &Standing, cx: &Context<'_, MainView>) -> Option<impl IntoElement + use<>> {
    let words = LiveRegion::new("pin", standing.status()?).flex_none().px_3().py_1().text_sm();
    Some(words.border_t_1().border_color(cx.theme().border).text_color(cx.theme().muted_foreground))
}

#[cfg(test)]
mod tests {
    use super::{NotFetched, Why};

    #[test]
    fn each_reason_is_said_and_trying_again_is_offered_where_it_may_help() {
        for (why, words, may_pass) in [
            (Why::NotFetched(NotFetched::Offline), "can't be downloaded while you're offline", true),
            (Why::NotFetched(NotFetched::Failed), "couldn't be downloaded", true),
            (Why::NotFetched(NotFetched::NotVerified), "didn't match its release, so it wasn't run", true),
            (Why::NotFetched(NotFetched::Unreleased), "was never released", false),
            (Why::NotFetched(NotFetched::Off), "is turned off in Settings", false),
            (Why::TooOld, "it is older than 0.11.0", false),
            (Why::NoFetch, "this app can't download it", false),
            (Why::Stopped, "stopped. No findings until it runs again", true),
        ] {
            let said = why.words("0.20.0");
            assert!(said.contains(words) && said.contains("0.20.0") && said.contains("No findings until"), "{said}");
            assert_eq!(why.may_pass(), may_pass, "{why:?}");
        }
    }
}
