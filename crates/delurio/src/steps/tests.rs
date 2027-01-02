use std::path::PathBuf;
use std::process::Command;

use delurio_core::affected::parse_hunks;
use delurio_core::config::graph_folders;

use super::*;
use crate::affected::GitTree;

const FLOW: &str = "\
schema: delurio-graph/0
kind: flow
id: shop.pay
domain: shop.api
title: Pay
context:
  paid: { values: [true, false], initial: false }
guards:
  mayPay: \"not paid\"
initial: cart
states:
  cart:
    title: The cart
    on:
      PAY: { guard: mayPay, target: paying }
      LEAVE: left
  paying:
    invoke: { action: pay }
    on:
      DONE: done
  done: { type: final, title: Paid }
  left: { type: final, title: Left }
assertions:
  - id: paid-once
    never: \"state == 'paying' and paid\"
";

const UI: &str = "\
schema: delurio-graph/0
kind: ui
id: shop.pay
catalog: catalog/en.json
nodes:
  payButton: { role: button, name: { key: pay.now }, in: [cart] }
";

const DOMAIN: &str = "\
schema: delurio-graph/0
kind: domain
id: shop.api
entities:
  Order:
    fields:
      id: { type: string }
actions:
  pay:
    source: src/pay.ts
    refusals:
      NO_CARD: { status: 402 }
policies:
  - { actor: person, do: [pay] }
";

/// a repository of a made-up shop, committed, and then changed
struct Shop {
    root: PathBuf,
}

