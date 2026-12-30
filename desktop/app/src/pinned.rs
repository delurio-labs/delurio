//! What the window says of the pin that the file in front is held to (F(desktop.local.edit) `judge`): the version that
//! checks it, or why none does and what the person may do then. The words are the flow's catalog's, `Pin.*`.

use delurio_core::{check::VERSION, release};
use delurio_desktop_source::{NotFetched, OwnCopy};
use gpui_kit::{
    Context, FocusHandle, InteractiveElement as _, IntoElement, ParentElement as _, Role, SharedString,
    StatefulInteractiveElement as _, Styled as _,
    component::{ActiveTheme as _, button::Button, live_region::LiveRegion},
    div,
};

use crate::{trust, window::MainView, words::words};

/// Why a pinned release does not judge.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Why {
    NotFetched(NotFetched),
    /// It came before the releases had a binary to fetch.
    TooOld,
    /// The person turned downloads off.
    Off,
    /// It is there, and its server ended or did not start.
    Stopped,
    /// The same of the folder's own copy, where the release cannot be fetched.
    OwnCopyStopped,
}

impl Why {
    /// Whether to try again may help.
    fn may_pass(self) -> bool {
        use NotFetched::{Failed, NotAttested, NotVerified, Offline, Unreleased};
        match self {
            Self::Stopped | Self::NotFetched(Offline | Failed | NotVerified | NotAttested) => true,
            Self::TooOld | Self::Off | Self::OwnCopyStopped | Self::NotFetched(Unreleased) => false,
        }
    }

    fn words(self, version: &str) -> SharedString {
        match self {
            Self::NotFetched(NotFetched::Offline) => words!("Pin.offline", version = version),
            Self::NotFetched(NotFetched::Failed) => words!("Pin.fetchFailed", version = version),
            Self::NotFetched(NotFetched::NotVerified) => words!("Pin.notVerified", version = version),
            Self::NotFetched(NotFetched::NotAttested) => words!("Pin.notAttested", version = version),
            Self::NotFetched(NotFetched::Unreleased) => words!("Pin.unreleased", version = version),
            Self::TooOld => words!("Pin.tooOld", version = version),
            Self::Off => words!("Pin.fetchOff", version = version),
            Self::Stopped | Self::OwnCopyStopped => words!("Pin.stopped", version = version),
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
    /// The folder's own copy of this version judges it.
    OwnCopy(String),
}

impl Standing {
    /// The version whose findings are waited for.
    pub(crate) fn awaited(&self) -> Option<&str> {
        match self {
            Self::Fetching(version) | Self::Unavailable(version, _) => Some(version),
            _ => None,
        }
    }

    /// The version that judges in this app's place.
    pub(crate) fn version(&self) -> Option<&str> {
        match self {
            Self::Other(version) | Self::OwnCopy(version) => Some(version),
            _ => None,
        }
    }

    /// What the status bar says.
    fn status(&self) -> Option<SharedString> {
        Some(match self {
            Self::Quiet | Self::Unavailable(..) => return None,
            Self::Unpinned => words!("Pin.none", own = VERSION),
            Self::Other(version) if release::is_attested(version) => words!("Pin.other", version = version),
            Self::Other(version) => format!("{}. {}", words!("Pin.other", version = version), checksum_alone()).into(),
            Self::Fetching(version) => words!("Pin.fetching", version = version),
            // the last with no server had no attestation either
            Self::BeforeLsp(version) => {
                format!("{} {}", words!("Pin.beforeLsp", version = version), checksum_alone()).into()
            }
            Self::SessionOwn(version) => words!("Pin.sessionOwn", own = VERSION, version = version),
            Self::OwnCopy(version) => words!("Pin.folderCopy", version = version),
        })
    }
}

/// How a release from before the attestations was verified, once it came.
fn checksum_alone() -> SharedString {
    let (major, minor, patch) = release::LAST_UNATTESTED;
    words!("Pin.checksumAlone", last = format!("{major}.{minor}.{patch}"))
}

/// The bar that says why nothing is found, and what can be done. It takes no focus.
pub(crate) fn unavailable(
    standing: &Standing,
    folder: &str,
    copy: Option<&OwnCopy>,
    (frame, first): &(FocusHandle, FocusHandle),
    cx: &Context<'_, MainView>,
) -> Option<impl IntoElement + use<>> {
    let Standing::Unavailable(version, why) = standing else { return None };
    let text = why.words(version);
    let button = |id: &'static str, label: SharedString, act: fn(&mut MainView, &str, &mut Context<'_, MainView>)| {
        let folder = folder.to_owned();
        Button::new(id).label(label).on_click(cx.listener(move |view, _, window, cx| {
            act(view, &folder, cx);
            // the button that had the keyboard is gone
            view.go_to_file(window, cx);
        }))
    };
    let try_again = why.may_pass().then(|| button("try-again", words!("Pin.tryAgain"), MainView::try_again));
    let run_copy = copy.map(|copy| {
        let (view, folder, copy) = (cx.entity(), folder.to_owned(), copy.clone());
        Button::new("run-own-copy").label(words!("Pin.runOwnCopy")).on_click(move |_, window, cx| {
            trust::run(&view, folder.clone(), copy.clone(), window, cx);
        })
    });
    let own = button("check-as-own", words!("Pin.checkAsOwn", own = VERSION), MainView::check_as_own);
    // the keyboard comes to the first of them
    let mut buttons: Vec<_> = try_again.into_iter().chain(run_copy).chain([own]).collect();
    let last = buttons.split_off(1);
    let buttons = buttons.into_iter().map(|button| button.track_focus(first)).chain(last);
    let missing = copy.is_none().then(|| {
        let text = words!("Pin.ownCopyMissing", version = version);
        let drawn = div().id("own-copy-missing").role(Role::Label).aria_value(text.clone());
        drawn.text_color(cx.theme().muted_foreground).child(text)
    });
    let bar = div().id("pin-unavailable").role(Role::Alert).track_focus(frame).aria_label(text.clone());
    let bar = bar.flex_none().flex().flex_wrap().items_center().gap_2().px_3().py_2().text_sm();
    let bar = bar.border_b_1().border_color(cx.theme().border);
    Some(bar.child(div().flex_1().child(text).children(missing)).children(buttons))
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
            (
                Why::NotFetched(NotFetched::NotAttested),
                "isn't attested as delurio's own release, so it wasn't run",
                true,
            ),
            (Why::NotFetched(NotFetched::Unreleased), "was never released", false),
            (Why::Off, "is turned off in Settings", false),
            (Why::TooOld, "it is older than 0.11.0", false),
            (Why::Stopped, "stopped. No findings until it runs again", true),
        ] {
            let said = why.words("0.20.0");
            assert!(said.contains(words) && said.contains("0.20.0") && said.contains("No findings until"), "{said}");
            assert_eq!(why.may_pass(), may_pass, "{why:?}");
        }
    }
}
