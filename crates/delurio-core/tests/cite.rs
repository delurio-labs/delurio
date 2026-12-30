// Citations (SPEC.md §16) on a small project of its own: which graph and which part one names, what it leads to, what
// its digest holds, and the three rules `check` holds, in a graph's words, in code and on no code at all.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use delurio_core::check::{CheckResult, Level, check_folders, sarif_text};
use delurio_core::cite::argument;
use delurio_core::cite::clause::{digest, index, messages_of, places, steps};
use delurio_core::cite::graphs::{Graphs, Miss, Named};
use delurio_core::sources::{Disk, Sources};
use delurio_core::units::{check_shared, check_unit};

const FLOW: &str = r#"schema: delurio-graph/0
kind: flow
id: shop.cart.pay
title: Pay for the cart
domain: shop.api
context:
  method: { values: [card, cash], initial: card, say: { cash: "at the door" } }
  tries: { values: [none, some], initial: none }
guards:
  # by card alone
  byCard: "method == 'card'"
  mayRetry: "byCard and tries == 'none'"
  locked: "tries == 'some'"
effects:
  tried: { set: { tries: "'some'" } }
  method: { set: { method: "'cash'" } }
initial: cart
states:
  cart:
    title: The cart
    description: "Paid by card (F(pay) `byCard`), refused by D:pay.DECLINED."
    on: { PAY: { target: paying, guard: byCard }, SWITCH: { target: cart, effect: [method] } }
  paying:
    title: Paying
    source: src/pay.ts
    invoke: { action: pay }
    on:
      DONE: paid
      FAIL: { target: cart, guard: mayRetry, effect: [tried] }
  locked: { title: Locked, on: { PAY: cart } }
  paid: { type: final, title: Paid }
assertions:
  - { id: never-paid-locked, never: "state in ['paid', 'locked'] and locked" }
"#;

const UI: &str = r#"schema: delurio-graph/0
kind: ui
id: shop.cart.pay
catalog: catalog/en.json
nodes:
  cart: { type: page, component: Page, role: main, name: { key: Cart.title }, in: [cart, paying] }
  payButton: { type: action, component: Button, role: button, text: { key: Cart.pay }, emits: PAY, in: [cart] }
"#;

const NEEDS: &str = r#"schema: delurio-graph/0
kind: needs
flow: shop.cart.pay
needs:
  - { id: pays-once, need: "a cart is paid once", evidence: [{ source: src/pay.ts }, { state: paying }, { node: payButton }] }
"#;

const DOMAIN: &str = r#"schema: delurio-graph/0
kind: domain
id: shop.api
entities:
  Cart: { fields: { id: { type: string }, source: { type: string } }, lifecycle: ["none -> open: pay"] }
policies:
  - { actor: person, needs: session, write: [Cart], do: [pay] }
"#;

const DOMAIN_ACTIONS: &str = r#"schema: delurio-graph/0
kind: domain
id: shop.api
actions:
  pay:
    route: POST /pay
    source: src/pay.ts
    refusals: { DECLINED: { status: 402 } }
policies:
  - { actor: ai, needs: session, write: [Cart], do: [pay] }
invariants:
  - { id: paid-once, rule: "a cart is paid once" }
"#;

fn nav(id: &str, page: &str) -> String {
    format!(
        "schema: delurio-graph/0\nkind: nav\nid: {id}\ntitle: The app\nframes:\n  main: {{ title: Main }}\npages:\n  home: {{ path: /, title: Home, frame: main }}\n  {page}: {{ path: /{page}, title: A page, frame: main }}\nentries:\n  - {{ from: home, to: {page}, how: link }}\n"
    )
}

