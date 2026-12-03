//! A flow's stories: the steps to a situation the exploration reached, the main story the graph declares, and either
//! told in plain words. The port of story.ts.

use std::rc::Rc;

use serde::ser::SerializeStruct;
use serde::{Serialize, Serializer};

use crate::edges::{NodeKind, kind_of, press_label};
use crate::error::Result;
use crate::graph::{Graph, Transition, alternatives, given, title_of};
use crate::js::{self, Value};
use crate::lazy::{Found, Lazy, TooMany};
use crate::model::{Ctx, Exploration, Model, Shown, Step};

#[derive(Debug, Clone, PartialEq)]
pub struct PathStep {
    pub state: Rc<str>,
    pub ctx: Ctx,
    /// the event that led here
    pub event: Option<Rc<str>>,
    /// the transition that led here: `${state}|${event or "always"}|${alternative}`
    pub taken: Option<Rc<str>>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Story {
    pub given: String,
    pub steps: Vec<String>,
    pub result: String,
}

pub fn steps_to(m: &Model, ex: &Exploration, index: usize) -> Result<Vec<PathStep>> {
    let mut chain: Vec<usize> = Vec::new();
    let mut i = Some(index);
    while let Some(k) = i.filter(|&k| k < ex.len()) {
        chain.push(k);
        i = ex.parent(k);
    }
    chain.reverse();
    let mut out: Vec<PathStep> = Vec::with_capacity(chain.len());
    for &ci in &chain {
        let Some(c) = ex.config(ci) else { break };
        let mut taken = None;
        if let Some(prev) = out.last() {
            let joined = m.joined(&c.ctx);
            let hit = m
                .steps(&prev.state, &prev.ctx)?
                .into_iter()
                .find(|s| s.target == c.state && s.event == c.event && m.joined(&s.ctx) == joined);
            taken = hit.map(|s| s.taken);
        }
        out.push(PathStep { state: c.state, ctx: c.ctx, event: c.event, taken });
    }
    Ok(out)
}

// The main story the graph declares: from a starting situation, send the events in order (`always` rules run by themselves).
pub fn steps_by_events(m: &Model, main: &Value) -> Result<Option<Vec<PathStep>>> {
    // a main that is neither a list nor a map with events (the TS crashed on it) sends no event
    let (events, given): (&[Value], Option<&js::Object>) = match main {
        Value::Array(items) => (items, None),
        other => (other.get_array("events").map_or(&[][..], Vec::as_slice), other.get_object("given")),
    };
    let initial: Rc<str> = Rc::from(m.flow().initial().unwrap_or("undefined"));
    // the starts `given` fits, searched in their order without making each one: a variable `given` does not name is
    // read only where the walk reads it (crate::lazy::first_start)
    let (choices, total) = m.initial_choices();
    let Some(allowed) = m.given_places(&choices, total, given) else { return Ok(None) };
    let found = crate::lazy::first_start(m, &allowed, &mut |start| {
        let mut path = vec![PathStep { state: initial.clone(), ctx: start.into(), event: None, taken: None }];
        match walk(m, &mut path, events, 0) {
            Ok(true) => Some(Ok(path)),
            Ok(false) => None,
            Err(e) => Some(Err(e)),
        }
    });
    match found {
        None => return Ok(None),
        Some(Ok((start, found))) => {
            let mut path = found?;
            // each value the walk did not read is the start's
            for step in &mut path {
                step.ctx =
                    step.ctx.iter().enumerate().map(|(i, &c)| if m.is_unknown(i, c) { start[i] } else { c }).collect();
            }
            return Ok(Some(path));
        }
        Some(Err(())) => {}
    }
    // the starts cannot be searched so: those `given` fits, walked in turn
    main_from_each_start(m, &choices, &allowed, &initial, events)
}

// The first walk that sends every event from the starts `allowed` leaves (`Model::given_places`), tried in their order
// (the first variable slowest), each made only when the one before it did not send them all.
fn main_from_each_start(
    m: &Model,
    choices: &[Vec<u16>],
    allowed: &[Vec<u16>],
    initial: &Rc<str>,
    events: &[Value],
) -> Result<Option<Vec<PathStep>>> {
    let mut out: Result<Option<Vec<PathStep>>> = Ok(None);
    crate::model::each_start(choices, allowed, &mut |start| {
        let mut path = vec![PathStep { state: initial.clone(), ctx: start.into(), event: None, taken: None }];
        match walk(m, &mut path, events, 0) {
            Ok(false) => true,
            Ok(true) => {
                out = Ok(Some(path));
                false
            }
            Err(e) => {
                out = Err(e);
                false
            }
        }
    });
    out
}

// Depth first, in document order, so the first walk that sends every event wins; when an effect leaves several
// situations (havoc), one that cannot go on gives way to the next. `path` is the walk when it is true.
fn walk(m: &Model, path: &mut Vec<PathStep>, events: &[Value], i: usize) -> Result<bool> {
    if path.len() > 500 {
        return Ok(false);
    }
    let Some(cur) = path.last() else { return Ok(false) };
    let steps = m.steps(&cur.state, &cur.ctx)?;
    let autos: Vec<&Step> = steps.iter().filter(|s| s.event.is_none()).collect();
    let next: Vec<&Step> = if !autos.is_empty() {
        autos.clone()
    } else if let Some(Value::String(e)) = events.get(i) {
        steps.iter().filter(|s| s.event.as_deref() == Some(e.as_str())).collect()
    } else {
        Vec::new()
    };
    if next.is_empty() {
        return Ok(i == events.len());
    }
    for s in next {
        path.push(PathStep {
            state: s.target.clone(),
            ctx: s.ctx.clone(),
            event: s.event.clone(),
            taken: Some(s.taken.clone()),
        });
        if walk(m, path, events, if autos.is_empty() { i + 1 } else { i })? {
            return Ok(true);
        }
        path.pop();
    }
    Ok(false)
}

// The first success exit reachable through at least one screen: the story a person expects to read first.
pub fn main_story_index(g: &Graph, ex: &Exploration) -> Option<usize> {
    let mut screen: std::collections::HashMap<&str, bool> = std::collections::HashMap::new();
    let mut via_screen: Vec<bool> = Vec::with_capacity(ex.len());
    for i in 0..ex.len() {
        let state = ex.state(i);
        let here = *screen.entry(state).or_insert_with(|| kind_of(g, state) == NodeKind::Screen);
        let v = here || ex.parent(i).is_some_and(|p| via_screen.get(p).copied().unwrap_or(false));
        via_screen.push(v);
    }
    for (name, st) in g.flow().states() {
        if !st.is_final() || st.redirect() != Some("success") {
            continue;
        }
        if let Some(i) = (0..ex.len()).find(|&i| ex.state(i) == name && via_screen[i]) {
            return Some(i);
        }
    }
    None
}

/// `main_story_index` over the walk the page makes (`crate::lazy`): the first situation of the first success exit
/// whose own way to it passes a screen, as over every situation. Err when it cannot be told so (`first_canonical`).
pub fn main_story_walk(g: &Graph, m: &Model, lz: &Lazy) -> std::result::Result<Option<Found<()>>, TooMany> {
    let ex = &lz.ex;
    let mut screen: std::collections::HashMap<&str, bool> = std::collections::HashMap::new();
    let mut via: Vec<bool> = Vec::with_capacity(ex.len());
    for i in 0..ex.len() {
        let state = ex.state(i);
        let here = *screen.entry(state).or_insert_with(|| kind_of(g, state) == NodeKind::Screen);
        let v = here || ex.parent(i).is_some_and(|p| via.get(p).copied().unwrap_or(false));
        via.push(v);
    }
    for (name, st) in g.flow().states() {
        if !st.is_final() || st.redirect() != Some("success") {
            continue;
        }
        if let Some(found) = lz.first_canonical(m.state_index(name), &via)? {
            return Ok(Some(found));
        }
    }
    Ok(None)
}

fn say_of(g: &Graph, taken: Option<&str>) -> Option<String> {
    let taken = taken?;
    let mut parts = taken.split('|');
    let (state, event, idx) = (parts.next()?, parts.next()?, parts.next().unwrap_or(""));
    let st = g.flow().state(state)?;
    let n: Option<usize> = idx.parse().ok();
    let a = if event == "always" {
        st.0.get_array("always").and_then(|a| a.get(n?)).map(Transition::of)
    } else {
        // `.at(Number(idx))`: an index that is no number is the first
        let alts = st.on_event(event).map(alternatives).unwrap_or_default();
        alts.get(n.unwrap_or(0)).copied()
    };
    match a? {
        Transition::Full(v) => given(v, "say").map(js::to_js_string),
        Transition::Target(_) => None,
    }
}

/// `s.charAt(0).toUpperCase() + s.slice(1)`: the first UTF-16 unit, so a letter outside the BMP stays as it is
fn capital(s: &str) -> String {
    let mut chars = s.chars();
    match chars.next() {
        Some(c) if c.len_utf16() == 1 => c.to_uppercase().chain(chars).collect(),
        _ => s.to_string(),
    }
}

pub fn narrate(g: &Graph, m: &Model, steps: &[PathStep]) -> Story {
    let flow = g.flow();
    let mut parts: Vec<String> = Vec::new();
    if let Some(start) = steps.first() {
        for (i, v) in m.vars.iter().enumerate() {
            let Some(cv) = flow.context_var(v) else { continue };
            if cv.initial().and_then(Value::as_str) != Some("any") {
                continue;
            }
            let value = start.ctx.get(i).map_or(crate::model::Scalar::Undefined, |&c| m.value_at(i, c));
            let text = value.text();
            match cv.say().and_then(|s| s.get(&text)) {
                None => parts.push(format!("{v} is {text}")),
                Some(Value::String(s)) if s.is_empty() => {}
                // `join` writes a null as nothing
                Some(Value::Null) => parts.push(String::new()),
                Some(said) => parts.push(js::to_js_string(said)),
            }
        }
    }
    let mut lines = Vec::new();
    for (k, s) in steps.iter().enumerate() {
        if flow.state(&s.state).is_some_and(|st| st.is_final()) {
            continue;
        }
        let mut line = title_of(flow, &s.state);
        if let Some(next) = steps.get(k + 1) {
            let say = say_of(g, next.taken.as_deref());
            let press = next.event.as_deref().and_then(|e| press_label(g, &s.state, e));
            if let Some(press) = press {
                line += &format!(": the user presses “{press}”");
            } else if let Some(say) = say {
                if next.event.as_deref().is_some_and(|e| e.starts_with("FAIL")) {
                    line += &format!(": it fails, because {say}");
                } else {
                    line += &format!(": {say}");
                }
            }
        }
        lines.push(line);
    }
    Story {
        given: if parts.is_empty() { "Any request".to_string() } else { capital(&parts.join(", ")) },
        steps: lines,
        result: steps.last().map_or_else(String::new, |last| title_of(flow, &last.state)),
    }
}

impl Serialize for Shown<'_, PathStep> {
    fn serialize<S: Serializer>(&self, s: S) -> std::result::Result<S::Ok, S::Error> {
        let x = self.value;
        let mut st = s.serialize_struct("PathStep", 4)?;
        st.serialize_field("state", &*x.state)?;
        st.serialize_field("ctx", &self.model.show(&x.ctx[..]))?;
        st.serialize_field("event", &x.event.as_deref())?;
        st.serialize_field("taken", &x.taken.as_deref())?;
        st.end()
    }
}

