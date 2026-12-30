use std::collections::HashMap;

use serde::Deserialize;
use serde_json::Value;

use crate::{MODEL_VERSION, NotRead};

/// The screens of a flow as a server answers `delurio/screens`: each step that shows something, as a wireframe.
///
/// A server gives each wireframe as the markup of the flow's page, and beside it what each thing in it is to a screen
/// reader. The first says how the things are arranged and the words on them, the second their role and name. A thing
/// that only the second has is kept, so that nothing the graph asks for is left out.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Screens {
    /// The flow's `id`.
    pub id: Option<String>,
    /// Its flow.yaml, as the server names files.
    pub file: String,
    /// In the order of the flow's states.
    pub screens: Vec<Screen>,
    /// The state at the caret, which may show nothing.
    pub at: Option<String>,
    /// What could not be drawn as the graph says, each once.
    pub warnings: Vec<String>,
}

/// What one step shows.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Screen {
    /// The step's key.
    pub state: String,
    /// Its `title`, else its key in words.
    pub title: String,
    /// What happens in it.
    pub description: Option<String>,
    /// The flow ends here.
    pub ends: bool,
    /// All that is on it, each before what is inside it.
    pub elements: Vec<Element>,
    /// How they are arranged.
    pub blocks: Vec<Block>,
}

/// A part of a screen's arrangement.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Block {
    /// One of the screen's elements, by its index.
    Element(usize),
    /// Several side by side.
    Row(Row, Vec<Block>),
}

/// What a row is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Row {
    /// Things that are only beside each other.
    Beside,
    /// An item of a list.
    Item,
    /// A row of a table.
    Cells,
    /// The row of a table that names its columns.
    Header,
}

/// One thing on a screen. A node of ui.yaml that repeats is there once for each of its sample rows.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Element {
    /// Its node's key in ui.yaml.
    pub node: String,
    /// Which of the node's it is on this screen, from 0.
    pub nth: usize,
    /// Its WAI-ARIA role, or `text`. None for a control that ui.yaml gives none.
    pub role: Option<String>,
    /// The HTML control it is, when WAI-ARIA has no role for that one, such as `date`.
    pub native: Option<String>,
    /// What a screen reader calls it.
    pub name: Option<String>,
    /// The words on it, sample values filled in. None are known of one with no look here.
    pub words: String,
    /// What it looks like.
    pub look: Look,
    /// Its fixed tone.
    pub tone: Option<String>,
    /// What else ui.yaml says of it, in the order the page says it.
    pub facts: Vec<Fact>,
    /// What is inside it, when it is a list, a table or an item.
    pub inside: Vec<Block>,
}

/// What an element looks like.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Look {
    /// A heading.
    Heading,
    /// Plain words.
    Text,
    /// A button, and whether it is the one that goes through with what the screen is for.
    Button {
        /// Its intent is `confirm`.
        confirms: bool,
    },
    /// A button that looks like a link.
    Link,
    /// A field for text under its label.
    Field,
    /// A choice under its label, with what it shows chosen.
    Select(String),
    /// A box beside its label.
    Check {
        /// It is one of several, of which one is chosen.
        is_radio: bool,
        /// It is drawn checked.
        is_checked: bool,
    },
    /// Something that is told as it changes.
    Status,
    /// Something that is told at once.
    Alert,
    /// A list.
    List,
    /// A table.
    Table,
    /// An item of a list.
    Item,
    /// Something this app or the server has no look for, with what the page writes in its place.
    Other(String),
}

/// Something ui.yaml says of an element.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Fact {
    /// The event it sends.
    Sends(String),
    /// It takes no press in this step.
    Disabled,
    /// When it takes none.
    DisabledWhen(String),
    /// When it is there.
    ShownWhen(String),
    /// The keyboard begins at it.
    FirstFocus,
    /// The tone it has, and when.
    Tone(String),
}

#[derive(Deserialize)]
struct Answer {
    id: Option<String>,
    file: String,
    screens: Vec<Drawn>,
    at: Option<String>,
    warnings: Vec<String>,
}

#[derive(Deserialize)]
struct Drawn {
    state: String,
    title: String,
    description: Option<String>,
    ends: bool,
    wireframe: String,
    expected: Vec<Expected>,
}

