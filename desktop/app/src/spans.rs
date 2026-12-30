//! Where each step and transition of a flow is in the text of its flow.yaml, so that what is found at a place of the
//! text is shown at the step or the transition it is in (F(desktop.local.edit) `findings-where-they-are`). The server
//! gives where each begins, its key. It ends where a line goes back to its key's depth, as YAML has it.

use std::ops::Range;

use delurio_desktop_layout::{Flow, Transition};
use lsp_types::Position;

/// A step or a transition, by its index in the flow's.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Element {
    State(usize),
    Transition(usize),
}

/// The places, in no order.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Spans(Vec<(Range<Position>, Element)>);

impl Spans {
    /// The places of a flow's steps and transitions in the text it was read from.
    pub(crate) fn of(flow: &Flow, text: &str) -> Self {
        let lines = Lines(text.lines().collect());
        let mut all = Vec::new();
        for (at, state) in flow.states.iter().enumerate() {
            let Some(place) = &state.place else { continue };
            let block = lines.block(place.range.start);
            all.push((block.clone(), Element::State(at)));

            let own: Vec<_> = flow.transitions.iter().enumerate().filter(|(_, t)| t.from == state.id).collect();
            for same in own.chunk_by(|(_, a), (_, b)| a.event == b.event) {
                let Some(key) = lines.key_of(same[0].1, &block) else { continue };
                let whole = lines.block(key);
                let ways = lines.items(&whole);
                if let [(at, _)] = same {
                    all.push((whole, Element::Transition(*at)));
                } else if ways.len() == same.len() {
                    all.extend(ways.into_iter().zip(same).map(|(way, (at, _))| (way, Element::Transition(*at))));
                }
                // which one of several on one line it is cannot be told: that is the step's
            }
        }
        Self(all)
    }

    /// The innermost one that a place of the text is in.
    pub(crate) fn at(&self, place: Position) -> Option<Element> {
        let holds = self.0.iter().filter(|(span, _)| span.contains(&place));
        holds.max_by_key(|(span, _)| span.start).map(|(_, element)| *element)
    }
}

/// A key of a file, and all that it holds.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Key {
    pub(crate) name: String,
    /// The key itself.
    pub(crate) range: lsp_types::Range,
    /// Whole lines.
    pub(crate) block: Range<Position>,
}

/// The keys under one at the left edge of a file, such as the nodes of a ui.yaml. One whose keys are written on its own
/// line gives none.
pub(crate) fn keys_under(section: &str, text: &str) -> Vec<Key> {
    let lines = Lines(text.lines().collect());
    let is_it = |line: &&str| line.strip_prefix(section).is_some_and(|rest| rest.starts_with(':'));
    let Some(first) = lines.0.iter().position(is_it) else { return Vec::new() };
    let inside = || first + 1..lines.block(start_of(first)).end.line as usize;
    let Some(depth) = inside().find_map(|line| lines.depth(line)) else { return Vec::new() };
    let key = |line: usize| {
        let words = &lines.0[line][depth..];
        let quote = words.chars().next().filter(|first| matches!(first, '"' | '\''));
        let end = match quote {
            Some(quote) => words[1..].find(quote)? + 2,
            None => words.find(':')?,
        };
        let at = |column: usize| Some(Position { character: u32::try_from(column).ok()?, ..start_of(line) });
        let (from, to) = (at(depth)?, at(depth + words[..end].encode_utf16().count())?);
        let name = words[..end].trim_end().trim_matches(['"', '\'']).to_owned();
        Some(Key { name, range: lsp_types::Range::new(from, to), block: start_of(line)..lines.block(from).end })
    };
    inside().filter(|line| lines.depth(*line) == Some(depth)).filter_map(key).collect()
}

struct Lines<'a>(Vec<&'a str>);

impl Lines<'_> {
    /// How deep a line begins. None for one that says nothing, which is at no depth.
    fn depth(&self, line: usize) -> Option<usize> {
        let line = self.0.get(line)?;
        let words = line.trim_start_matches(' ');
        (!words.trim().is_empty() && !words.starts_with('#')).then(|| line.len() - words.len())
    }

    fn is_item(&self, line: usize) -> bool {
        let words = self.0[line].trim_start_matches(' ');
        words.trim_end() == "-" || words.starts_with("- ")
    }

    /// From a key to the first line that is not inside it.
    fn block(&self, key: Position) -> Range<Position> {
        let first = key.line as usize;
        let own = self.depth(first).unwrap_or_default();
        let is_out = |line: &usize| {
            // the items of a list may be as deep as the key they are under
            self.depth(*line).is_some_and(|depth| depth < own || depth == own && !self.is_item(*line))
        };
        let end = (first + 1..self.0.len()).find(is_out).unwrap_or(self.0.len());
        key..start_of(end)
    }

    /// Where the key of a transition's event is, or of the `always` of its step's block.
    fn key_of(&self, transition: &Transition, block: &Range<Position>) -> Option<Position> {
        if transition.event.is_some() {
            return Some(transition.place.as_ref()?.range.start);
        }
        let inside = || block.start.line as usize + 1..block.end.line as usize;
        let depth = inside().find_map(|line| self.depth(line))?;
        let is_it = |line: &usize| self.depth(*line) == Some(depth) && self.0[*line][depth..].starts_with("always:");
        Some(Position { character: u32::try_from(depth).ok()?, ..start_of(inside().find(is_it)?) })
    }

    /// The items of the list under a key, each from its dash to the next.
    fn items(&self, block: &Range<Position>) -> Vec<Range<Position>> {
        let inside = || block.start.line as usize + 1..block.end.line as usize;
        let Some(depth) = inside().find_map(|line| self.depth(line)) else { return Vec::new() };
        let starts = inside().filter(|line| self.depth(*line) == Some(depth) && self.is_item(*line)).map(start_of);
        let starts: Vec<_> = starts.collect();
        let ends = starts.iter().skip(1).copied().chain([block.end]);
        starts.iter().copied().zip(ends).map(|(start, end)| start..end).collect()
    }
}

