// A product's claims (SPEC.md §15): the registry of tests/claims passes, and each edit of it, laid as an editor's
// buffer over the disk, gives the one finding it should, where it should. Each is held in parts as well, as an editor
// runs it: the units and the shared files give the whole check's findings.

use std::sync::Arc;

use delurio_core::check::{Report, check_folders};
use delurio_core::nodepath::normalize;
use delurio_core::sources::{self, Disk, Overlay, Sources};
use delurio_core::units::{Partition, WhyWhole, check_shared, check_unit, merge, partition};

fn at(path: &str) -> String {
    normalize(&format!("{}/tests/claims/{path}", env!("CARGO_MANIFEST_DIR")))
}

/// `(file, from, to)`: the text `from`, there once, written as `to`
type Edit<'a> = (&'a str, &'a str, &'a str);

fn laid(edits: &[Edit]) -> Arc<dyn Sources> {
    let mut over = Overlay::on_disk();
    let mut texts: std::collections::BTreeMap<&str, String> = Default::default();
    for (file, from, to) in edits {
        let text = texts.entry(file).or_insert_with(|| std::fs::read_to_string(at(file)).unwrap());
        assert_eq!(text.matches(from).count(), 1, "{file} holds {from:?} once");
        *text = text.replace(from, to);
    }
    for (file, text) in texts {
        over.put(&at(file), text);
    }
    Arc::new(over)
}

/// the check of the fixture's graphs read through `sources`, held to its parts' findings put together
fn checked(sources: &Arc<dyn Sources>, app: bool) -> Report {
    let (root, app) = (at("graphs"), app.then(|| at("")));
    let whole = sources::reading(sources.clone(), || check_folders(std::slice::from_ref(&root), app.as_deref()));
    let Partition::Units { units, .. } = partition(&root, sources) else { panic!("the fixture has units") };
    let mut parts: Vec<_> = units.iter().map(|u| check_unit(u, app.as_deref(), sources).results).collect();
    parts.push(check_shared(&root, &units, app.as_deref(), sources).results);
    assert_eq!(merge(&parts.iter().map(Vec::as_slice).collect::<Vec<_>>()), whole.results, "the parts' findings");
    whole
}

/// each finding but the pending note: `<rule> <file>:<line> <element>`
fn said(report: &Report) -> Vec<String> {
    let name = |f: &str| f.rsplit("/graphs/").next().unwrap().to_string();
    let found = report.results.iter().filter(|r| r.rule != "claim-pending");
    found.map(|r| format!("{} {}:{} {}", r.rule, name(&r.file), r.line, r.element)).collect()
}

#[test]
fn the_registry_passes() {
    let report = checked(&laid(&[]), true);
    assert_eq!(said(&report), Vec::<String>::new(), "{:#?}", report.results);
    assert_eq!(report.exit_code(true), 0);
    let pending: Vec<&str> =
        report.results.iter().filter(|r| r.rule == "claim-pending").map(|r| r.message.as_str()).collect();
    assert_eq!(pending, ["POST /v1/admin/import has no graph yet: #12, until 2027-03-31"]);
}