#[derive(Deserialize)]
struct Expected {
    id: String,
    index: usize,
    role: Option<String>,
    #[serde(rename = "roleGiven")]
    role_given: bool,
    native: Option<String>,
    name: Option<String>,
    disabled: bool,
}

impl Screens {
    /// Reads a server's answer to `delurio/screens`.
    ///
    /// # Errors
    ///
    /// When the answer is of another version of the model, or is none.
    pub fn read(answer: Value) -> Result<Self, NotRead> {
        if let Some(version) = answer.get("version").and_then(Value::as_u64)
            && version != u64::from(MODEL_VERSION)
        {
            return Err(NotRead::OtherVersion(version));
        }
        let Answer { id, file, screens, at, warnings: said } = serde_json::from_value(answer)?;
        let mut warnings: Vec<String> = Vec::new();
        for warning in said {
            // the server says one each time it meets it
            if !warnings.contains(&warning) {
                warnings.push(warning);
            }
        }
        Ok(Self { id, file, screens: screens.into_iter().map(Screen::of).collect(), at, warnings })
    }
}

impl Screen {
    fn of(drawn: Drawn) -> Self {
        let Drawn { state, title, description, ends, wireframe, expected } = drawn;
        let mut reader = Reader { expected: expected.into_iter().map(Some).collect(), ..Reader::default() };
        let mut blocks = reader.blocks(&markup(&wireframe));
        for expected in std::mem::take(&mut reader.expected).into_iter().flatten() {
            blocks.push(Block::Element(reader.elements.len()));
            let caption = expected.name.clone().unwrap_or_else(|| expected.id.clone());
            let element = Element::of(expected, String::new(), Look::Other(caption));
            reader.elements.push(element);
        }
        Self { state, title, description, ends, elements: reader.elements, blocks }
    }
}

impl Element {
    fn of(expected: Expected, words: String, look: Look) -> Self {
        let Expected { id, index, role, role_given, native, name, disabled } = expected;
        Self {
            node: id,
            nth: index,
            role: role.filter(|_| role_given),
            native,
            name,
            words,
            look,
            tone: None,
            facts: disabled.then_some(Fact::Disabled).into_iter().collect(),
            inside: Vec::new(),
        }
    }
}

/// Makes a screen of its markup.
#[derive(Default)]
struct Reader {
    /// What was not met in the markup so far.
    expected: Vec<Option<Expected>>,
    /// How many of each node were.
    met: HashMap<String, usize>,
    elements: Vec<Element>,
}

impl Reader {
    fn blocks(&mut self, inside: &[Markup]) -> Vec<Block> {
        let mut blocks = Vec::new();
        for tag in inside {
            let Markup::Tag { name, attributes, inside } = tag else { continue };
            if let Some(node) = attributes.get("data-node") {
                blocks.extend(self.element(node, tag));
                continue;
            }
            let row = match tag.classes().next() {
                Some("wf-row" | "wf-cells") => Row::Beside,
                Some("wf-tr") if attributes.get("style").is_some_and(|style| style.contains("font-weight")) => {
                    Row::Header
                }
                Some("wf-tr") => Row::Cells,
                _ if name == "li" => Row::Item,
                _ => {
                    // what holds nothing else that is known
                    blocks.extend(self.blocks(inside));
                    continue;
                }
            };
            let inside = self.blocks(inside);
            if !inside.is_empty() {
                blocks.push(Block::Row(row, inside));
            }
        }
        blocks
    }

    /// The element of a node's tag. What is in one that nothing is expected of comes in its place.
    fn element(&mut self, node: &str, tag: &Markup) -> Vec<Block> {
        let Markup::Tag { name, inside, .. } = tag else { return Vec::new() };
        let nth = self.met.entry(node.to_owned()).or_default();
        let is_it = |expected: &&mut Option<Expected>| {
            expected.as_ref().is_some_and(|expected| expected.id == node && expected.index == *nth)
        };
        let expected = self.expected.iter_mut().find(is_it).and_then(Option::take);
        *nth += 1;

        let is_chip = |tag: &Markup| tag.classes().any(|class| class == "chip");
        let is_table = tag.classes().any(|class| class == "wf-table");
        let (look, words) = match &**name {
            _ if is_table => (Look::Table, String::new()),
            "ul" => (Look::List, String::new()),
            "li" => (Look::Item, inside.iter().filter_map(Markup::own_text).collect()),
            _ => inside.iter().find(|tag| !is_chip(tag)).map_or((Look::Other(node.to_owned()), String::new()), look_of),
        };
        let holds = matches!(look, Look::Table | Look::List | Look::Item);
        let Some(expected) = expected else {
            return if holds { self.blocks(inside) } else { Vec::new() };
        };
        let mut element = Element::of(expected, words, look);
        element.tone = tag.classes().find_map(|class| class.strip_prefix("wf-tone-")).map(str::to_owned);
        if let Some(chip) = inside.iter().find(|tag| is_chip(tag)) {
            element.facts = facts_of(&chip.text());
        }
        let at = self.elements.len();
        self.elements.push(element);
        if holds {
            self.elements[at].inside = self.blocks(inside);
        }
        vec![Block::Element(at)]
    }
}

