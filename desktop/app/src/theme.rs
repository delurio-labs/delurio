//! delurio's light and dark themes: the colours of its web panel, on gpui-kit's theme.

use std::rc::Rc;

use gpui_kit::{
    App, Global, Hsla, SharedString, Window,
    component::{Colorize as _, Theme, ThemeConfig, ThemeConfigColors, ThemeMode, oklch},
};

/// Which theme the person asked for.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Choice {
    /// The system's, and it changes with it.
    #[default]
    System,
    /// The light one.
    Light,
    /// The dark one.
    Dark,
}

impl Global for Choice {}

/// The theme the person asked for.
#[must_use]
pub fn choice(cx: &App) -> Choice {
    *cx.global::<Choice>()
}

pub(crate) fn init(cx: &mut App) {
    cx.set_global(Choice::default());
    let theme = Theme::global(cx);
    let [light, dark] =
        [(&theme.light_theme, &LIGHT), (&theme.dark_theme, &DARK)].map(|(base, palette)| palette.over(base));
    let mode = theme.mode;
    let theme = Theme::global_mut(cx);
    theme.light_theme = light;
    theme.dark_theme = dark;
    Theme::change(mode, None, cx);
}

pub(crate) fn choose(choice: Choice, cx: &mut App) {
    cx.set_global(choice);
    match choice {
        Choice::Light => Theme::change(ThemeMode::Light, None, cx),
        Choice::Dark => Theme::change(ThemeMode::Dark, None, cx),
        // a window knows the system's theme where the app does not (Linux), and the one asking is busy until later
        Choice::System => cx.defer(|cx| {
            if let Some(window) = cx.windows().first() {
                // a window that has just closed has nothing to follow with
                let _ = window.update(cx, |_, window, cx| follow_system(window, cx));
            }
        }),
    }
}

/// Takes the system's theme, unless the person chose one.
pub(crate) fn follow_system(window: &mut Window, cx: &mut App) {
    if choice(cx) == Choice::System {
        Theme::sync_system_appearance(Some(window), cx);
    }
}

/// A colour as the panel's stylesheet writes it: OKLCH's lightness, chroma and hue, and how opaque it is.
#[derive(Clone, Copy)]
struct Colour(f32, f32, f32, f32);

impl Colour {
    const fn new(lightness: f32, chroma: f32, hue: f32) -> Self {
        Self(lightness, chroma, hue, 1.)
    }

    fn hsla(self) -> Hsla {
        oklch(self.0, self.1, self.2).opacity(self.3)
    }

    /// As gpui-kit's theme reads one.
    fn hex(self) -> SharedString {
        self.hsla().to_hex().into()
    }
}

/// The colours of one theme, by the names the panel's stylesheet gives them.
struct Palette {
    name: &'static str,
    background: Colour,
    foreground: Colour,
    popover: Colour,
    popover_foreground: Colour,
    primary: Colour,
    primary_foreground: Colour,
    secondary: Colour,
    secondary_foreground: Colour,
    muted: Colour,
    muted_foreground: Colour,
    accent: Colour,
    accent_foreground: Colour,
    destructive: Colour,
    border: Colour,
    input: Colour,
    ring: Colour,
    sidebar: Colour,
    sidebar_foreground: Colour,
}

const LIGHT: Palette = Palette {
    name: "delurio light",
    background: Colour::new(1., 0., 0.),
    foreground: Colour::new(0.148, 0.004, 228.8),
    popover: Colour::new(1., 0., 0.),
    popover_foreground: Colour::new(0.148, 0.004, 228.8),
    primary: Colour::new(0.511, 0.096, 186.391),
    primary_foreground: Colour::new(0.984, 0.014, 180.72),
    secondary: Colour::new(0.967, 0.001, 286.375),
    secondary_foreground: Colour::new(0.21, 0.006, 285.885),
    muted: Colour::new(0.963, 0.002, 197.1),
    muted_foreground: Colour::new(0.52, 0.021, 213.5),
    accent: Colour::new(0.963, 0.002, 197.1),
    accent_foreground: Colour::new(0.218, 0.008, 223.9),
    destructive: Colour::new(0.5, 0.2, 27.325),
    border: Colour::new(0.925, 0.005, 214.3),
    input: Colour::new(0.62, 0.012, 214.3),
    ring: Colour::new(0.56, 0.021, 213.5),
    sidebar: Colour::new(0.987, 0.002, 197.1),
    sidebar_foreground: Colour::new(0.148, 0.004, 228.8),
};

const DARK: Palette = Palette {
    name: "delurio dark",
    background: Colour::new(0.148, 0.004, 228.8),
    foreground: Colour::new(0.987, 0.002, 197.1),
    popover: Colour::new(0.218, 0.008, 223.9),
    popover_foreground: Colour::new(0.987, 0.002, 197.1),
    primary: Colour::new(0.704, 0.14, 182.503),
    primary_foreground: Colour::new(0.277, 0.046, 192.524),
    secondary: Colour::new(0.274, 0.006, 286.033),
    secondary_foreground: Colour::new(0.985, 0., 0.),
    muted: Colour::new(0.275, 0.011, 216.9),
    muted_foreground: Colour::new(0.723, 0.014, 214.4),
    accent: Colour::new(0.275, 0.011, 216.9),
    accent_foreground: Colour::new(0.987, 0.002, 197.1),
    destructive: Colour::new(0.74, 0.191, 22.216),
    border: Colour(1., 0., 0., 0.1),
    input: Colour(1., 0., 0., 0.4),
    ring: Colour::new(0.6, 0.021, 213.5),
    sidebar: Colour::new(0.218, 0.008, 223.9),
    sidebar_foreground: Colour::new(0.987, 0.002, 197.1),
};