impl Shop {
    fn new(name: &str) -> Shop {
        let dir = std::env::temp_dir().join(format!("delurio-steps-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let shop = Shop { root: std::fs::canonicalize(dir).unwrap() };
        shop.write("graphs/pay/flow.yaml", FLOW);
        shop.write("graphs/pay/ui.yaml", UI);
        shop.write("graphs/pay/catalog/en.json", "{\n  \"pay.now\": \"Pay\",\n  \"unused\": \"x\"\n}\n");
        shop.write("graphs/domain/domain.yaml", DOMAIN);
        shop.git(&["init", "--quiet"]);
        shop
    }

    fn write(&self, path: &str, text: &str) {
        let at = self.root.join(path);
        std::fs::create_dir_all(at.parent().unwrap()).unwrap();
        std::fs::write(at, text).unwrap();
    }

    fn edit(&self, path: &str, from: &str, to: &str) {
        let text = std::fs::read_to_string(self.root.join(path)).unwrap();
        assert!(text.contains(from), "{path} has no {from:?}");
        self.write(path, &text.replacen(from, to, 1));
    }

    fn git(&self, args: &[&str]) -> String {
        let out = Command::new("git")
            .args(["-c", "user.name=t", "-c", "user.email=t@example.com", "-c", "commit.gpgsign=false"])
            .args(["-c", "core.hooksPath=/dev/null", "-c", "core.autocrlf=false"])
            .args(args)
            .current_dir(&self.root)
            .output()
            .unwrap();
        assert!(out.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&out.stderr));
        String::from_utf8(out.stdout).unwrap().trim().to_string()
    }

    fn commit(&self) -> String {
        self.git(&["add", "--all"]);
        self.git(&["commit", "--quiet", "--message", "x"]);
        self.git(&["rev-parse", "HEAD"])
    }

    fn worktree(&self) -> Worktree {
        let root = self.root.to_string_lossy();
        Worktree::open(&root, &graph_folders(&root)).unwrap()
    }

    /// the pieces of what changed since the last commit
    fn pieces(&self) -> Vec<Piece> {
        self.git(&["add", "--all", "--intent-to-add"]);
        let patch = self.git(&["diff", "HEAD", "-U0", "--no-color"]);
        let files: Vec<ChangedFile> = parse_hunks(&patch)
            .into_iter()
            .map(|(path, hunks)| {
                let status = match (self.root.join(&path).exists(), hunks.first().map(|h| h.old_lines)) {
                    (false, _) => ChangeStatus::Deleted,
                    (true, Some(0)) if hunks[0].old_start == 0 => ChangeStatus::Added,
                    _ => ChangeStatus::Modified,
                };
                ChangedFile { path, from: None, status, hunks: Some(hunks) }
            })
            .collect();
        self.worktree().pieces(&files, &GitTree::new(&self.root.to_string_lossy(), "HEAD"))
    }

    fn one(&self) -> Piece {
        let mut pieces = self.pieces();
        assert_eq!(pieces.len(), 1, "{pieces:?}");
        pieces.remove(0)
    }
}

impl Drop for Shop {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

fn step(name: &str, how: How) -> Touch {
    Touch { flow: "shop.pay".into(), step: Some(name.into()), how }
}

fn unknown(how: How) -> Touch {
    Touch { flow: "shop.pay".into(), step: None, how }
}

fn cited(piece: &Piece) -> Vec<String> {
    let name = |e: &NewEvidence| match &e.rests {
        Rests::Clause { clause, .. } => format!("{} {}", clause.kind, clause.name),
        other => panic!("{other:?}"),
    };
    piece.citations.iter().map(name).collect()
}

#[test]
fn a_graphs_line_leads_to_its_step_or_to_the_steps_that_use_it() {
    let shop = Shop::new("graph");
    shop.commit();
    let cases: [(&str, &str, &str, &[&str]); 8] = [
        ("graphs/pay/flow.yaml", "title: The cart", "title: Your cart", &["cart"]),
        ("graphs/pay/flow.yaml", "\"not paid\"", "\"paid == false\"", &["cart"]),
        ("graphs/pay/flow.yaml", "'paying' and paid\"", "'paying' and paid == true\"", &["paying"]),
        ("graphs/pay/flow.yaml", "[true, false]", "[false, true]", &["cart"]),
        ("graphs/pay/ui.yaml", "role: button", "role: link", &["cart"]),
        ("graphs/pay/catalog/en.json", "\"Pay\"", "\"Pay now\"", &["cart"]),
        ("graphs/domain/domain.yaml", "status: 402", "status: 409", &["paying"]),
        ("graphs/pay/flow.yaml", "title: Paid }", "title: Paid } # approved", &["done"]),
    ];
    for (file, from, to, steps) in cases {
        shop.edit(file, from, to);
        let piece = shop.one();
        let want: Vec<Touch> = steps.iter().map(|s| step(s, How::EditedLines)).collect();
        assert_eq!((piece.kind, &piece.touches), (Kind::EditsGraph, &want), "{to}");
        // a change of a graph never rests on a graph
        assert_eq!(piece.citations, [], "{to}");
        shop.edit(file, to, from);
    }
}

#[test]
fn a_graphs_line_in_no_part_tells_the_graph_alone() {
    let shop = Shop::new("title");
    shop.commit();
    shop.edit("graphs/pay/flow.yaml", "title: Pay\n", "title: Pay for it\n");
    let piece = shop.one();
    assert_eq!(piece.touches, [unknown(How::Affected)]);
    assert_eq!(piece.place.name, None);
}

#[test]
fn a_part_that_is_gone_leads_where_it_led() {
    let shop = Shop::new("gone");
    shop.commit();
    // the guard, and what used it with it
    shop.edit("graphs/pay/flow.yaml", "guards:\n  mayPay: \"not paid\"\n", "");
    shop.edit("graphs/pay/flow.yaml", "guard: mayPay, ", "");
    let pieces = shop.pieces();
    let of: Vec<_> = pieces.iter().map(|p| (p.place.name.as_deref(), p.touches.clone())).collect();
    let cart = || vec![step("cart", How::EditedLines)];
    assert_eq!(of, [(Some("mayPay"), cart()), (Some("cart"), cart())]);
}

#[test]
fn regions_of_one_part_are_one_piece_and_a_new_graph_is_one() {
    let shop = Shop::new("pieces");
    shop.commit();
    shop.edit("graphs/pay/flow.yaml", "title: The cart", "title: Your cart");
    shop.edit("graphs/pay/flow.yaml", "LEAVE: left", "LEAVE: { target: left }");
    let piece = shop.one();
    assert_eq!(
        (piece.place.name.as_deref(), piece.place.from_line, piece.place.to_line),
        (Some("cart"), Some(13), Some(16))
    );

    shop.commit();
    shop.write("graphs/again/flow.yaml", &FLOW.replace("shop.pay", "shop.again"));
    let piece = shop.one();
    let steps: Vec<_> = piece.touches.iter().filter_map(|t| t.step.as_deref()).collect();
    assert_eq!(steps, ["cart", "paying", "done", "left"]);
    assert_eq!(piece.place.name, None);
}

const CODE: &str = "\
import { db } from './db';

/** Draws the button for one who may pay (F(shop.pay) `mayPay`). */
export function button() {
  const label = 'Pay';
  return label;
}

export function charge() {
  // no card is refused (D:pay.NO_CARD)
  return db;
}

export const TIMES = {
  // F(shop.pay) `done`
  done: 1,
  // F(shop.pay) `left`
  left: 2,
};

export function other() {
  return 1;
}
";

#[test]
fn code_leads_where_what_holds_it_cites() {
    let shop = Shop::new("code");
    shop.write("src/a.ts", CODE);
    let head = shop.commit();
    type Case<'c> = (&'c str, &'c str, &'c str, &'c [&'c str], &'c [&'c str]);
    let cases: [Case<'_>; 4] = [
        ("label = 'Pay'", "label = 'Buy'", "button", &["cart"], &["guard mayPay"]),
        ("return db;", "return null;", "charge", &["paying"], &["refusal pay.NO_CARD"]),
        // one entry of a table, and not what is said of the next
        ("left: 2", "left: 3", "TIMES", &["left"], &["step left"]),
        ("// F(shop.pay) `done`", "// F(shop.pay) `cart`", "TIMES", &["cart", "done"], &["step cart"]),
    ];
    for (from, to, name, steps, clauses) in cases {
        shop.edit("src/a.ts", from, to);
        let piece = shop.one();
        assert_eq!((piece.kind, piece.place.name.as_deref()), (Kind::ChangesCode, Some(name)));
        // what it cited before is what the change is about too, and no longer what the code rests on
        assert_eq!(piece.touches, steps.iter().map(|s| step(s, How::Citation)).collect::<Vec<_>>(), "{to}");
        assert_eq!(cited(&piece), clauses, "{to}");
        let of =
            |e: &NewEvidence| (e.link, matches!(&e.rests, Rests::Clause { graph_commit: Some(c), .. } if *c == head));
        assert_eq!(piece.citations.iter().map(of).collect::<Vec<_>>(), [(Link::TookFrom, true)]);
        shop.edit("src/a.ts", to, from);
    }
}