/// a project in a folder of its own, a repository of git's by its `.git`, whose listing git refuses: its folders are
/// then walked
fn project(name: &str, files: &[(&str, &str)]) -> PathBuf {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join("cite").join(name);
    let _ = std::fs::remove_dir_all(&dir);
    let (web, desk) = (nav("shop.web", "cart"), nav("shop.desk", "till"));
    let own = [
        (".git", "gitdir: nowhere\n"),
        ("graphs/pay/flow.yaml", FLOW),
        ("graphs/pay/ui.yaml", UI),
        ("graphs/pay/catalog/en.json", r#"{ "Cart.title": "Your cart", "Cart.pay": "Pay" }"#),
        ("graphs/pay/needs.yaml", NEEDS),
        ("graphs/domain/domain.yaml", DOMAIN),
        ("graphs/domain/actions.yaml", DOMAIN_ACTIONS),
        ("graphs/web/nav.yaml", web.as_str()),
        ("graphs/desk/nav.yaml", desk.as_str()),
        ("src/pay.ts", "export const pay = 1;\n"),
    ];
    for (file, text) in own.iter().chain(files) {
        let path = dir.join(file);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }
    dir
}

fn graphs(dir: &Path) -> Graphs {
    Graphs::under(&[dir.join("graphs").to_string_lossy().into_owned()], false)
}

fn named(g: &Graphs, citation: &str) -> Named {
    g.find(&argument(citation).unwrap()).unwrap_or_else(|e| panic!("{citation}: {}", e.said())).unwrap()
}

fn kind(g: &Graphs, citation: &str) -> String {
    let n = named(g, citation);
    format!("{} {}", n.hit.kind.as_str(), n.hit.name)
}

fn missed(g: &Graphs, citation: &str) -> Miss {
    g.find(&argument(citation).unwrap()).err().unwrap_or_else(|| panic!("{citation} names something"))
}

fn states(g: &Graphs, citation: &str) -> Vec<String> {
    steps(&named(g, citation), g).0.into_iter().map(|s| s.state).collect()
}

#[test]
fn a_flow_s_name_is_its_own_part_first() {
    let g = graphs(&project("names", &[]));
    for (citation, is) in [
        ("F(pay) cart", "step cart"),
        ("F(pay) nodes/cart", "node cart"),
        ("F(cart.pay) PAY", "event PAY"),
        ("F(shop.cart.pay) cart/PAY", "event cart/PAY"),
        ("F(pay) byCard", "guard byCard"),
        ("F(pay) method", "variable method"),
        ("F(pay) effects/method", "effect method"),
        ("F(pay) method/cash", "variable method/cash"),
        ("F(pay) tried", "effect tried"),
        ("F(pay) payButton", "node payButton"),
        ("F(pay) pays-once", "need pays-once"),
        ("F(pay) never-paid-locked", "assertion never-paid-locked"),
        ("F(pay) states/locked", "step locked"),
        ("F(pay) guards/locked", "guard locked"),
        ("F(pay) assertions", "section assertions"),
        ("F(pay)", "flow shop.cart.pay"),
        ("D:pay", "action pay"),
        ("D:pay.DECLINED", "refusal pay.DECLINED"),
        ("D:pay.policy", "policy pay.policy"),
        ("D:Cart", "entity Cart"),
        ("D:Cart.id", "field Cart.id"),
        ("D:Cart.source", "field Cart.source"),
        ("D:Cart.lifecycle", "lifecycle Cart.lifecycle"),
        ("D:paid-once", "invariant paid-once"),
        ("D:api/policies", "section policies"),
        ("N:till", "page till"),
        ("N:web/home", "page home"),
        ("N:home->till", "entry home->till"),
        ("N:desk/frame:main", "frame frame:main"),
    ] {
        assert_eq!(kind(&g, citation), is, "{citation}");
    }
}

#[test]
fn what_names_nothing_or_two_things_says_what_to_write() {
    let g = graphs(&project("misses", &[]));
    let said = |c: &str| missed(&g, c).said();
    assert_eq!(
        said("F(pay) locked"),
        "is a step and a guard of shop.cart.pay: write F(pay) `states/locked` or F(pay) `guards/locked`"
    );
    assert_eq!(said("N:home"), "is a name of shop.desk and of shop.web: write N:desk/home or N:web/home");
    assert_eq!(said("F(pay) byCrad"), "names nothing in shop.cart.pay; did you mean F(pay) `byCard`?");
    assert_eq!(said("F(pay) cash"), "names nothing in shop.cart.pay; did you mean F(pay) `method/cash`?");
    assert_eq!(said("F(cart.pya) cart"), "names no flow of the project; did you mean F(cart.pay) `cart`?");
    assert_eq!(said("D:pay.DECLINE"), "names nothing in shop.api; did you mean D:pay.DECLINED?");
    assert_eq!(said("D:nothing-like-it"), "names nothing in shop.api");
    // a pattern: the flow is held, the name is the reader's
    assert!(g.find(&argument("F(pay) FAIL.*").unwrap()).unwrap().is_none());
    assert!(matches!(missed(&g, "F(nope) FAIL.*"), Miss::Unknown { .. }));
}

#[test]
fn an_id_that_is_the_name_wins_and_a_shared_end_names_neither() {
    let flow = |id: &str| FLOW.replace("shop.cart.pay", id);
    let (short, other) = (flow("pay"), flow("admin.cart.pay"));
    let dir = project("ids", &[("graphs/short/flow.yaml", short.as_str()), ("graphs/other/flow.yaml", other.as_str())]);
    let g = graphs(&dir);
    assert_eq!(named(&g, "F(pay) byCard").graph.id, "pay");
    let Miss::Ambiguous { spellings, .. } = missed(&g, "F(cart.pay) byCard") else { panic!("two flows end so") };
    assert_eq!(spellings, ["F(admin.cart.pay) `byCard`", "F(shop.cart.pay) `byCard`"]);
}

#[test]
fn the_steps_a_clause_leads_to() {
    let g = graphs(&project("steps", &[]));
    assert_eq!(states(&g, "F(pay) cart"), ["cart"]);
    assert_eq!(states(&g, "F(pay) PAY"), ["cart", "locked"]);
    assert_eq!(states(&g, "F(pay) locked/PAY"), ["locked"]);
    // through mayRetry, which reads it
    assert_eq!(states(&g, "F(pay) byCard"), ["cart", "paying"]);
    // no transition uses it
    assert_eq!(states(&g, "F(pay) guards/locked"), Vec::<String>::new());
    assert_eq!(states(&g, "F(pay) tried"), ["paying"]);
    assert_eq!(states(&g, "F(pay) tries"), ["paying"]);
    assert_eq!(states(&g, "F(pay) payButton"), ["cart"]);
    assert_eq!(states(&g, "F(pay) never-paid-locked"), ["paid", "locked"]);
    assert_eq!(states(&g, "F(pay) pays-once"), ["paying", "cart"]);
    for of_the_action in ["D:pay", "D:pay.DECLINED", "D:pay.policy"] {
        assert_eq!(states(&g, of_the_action), ["paying"]);
    }
    assert_eq!(states(&g, "D:Cart"), Vec::<String>::new());
}

#[test]
fn a_clause_s_places_are_its_own_lines() {
    let g = graphs(&project("places", &[]));
    let of = |c: &str| -> Vec<(String, usize, usize, String)> {
        let file = |f: &str| f.rsplit('/').next().unwrap().to_string();
        places(&named(&g, c)).into_iter().map(|p| (file(&p.file), p.line, p.end_line, p.text)).collect()
    };
    let guard = "  byCard: \"method == 'card'\"".to_string();
    assert_eq!(of("F(pay) byCard"), [("flow.yaml".into(), 11, 11, guard)]);
    let paying = &of("F(pay) paying")[0];
    assert_eq!((paying.1, paying.2), (23, 29));
    assert!(paying.3.ends_with("effect: [tried] }"), "{}", paying.3);
    // an event in two states, a policy in two files
    assert_eq!(of("F(pay) PAY").len(), 2);
    let policies: Vec<String> = of("D:pay.policy").into_iter().map(|p| p.0).collect();
    assert_eq!(policies.len(), 2);
    assert!(policies.contains(&"domain.yaml".to_string()) && policies.contains(&"actions.yaml".to_string()));
    let messages = messages_of(&named(&g, "F(pay) payButton"));
    assert_eq!(messages.get("Cart.pay").and_then(|m| m.as_str()), Some("Pay"));
}

#[test]
fn a_digest_changes_when_what_the_clause_says_does() {
    let before = graphs(&project("digest-before", &[]));
    // quotes, a comment, an indent, a line moved and an anchor: the same clauses
    let same = FLOW
        .replace("  # by card alone\n", "\n\n")
        .replace("byCard: \"method == 'card'\"", "byCard: method == 'card' # the card")
        .replace("source: src/pay.ts", "source: src/elsewhere.ts");
    let catalog = r#"{ "Cart.title": "Your cart", "Cart.pay": "Pay now" }"#;
    let files = [("graphs/pay/flow.yaml", same.as_str()), ("graphs/pay/catalog/en.json", catalog)];
    let after = graphs(&project("digest-after", &files));
    let of = |g: &Graphs, c: &str| digest(&named(g, c));
    for c in ["F(pay) byCard", "F(pay) paying", "F(pay) nodes/cart"] {
        assert_eq!(of(&before, c), of(&after, c), "{c}");
    }
    // a node's message is part of it
    assert_ne!(of(&before, "F(pay) payButton"), of(&after, "F(pay) payButton"));
    // canonical JSON (RFC 8785) of the graph, the kind, the name and the value
    let data = r#"{"graph":"shop.cart.pay","kind":"guard","name":"byCard","value":"method == 'card'"}"#;
    assert_eq!(of(&before, "F(pay) byCard"), delurio_core::check::sha256_hex(data.as_bytes()));
}

#[test]
fn a_whole_flow_and_a_section_are_an_index() {
    let g = graphs(&project("index", &[]));
    let flow = index(&named(&g, "F(pay)"));
    assert_eq!(flow.title.as_deref(), Some("Pay for the cart"));
    assert_eq!(flow.parts["step"], ["cart", "paying", "locked", "paid"]);
    assert_eq!(flow.parts["need"], ["pays-once"]);
    let section = index(&named(&g, "D:policies"));
    assert_eq!(section.parts["policy"], ["pay.policy"]);
    assert_eq!(index(&named(&g, "N:web/entries")).parts["entry"], ["home->cart"]);
}

/// the citations' findings of a check, with their files from the project's folder
fn cited(dir: &Path, given: &str, app: bool) -> (Vec<String>, Vec<String>) {
    let at = |p: &str| dir.join(p).to_string_lossy().into_owned();
    let root = dir.to_string_lossy().into_owned();
    let report = check_folders(&[at(given)], app.then_some(root.as_str()));
    let of_citations = |r: &&CheckResult| {
        ["citation-unknown", "citation-ambiguous", "citation-line"].contains(&r.rule.as_str()) || r.rule == "config"
    };
    let file = |r: &CheckResult| {
        let whole = delurio_core::nodepath::resolve1(&r.file);
        whole.strip_prefix(&format!("{root}/")).unwrap_or(&whole).to_string()
    };
    let line = |r: &CheckResult| {
        let level = if r.level == Level::Error { "error" } else { "warning" };
        format!("{}:{}:{}: {level} {}", file(r), r.line, r.column, r.rule)
    };
    (report.results.iter().filter(of_citations).map(line).collect(), report.said)
}

const CODE: &str = "// ğ F(pay) `byCard` is right, D:pay.NOPE is not\n// N:home is two pages\n// D:12-14 is a line\n";

#[test]
fn code_is_read_where_the_project_asks() {
    let asks = |list: &str| format!("delurio: 0.29.0\ncheck:\n  citations: {list}\n");
    let wrong = [
        "src/a.ts:1:32: error citation-unknown",
        "src/a.ts:2:4: error citation-ambiguous",
        "src/a.ts:3:4: error citation-line",
    ];
    let binary = "\u{0}";
    let yaml = asks("[src, \"!src/wrong.test.ts\", nowhere]");
    let dir = project(
        "code",
        &[
            ("delurio.yaml", yaml.as_str()),
            ("src/a.ts", CODE),
            ("src/wrong.test.ts", CODE),
            ("lib/b.ts", CODE),
            ("src/c.bin", binary),
        ],
    );
    std::fs::write(dir.join("src/d.bin"), [0xff, 0xfe]).unwrap();
    let (found, said) = cited(&dir, "graphs", true);
    assert_eq!(found, [&["delurio.yaml:3:42: error config"][..], &wrong[..]].concat());
    assert_eq!(said, ["check.citations: 1 file is not UTF-8 or over 2 MiB, and not read for citations (SPEC.md §16)"]);
    // whatever folder the run was given, the graphs are the project's
    assert_eq!(cited(&dir, "graphs/web", true).0.len(), 4);
    // --no-app: not looked for, and its one line says so
    let (found, said) = cited(&dir, "graphs", false);
    assert_eq!(found, Vec::<String>::new());
    assert_eq!(said.len(), 1);
    assert!(said[0].ends_with("; nor were the citations in its code (check.citations, SPEC.md §16)"), "{said:?}");
    // no key, no code read
    let none = project("code-unasked", &[("delurio.yaml", "delurio: 0.29.0\n"), ("src/a.ts", CODE)]);
    assert_eq!(cited(&none, "graphs", true), (Vec::new(), Vec::new()));
}

#[test]
fn a_graph_s_words_are_read_always_as_warnings() {
    let flow = FLOW.replace("D:pay.DECLINED.\"", "D:pay.NOPE.\"  # D:nope in a comment is not read");
    let dir = project("words", &[("graphs/pay/flow.yaml", flow.as_str())]);
    let warning = ["graphs/pay/flow.yaml:21:5: warning citation-unknown"];
    assert_eq!(cited(&dir, "graphs", true).0, warning);
    assert_eq!(cited(&dir, "graphs", false).0, warning);
    // one graph checked by hand, with no project's file: its citations of the others beside it are found
    assert_eq!(cited(&dir, "graphs/pay", true).0, warning);
}

#[test]
fn a_part_of_a_folder_is_checked_without_its_citations() {
    let flow = FLOW.replace("D:pay.DECLINED.", "D:pay.NOPE.");
    let yaml = "delurio: 0.29.0\ncheck: { citations: [src] }\n";
    let files = [("graphs/pay/flow.yaml", flow.as_str()), ("delurio.yaml", yaml), ("src/a.ts", CODE)];
    let dir = project("part", &files);
    let disk: Arc<dyn Sources> = Arc::new(Disk);
    let root = dir.to_string_lossy().into_owned();
    let unit = check_unit(&format!("{root}/graphs/pay"), Some(&root), &disk);
    let shared = check_shared(&format!("{root}/graphs"), &[format!("{root}/graphs/pay")], Some(&root), &disk);
    assert!(unit.results.iter().chain(&shared.results).all(|r| !r.rule.starts_with("citation-")));
    assert_eq!(cited(&dir, "graphs", true).0.len(), 4);
}

#[test]
fn a_citation_in_code_is_under_approot_in_sarif() {
    let dir = project(
        "sarif",
        &[("delurio.yaml", "delurio: 0.29.0\ncheck: { citations: [src] }\n"), ("src/a.ts", "// D:nope\n")],
    );
    let root = dir.to_string_lossy().into_owned();
    let report = check_folders(&[dir.join("graphs").to_string_lossy().into_owned()], Some(&root));
    let sarif = delurio_core::js::json_parse(&sarif_text(&report, true)).unwrap();
    let run = &sarif.get_array("runs").unwrap()[0];
    let result = run.get_array("results").unwrap().iter().find(|r| r.get_str("ruleId") == Some("citation-unknown"));
    let location = result.unwrap().get_array("locations").unwrap()[0].get("physicalLocation").unwrap().clone();
    let artifact = location.get("artifactLocation").unwrap();
    assert_eq!((artifact.get_str("uri"), artifact.get_str("uriBaseId")), (Some("src/a.ts"), Some("APPROOT")));
    let base = run.get("originalUriBaseIds").and_then(|b| b.get("APPROOT")).unwrap();
    assert_eq!(base.get_str("uriBaseId"), Some("SRCROOT"));
}

#[test]
fn a_clause_that_was_kept_is_found_again_by_its_names() {
    let dir = project("kept", &[]);
    let g = graphs(&dir);
    let citations = [
        "F(pay) cart",
        "F(pay) cart/PAY",
        "F(pay) PAY",
        "F(pay) byCard",
        "F(pay) never-paid-locked",
        "F(pay) context/method",
        "F(pay) method/cash",
        "F(pay) effects/method",
        "F(pay) nodes/payButton",
        "D:pay",
        "D:pay.DECLINED",
        "D:pay.policy",
        "N:till",
    ];
    for citation in citations {
        let named = named(&g, citation);
        let (id, kind) = (named.graph.id.as_str(), named.hit.kind.as_str());
        let again =
            g.clause(id, kind, &named.hit.name).unwrap().unwrap_or_else(|| panic!("{citation} is not found again"));
        assert_eq!((&again.hit, digest(&again)), (&named.hit, digest(&named)), "{citation}");
        assert!(g.clause(id, kind, "gone").unwrap().is_none());
        assert!(g.clause("shop.gone", kind, &named.hit.name).unwrap().is_none());
    }
}