impl Serialize for Shown<'_, [PathStep]> {
    fn serialize<S: Serializer>(&self, s: S) -> std::result::Result<S::Ok, S::Error> {
        s.collect_seq(self.value.iter().map(|x| self.model.show(x)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const PLANS: &str = r#"{"id":"plans","initial":"start",
        "context":{"plan":{"values":["free","team","pro"],"initial":"any"},
          "seats":{"values":["one","few","many"],"initial":"any"},"paid":{"values":[false,true],"initial":"any"},
          "region":{"values":["eu","us","asia"],"initial":"any"},"note":{"values":["none","some"],"initial":"any"}},
        "guards":{},"effects":{"pay":{"set":{"paid":true}},"grow":{"set":{"seats":"many"}}},
        "states":{"start":{"on":{"NEXT":"review"}},
          "review":{"on":{"NEXT":[{"guard":"plan == 'pro'","target":"billing"},{"target":"done"}]}},
          "billing":{"on":{"PAY":{"target":"billed","effect":["pay"]},
            "GROW":{"guard":"seats != 'many'","target":"billing","effect":["grow"]}}},
          "billed":{"always":[{"guard":"region == 'asia' and seats == 'many'","target":"held"},{"target":"done"}]},
          "held":{"on":{"RELEASE":{"guard":"paid","target":"done"}}},
          "done":{"type":"final","redirect":"success"}}}"#;

    // where the starts cannot be searched lazily, the main story is walked from each start `given` fits in turn: it is
    // the story the lazy search finds, `given` or not, and none where no start fits
    #[test]
    fn the_main_story_from_each_start_is_the_one_the_search_finds() {
        let m = Model::new(js::json_parse(PLANS).expect("JSON"));
        let initial: Rc<str> = Rc::from("start");
        let mut found = 0;
        for main in [
            r#"{"given":{"plan":"pro"},"events":["NEXT","NEXT","PAY"]}"#,
            r#"{"given":{"plan":"pro","region":"asia"},"events":["NEXT","NEXT","PAY","RELEASE"]}"#,
            r#"{"given":{"region":"asia"},"events":["NEXT","NEXT","GROW","PAY","RELEASE"]}"#,
            r#"{"events":["NEXT","NEXT","PAY","RELEASE"]}"#,
            r#"["NEXT","NEXT"]"#,
            r#"{"given":{"plan":"team"},"events":["NEXT","NEXT","PAY"]}"#,
            r#"{"given":{"plan":"gold"},"events":["NEXT"]}"#,
            r#"{"given":{"tier":"team"},"events":["NEXT"]}"#,
        ] {
            let main = js::json_parse(main).expect("JSON");
            let lazily = steps_by_events(&m, &main).expect("the story");
            let (events, given): (&[Value], Option<&js::Object>) = match &main {
                Value::Array(items) => (items, None),
                other => (other.get_array("events").map_or(&[][..], Vec::as_slice), other.get_object("given")),
            };
            let (choices, total) = m.initial_choices();
            let each = match m.given_places(&choices, total, given) {
                None => None,
                Some(allowed) => main_from_each_start(&m, &choices, &allowed, &initial, events).expect("the story"),
            };
            found += usize::from(each.is_some());
            assert_eq!(format!("{lazily:?}"), format!("{each:?}"), "main {}", js::stringify(&main));
        }
        assert_eq!(found, 5);
    }

    #[test]
    fn a_capital_as_javascript_writes_it() {
        // node -e "const c = (s) => s.charAt(0).toUpperCase() + s.slice(1); console.log(c('ßa'), c('ımm'), c('𐐨x'), c(''))"
        assert_eq!(capital("ßa"), "SSa");
        assert_eq!(capital("ımm"), "Imm");
        assert_eq!(capital("𐐨x"), "𐐨x");
        assert_eq!(capital(""), "");
    }
}