fn start_of(line: usize) -> Position {
    Position::new(u32::try_from(line).unwrap_or(u32::MAX), 0)
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    const TEXT: &str = "\
initial: asking
states:
  asking:
    title: Ask
    on:
      PAY:
        - { target: charging, guard: hasCard }
        # a remark
        - target: asking
          guard: notYet
      LEAVE: { target: left }
      STAY: [{ target: asking }, { target: left }]
    description: After its events.

  charging:
    always:
    - target: left
    - target: asking
  left: { type: final }
guards:
  hasCard: \"x\"
";

    /// The position where these words first are.
    fn place(words: &str) -> Position {
        let at = TEXT.find(words).expect("it is in the text");
        let line = TEXT[..at].matches('\n').count();
        let column = at - TEXT[..at].rfind('\n').map_or(0, |end| end + 1);
        Position::new(line.try_into().expect("few"), column.try_into().expect("few"))
    }

    fn flow() -> Flow {
        let at = |words: &str| json!({ "uri": "file:///a", "range": { "start": place(words), "end": place(words) } });
        let state = |id: &str| {
            json!({ "id": id, "title": id, "by": null, "description": null, "ends": false, "goal": false,
                "invokes": null, "place": at(&format!("{id}:")) })
        };
        let transition = |from: &str, event: Option<&str>, key: &str| {
            json!({ "from": from, "event": event, "target": "left", "guard": null, "effects": [], "say": null,
                "place": at(key) })
        };
        let flow = json!({
            "id": "a", "title": "A", "initial": "asking", "at": null,
            "states": [state("asking"), state("charging"), state("left")],
            "transitions": [
                transition("asking", Some("PAY"), "PAY:"), transition("asking", Some("PAY"), "PAY:"),
                transition("asking", Some("LEAVE"), "LEAVE:"),
                transition("asking", Some("STAY"), "STAY:"), transition("asking", Some("STAY"), "STAY:"),
                transition("charging", None, "charging:"), transition("charging", None, "charging:"),
            ],
        });
        Flow::read(flow).expect("it is a flow")
    }

    #[test]
    fn the_keys_of_a_section_are_given_with_what_they_hold() {
        let text =
            "id: a\nnodes: # the screen\n  # one\n  title: { in: [a] }\n\n  \"ödeme\":\n    in: [a]\nrules:\n  x: 1\n";
        let at = |line, character| Position::new(line, character);
        let keys = keys_under("nodes", text);
        let said: Vec<_> = keys.iter().map(|key| (&*key.name, key.range.start, key.range.end, key.block.end)).collect();
        assert!(
            keys.iter().all(|key| key.block.start == at(key.range.start.line, 0)),
            "the caret is in one at its line's start"
        );
        assert_eq!(said, [("title", at(3, 2), at(3, 7), at(5, 0)), ("ödeme", at(5, 2), at(5, 9), at(7, 0))]);
        for text in ["", "nodes:", "nodes: { a: { in: [x] } }\n", "nodesmore:\n  a: 1\n", "x:\n  nodes:\n    a: 1\n"] {
            assert_eq!(keys_under("nodes", text), [], "{text}");
        }
    }

    #[test]
    fn a_place_is_in_the_innermost_step_or_transition_around_it() {
        use Element::{State, Transition};

        let spans = Spans::of(&flow(), TEXT);
        for (words, element) in [
            ("initial", None),
            ("states:", None),
            ("asking:", Some(State(0))),
            ("title: Ask", Some(State(0))),
            // of an event with several ways, the key is no one's
            ("PAY:", Some(State(0))),
            ("hasCard }", Some(Transition(0))),
            ("notYet", Some(Transition(1))),
            ("LEAVE", Some(Transition(2))),
            ("left }\n      STAY", Some(Transition(2))),
            // two on one line
            ("STAY", Some(State(0))),
            ("description: After", Some(State(0))),
            ("always:", Some(State(1))),
            ("target: left\n    - target", Some(Transition(5))),
            ("target: asking\n  left", Some(Transition(6))),
            ("type: final", Some(State(2))),
            ("guards:", None),
            ("hasCard: ", None),
        ] {
            assert_eq!(spans.at(place(words)), element, "{words}");
        }
    }
}
