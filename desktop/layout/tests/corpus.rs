//! What the desktop reads of a flow, the graph it makes of it and the places it gives it, held to `tests/editor-corpus`:
//! the same files the panel's tests read, so that a flow looks the same in both.

use std::{
    fs,
    path::{Path, PathBuf},
    sync::Arc,
    time::Instant,
};

use delurio_core::nodepath;
use delurio_desktop_layout::{Flow, Graph, Layout, Layouts, Point, Rect};
use delurio_lang::{index::Index, t0::T0, views, workspace::Workspace};
use serde_json::{Value, json};

/// How far from its place a thing may be: arithmetic differs in its last digits from one processor to another.
const NEAR: f64 = 0.01;

fn corpus() -> PathBuf {
    let repository = Path::new(env!("CARGO_MANIFEST_DIR")).ancestors().nth(2).expect("the crate is in desktop/");
    repository.join("tests").join("editor-corpus")
}

fn cases() -> Vec<PathBuf> {
    let entries = fs::read_dir(corpus()).expect("it is a folder").map(|entry| entry.expect("it can be read").path());
    let mut cases: Vec<_> = entries.filter(|path| path.is_dir()).collect();
    cases.sort();
    assert!(cases.len() >= 7, "{cases:?}");
    cases
}

fn read(case: &Path, file: &str) -> Value {
    let text =
        fs::read_to_string(case.join(file)).unwrap_or_else(|error| panic!("{file} of {}: {error}", case.display()));
    serde_json::from_str(&text).expect("it is JSON")
}

/// What a server answers of a folder's flow.yaml, without what depends on where the folder is.
fn model(folder: &Path) -> Value {
    let folder = nodepath::normalize(folder.to_str().expect("a path in Unicode"));
    let snapshot = Workspace::on_disk(&folder).snapshot();
    let (mut t0, mut index) = (T0::new(), Index::new());
    index.read_all(&mut t0, &snapshot);
    let flow = nodepath::join2(&folder, "flow.yaml");
    let model = views::model(&index, &mut t0, &snapshot, &flow, None).expect("it is a flow");
    let mut model = serde_json::to_value(model).expect("it can be written");
    let fields = model.as_object_mut().expect("it is an object");
    fields.remove("file");
    fields.remove("at");
    for list in ["states", "transitions"] {
        for item in model[list].as_array_mut().expect("it is a list") {
            item.as_object_mut().expect("it is an object").remove("place");
        }
    }
    model
}

fn graph(model: Value) -> Arc<Graph> {
    let flow = Flow::read(model).expect("this app draws it");
    Arc::new(Graph::of(&flow, "always").expect("it is small enough"))
}

/// The layout in the form of places.json.
fn places(graph: &Graph, layout: &Layout) -> Value {
    let rect = |&Rect { x, y, width, height }: &Rect| json!({ "x": x, "y": y, "width": width, "height": height });
    let nodes = graph.nodes.iter().zip(&layout.nodes).map(|(node, place)| {
        let mut place = rect(place);
        place["id"] = node.id.clone().into();
        place
    });
    let edges = graph.edges.iter().zip(&layout.edges).map(|(edge, route)| {
        let points: Vec<_> = route.points.iter().map(|Point { x, y }| json!({ "x": x, "y": y })).collect();
        json!({ "id": edge.id, "points": points, "label": route.label.as_ref().map(rect) })
    });
    json!({
        "width": layout.width, "height": layout.height,
        "nodes": nodes.collect::<Vec<_>>(), "edges": edges.collect::<Vec<_>>(),
    })
}

/// Panics where two values differ, numbers by more than `NEAR`; `at` says where.
fn assert_near(ours: &Value, theirs: &Value, at: &str) {
    match (ours, theirs) {
        (Value::Number(a), Value::Number(b)) => {
            let (a, b) = (a.as_f64().expect("a number"), b.as_f64().expect("a number"));
            assert!((a - b).abs() <= NEAR, "{at}: {a}, and not {b}");
        }
        (Value::Array(a), Value::Array(b)) => {
            assert_eq!(a.len(), b.len(), "how many in {at}");
            a.iter().zip(b).enumerate().for_each(|(n, (a, b))| assert_near(a, b, &format!("{at}/{n}")));
        }
        (Value::Object(a), Value::Object(b)) => {
            assert!(a.keys().eq(b.keys()) || a.len() == b.len(), "the fields of {at}");
            a.iter().for_each(|(key, value)| assert_near(value, &b[key], &format!("{at}/{key}")));
        }
        _ => assert_eq!(ours, theirs, "{at}"),
    }
}

#[test]
fn each_flow_is_read_and_measured_as_the_corpus_says() {
    for case in cases() {
        let model = model(&case);
        if std::env::var_os("WRITE_CORPUS").is_some() {
            let text = serde_json::to_string_pretty(&model).expect("it can be written") + "\n";
            fs::write(case.join("model.json"), text).expect("it can be written");
        }
        assert_eq!(model, read(&case, "model.json"), "{case:?}");
        assert_near(&graph(model).elk(), &read(&case, "graph.json"), &case.display().to_string());
    }
}

#[test]
fn each_flow_is_laid_out_as_elkjs_lays_it_out() {
    for case in cases() {
        let graph = graph(read(&case, "model.json"));
        let layout = Layouts::default().lay(&graph).expect("it can be laid out");
        assert_near(&places(&graph, &layout), &read(&case, "places.json"), &case.display().to_string());
    }
}

/// How long each flow of a folder of graphs takes, and its graph and places for comparing with elkjs's.
#[test]
#[ignore = "measures; run: GRAPHS=<folder> LAID=<a folder to write to> cargo test --release -p delurio-desktop-layout \
            --test corpus how_long -- --ignored --nocapture"]
fn how_long_each_flow_takes() {
    let asked = |name: &str| std::env::var(name).unwrap_or_else(|_| panic!("{name} is not said"));
    let (graphs, laid) = (PathBuf::from(asked("GRAPHS")), PathBuf::from(asked("LAID")));
    let (mut folders, mut flows) = (vec![graphs], Vec::new());
    while let Some(folder) = folders.pop() {
        let inside = fs::read_dir(&folder).expect("it is a folder").map(|entry| entry.expect("it can be read").path());
        folders.extend(inside.filter(|path| path.is_dir()));
        if folder.join("flow.yaml").exists() {
            flows.push(folder);
        }
    }
    let mut times = Vec::new();
    for folder in flows {
        let name = folder.file_name().expect("it has a name").to_string_lossy().into_owned();
        let graph = graph(model(&folder));
        let start = Instant::now();
        let layout = Layouts::default().lay(&graph).unwrap_or_else(|error| panic!("{name}: {error}"));
        times.push((start.elapsed(), name.clone(), graph.nodes.len(), graph.edges.len()));
        let case = laid.join(name);
        fs::create_dir_all(&case).expect("it can be made");
        fs::write(case.join("graph.json"), graph.elk().to_string()).expect("it can be written");
        fs::write(case.join("places.json"), places(&graph, &layout).to_string()).expect("it can be written");
    }
    times.sort();
    for (time, name, nodes, edges) in &times {
        println!("{time:>10.1?}  {name}: {nodes} boxes, {edges} lines");
    }
    println!("{} flows, median {:.1?}", times.len(), times[times.len() / 2].0);
}