/// What the tag in an element's own looks like, and the words on it.
fn look_of(tag: &Markup) -> (Look, String) {
    let Markup::Tag { name, .. } = tag else { return (Look::Other(tag.text()), String::new()) };
    let has = |class: &str| tag.classes().any(|other| other == class);
    let look = match &**name {
        "h4" => Look::Heading,
        "p" => Look::Text,
        "button" if has("wf-link") => Look::Link,
        "button" => Look::Button { confirms: has("wf-confirm") },
        "label" => match (tag.find("select"), tag.find("input")) {
            (Some(select), _) => Look::Select(select.text()),
            (_, Some(Markup::Tag { attributes, .. })) if has("wf-check") => Look::Check {
                is_radio: attributes.get("type").is_some_and(|kind| kind == "radio"),
                is_checked: attributes.contains_key("checked"),
            },
            _ => Look::Field,
        },
        _ if has("wf-status") => Look::Status,
        _ if has("wf-alert") => Look::Alert,
        // the server has no look for its component, and names that instead of its words
        _ => return (Look::Other(tag.text()), String::new()),
    };
    // the choice of a select is no part of its label
    let words = tag.find("span").filter(|_| *name == "label").unwrap_or(tag).text();
    (look, words)
}

/// What the page's note on an element says, after its role.
fn facts_of(note: &str) -> Vec<Fact> {
    let fact = |part: &str| {
        Some(match part {
            "disabled" => Fact::Disabled,
            "first focus" => Fact::FirstFocus,
            _ => {
                let of = |word: &str| part.strip_prefix(word).map(str::to_owned);
                return of("emits ")
                    .map(Fact::Sends)
                    .or_else(|| of("disabled when ").map(Fact::DisabledWhen))
                    .or_else(|| of("when ").map(Fact::ShownWhen))
                    .or_else(|| of("tone ").map(Fact::Tone));
            }
        })
    };
    note.split(" · ").skip(1).filter_map(fact).collect()
}

/// How deep a wireframe's tags are read as they are nested. The server's are not a quarter of it: what goes deeper would
/// only fill the stack.
const MOST_DEEP: usize = 32;

/// The markup of a wireframe. The server writes it, always in the same few ways: tags that are closed, but for the ones
/// that hold nothing, and attributes with a value in double quotes or none.
enum Markup {
    Text(String),
    Tag { name: String, attributes: HashMap<String, String>, inside: Vec<Markup> },
}

impl Markup {
    fn classes(&self) -> impl Iterator<Item = &str> {
        let classes = match self {
            Self::Tag { attributes, .. } => attributes.get("class").map_or("", String::as_str),
            Self::Text(_) => "",
        };
        classes.split(' ')
    }

    fn own_text(&self) -> Option<&str> {
        if let Self::Text(text) = self { Some(text) } else { None }
    }

    /// All the text in it.
    fn text(&self) -> String {
        match self {
            Self::Text(text) => text.clone(),
            Self::Tag { inside, .. } => inside.iter().map(Self::text).collect(),
        }
    }

    /// The first tag of this name in it.
    fn find(&self, wanted: &str) -> Option<&Self> {
        let Self::Tag { inside, .. } = self else { return None };
        inside.iter().find_map(|tag| match tag {
            Self::Tag { name, .. } if name == wanted => Some(tag),
            _ => tag.find(wanted),
        })
    }
}

