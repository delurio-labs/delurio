//! N:desktop/trustFolder: running the folder's own copy of delurio, in place of a pinned release that cannot be had
//! (F(desktop.local.edit) `RUN_OWN_COPY`). That copy is the folder's code, so the app asks first whether the person
//! trusts the folder. A folder trusted before is not asked about, and its copy still runs only when it is asked for.

use delurio_desktop_source::OwnCopy;
use gpui_kit::{
    App, Entity, ParentElement as _, Role, StatefulInteractiveElement as _, Window,
    component::{
        WindowExt as _,
        button::{Button, ButtonVariants as _},
        dialog::{DialogEntrance, DialogFooter},
    },
};

use crate::{closing::unseen, settings, window::MainView, words::words};

/// Runs the copy that was found for the folder that pins its version, once the person trusts the folder it is from.
pub(crate) fn run(view: &Entity<MainView>, pinned: String, copy: OwnCopy, window: &mut Window, cx: &mut App) {
    if window.has_active_dialog(cx) {
        return;
    }
    if settings::trusts(copy.folder(), cx) {
        start(view, &pinned, &copy, window, cx);
    } else {
        ask(view.clone(), pinned, copy, window, cx);
    }
}

fn start(view: &Entity<MainView>, pinned: &str, copy: &OwnCopy, window: &mut Window, cx: &mut App) {
    view.update(cx, |view, cx| {
        view.run_own_copy(pinned, copy, cx);
        // the button that had the keyboard is gone
        view.go_to_file(window, cx);
    });
}

fn ask(view: Entity<MainView>, pinned: String, copy: OwnCopy, window: &mut Window, cx: &mut App) {
    let run = cx.focus_handle();
    window.open_alert_dialog(cx, move |dialog, _, _| {
        let trust = {
            let (view, pinned, copy) = (view.clone(), pinned.clone(), copy.clone());
            move |window: &mut Window, cx: &mut App| trust(&view, &pinned, &copy, window, cx)
        };
        let body = words!("Trust.body", version = copy.version());
        dialog
            .title(words!("Trust.title"))
            .description(body.clone())
            .entrance(DialogEntrance::None)
            // Enter does what the button under the keyboard says. With none there, nothing runs.
            .on_ok({
                let (trust, run) = (trust.clone(), run.clone());
                move |_, window, cx| {
                    if run.is_focused(window) {
                        trust(window, cx);
                    } else {
                        window.close_dialog(cx);
                    }
                    false
                }
            })
            .on_cancel(|_, window, cx| {
                window.close_dialog(cx);
                false
            })
            .footer(
                // the keyboard starts on the first one, which runs nothing
                DialogFooter::new()
                    .child(unseen("title", Role::Heading, words!("Trust.title")).aria_level(2))
                    .child(unseen("body", Role::Label, body))
                    .child(
                        Button::new("dont-trust")
                            .label(words!("Trust.dont"))
                            .primary()
                            .on_click(|_, window, cx| window.close_dialog(cx)),
                    )
                    .child(
                        Button::new("trust")
                            .label(words!("Trust.run"))
                            .track_focus(&run)
                            .on_click(move |_, window, cx| trust(window, cx)),
                    ),
            )
    });
}

/// Keeps the trust and runs the copy, when that is still the one that was asked about.
fn trust(view: &Entity<MainView>, pinned: &str, copy: &OwnCopy, window: &mut Window, cx: &mut App) {
    window.close_dialog(cx);
    if view.read(cx).judges.offers(pinned, copy) {
        settings::change(|settings| _ = settings.trusted.insert(copy.folder().to_owned()), cx);
        start(view, pinned, copy, window, cx);
    }
}
