//! The layout of a flow's diagram: ELK's layered layout, taken from ferrigura-elk, a port of it to Rust. It gives the
//! places elkjs 0.12.1 gives, so the page draws a flow as delurio's dashboard and `renderSpine` of the npm package do,
//! which run elkjs itself. `tests/node/contracts.test.mjs` holds the two to the same drawing.

use std::panic::{AssertUnwindSafe, catch_unwind};

use delurio_core::js::{self, Value};
use ferrigura_elk::{elkjs_0_12, json::JsonNode};

/// `await new ELK().layout(graph)`: the graph with every node's and edge's place
///
/// The engine follows a flow's steps by calling itself: call it on a thread with a stack for the longest way of the
/// largest flow, as the page command does.
///
/// # Errors
///
/// When the engine cannot lay the graph out.
pub fn layout(graph: &Value) -> Result<Value, String> {
    let graph: JsonNode = serde_json::from_str(&js::stringify(&named_whole(graph))).map_err(|e| e.to_string())?;
    // a graph the engine fails on is one page's error, not the end of the folder's
    let laid = catch_unwind(AssertUnwindSafe(|| elkjs_0_12::layout_graph_owned(graph)))
        .map_err(|_| "the layout engine panicked".to_string())?
        .map_err(|e| e.to_string())?;
    let text = serde_json::to_string(&laid).map_err(|e| e.to_string())?;
    js::json_parse(&text).map_err(|e| e.message)
}

/// elkjs takes an algorithm by the end of its name (`layered`), this engine by the whole of it
fn named_whole(graph: &Value) -> Value {
    let mut graph = graph.clone();
    if let Value::Object(root) = &mut graph
        && let Some(Value::Object(options)) = root.get_mut("layoutOptions")
        && options.get("elk.algorithm").and_then(Value::as_str) == Some("layered")
    {
        options.insert("elk.algorithm", Value::from("org.eclipse.elk.layered"));
    }
    graph
}

#[cfg(test)]
mod tests {
    use super::*;

    fn laid(graph: &str) -> Result<Value, String> {
        layout(&js::json_parse(graph).unwrap())
    }

    #[test]
    fn lays_out_as_elkjs_does() {
        // node -e "new (require('elkjs/lib/elk.bundled.js'))().layout(g).then(r => console.log(JSON.stringify(r)))"
        let out = laid(
            r#"{"id":"root","layoutOptions":{"elk.algorithm":"layered","elk.direction":"DOWN"},"children":[{"id":"a","width":30,"height":20},{"id":"b","width":30,"height":20}],"edges":[{"id":"e","sources":["a"],"targets":["b"]}]}"#,
        )
        .unwrap();
        let place = |v: &Value| ["x", "y", "width", "height"].map(|key| v.get(key).and_then(Value::as_f64).unwrap());
        assert_eq!(["width", "height"].map(|key| out.get(key).and_then(Value::as_f64)), [Some(54.0), Some(84.0)]);
        let children: Vec<_> = out.get_array("children").unwrap().iter().map(place).collect();
        assert_eq!(children, [[12.0, 12.0, 30.0, 20.0], [12.0, 52.0, 30.0, 20.0]]);
        let section = &out.get_array("edges").unwrap()[0].get_array("sections").unwrap()[0];
        let point = |key: &str| ["x", "y"].map(|c| section.get(key).unwrap().get(c).and_then(Value::as_f64).unwrap());
        assert_eq!([point("startPoint"), point("endPoint")], [[27.0, 32.0], [27.0, 52.0]]);
    }

    #[test]
    fn what_cannot_be_laid_out_is_an_error() {
        let to_nowhere = r#"{"id":"root","layoutOptions":{"elk.algorithm":"layered"},"children":[{"id":"a","width":30,"height":20}],"edges":[{"id":"e","sources":["a"],"targets":["gone"]}]}"#;
        assert!(laid(to_nowhere).is_err());
    }
}
