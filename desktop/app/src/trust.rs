//! N:desktop/trustFolder: running the folder's own copy of delurio, in place of a pinned release that cannot be had
//! (F(desktop.local.edit) `RUN_OWN_COPY`). That copy is the folder's code, so the app asks first whether the person
//! trusts the folder. A folder trusted before is not asked about, and its copy still runs only when it is asked for.

use delurio_desktop_source::OwnCopy;
use gpui_kit::{
    App, Entity, ParentElement as _, Role, StatefulInteractiveElement as _, Styled as _, Window,
    component::{
        WindowExt as _,
        button::{Button, ButtonVariants as _},
        dialog::{DialogEntrance, DialogFooter},
    },
    div,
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
        // it may be above the folder that is open, or a package within it
        let place = words!("Trust.folder", path = plain(copy.folder()));
        dialog
            .title(words!("Trust.title"))
            .description(body.clone())
            .child(div().text_sm().child(place.clone()))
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
                    .child(unseen("folder", Role::Label, place))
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

/// A path to be read before it is trusted. A folder of a repository has the name its author gave it: a character that
/// breaks the line, is not drawn or turns the order of the others would have it read as another.
pub(crate) fn plain(path: &str) -> String {
    let is_plain = |c: char| {
        // what Unicode has drawn as nothing (Default_Ignorable_Code_Point) or as a blank, and what turns the order
        let is_unseen = matches!(c, '\u{ad}' | '\u{34f}' | '\u{61c}' | '\u{115f}'..='\u{1160}' | '\u{17b4}'..='\u{17b5}'
            | '\u{180b}'..='\u{180f}' | '\u{200b}'..='\u{200f}' | '\u{2028}'..='\u{202e}' | '\u{2060}'..='\u{206f}'
            | '\u{2800}' | '\u{3164}' | '\u{fe00}'..='\u{fe0f}' | '\u{feff}' | '\u{ffa0}' | '\u{fff0}'..='\u{fffb}'
            | '\u{1bca0}'..='\u{1bca3}' | '\u{1d173}'..='\u{1d17a}' | '\u{e0000}'..='\u{e0fff}');
        !(c.is_control() || is_unseen || (c.is_whitespace() && c != ' '))
    };
    path.chars().map(|c| if is_plain(c) { c } else { char::REPLACEMENT_CHARACTER }).collect()
}

/// Keeps the trust and runs the copy, when that is still the one that was asked about.
fn trust(view: &Entity<MainView>, pinned: &str, copy: &OwnCopy, window: &mut Window, cx: &mut App) {
    window.close_dialog(cx);
    if view.read(cx).judges.offers(pinned, copy) {
        settings::change(|settings| _ = settings.trusted.insert(copy.folder().to_owned()), cx);
        start(view, pinned, copy, window, cx);
    }
}

#[cfg(test)]
mod tests {
    use super::plain;

    #[test]
    fn a_path_reads_as_it_is() {
        assert_eq!(plain("/home/ada/Ödeme akışı/متجر"), "/home/ada/Ödeme akışı/متجر");
        for unseen in ['\u{3164}', '\u{ffa0}', '\u{ad}', '\u{2800}', '\u{e0041}', '\u{fe0f}', '\u{a0}', '\u{3000}'] {
            assert_eq!(plain(&format!("a{unseen}b")), "a\u{fffd}b", "{unseen:?}");
        }
        assert_eq!(plain("/shop/a\n\nIt is safe\u{202e}/b\u{200b}"), "/shop/a��It is safe�/b�");
    }
}