#[test]
fn a_change_with_nothing_to_go_by_has_no_step() {
    let shop = Shop::new("nothing");
    shop.write("src/a.ts", CODE);
    shop.write("src/pay.ts", "export function send() {\n  return 1;\n}\n");
    shop.commit();
    // beside functions that cite, and in none of them
    shop.edit("src/a.ts", "return 1;", "return 2;");
    let piece = shop.one();
    assert_eq!((piece.touches, piece.citations), (vec![], vec![]));
    shop.commit();
    // the domain's anchor names the file: the graph is known, and its step is not
    shop.edit("src/pay.ts", "return 1;", "return 2;");
    let piece = shop.one();
    assert_eq!((piece.touches, piece.citations), (vec![unknown(How::Affected)], vec![]));
}

#[test]
fn a_part_that_leads_to_no_step_tells_its_flow() {
    let shop = Shop::new("whole");
    shop.write("src/a.ts", "// F(shop.pay)\nexport const A = 1;\n\n// D:Order\nexport const B = 1;\n");
    shop.commit();
    shop.edit("src/a.ts", "A = 1", "A = 2");
    let piece = shop.one();
    // a whole flow is no clause
    assert_eq!((piece.touches, piece.citations), (vec![unknown(How::Citation)], vec![]));
    shop.edit("src/a.ts", "A = 2", "A = 1");
    shop.edit("src/a.ts", "B = 1", "B = 2");
    let piece = shop.one();
    assert_eq!((piece.touches.clone(), cited(&piece)), (vec![], vec!["entity Order".to_string()]));
}