/// What is in a text of markup. A tag that is not closed ends where the text does, and one that is too deep is left out
/// around what it holds.
fn markup(text: &str) -> Vec<Markup> {
    let mut open: Vec<(String, HashMap<String, String>, Vec<Markup>)> = Vec::new();
    let mut top = Vec::new();
    let mut too_deep = 0_usize;
    let mut rest = text;
    while !rest.is_empty() {
        let end = rest.find('<').unwrap_or(rest.len());
        let (words, tag) = rest.split_at(end);
        let into = open.last_mut().map_or(&mut top, |(_, _, inside)| inside);
        if !words.trim().is_empty() {
            into.push(Markup::Text(plain(words)));
        }
        let Some(tag) = tag.strip_prefix('<') else { break };
        // no `>` is in an attribute as it is: it is written `&gt;`
        let (tag, after) = tag.split_once('>').unwrap_or((tag, ""));
        rest = after;
        if tag.starts_with('/') {
            if too_deep > 0 {
                too_deep -= 1;
                continue;
            }
            if let Some((name, attributes, inside)) = open.pop() {
                let into = open.last_mut().map_or(&mut top, |(_, _, inside)| inside);
                into.push(Markup::Tag { name, attributes, inside });
            }
            continue;
        }
        let (name, attributes) = tag.split_once(' ').unwrap_or((tag, ""));
        let (name, attributes) = (name.to_owned(), attributes_of(attributes));
        if name == "input" {
            into.push(Markup::Tag { name, attributes, inside: Vec::new() });
        } else if open.len() == MOST_DEEP {
            too_deep += 1;
        } else {
            open.push((name, attributes, Vec::new()));
        }
    }
    while let Some((name, attributes, inside)) = open.pop() {
        let into = open.last_mut().map_or(&mut top, |(_, _, inside)| inside);
        into.push(Markup::Tag { name, attributes, inside });
    }
    top
}

fn attributes_of(mut text: &str) -> HashMap<String, String> {
    let mut attributes = HashMap::new();
    loop {
        text = text.trim_start();
        if text.is_empty() {
            return attributes;
        }
        let end = text.find([' ', '=']).unwrap_or(text.len());
        let (name, after) = text.split_at(end);
        let (value, after) = after.strip_prefix("=\"").and_then(|value| value.split_once('"')).unwrap_or(("", after));
        attributes.insert(name.to_owned(), plain(value));
        // a value with no quotes is none the server writes
        text = after.trim_start_matches('=');
    }
}

fn plain(text: &str) -> String {
    text.replace("&lt;", "<").replace("&gt;", ">").replace("&quot;", "\"").replace("&amp;", "&")
}

#[cfg(test)]
mod tests {
    use std::fmt::Write as _;

    use delurio_core::{graph, wireframe};
    use serde_json::json;

    use super::*;

    const FLOW: &str = "\
schema: delurio-graph/0
kind: flow
id: shop.pay
status: proposed
title: Pay
context:
  method: { values: [card, cash], initial: card }
initial: asking
states:
  asking: { title: Ask, description: The shop asks., on: { PAY: { target: paid } } }
  working: { on: { DONE: { target: paid } } }
  paid: { type: final, title: Paid }
";

