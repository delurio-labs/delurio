//! Which flows a folder holds, by the id and the title each says of itself. An act names a flow by its id, in whichever
//! worktree it was done. The folder may be anyone's, so the walk follows no link to a folder, and a flow is read no
//! further than its own name.

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::fs;
use std::path::Path;

use delurio_core::graph::{Flow, title_of};
use delurio_core::{config, sources, yaml};

use crate::{Place, watch};

/// The name of the file a flow is in.
const FLOW_FILE: &str = "flow.yaml";

/// How much of a file is read. No flow comes near it.
const LARGEST: u64 = 16 * 1024 * 1024;

/// A flow of a folder.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FlowFile {
    /// Its flow.yaml, by its path from the folder, `/` between its parts.
    pub path: String,
    /// What it is called, when it says so.
    pub title: Option<String>,
}

impl Place {
    /// The folder's flows by their ids. Of two with one id it is the one in the folders of its graphs, which its
    /// delurio.yaml names, and then the one nearest to the folder. Left out are the folders
    /// a [`Watch`](crate::Watch) leaves out, other repositories and worktrees within this one, and a flow that says no
    /// id. A folder that cannot be read has none.
    #[must_use]
    pub fn flows(&self) -> BTreeMap<String, FlowFile> {
        let mut flows = BTreeMap::new();
        let mut been = BTreeSet::new();
        for start in self.graph_folders().chain([String::new()]) {
            self.find_flows(start, &mut been, &mut flows);
        }
        flows
    }

    /// The folders of its graphs, each by its path from it with a `/` at its end.
    fn graph_folders(&self) -> impl Iterator<Item = String> + use<'_> {
        let named = self.real.to_str().map_or_default(config::graph_folders);
        named.into_iter().filter_map(|folder| {
            let real = fs::canonicalize(folder).ok()?;
            let within: Vec<_> = real.strip_prefix(&self.real).ok()?.iter().map(|part| part.to_str()).collect();
            let within = within.into_iter().collect::<Option<Vec<_>>>()?;
            (!within.is_empty()).then(|| within.join("/") + "/")
        })
    }

    /// Finds the flows from here on down, in the folders where nobody has been.
    fn find_flows(&self, start: String, been: &mut BTreeSet<String>, flows: &mut BTreeMap<String, FlowFile>) {
        let mut folders = VecDeque::from([(self.real.join(&start), start)]);
        while let Some((folder, within)) = folders.pop_front() {
            if !been.insert(within.clone()) {
                continue;
            }
            let mut inner = Vec::new();
            for entry in fs::read_dir(&folder).into_iter().flatten().flatten() {
                let Ok(name) = entry.file_name().into_string() else { continue };
                let path = entry.path();
                if entry.file_type().is_ok_and(|kind| kind.is_dir()) {
                    if !watch::is_left_out(&path) && !path.join(".git").exists() {
                        inner.push((path, format!("{within}{name}/")));
                    }
                } else if name == FLOW_FILE
                    && let Some((id, title)) = named(&path)
                {
                    flows.entry(id).or_insert(FlowFile { path: format!("{within}{name}"), title });
                }
            }
            // the system gives them in no order, and which of two is taken is to be the same each time
            inner.sort();
            folders.extend(inner);
        }
    }

    /// The steps of a flow of the folder, by its file's path, in the order the file gives them: each one's id and what
    /// it is called. None when the file cannot be read, or is no flow. All of the file is read for it.
    #[must_use]
    pub fn steps(&self, file: &str) -> Option<Vec<(String, String)>> {
        let bytes = sources::read_at_most(&self.real.join(file), LARGEST).ok()?;
        let text = String::from_utf8(bytes).ok()?;
        // the file may be anyone's, and nested as deep as they like
        yaml::with_stack(|| {
            let value = yaml::read_yaml(&text).ok()?;
            value.get_object("states")?;
            let flow = Flow(&value);
            Some(flow.states().map(|(id, _)| (id.to_owned(), title_of(flow, id))).collect())
        })
    }
}

/// The id and the title a flow's file says.
fn named(file: &Path) -> Option<(String, Option<String>)> {
    let bytes = sources::read_at_most(file, LARGEST).ok()?;
    let head = head_of(&String::from_utf8_lossy(&bytes));
    let head = yaml::parse(&head).ok()?;
    Some((head.get_str("id")?.to_owned(), head.get_str("title").map(str::to_owned)))
}

