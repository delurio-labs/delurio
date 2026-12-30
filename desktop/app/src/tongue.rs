//! The language a part of the window is in, for a screen reader to say it in that one's voice. All under it is in the
//! same one, unless it says otherwise.

use gpui_kit::{
    A11ySubtreeBuilder, App, Bounds, Element, ElementId, GlobalElementId, InspectorElementId, LayoutId, Pixels, Role,
    SharedString, Window, accesskit,
};

use crate::words;

/// The language the app speaks, as BCP 47 names it.
pub(crate) fn own() -> SharedString {
    SharedString::new_static(words::language().tag())
}

/// The language of what the checker says, whatever the app speaks.
pub(crate) const CHECKER: SharedString = SharedString::new_static("en");

/// A language nobody named.
pub(crate) const UNKNOWN: SharedString = SharedString::new_static("und");

/// The language a file says it is in: a catalog in its name (`catalog/tr.json`), another in its `locale`. A flow or a
/// domain says none, and is not taken for English.
pub(crate) fn of_file(path: &str, text: &str) -> SharedString {
    let is_tag = |tag: &&str| {
        let mut parts = tag.split('-');
        let is_word = |part: &str| !part.is_empty() && part.chars().all(|c| c.is_ascii_alphanumeric());
        parts.next().is_some_and(|first| is_word(first) && (2..=3).contains(&first.len())) && parts.all(is_word)
    };
    let mut names = path.rsplit('/');
    let (file, folder) = (names.next().unwrap_or_default(), names.next());
    let in_name = file.strip_suffix(".json").filter(|_| folder == Some("catalog"));
    let said = || {
        let value = text.lines().find_map(|line| line.strip_prefix("locale:"))?;
        Some(value.split(" #").next()?.trim().trim_matches(['"', '\'']))
    };
    in_name.or_else(said).filter(is_tag).map_or(UNKNOWN, |tag| tag.to_owned().into())
}

/// An element, and all that is in it, in this language.
pub(crate) fn within<E: Element>(language: SharedString, element: E) -> Within<E> {
    Within { language, element }
}

pub(crate) struct Within<E> {
    language: SharedString,
    element: E,
}

impl<E: Element> Element for Within<E> {
    type RequestLayoutState = E::RequestLayoutState;
    type PrepaintState = E::PrepaintState;

    fn id(&self) -> Option<ElementId> {
        self.element.id()
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        self.element.source_location()
    }

    fn a11y_role(&self) -> Option<Role> {
        self.element.a11y_role()
    }

    fn write_a11y_info(&self, node: &mut accesskit::Node) {
        self.element.write_a11y_info(node);
        node.set_language(self.language.to_string());
    }

    fn a11y_synthetic_children(&mut self, prepaint: &mut E::PrepaintState, builder: &mut A11ySubtreeBuilder<'_>) {
        self.element.a11y_synthetic_children(prepaint, builder);
    }

    fn request_layout(
        &mut self,
        id: Option<&GlobalElementId>,
        inspector_id: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, E::RequestLayoutState) {
        self.element.request_layout(id, inspector_id, window, cx)
    }

    fn prepaint(
        &mut self,
        id: Option<&GlobalElementId>,
        inspector_id: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        layout: &mut E::RequestLayoutState,
        window: &mut Window,
        cx: &mut App,
    ) -> E::PrepaintState {
        self.element.prepaint(id, inspector_id, bounds, layout, window, cx)
    }

    fn paint(
        &mut self,
        id: Option<&GlobalElementId>,
        inspector_id: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        layout: &mut E::RequestLayoutState,
        prepaint: &mut E::PrepaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
        self.element.paint(id, inspector_id, bounds, layout, prepaint, window, cx);
    }
}

#[cfg(test)]
mod tests {
    use gpui_kit::{Element as _, InteractiveElement as _, Role, StatefulInteractiveElement as _, accesskit, div};

    use super::{of_file, within};

    #[test]
    fn a_file_is_in_the_language_it_says() {
        for (path, text, language) in [
            ("pay/catalog/tr.json", "{}", "tr"),
            ("pay/catalog/pt-BR.json", "{}", "pt-BR"),
            ("nav/nav.yaml", "kind: nav\nlocale: en # the panel's\n", "en"),
            ("nav/nav.yaml", "locale: \"ja\"\n", "ja"),
            ("pay/flow.yaml", "title: Öde\n", "und"),
            ("pay/flow.yaml", "locale: not a tag\n", "und"),
            ("tr.json", "{}", "und"),
        ] {
            assert_eq!(of_file(path, text), language, "{path}: {text}");
        }
    }

    #[test]
    fn a_node_says_its_language_and_all_it_said_before() {
        let element = within("tr".into(), div().id("file").role(Role::TabPanel).aria_label("pay/flow.yaml"));
        assert_eq!(element.a11y_role(), Some(Role::TabPanel));
        let mut node = accesskit::Node::new(Role::TabPanel);
        element.write_a11y_info(&mut node);
        assert_eq!((node.language(), node.label()), (Some("tr"), Some("pay/flow.yaml")));
    }
}