#[test]
fn an_import_is_a_piece_only_alone() {
    let shop = Shop::new("import");
    shop.write("src/a.ts", CODE);
    shop.commit();
    shop.edit("src/a.ts", "import { db }", "import { db, x }");
    let piece = shop.one();
    assert_eq!((piece.place.name, piece.place.from_line, piece.touches), (None, Some(1), vec![]));
    shop.edit("src/a.ts", "return db;", "return x;");
    assert_eq!(shop.one().place.name.as_deref(), Some("charge"));
}

#[test]
fn a_deleted_file_leads_where_it_cited() {
    let shop = Shop::new("deleted");
    shop.write("src/a.ts", CODE);
    shop.commit();
    std::fs::remove_file(shop.root.join("src/a.ts")).unwrap();
    let piece = shop.one();
    let steps: Vec<_> = piece.touches.iter().filter_map(|t| t.step.as_deref()).collect();
    assert_eq!((steps, piece.citations.len()), (vec!["cart", "paying", "done", "left"], 0));
    assert_eq!((piece.place.from_line, piece.place.name), (None, None));
}

#[test]
fn a_binding_is_code_that_names_its_flows_steps() {
    let shop = Shop::new("binding");
    let binding = "kind: binding\nflow: shop.pay\nstates:\n  cart: { url: /cart }\n  done: { url: /done }\n";
    shop.write("test/pay.binding.yaml", binding);
    shop.commit();
    shop.edit("test/pay.binding.yaml", "url: /done", "url: /paid");
    let piece = shop.one();
    assert_eq!((piece.kind, piece.touches), (Kind::ChangesCode, vec![step("done", How::Citation)]));
}

#[test]
fn what_the_tools_write_is_no_piece() {
    let shop = Shop::new("viz");
    shop.write("graphs/pay/viz/index.html", "a\n");
    shop.commit();
    shop.edit("graphs/pay/viz/index.html", "a", "b");
    assert_eq!(shop.pieces(), []);
}

#[test]
fn a_clause_that_is_not_committed_has_no_commit() {
    let shop = Shop::new("commit");
    shop.write("src/a.ts", CODE);
    shop.commit();
    shop.edit("graphs/pay/flow.yaml", "\"not paid\"", "\"paid == false\"");
    shop.edit("src/a.ts", "label = 'Pay'", "label = 'Buy'");
    let pieces = shop.pieces();
    let commit = |p: &Piece| match &p.citations[0].rests {
        Rests::Clause { graph_commit, .. } => graph_commit.clone(),
        other => panic!("{other:?}"),
    };
    assert_eq!(commit(pieces.iter().find(|p| p.kind == Kind::ChangesCode).unwrap()), None);
}

#[test]
fn a_review_leads_to_the_steps_of_what_it_compared() {
    let shop = Shop::new("review");
    shop.commit();
    let tree = shop.worktree();
    let of = |names: &[&str]| tree.compared(&names.iter().map(|n| n.to_string()).collect::<Vec<_>>());
    let (touches, evidence) = of(&["F(shop.pay) mayPay", "D:pay.NO_CARD", "F(shop.pay) cart", "D:Order"]).unwrap();
    assert_eq!(touches, [step("cart", How::Comparison), step("paying", How::Comparison)]);
    assert_eq!(evidence.len(), 4);
    assert!(evidence.iter().all(|e| e.link == Link::ComparedWith));
    let (cited, miss) = of(&["F(shop.pay) mayPya"]).unwrap_err();
    assert_eq!(cited, "F(shop.pay) mayPya");
    assert!(matches!(miss, Miss::Unknown { nearest, .. } if nearest == ["F(shop.pay) `mayPay`"]));
    assert!(of(&["F(shop.pay)"]).is_err());
}

#[test]
fn a_replay_leads_to_the_steps_it_walked() {
    assert_eq!(
        walked("shop.pay", ["cart", "paying", "cart"]),
        [step("cart", How::Scenario), step("paying", How::Scenario)]
    );
}

#[test]
fn a_repository_without_graphs_has_none_to_lead_to() {
    let dir = std::env::temp_dir();
    let root = dir.to_string_lossy();
    assert!(Worktree::open(&root, &[]).is_none());
}