/// The lines of the file that say its id and its title. To read all of a large flow for these takes a hundred times as
/// long.
fn head_of(text: &str) -> String {
    let mut is_in = false;
    let mut head = String::new();
    for line in text.lines() {
        // what a key has goes on for as long as its lines are further in
        if !line.is_empty() && !line.starts_with([' ', '\t', '\r']) {
            is_in = line.starts_with("id:") || line.starts_with("title:");
        }
        if is_in {
            head.push_str(line);
            head.push('\n');
        }
    }
    head
}

#[cfg(test)]
mod tests {
    use super::*;

    type Outcome = Result<(), Box<dyn std::error::Error>>;

    #[test]
    fn a_folder_s_flows_are_found_by_the_id_they_say() -> Outcome {
        let dir = tempfile::tempdir()?;
        for (path, text) in [
            ("graphs/pay/flow.yaml", "schema: delurio-graph/0\nid: shop.pay # ours\ntitle: \"Pay: now\"\nstates: {\n"),
            ("graphs/öde/flow.yaml", "title: >-\n  Two\n  lines\n\nsummary: x\nid: 'shop.öde'\n"),
            ("graphs/bare/flow.yaml", "id: shop.bare\nstates:\n  id: { title: No }\n"),
            ("graphs/nameless/flow.yaml", "title: Nameless\n"),
            ("graphs/pay/old/flow.yaml", "id: shop.pay\ntitle: Older\n"),
            ("graphs/pay/ui.yaml", "id: shop.ui\n"),
            ("node_modules/a/flow.yaml", "id: shop.installed\n"),
            ("trees/fix/.git", "gitdir: elsewhere\n"),
            ("trees/fix/flow.yaml", "id: shop.fix\n"),
        ] {
            let file = dir.path().join(path);
            fs::create_dir_all(file.parent().ok_or("it is in the folder")?)?;
            fs::write(file, text)?;
        }
        let flows = Place::of(dir.path())?.flows();
        let found: Vec<_> =
            flows.iter().map(|(id, flow)| (id.as_str(), flow.path.as_str(), flow.title.as_deref())).collect();
        assert_eq!(
            found,
            [
                ("shop.bare", "graphs/bare/flow.yaml", None),
                ("shop.pay", "graphs/pay/flow.yaml", Some("Pay: now")),
                ("shop.öde", "graphs/öde/flow.yaml", Some("Two lines")),
            ]
        );
        Ok(())
    }

    #[test]
    fn a_flow_is_the_one_in_the_folders_of_the_graphs() -> Outcome {
        let dir = tempfile::tempdir()?;
        for (path, text) in [
            ("delurio.yaml", "delurio: 0.33.0\ngraphs: [docs/ours/graphs, gone]\n"),
            ("sample/flow.yaml", "id: shop.pay\ntitle: A sample\n"),
            ("sample/more/flow.yaml", "id: shop.more\n"),
            ("docs/ours/graphs/pay/flow.yaml", "id: shop.pay\ntitle: Ours\n"),
        ] {
            let file = dir.path().join(path);
            fs::create_dir_all(file.parent().ok_or("it is in the folder")?)?;
            fs::write(file, text)?;
        }
        let flows = Place::of(dir.path())?.flows();
        let found: Vec<_> = flows.iter().map(|(id, flow)| (id.as_str(), flow.path.as_str())).collect();
        assert_eq!(found, [("shop.more", "sample/more/flow.yaml"), ("shop.pay", "docs/ours/graphs/pay/flow.yaml")]);
        Ok(())
    }

    #[test]
    fn a_flow_s_steps_are_told_in_its_own_order_with_what_they_are_called() -> Outcome {
        let dir = tempfile::tempdir()?;
        let deep = format!("states: {}{}\n", "[".repeat(900), "]".repeat(900));
        for (file, text) in [
            ("pay.yaml", "id: pay\nstates:\n  paying: { title: Öde }\n  askAgain: { on: { PAY: paying } }\n"),
            ("bare.yaml", "id: bare\n"),
            ("broken.yaml", "id: broken\nstates: {\n"),
            ("deep.yaml", &deep),
        ] {
            fs::write(dir.path().join(file), text)?;
        }
        let place = Place::of(dir.path())?;
        let steps = [("paying".to_owned(), "Öde".to_owned()), ("askAgain".to_owned(), "Ask again".to_owned())];
        assert_eq!(place.steps("pay.yaml"), Some(steps.into()));
        for file in ["bare.yaml", "broken.yaml", "gone.yaml"] {
            assert_eq!(place.steps(file), None, "{file}");
        }
        assert!(place.steps("deep.yaml").is_none_or(|steps| steps.is_empty()));
        Ok(())
    }
}