    const UI: &str = "\
schema: delurio-graph/0
kind: ui
id: shop.pay
flow: shop.pay
status: proposed
catalog: catalog/en.json
locales: [en]
samples:
  cart: [ { name: 'Tea & <milk>', price: '3' }, { name: Bread, price: '2' } ]
  ways: [ { name: Card }, { name: Cash } ]
nodes:
  page: { type: page, component: Page, role: main, in: [asking], initialFocus: pay }
  title: { type: text, component: Heading, role: heading, text: { literal: Your basket }, in: [asking, paid] }
  cart: { type: list, component: List, role: table, name: { literal: Basket }, in: [asking] }
  colName: { type: text, component: Text, role: columnheader, text: { literal: Name }, in: [asking] }
  colPrice: { type: text, component: Text, role: columnheader, text: { literal: Price }, in: [asking] }
  name: { type: text, component: Text, role: cell, repeat: cart, text: { key: Pay.name, params: { name: row.name } }, in: [asking] }
  price: { type: text, component: Text, role: cell, repeat: cart, text: { key: Pay.price, params: { price: row.price } }, in: [asking] }
  ways: { type: list, component: List, role: list, name: { literal: Ways to pay }, in: [asking] }
  way: { type: action, component: ListItem, role: listitem, repeat: ways, text: { key: Pay.name, params: { name: row.name } }, in: [asking], emits: PAY }
  use: { type: action, component: Button, role: button, repeat: ways, text: { literal: Use }, in: [asking], emits: PAY }
  code: { type: field, component: TextField, text: { literal: Code }, in: [asking] }
  bank: { type: field, component: Select, role: combobox, text: { literal: Bank }, value: { literal: First }, in: [asking] }
  keep: { type: field, component: Checkbox, role: checkbox, text: { literal: Keep it }, checked: true, in: [asking] }
  pay: { type: action, component: Button, role: button, intent: confirm, tone: danger, text: { literal: Pay }, in: [asking], disabledIn: [asking], when: \"method == 'card'\", emits: PAY }
  back: { type: action, component: LinkButton, role: link, text: { literal: Back }, name: { literal: Back to the shop }, in: [asking], disabledWhen: \"method == 'cash'\", emits: PAY }
  late: { type: text, component: Text, text: { key: Pay.missing }, in: [asking] }
  told: { type: alert, component: Alert, role: alert, text: { literal: No bank }, in: [asking] }
  day: { type: field, component: TextField, native: date, text: { literal: Day }, in: [paid] }
  odd: { type: text, component: Chart, role: img, name: { literal: Prices }, in: [paid] }
";

    /// The two screens: what each thing is, its name, the words on it, its look, its tone and what else is said of it.
    const DRAWN: &str = r#"title.0 heading "Your basket" "Your basket" Heading
cart.0 table "Basket" "" Table
  Header
    colName.0 columnheader "-" "Name" Text
    colPrice.0 columnheader "-" "Price" Text
  Cells
    name.0 cell "-" "Tea & <milk>" Text
    price.0 cell "-" "3" Text
  Cells
    name.1 cell "-" "Bread" Text
    price.1 cell "-" "2" Text
ways.0 list "Ways to pay" "" List
  way.0 listitem "Card" "Card" Item [Sends("PAY")]
    Beside
      use.0 button "Use" "Use" Button { confirms: false } [Sends("PAY")]
  way.1 listitem "Cash" "Cash" Item [Sends("PAY")]
    Beside
      use.1 button "Use" "Use" Button { confirms: false } [Sends("PAY")]
code.0 - "-" "Code" Field
bank.0 combobox "Bank" "Bank" Select("First")
keep.0 checkbox "Keep it" "Keep it" Check { is_radio: false, is_checked: true }
Beside
  pay.0 button "Pay" "Pay" Button { confirms: true } danger [Sends("PAY"), Disabled, ShownWhen("method == 'card'"), FirstFocus, Tone("danger")]
back.0 link "Back to the shop" "Back" Link [Sends("PAY"), DisabledWhen("method == 'cash'")]
late.0 text "⟨missing Pay.missing⟩" "⟨missing Pay.missing⟩" Text
told.0 alert "No bank" "No bank" Alert
title.0 heading "Your basket" "Your basket" Heading
day.0 - (date) "-" "Day" Field
odd.0 img "Prices" "" Other("Chart odd")
"#;

    #[expect(clippy::result_large_err, reason = "the server's own error, which no reading here gives")]
    fn answer() -> Value {
        let text = |file: &str| match file {
            "flow.yaml" => FLOW.to_owned(),
            "ui.yaml" => UI.to_owned(),
            _ => r#"{ "Pay.name": "{name}", "Pay.price": "{price}" }"#.to_owned(),
        };
        let graph = graph::load_with("pay", &|file| Ok(text(file)), &|file| file != "tutorial.yaml").expect("it loads");
        let mut warnings = Vec::new();
        let screens = wireframe::screens(&graph, None, &mut |warning| warnings.push(warning.to_owned()));
        json!({ "version": 1, "id": "shop.pay", "file": "/shop/flow.yaml", "at": "working", "screens": screens,
            "warnings": warnings, "colours": "new" })
    }

    fn outline(screen: &Screen, blocks: &[Block], depth: usize, text: &mut String) {
        for block in blocks {
            write!(text, "{:1$}", "", depth * 2).expect("a string takes text");
            match block {
                Block::Row(row, inside) => {
                    writeln!(text, "{row:?}").expect("a string takes text");
                    outline(screen, inside, depth + 1, text);
                }
                Block::Element(at) => {
                    let Element { node, nth, role, native, name, words, look, tone, facts, inside } =
                        &screen.elements[*at];
                    let role = role.as_deref().unwrap_or("-");
                    let name = name.as_deref().unwrap_or("-");
                    let native = native.as_ref().map_or_default(|native| format!("({native}) "));
                    write!(text, "{node}.{nth} {role} {native}{name:?} {words:?} {look:?}")
                        .expect("a string takes text");
                    if let Some(tone) = tone {
                        write!(text, " {tone}").expect("a string takes text");
                    }
                    if !facts.is_empty() {
                        write!(text, " {facts:?}").expect("a string takes text");
                    }
                    text.push('\n');
                    outline(screen, inside, depth + 1, text);
                }
            }
        }
    }

    #[test]
    fn a_screen_is_read_with_the_arrangement_the_role_and_the_name_of_each_thing() {
        let read = Screens::read(answer()).expect("it is one");
        let states: Vec<_> = read.screens.iter().map(|screen| (&*screen.state, &*screen.title, screen.ends)).collect();
        assert_eq!(states, [("asking", "Ask", false), ("paid", "Paid", true)], "a step that shows nothing has none");
        assert_eq!(
            (read.at.as_deref(), read.screens[0].description.as_deref()),
            (Some("working"), Some("The shop asks."))
        );
        let mut text = String::new();
        for screen in &read.screens {
            outline(screen, &screen.blocks, 0, &mut text);
        }
        assert_eq!(text, DRAWN);
    }

    #[test]
    fn a_warning_is_said_once() {
        let mut answer = answer();
        let warnings = Screens::read(answer.clone()).expect("it is one").warnings;
        assert!(warnings.iter().any(|warning| warning.contains("Pay.missing")), "{warnings:?}");
        answer["warnings"] = json!(["a", "b", "a"]);
        assert_eq!(Screens::read(answer).expect("it is one").warnings, ["a", "b"]);
    }

    #[test]
    fn what_the_markup_does_not_show_is_kept_with_its_role_and_name() {
        let mut answer = answer();
        for (markup, elements) in
            [("", 1), ("<section><b data-node=\"title\">", 1), ("<<< =\"\" <p", 1), ("</div>é<", 1)]
        {
            answer["screens"] = json!([{ "state": "paid", "title": "Paid", "ends": true, "wireframe": markup,
                "expected": [{ "state": "paid", "id": "title", "index": 0, "role": "heading", "roleGiven": true,
                    "name": "Your basket", "disabled": true }] }]);
            let screen = Screens::read(answer.clone()).expect("it is one").screens.remove(0);
            assert_eq!(screen.elements.len(), elements, "{markup}");
            let title = &screen.elements[0];
            assert_eq!((title.role.as_deref(), title.name.as_deref()), (Some("heading"), Some("Your basket")));
            assert_eq!(title.facts, [Fact::Disabled], "{markup}");
        }
    }

    #[test]
    fn markup_without_an_end_to_its_depth_is_read_with_all_that_is_in_it() {
        let deep = 100_000;
        let mut answer = answer();
        let title = "<div class=\"wf-item\" data-node=\"title\"><p>In</p></div>";
        answer["screens"][0]["wireframe"] =
            json!(format!("{}{title}{}{title}", "<li>".repeat(deep), "</li>".repeat(deep)));
        let expected = |index| {
            json!({ "id": "title", "index": index, "role": "text", "roleGiven": true, "native": null, "name": null,
                "disabled": false })
        };
        answer["screens"][0]["expected"] = json!([expected(0), expected(1)]);
        let screen = Screens::read(answer).expect("it is one").screens.remove(0);
        let words: Vec<_> = screen.elements.iter().map(|element| (&*element.node, &*element.words)).collect();
        assert_eq!(words, [("title", "In"), ("title", "")], "the one too deep has its role and name alone");
    }

    #[test]
    fn an_answer_of_another_version_or_of_none_is_refused() {
        let mut answer = answer();
        answer["version"] = json!(2);
        assert!(matches!(Screens::read(answer), Err(NotRead::OtherVersion(2))));
        assert!(matches!(Screens::read(json!(null)), Err(NotRead::NoModel(_))));
    }
}