#[test]
fn each_failure() {
    const C: &str = "graphs/claims.yaml";
    let cases: &[(&str, &[Edit], &str)] = &[
        (
            "an operation the API gained",
            &[("api/openapi.json", "\"/keys\": {", "\"/keys\": { \"post\": { \"responses\": {} },")],
            "claim-missing claims.yaml:9 claims/api/POST /v1/keys",
        ),
        (
            "a page the app gained",
            &[(
                "web/routeTree.gen.ts",
                "  '/': typeof AppIndexRoute\n  '/notes",
                "  '/new/$kind': typeof X\n  '/': typeof AppIndexRoute\n  '/notes",
            )],
            "claim-missing claims.yaml:16 claims/web//new/{kind}",
        ),
        (
            "an operation that is gone",
            &[(C, "GET /v1/keys:", "GET /v1/old-keys: { system: gone }\n    GET /v1/keys:")],
            "claim-gone claims.yaml:13 claims/api/GET /v1/old-keys",
        ),
        (
            "a page with a method",
            &[(C, "    /: {", "    GET /: { system: x }\n    /: {")],
            "claim-gone claims.yaml:17 claims/web/GET /",
        ),
        (
            "entries of a source that is none",
            &[(C, "  web:\n    /:", "  old: {}\n  web:\n    /:")],
            "claim-gone claims.yaml:16 claims/old",
        ),
        (
            "an operation given twice, its parameter named otherwise",
            &[(C, "    GET /v1/keys:", "    GET /v1/notes/{id}: { system: again }\n    GET /v1/keys:")],
            "claim-twice claims.yaml:13 claims/api/GET /v1/notes/{id}",
        ),
        (
            "a flow that is none",
            &[(C, "{ system: static files }", "{ flows: [shop.dosya] }")],
            "claim-flow-unknown claims.yaml:20 claims/web//files/{...path}/flows/shop.dosya",
        ),
        (
            "a flow that does not list it back",
            &[(C, "{ system: static files }", "{ flows: [shop.archive] }")],
            "claim-unlisted claims.yaml:20 claims/web//files/{...path}/flows/shop.archive",
        ),
        (
            "a flow that no longer invokes the operation's action",
            &[("graphs/domain/domain.yaml", "/v1/notes/:id/archive", "/v1/notes/:id/shelve")],
            "claim-unlisted claims.yaml:11 claims/api/POST /v1/notes/{id}/archive/flows/shop.archive",
        ),
        (
            "a flow that lists what is not claimed by it",
            &[("graphs/sign-in/flow.yaml", "[POST /v1/sign-in]", "[POST /v1/sign-in, GET /v1/keys]")],
            "claim-unlisted sign-in/flow.yaml:6 flow.yaml#/claims/api/GET /v1/keys",
        ),
        (
            "a flow that lists a source there is not",
            &[("graphs/archive/flow.yaml", "claims:\n", "claims:\n  mobile: [/x]\n")],
            "claim-unlisted archive/flow.yaml:7 flow.yaml#/claims/mobile",
        ),
        (
            "an entity that is none",
            &[(C, "resource: Note", "resource: Defter")],
            "claim-entity-unknown claims.yaml:12 claims/api/GET /v1/notes/{noteId}/resource",
        ),
        (
            "a document that is not there",
            &[(C, "api/admin.yaml", "api/yok.yaml")],
            "claims-source claims.yaml:6 sources/api/api/yok.yaml",
        ),
        (
            "a route tree that is none",
            &[("web/routeTree.gen.ts", "interface FileRoutesByTo", "interface Other")],
            "claims-source claims.yaml:7 sources/web/web/routeTree.gen.ts",
        ),
        (
            "two classes",
            &[(C, "{ resource: Note }", "{ resource: Note, system: x }")],
            "schema claims.yaml:12 claims.yaml#/claims/api/GET ~1v1~1notes~1{noteId}",
        ),
        (
            "a pending entry without its day",
            &[(C, "{ issue: 12, until: 2027-03-31 }", "{ issue: 12 }")],
            "schema claims.yaml:15 claims.yaml#/claims/api/POST ~1v1~1admin~1import/pending/until",
        ),
    ];
    for (what, edits, want) in cases {
        let report = checked(&laid(edits), true);
        assert_eq!(said(&report), [want.to_string()], "{what}: {:#?}", report.results);
        assert_eq!(report.exit_code(true), 2, "{what}");
    }
}

#[test]
fn without_the_code_the_flows_are_still_held() {
    // an entry for what is gone is not known to be; a flow that is none is
    let edits: &[Edit] =
        &[("graphs/claims.yaml", "    GET /v1/keys:", "    GET /v1/old: { flows: [shop.yok] }\n    GET /v1/keys:")];
    let report = checked(&laid(edits), false);
    assert_eq!(said(&report), ["claim-flow-unknown claims.yaml:13 claims/api/GET /v1/old/flows/shop.yok"]);
    assert!(report.said[0].contains("3 sources of claims name files of the application"), "{:?}", report.said);
}

#[test]
fn a_flow_s_list_with_no_claims_above_it() {
    let mut over = Overlay::new(Arc::new(Disk));
    over.delete(&at("graphs/claims.yaml"));
    let report = checked(&(Arc::new(over) as Arc<dyn Sources>), true);
    let want = [
        "claim-unlisted archive/flow.yaml:6 flow.yaml#/claims",
        "claim-unlisted sign-in/flow.yaml:5 flow.yaml#/claims",
    ];
    assert_eq!(said(&report), want);
}

#[test]
fn claims_beside_a_domain_or_in_a_graph_s_folder() {
    // a domain's part may be named claims.yaml: its kind says so, and it is no registry
    let mut over = Overlay::on_disk();
    let part =
        "schema: delurio-graph/0\nkind: domain\nid: shop\nentities:\n  Claim: { fields: { id: { type: string } } }\n";
    over.put(&at("graphs/domain/claims.yaml"), part);
    assert_eq!(said(&checked(&(Arc::new(over) as Arc<dyn Sources>), true)), Vec::<String>::new());
    let mut over = Overlay::on_disk();
    over.put(&at("graphs/archive/claims.yaml"), "schema: delurio-graph/0\nkind: claims\n");
    let split = partition(&at("graphs"), &(Arc::new(over) as Arc<dyn Sources>));
    assert_eq!(split, Partition::Whole(WhyWhole::ClaimsInUnit(at("graphs/archive/claims.yaml"))));
}