impl Palette {
    /// gpui-kit's theme with these colours. What the panel has no colour for, gpui-kit works out from these; the
    /// colours of the text's syntax stay `base`'s.
    fn over(&self, base: &ThemeConfig) -> Rc<ThemeConfig> {
        let mut colors = ThemeConfigColors::default();
        colors.background = Some(self.background.hex());
        colors.foreground = Some(self.foreground.hex());
        colors.popover = Some(self.popover.hex());
        colors.popover_foreground = Some(self.popover_foreground.hex());
        colors.primary = Some(self.primary.hex());
        colors.primary_foreground = Some(self.primary_foreground.hex());
        colors.secondary = Some(self.secondary.hex());
        colors.secondary_foreground = Some(self.secondary_foreground.hex());
        colors.muted = Some(self.muted.hex());
        colors.muted_foreground = Some(self.muted_foreground.hex());
        colors.accent = Some(self.accent.hex());
        colors.accent_foreground = Some(self.accent_foreground.hex());
        colors.danger = Some(self.destructive.hex());
        colors.border = Some(self.border.hex());
        colors.input = Some(self.input.hex());
        colors.ring = Some(self.ring.hex());
        colors.sidebar = Some(self.sidebar.hex());
        colors.sidebar_foreground = Some(self.sidebar_foreground.hex());
        // the bars round the text are the side panels' colour, and the tab in front is the text's
        colors.title_bar = Some(self.sidebar.hex());
        colors.tab_bar = Some(self.sidebar.hex());
        colors.tab = Some(self.sidebar.hex());
        colors.tab_foreground = Some(self.muted_foreground.hex());
        colors.tab_active = Some(self.background.hex());
        colors.tab_active_foreground = Some(self.foreground.hex());
        colors.scrollbar_thumb = Some(self.input.hex());

        let mut config = base.clone();
        config.name = self.name.into();
        config.radius = Some(8);
        config.radius_lg = Some(10);
        config.colors = colors;
        if let Some(text) = &mut config.highlight {
            text.editor_background = Some(self.background.hsla());
            text.editor_foreground = Some(self.foreground.hsla());
            text.editor_active_line = Some(self.muted.hsla());
            text.editor_line_number = Some(self.muted_foreground.hsla());
            text.editor_active_line_number = Some(self.foreground.hsla());
        }
        Rc::new(config)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui_kit::component::ThemeColor;

    /// WCAG 2.2's contrast between a colour and the opaque one it is drawn on.
    fn contrast(over: Hsla, under: Hsla) -> f32 {
        let luminance = |colour: Hsla| {
            let rgb = colour.to_rgb();
            let linear = |c: f32| if c <= 0.04045 { c / 12.92 } else { ((c + 0.055) / 1.055).powf(2.4) };
            0.2126 * linear(rgb.r) + 0.7152 * linear(rgb.g) + 0.0722 * linear(rgb.b)
        };
        let (a, b) = (luminance(under.blend(over)), luminance(under));
        (a.max(b) + 0.05) / (a.min(b) + 0.05)
    }

    fn both_themes(cx: &mut gpui_kit::TestAppContext) -> [(&'static str, ThemeColor); 2] {
        cx.update(|cx| {
            crate::init(cx);
            [("light", Choice::Light), ("dark", Choice::Dark)].map(|(name, choice)| {
                choose(choice, cx);
                (name, Theme::global(cx).colors)
            })
        })
    }

    #[gpui_kit::test]
    fn text_is_read_on_what_it_is_drawn_on(cx: &mut gpui_kit::TestAppContext) {
        for (theme, c) in both_themes(cx) {
            for (what, text, on) in [
                ("the text", c.foreground, c.background),
                ("quiet text", c.muted_foreground, c.background),
                ("a side panel", c.sidebar_foreground, c.sidebar),
                ("a side panel's quiet text", c.muted_foreground, c.sidebar),
                ("a menu", c.popover_foreground, c.popover),
                ("a menu's item in hand", c.accent_foreground, c.accent),
                ("the menu bar", c.foreground, c.title_bar),
                ("a tab", c.tab_foreground, c.tab),
                ("the tab in front", c.tab_active_foreground, c.tab_active),
                ("a primary button", c.primary_foreground, c.primary),
                ("a secondary button", c.secondary_foreground, c.secondary),
                ("an error", c.danger, c.background),
            ] {
                let contrast = contrast(text, on);
                assert!(contrast >= 4.5, "{theme}: {what} has a contrast of {contrast:.2}, under 4.5");
            }
        }
    }

    #[gpui_kit::test]
    fn focus_and_fields_are_seen_on_what_they_are_drawn_on(cx: &mut gpui_kit::TestAppContext) {
        for (theme, c) in both_themes(cx) {
            for (what, edge, on) in [
                ("the focus ring on the text", c.ring, c.background),
                ("the focus ring on a side panel", c.ring, c.sidebar),
                ("the focus ring on the menu bar", c.ring, c.title_bar),
                ("a field's edge", c.input, c.background),
            ] {
                let contrast = contrast(edge, on);
                assert!(contrast >= 3., "{theme}: {what} has a contrast of {contrast:.2}, under 3");
            }
        }
    }

    #[gpui_kit::test]
    fn the_colours_are_the_panels(cx: &mut gpui_kit::TestAppContext) {
        // delurio's teal, as a browser shows the panel's `--primary`
        let teal = both_themes(cx).map(|(_, colors)| colors.primary.to_hex());
        assert_eq!(teal, [LIGHT, DARK].map(|palette| palette.primary.hsla().to_hex()));
        assert_ne!(teal[0], teal[1]);
    }
}
