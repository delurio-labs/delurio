use super::*;

#[test]
fn every_schema_compiles() {
    for kind in KINDS {
        let v = validator(kind);
        assert_eq!(v.pointer(v.root()), "");
    }
}

// each file of a folder made for the test, with what the schema rule says of it: `<line>:<column> <message>`
fn findings_of(name: &str, files: &[(&str, &str)]) -> Vec<(String, Vec<String>)> {
    let dir = std::env::temp_dir().join(format!("delurio-schemas-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("the folder is made");
    let mut out = Vec::new();
    for (file, text) in files {
        let path = dir.join(file);
        std::fs::write(&path, text).expect("the file is written");
        let path = path.to_string_lossy().into_owned();
        let said = validate_file(&path).iter().map(|f| format!("{}:{} {}", f.line, f.column, f.message)).collect();
        out.push((file.to_string(), said));
    }
    let _ = std::fs::remove_dir_all(&dir);
    out
}

#[test]
fn a_binding_is_known_by_its_name() {
    assert_eq!(schema_kind_of("graphs/team/binding.yaml"), Some(SchemaKind::Binding));
    assert_eq!(schema_kind_of("graphs/replay.base.binding.yaml"), Some(SchemaKind::Binding));
    assert_eq!(schema_kind_of("graphs/team/binding.noSessions.yaml"), Some(SchemaKind::Binding));
    assert_eq!(schema_kind_of("graphs/team/binding.common.yaml"), Some(SchemaKind::Binding));
    assert!(!is_binding_name("binding..yaml"));
    assert!(!is_binding_name("bindings.yaml"));
    assert!(!is_binding_name("binding.yml"));
    assert_eq!(schema_kind_of("graphs/team/tutorial.yaml"), None);
}

#[test]
fn a_binding_of_a_flow_of_a_navigation_graph_and_a_shared_one_follow_the_schema() {
    let flow = r##"schema: delurio-graph/0
kind: binding
flow: demo.team
extends: ../replay.base.binding.yaml
commands: { timeout: 240 }
apps: { app: "http://127.0.0.1:3000" }
browser: { width: 390, height: 844, locale: tr-TR, timeout: 20, ignoreHTTPSErrors: true }
data: { seed: { json: .work/seed.json }, env: { dotenv: .work/replay.env } }
accounts:
  owner: { address: owner@example.test, pin: 1234 }
signIn:
  - goto: "{app}/login"
  - fill: { label: Email, value: "{address}" }
  - click: { role: button, name: /Sign in|Giriş/ }
scenarios:
  owner:
    given: { role: owner, taken: false }
    as: owner
    open: "{app}/team"
    vars: { invitee: "ada@example.test" }
    setup: [{ run: [node, seed.mjs, 3] }]
    viewport: { width: 390, height: 844 }
    then: { next: [{ lastStep: false }, { lastStep: true, found: null }] }
  entered:
    given: { role: owner, taken: false }
    open: "{app}/"
    enter: { nav: ../nav, entry: "frame:workspace->team" }
events:
  NAVIGATE: [{ goto: "{app}/elsewhere", as: owner }, { reload: true }, { key: Escape }]
states:
  teamPage: { url: "{app}/team", text: Members }
  inviting:
    call: { url: "{app}/api/invite", method: POST, code: error.code, returns: { DONE: { path: ok, equals: true } } }
    fail: { FAIL.network: abort, FAIL.unavailable: { status: 503, body: '{"detail":"{message}"}' }, FAIL.timeout: hang }
  left: { url: "{app}/elsewhere", before: [{ waitResponse: { url: "{app}/api/*", status: 200 } }] }
  filled: { storage: { session: { "rehber:*": absent }, local: { theme: /^(dark|light)$/, visits: 3 } } }
  sending: { call: { url: "{shop}/orders", method: POST, status: [201, 409] } }
  inert: { call: { url: "{embed}/rehber/v1/*/guides*", status: 404 } }
nodes:
  memberItem: { count: "{seed.members}" }
  removeButton: { role: button, name: Remove, within: { css: "#members" }, nth: 0, before: [{ click: { testId: menu } }] }
  moveUp:
    role: button
    name: Move up
    before: { listPage: [{ click: { role: button, name: Actions } }], rowPage: [] }
  saveButton: { before: [{ click: { role: button, name: Dismiss }, optional: true }, { fill: { label: Note, value: x }, optional: true }] }
  avatar: { skip: drawn on a canvas }
  newestRow: { role: row, within: { role: table, name: Weeks }, nth: -1 }
  stepBox: { near: { role: button, name: Order } }
  screenPart:
    role: dialog
    name: Order a coffee
    draws: { flow: ../cafe/order, bind: ../cafe/order/binding.yaml, given: { oat: true }, states: { sentPage: done } }
effects:
  sendInvitation:
    - { run: [node, mail.mjs], expect: sent }
    - { attach: { label: Photo, file: [fixtures/a.png] } }
    - { attach: { css: "input[type=file]", run: [node, csv.mjs], fileName: grades.csv, mimeType: text/csv } }
    - download: { name: grades-*.csv, rows: 3, columns: [Name, Grade], cells: [{ row: 1, column: Name, equals: Ada }, { cell: B2, equals: 90 }] }
    - { resize: { width: 800, height: 600 } }
settle: { quiet: 300, max: 8000 }
parallel: { walks: auto, serial: [[owner, entered]] }
session: { check: { open: "{app}/account", find: { role: heading, name: Account } }, maxAge: 12h, fresh: [entered] }
snapshot: { save: [{ run: [node, save.mjs] }], restore: [{ run: [node, restore.mjs] }] }
mask: [credential, personal]
pageErrors: report
"##;
    let nav = r#"kind: binding
nav: demo.panel
commands: { timeout: 1800 }
apps: { panel: "http://panel.test" }
accounts: { owner: { address: owner@example.test } }
setup: [{ run: [psql, -c, "select 1"] }]
personas:
  viewer: { as: owner, setup: [{ run: [psql, -c, "update membership set role = 'viewer'"] }] }
frames:
  workspace:
    find: { role: navigation, name: Main menu }
    user: { open: [{ click: { css: "button.avatar" } }], find: { role: menu } }
pages:
  signIn: { skip: the realm's page }
  connections: { refusal: { text: Only an owner manages its connections. }, samples: { workspace: ws-1 } }
entries:
  "frame:workspace->signOut": { follow: false }
  "overview->projects": { role: link, name: All projects }
parallel: 2
"#;
    let shared = r#"kind: binding
mask: []
signIn: [{ goto: "{app}/login" }]
browser: { locale: tr-TR }
session: { check: { open: "{app}/", find: { role: main } } }
"#;
    let found = findings_of(
        "good",
        &[("binding.yaml", flow), ("panel.nav.binding.yaml", nav), ("replay.base.binding.yaml", shared)],
    );
    for (file, said) in found {
        assert_eq!(said, Vec::<String>::new(), "{file}");
    }
}

// a scenario's then gives an effect a list of entries, read in order, or one entry that holds every time (SPEC.md §7)
#[test]
fn a_scenario_s_then_is_a_list_of_entries_or_one_entry() {
    let binding =
        |then: &str| format!("kind: binding\nflow: demo.team\nscenarios:\n  s:\n    open: /\n    then: {then}\n");
    let good = findings_of(
        "then-good",
        &[
            ("binding.yaml", &binding("{ next: [ { lastStep: false }, { lastStep: true } ] }")),
            ("binding.every.yaml", &binding("{ dialogOpens: { movingOff: false, signInSaved: false } }")),
            ("binding.both.yaml", &binding("{ next: [ { lastStep: true } ], dialogOpens: { movingOff: false } }")),
        ],
    );
    for (file, said) in good {
        assert_eq!(said, Vec::<String>::new(), "{file}");
    }
    let bad = findings_of(
        "then-bad",
        &[
            ("binding.yaml", &binding("{ next: [] }")),
            ("binding.empty.yaml", &binding("{ dialogOpens: {} }")),
            ("binding.word.yaml", &binding("{ dialogOpens: open }")),
            ("binding.deep.yaml", &binding("{ dialogOpens: { movingOff: [false] } }")),
        ],
    );
    for (file, said) in &bad {
        assert_eq!(said.len(), 1, "{file}: {said:?}");
    }
}

// a binding's commands get 180 s each unless `commands.timeout` says otherwise: more than 0 and at most 1800 s, so a
// time written in milliseconds (180000) is refused rather than read as two days
#[test]
fn a_command_s_time_is_more_than_0_and_at_most_1800_seconds() {
    let good = findings_of(
        "commands-good",
        &[
            ("binding.yaml", "kind: binding\nflow: demo.team\ncommands: { timeout: 1800 }\n"),
            ("binding.quick.yaml", "kind: binding\nflow: demo.team\ncommands: { timeout: 0.5 }\n"),
            ("binding.left.yaml", "kind: binding\nflow: demo.team\ncommands: {}\n"),
            ("panel.nav.binding.yaml", "kind: binding\nnav: demo.panel\ncommands: { timeout: 600 }\n"),
        ],
    );
    for (file, said) in good {
        assert_eq!(said, Vec::<String>::new(), "{file}");
    }
    let bad = findings_of(
        "commands-bad",
        &[
            ("binding.yaml", "kind: binding\nflow: demo.team\ncommands: { timeout: 0 }\n"),
            ("binding.below.yaml", "kind: binding\nflow: demo.team\ncommands: { timeout: -30 }\n"),
            ("binding.ms.yaml", "kind: binding\nflow: demo.team\ncommands: { timeout: 180000 }\n"),
            ("binding.text.yaml", "kind: binding\nflow: demo.team\ncommands: { timeout: 3m }\n"),
            ("binding.key.yaml", "kind: binding\nflow: demo.team\ncommands: { timeot: 240 }\n"),
            ("binding.flat.yaml", "kind: binding\nflow: demo.team\ncommands: 240\n"),
            ("panel.nav.binding.yaml", "kind: binding\nnav: demo.panel\ncommands: { timeout: 3600 }\n"),
        ],
    );
    let said: Vec<(&str, Vec<&str>)> =
        bad.iter().map(|(f, s)| (f.as_str(), s.iter().map(String::as_str).collect())).collect();
    assert_eq!(
        said,
        [
            ("binding.yaml", vec!["3:22 commands.timeout: must be > 0"]),
            ("binding.below.yaml", vec!["3:22 commands.timeout: must be > 0"]),
            ("binding.ms.yaml", vec!["3:22 commands.timeout: must be <= 1800"]),
            ("binding.text.yaml", vec!["3:22 commands.timeout: must be a number"]),
            ("binding.key.yaml", vec![r#"3:13 commands: "timeot" is not a key here; did you mean "timeout"?"#]),
            ("binding.flat.yaml", vec!["3:11 commands: must be an object"]),
            ("panel.nav.binding.yaml", vec!["3:22 commands.timeout: must be <= 1800"]),
        ]
    );
}

#[test]
fn a_binding_that_does_not_follow_the_schema_is_told_where_and_why() {
    let text = r#"kind: binding
flow: demo.team
scenarious:
  owner: { open: "{app}/team" }
scenarios:
  owner:
    open: "{app}/team"
    setup: [{ click: { role: button, name: Reset } }]
  member: { given: { role: member } }
  next: { open: "{app}/", then: { next: lastStep } }
events:
  NAVIGATE:
    - { goto: "{app}/x", click: { role: link, name: Away } }
    - { key: Enter, expect: done }
    - { as: owner }
states:
  inviting: { fail: { FAIL.network: abort } }
  sent: { call: { url: "{app}/api", methd: POST } }
  kept: { storage: { cookie: { a: b } } }
  posted: { call: { url: "{app}/x", status: 99 } }
  shown: { storage: { session: {} } }
nodes:
  approve: { role: button, name: Approve, exact: true }
  part: { draws: { flow: ../cafe/order, state: done } }
  box: { near: { nth: 1 } }
  moved: { before: { listPage: { click: { role: button } } } }
  kept: { before: {} }
  left: { before: [{ goto: "{app}/", optional: true }] }
effects:
  sendInvitation: [{ attach: { label: File, run: [node, gen.mjs] } }]
pageErrors: warn
mask: [secret, credential, credential]
"#;
    // in the order the schema finds them; check sorts every finding by its place
    let found = findings_of("bad", &[("binding.yaml", text)]);
    assert_eq!(
        found[0].1,
        [
            r#"3:1 the file: "scenarious" is not a key here; did you mean "scenarios"?"#,
            r#"32:8 mask.0: must be "credential", "personal" or "internal""#,
            r#"32:7 mask: must NOT have duplicate items (items ## 1 and 2 are identical)"#,
            r#"31:13 pageErrors: must be "fail" or "report""#,
            concat!(
                r#"8:22 scenarios.owner.setup.0.click: is not allowed here (a setup runs commands, and on a flow "#,
                "with no screen sends requests: there is no page)"
            ),
            r#"10:41 scenarios.next.then.next: must be a list or an object"#,
            r#"13:33 events.NAVIGATE.0.click: is not allowed here (an action does one thing: give each its own item)"#,
            r#"14:7 events.NAVIGATE.1: "run" is missing (expect goes with run)"#,
            concat!(
                r#"15:7 events.NAVIGATE.2: "goto" or "reload" or "click" or "fill" or "attach" or "key" or "waitUrl" or "#,
                r#""waitText" or "waitResponse" or "download" or "resize" or "run" or "WebAuthn.addCredential" or "#,
                r#""request" is missing"#
            ),
            r#"17:13 states.inviting: "call" is missing (fail makes the state's call fail, so it needs call)"#,
            r#"18:37 states.sent.call: "methd" is not a key here; did you mean "method"?"#,
            r#"19:22 states.kept.storage: "cookie" is not a key here"#,
            r#"20:45 states.posted.call.status: must be >= 100"#,
            r#"21:32 states.shown.storage.session: needs at least 1 key"#,
            r#"23:43 nodes.approve: "exact" is not a key here"#,
            concat!(
                r#"24:9 nodes.part: "role" or "text" or "label" or "testId" or "css" is missing (draws finds the element "#,
                r#"that holds the drawn screen by the node's own locator)"#
            ),
            r#"24:41 nodes.part.draws: "state" is not a key here; did you mean "states"?"#,
            r#"25:16 nodes.box.near: "role" or "text" or "label" or "testId" or "css" is missing"#,
            r#"26:32 nodes.moved.before.listPage: must be a list"#,
            r#"27:19 nodes.kept.before: needs at least 1 key"#,
            r#"28:20 nodes.left.before.0: "click" or "fill" or "attach" is missing (optional goes with click, fill or attach)"#,
            r#"30:30 effects.sendInvitation.0.attach: "fileName" is missing (run gives a file of the name fileName)"#,
        ]
    );
}

// a field kept read-only while its form is sent (SPEC.md §4): only on a field whose role takes aria-readonly, or a
// native date or time input
#[test]
fn a_field_is_read_only_only_where_it_can_be() {
    let good = r#"schema: delurio-graph/0
kind: ui
id: demo.invite
catalog: catalog/en.json
nodes:
  address: { type: field, component: TextField, role: textbox, in: [asking, inviting], readOnlyIn: [inviting] }
  due: { type: field, native: date, in: [asking, inviting], readOnlyIn: [inviting] }
  roles: { type: field, component: List, role: radiogroup, in: [asking, inviting], readOnlyIn: [inviting] }
  send: { type: action, component: Button, role: button, in: [asking, inviting], disabledIn: [inviting], emits: SEND }
"#;
    let bad = r#"schema: delurio-graph/0
kind: ui
id: demo.invite
catalog: catalog/en.json
nodes:
  send: { type: action, role: button, readOnlyIn: [inviting], emits: SEND }
  option: { type: field, role: radio, readOnlyIn: [inviting] }
  upload: { type: field, native: file, readOnlyIn: [inviting] }
  bare: { type: field, readOnlyIn: [inviting] }
  flat: { type: field, role: textbox, readOnlyIn: inviting }
"#;
    assert_eq!(findings_of("read-only-good", &[("ui.yaml", good)])[0].1, Vec::<String>::new());
    let found = findings_of("read-only-bad", &[("ui.yaml", bad)]);
    let because = concat!(
        "(readOnlyIn is only on a field that can be read-only: one whose role takes aria-readonly (checkbox, ",
        "columnheader, combobox, grid, gridcell, listbox, radiogroup, rowheader, searchbox, slider, spinbutton, switch, ",
        "textbox, treegrid), or a native date, time, datetime-local, month or week input)"
    );
    assert_eq!(
        found[0].1,
        [
            format!("6:51 nodes.send.readOnlyIn: is not allowed here {because}"),
            format!("7:51 nodes.option.readOnlyIn: is not allowed here {because}"),
            format!("8:52 nodes.upload.readOnlyIn: is not allowed here {because}"),
            format!("9:36 nodes.bare.readOnlyIn: is not allowed here {because}"),
            "10:51 nodes.flat.readOnlyIn: must be a list".to_string(),
        ]
    );
}

// a passkey in the walk's own browser, so that a walk can sign in by passkey (SPEC.md §7)
#[test]
fn a_passkey_is_given_by_its_relying_party_its_id_its_key_and_its_user() {
    let good = r#"kind: binding
flow: demo.signIn
data: { keys: { json: .work/keys.json } }
accounts:
  owner: { address: owner@example.test, passkeyId: AAEC, passkeyKey: "{keys.owner}" }
signIn:
  - WebAuthn.addCredential: { rpId: id.example.test, credentialId: "{passkeyId}", privateKey: "{passkeyKey}", userHandle: dXNlci0x }
  - goto: "{app}/login"
  - click: { role: button, name: Sign in with a passkey }
events:
  PASSKEY:
    - { WebAuthn.addCredential: { rpId: "{rp}", credentialId: Zm9vYmFy_-, privateKey: "{keys.member}", resident: false, signCount: 3 }, as: member }
    - { WebAuthn.addCredential: { rpId: localhost, credentialId: a, privateKey: b, userHandle: "user-{walk}", resident: true, signCount: 0 } }
"#;
    let long = "u".repeat(87);
    let bad = format!(
        r#"kind: binding
flow: demo.signIn
events:
  PASSKEY:
    - WebAuthn.addCredential: {{ rpId: "https://id.example.test", credentialId: "ab+/==", privateKey: k, userHandle: u }}
    - WebAuthn.addCredential: {{ rpId: id.example.test, credentialId: abc, privateKey: k }}
    - WebAuthn.addCredential: {{ rpId: id.example.test, credentialId: abc, privateKey: k, resident: false, signCount: -1, transport: usb }}
    - {{ WebAuthn.addCredential: {{ rpId: id.example.test, credentialId: abc, privateKey: k, userHandle: u }}, click: {{ role: button }} }}
    - {{ WebAuthn.addCredential: {{ rpId: id.example.test, credentialId: abc, privateKey: k, userHandle: u }}, optional: true }}
    - WebAuthn.addCredential: {{ credentialId: abc, privateKey: k, userHandle: {long} }}
scenarios:
  s: {{ open: "{{app}}/", setup: [{{ WebAuthn.addCredential: {{ rpId: x, credentialId: a, privateKey: k, userHandle: u }} }}] }}
"#
    );
    let found = findings_of("passkey", &[("binding.yaml", good), ("binding.bad.yaml", &bad)]);
    assert_eq!(found[0].1, Vec::<String>::new());
    assert_eq!(
        found[1].1,
        [
            concat!(
                r#"12:58 scenarios.s.setup.0.WebAuthn.addCredential: is not allowed here (a setup runs commands, and "#,
                "on a flow with no screen sends requests: there is no page)"
            )
            .to_string(),
            r#"5:39 events.PASSKEY.0.WebAuthn.addCredential.rpId: "https://id.example.test" does not match ^[^\s/:]+$"#.to_string(),
            r#"5:80 events.PASSKEY.0.WebAuthn.addCredential.credentialId: "ab+/==" does not match ^(?:[A-Za-z0-9_-]+|.*\{[^{}]+\}.*)$"#
                .to_string(),
            concat!(
                r#"6:31 events.PASSKEY.1.WebAuthn.addCredential: "userHandle" is missing (a resident passkey has a user handle, as "#,
                "WebAuthn keeps one for every discoverable credential)"
            )
            .to_string(),
            r#"7:122 events.PASSKEY.2.WebAuthn.addCredential: "transport" is not a key here"#.to_string(),
            "7:118 events.PASSKEY.2.WebAuthn.addCredential.signCount: must be >= 0".to_string(),
            "8:33 events.PASSKEY.3.WebAuthn.addCredential: is not allowed here (an action does one thing: give each its own item)"
                .to_string(),
            r#"9:7 events.PASSKEY.4: "click" or "fill" or "attach" is missing (optional goes with click, fill or attach)"#
                .to_string(),
            r#"10:31 events.PASSKEY.5.WebAuthn.addCredential: "rpId" is missing"#.to_string(),
            format!(
                r#"10:79 events.PASSKEY.5.WebAuthn.addCredential.userHandle: "{long}" does not match ^(?:[A-Za-z0-9_-]{{1,86}}|.*\{{[^{{}}]+\}}.*)$"#
            ),
        ]
    );
}

// A flow with no screen is replayed over HTTP (SPEC.md §7): an event is a request, with one body, kept values named by
// where they are in the answer, and no account's browser; a state's response gives what the graph says in words; and
// a scenario opens no page
#[test]
fn a_request_is_one_http_request_and_a_state_s_response_its_values() {
    let good = r#"kind: binding
flow: demo.token
apps: { api: "http://127.0.0.1:9" }
data: { secrets: { dotenv: secrets.env } }
scenarios:
  known: { given: { client: known }, vars: { clientId: app } }
events:
  AUTHORIZE:
    - request: { url: "{api}/authorize", query: { client_id: "{clientId}", n: 2 } }
      keep: { code: location.query.code }
  EXCHANGE:
    - request: { method: POST, url: "{api}/token", form: { code: "{code}" }, headers: { accept: application/json } }
    - { run: [node, check.mjs], expect: issued }
  REVOKE:
    - request: { method: POST, url: "{api}/revoke", json: { token: "{t}", all: [1, 2] }, follow: true }
      keep: { t: body.a.b }
states:
  issued: { response: { status: 200, headers: { x-reset: "/^\\d+$/" }, body: { access_token: "/^[A-Za-z0-9_-]+$/" } } }
  moved: { response: { status: 3xx, redirect: "{api}/ui/**" } }
"#;
    let bad = r#"kind: binding
flow: demo.token
events:
  AUTHORIZE:
    - request: { query: { a: b } }
    - request: { url: "{api}/a", form: { a: b }, json: { a: b } }
    - { request: { url: "{api}/a" }, as: owner }
    - { request: { url: "{api}/a" }, goto: "{api}/b" }
    - request: { url: "{api}/a", keep: { code: status }, follow: yes, method: "PO ST" }
states:
  issued: { response: { status: 200, cookies: { a: b } } }
"#;
    let found = findings_of("request", &[("binding.yaml", good), ("binding.bad.yaml", bad)]);
    assert_eq!(found[0].1, Vec::<String>::new());
    assert_eq!(
        found[1].1,
        [
            r#"5:16 events.AUTHORIZE.0.request: "url" is missing"#,
            r#"6:16 events.AUTHORIZE.1.request: must NOT be valid (a request has one body: form, json or body)"#,
            concat!(
                r#"7:42 events.AUTHORIZE.2.as: is not allowed here (a request goes with the walk's own cookies, not an "#,
                "account's browser: no as)"
            ),
            r#"8:18 events.AUTHORIZE.3.request: is not allowed here (an action does one thing: give each its own item)"#,
            r#"9:34 events.AUTHORIZE.4.request: "keep" is not a key here"#,
            r#"9:79 events.AUTHORIZE.4.request.method: "PO ST" does not match ^[A-Za-z]+$"#,
            r#"9:66 events.AUTHORIZE.4.request.follow: must be true or false"#,
            r#"11:38 states.issued.response: "cookies" is not a key here"#,
        ]
    );
}

// What a replay over HTTP needs of a binding beside its events (SPEC.md §7): vars given in the binding, maps among them;
// a setup that sends requests; a value kept beside the request or the command it is read from, from a cookie, from
// the HTML by a CSS selector or from a command's output; a step done again; a query's parameter repeated; and a
// scenario's walks, its request over the events', and a scenario skipped with why
#[test]
fn a_walk_over_http_sends_its_setup_its_walks_and_its_scenario_s_request() {
    let good = r#"kind: binding
flow: demo.signin
vars:
  password: throwaway
  pkce: { verifier: v, challenge: c }
scenarios:
  resumes:
    given: { gate: open }
    walks: [[SHOW, SUBMIT, RESUME]]
    as: verified
    signIn: true
    setup:
      - request: { method: POST, url: /oauth/register, json: { redirect_uris: ["{client.redirectUri}"] } }
        keep: { clientId: body.client_id }
      - request: { url: /oauth/authorize, query: { client_id: "{clientId}", code_challenge: "{pkce.challenge}" } }
        keep: { returnTo: location.query.return_to }
      - { run: [node, --eval, "process.stdout.write('~')"], keep: { tildes: stdout } }
      - request: { method: POST, url: /auth/login, form: {} }
        repeat: "{loginRateLimit}"
      - { run: [sleep, "1"], repeat: 2 }
    vars: { resumePath: "{returnTo}", tries: 3, open: true, list: [a, b] }
  forged:
    given: { gate: csrfMismatch }
    walks: [[SUBMIT], [SHOW], [SUBMIT]]
    request: { form: { csrf_token: other }, headers: { Cookie: null }, query: { return_to: [/a, /b] }, json: null }
  storeFailure:
    given: { gate: open }
    skip: the replay cannot make the store fail
events:
  SHOW:
    - request: { url: /ui/login, query: { return_to: [/a, /b] } }
      keep:
        csrfToken: { css: 'form input[name="csrf_token"]', attribute: value }
        heading: { css: h1 }
        csrfCookie: cookie.__Host-qauth_login_csrf
  SUBMIT:
    - request: { method: POST, url: /ui/login, form: { csrf_token: "{csrfToken}", email: [a, b] } }
"#;
    let bad = r#"kind: binding
flow: demo.signin
vars: { "1x": a }
scenarios:
  a:
    given: { gate: open }
    walks: [[], SHOW]
    request: { form: { a: { b: c } }, cookies: x }
    setup:
      - { goto: /a }
      - { run: [x], keep: { a: body.a } }
      - { request: { url: /a }, keep: { a: stdout, b: { css: "" }, c: { css: p, text: true } } }
      - { request: { url: /a }, repeat: 0 }
      - { request: { url: /a }, repeat: many }
  b:
    given: { gate: open }
    skip: the store
    setup: [ { run: [x] } ]
    as: verified
events:
  SHOW:
    - { click: { role: button }, keep: { a: status }, repeat: 2 }
"#;
    let found = findings_of("http", &[("binding.yaml", good), ("binding.bad.yaml", bad)]);
    assert_eq!(found[0].1, Vec::<String>::new());
    assert_eq!(
        found[1].1,
        [
            r#"3:9 vars: the name "1x" is not allowed"#,
            r#"7:13 scenarios.a.walks.0: needs at least 1 item"#,
            r#"7:17 scenarios.a.walks.1: must be a list"#,
            r#"8:39 scenarios.a.request: "cookies" is not a key here"#,
            r#"8:27 scenarios.a.request.form.a: must be a string, a number, true or false, null or a list"#,
            concat!(
                r#"10:17 scenarios.a.setup.0.goto: is not allowed here (a setup runs commands, and on a flow with no "#,
                "screen sends requests: there is no page)"
            ),
            r#"11:32 scenarios.a.setup.1.keep.a: must be "stdout" (a command's output is all a run keeps)"#,
            concat!(
                r#"12:44 scenarios.a.setup.2.keep.a: must NOT be valid (stdout is a command's output: a request "#,
                "keeps its answer)"
            ),
            r#"12:62 scenarios.a.setup.2.keep.b.css: must NOT have fewer than 1 characters"#,
            r#"12:81 scenarios.a.setup.2.keep.c: "text" is not a key here"#,
            r#"13:41 scenarios.a.setup.3.repeat: must be >= 1"#,
            r#"14:41 scenarios.a.setup.4.repeat: "many" does not match ^\{[^{}]+\}$"#,
            r#"19:9 scenarios.b.as: is not allowed here (a scenario that is skipped is a start, and no walk)"#,
            r#"18:12 scenarios.b.setup: is not allowed here (a scenario that is skipped is a start, and no walk)"#,
            r#"22:7 events.SHOW.0: "request" or "run" is missing (keep and repeat go with request or run)"#,
        ]
    );
}

// a dialog says whether it is modal; no other node does (SPEC.md §4)
#[test]
fn only_a_dialog_says_whether_it_is_modal() {
    let ui = r#"schema: delurio-graph/0
kind: ui
id: demo.guide
catalog: catalog/en.json
nodes:
  box: { type: page, role: dialog, modal: false, in: [shown] }
  ask: { type: page, role: alertdialog, modal: true, in: [asking] }
  page: { type: page, role: main, modal: false, in: [shown] }
  note: { type: text, modal: true, in: [shown] }
"#;
    let found = findings_of("modal", &[("ui.yaml", ui)]);
    let because = "(modal is only on a dialog: a page whose role is dialog or alertdialog)";
    assert_eq!(
        found[0].1,
        [
            format!("8:42 nodes.page.modal: is not allowed here {because}"),
            format!("9:30 nodes.note.modal: is not allowed here {because}"),
        ]
    );
}

// where the node a returnsFocus names is gone, the edge's whenGone has the focus, one node or the first drawn of a list;
// no other edge says one (SPEC.md §4)
#[test]
fn a_when_gone_is_one_node_on_a_returns_focus() {
    let good = r#"schema: delurio-graph/0
kind: ui
id: demo.members
catalog: catalog/en.json
nodes:
  removeDialog: { type: page, role: alertdialog, in: [asking] }
edges:
  - { returnsFocus: [removeDialog, memberMenu], whenGone: removedNote }
  - { returnsFocus: [removeDialog, [memberMenu, inviteMenu]], whenGone: removedNote }
  - { returnsFocus: [removeDialog, opener] }
  - { returnsFocus: [removeDialog, memberMenu], whenGone: [pausedStatus, waitingStatus] }
"#;
    let bad = r#"schema: delurio-graph/0
kind: ui
id: demo.members
catalog: catalog/en.json
nodes:
  removeDialog: { type: page, role: alertdialog, in: [asking] }
edges:
  - { labelledBy: [removeDialog, title], whenGone: removedNote }
  - { whenGone: removedNote }
  - { returnsFocus: [removeDialog, memberMenu], whenGone: { node: removedNote } }
  - { returnsFocus: [removeDialog, memberMenu], whenGone: Removed }
  - { triggers: [send, sending], labelledBy: [send, title] }
  - { returnsFocus: [removeDialog, memberMenu], whenGone: removedNote, triggers: [send, sending] }
  - { returnsFocus: [removeDialog, memberMenu], whenGone: [] }
  - { returnsFocus: [removeDialog, memberMenu], whenGone: [removedNote, removedNote] }
  - { returnsFocus: [removeDialog, memberMenu], whenGone: [removedNote, Gone] }
"#;
    assert_eq!(findings_of("when-gone-good", &[("ui.yaml", good)])[0].1, Vec::<String>::new());
    let found = findings_of("when-gone-bad", &[("ui.yaml", bad)]);
    let because = "(whenGone is only on a returnsFocus: where the focus goes when the dialog closes and the node it names is gone)";
    assert_eq!(
        found[0].1,
        [
            format!("8:52 edges.0.whenGone: is not allowed here {because}"),
            format!("9:17 edges.1.whenGone: is not allowed here {because}"),
            r#"10:59 edges.2.whenGone: "row" or "drawn" is missing"#.to_string(),
            r#"11:59 edges.3.whenGone: "Removed" does not match ^[a-z][A-Za-z0-9]*$"#.to_string(),
            "12:5 edges.4: has more than 1 key (an edge is one relation: labelledBy, triggers, or returnsFocus with its whenGone)"
                .to_string(),
            "13:5 edges.5: has more than 2 keys".to_string(),
            "14:59 edges.6.whenGone: needs at least 1 item".to_string(),
            "15:59 edges.7.whenGone: must NOT have duplicate items (items ## 0 and 1 are identical)".to_string(),
            r#"16:73 edges.8.whenGone.1: "Gone" does not match ^[a-z][A-Za-z0-9]*$"#.to_string(),
        ]
    );
}

// focus.<state> gives one node, or a list of them of which the first the state draws (SPEC.md §4)
#[test]
fn a_focus_is_a_node_or_a_list_of_nodes() {
    let ui = r#"schema: delurio-graph/0
kind: ui
id: demo.members
catalog: catalog/en.json
focus:
  teamPage: [goneAlert, approvedNote, requestDeclinedNote, resentNote]
  saved: savedNote
  asking: []
  inviting: [sentNote, sentNote]
  sending: [sentNote, Sent]
  removed: { node: removedNote }
  left: { node: removedNote, row: firstAdded, drawn: initialFocus }
nodes:
  page: { type: page, role: main, in: [teamPage] }
"#;
    assert_eq!(
        findings_of("focus-list", &[("ui.yaml", ui)])[0].1,
        [
            "8:11 focus.asking: needs at least 1 item",
            "9:13 focus.inviting: must NOT have duplicate items (items ## 0 and 1 are identical)",
            r#"10:23 focus.sending.1: "Sent" does not match ^[a-z][A-Za-z0-9]*$"#,
            r#"11:12 focus.removed: "row" or "drawn" is missing"#,
            "12:54 focus.left.drawn: is not allowed here (a target is a row or a drawn flow's focus, not both)",
        ]
    );
}

// a node that sends an event says where the focus goes when it was pressed and is gone; no other node does (SPEC.md §4)
#[test]
fn a_node_s_when_gone_is_on_a_node_that_sends_an_event() {
    let ui = r#"schema: delurio-graph/0
kind: ui
id: demo.invitations
catalog: catalog/en.json
nodes:
  sendAgain: { type: action, role: button, emits: SEND_AGAIN, whenGone: resentNote }
  replay: { type: action, role: button, emits: REPLAY, whenGone: [replayingStatus, replayFailedAlert] }
  resentNote: { type: status, role: status, whenGone: sendAgain }
  resend: { type: action, role: button, emits: RESEND, whenGone: [] }
"#;
    let because =
        "(whenGone is only on a node that sends an event: where the focus goes when the node pressed is gone)";
    assert_eq!(
        findings_of("node-when-gone", &[("ui.yaml", ui)])[0].1,
        [
            format!("8:55 nodes.resentNote.whenGone: is not allowed here {because}"),
            "9:66 nodes.resend.whenGone: needs at least 1 item".to_string()
        ]
    );
}

// a target is a node, a row a step added of a repeat node, or a drawn flow's own focus; whenStays is on a node that
// sends an event (SPEC.md §4)
#[test]
fn a_target_is_a_node_a_row_or_a_drawn_flow_s_focus() {
    let good = r#"schema: delurio-graph/0
kind: ui
id: demo.audit
catalog: catalog/en.json
focus:
  viewing: [{ node: stage, drawn: initialFocus }, title]
nodes:
  more: { type: action, role: button, emits: MORE, whenStays: { node: event, row: firstAdded }, whenGone: [{ node: event, row: firstAdded }, title] }
edges:
  - { returnsFocus: [dialog, more], whenGone: { node: stage, drawn: initialFocus } }
"#;
    let bad = r#"schema: delurio-graph/0
kind: ui
id: demo.audit
catalog: catalog/en.json
nodes:
  more: { type: action, role: button, emits: MORE, whenStays: { node: event, row: last } }
  less: { type: action, role: button, emits: LESS, whenStays: { node: event } }
  note: { type: status, role: status, whenStays: title }
"#;
    assert_eq!(findings_of("targets-good", &[("ui.yaml", good)])[0].1, Vec::<String>::new());
    assert_eq!(
        findings_of("targets-bad", &[("ui.yaml", bad)])[0].1,
        [
            r#"6:83 nodes.more.whenStays.row: must be "firstAdded""#,
            r#"7:63 nodes.less.whenStays: "row" or "drawn" is missing"#,
            "8:50 nodes.note.whenStays: is not allowed here (whenStays is only on a node that sends an event: where the focus goes when the node pressed is still drawn)",
        ]
    );
}

// a node that yields to the focus another screen placed says so with yieldsFocus: true, on any node (SPEC.md §4)
#[test]
fn a_node_says_it_yields_the_focus_with_true() {
    let good = r#"schema: delurio-graph/0
kind: ui
id: demo.guide
catalog: catalog/en.json
nodes:
  doneBox: { type: page, role: dialog, modal: false, initialFocus: doneText }
  doneText: { type: text, yieldsFocus: true }
  waitingNote: { type: status, role: status, yieldsFocus: true }
"#;
    let bad = r#"schema: delurio-graph/0
kind: ui
id: demo.guide
catalog: catalog/en.json
nodes:
  doneText: { type: text, yieldsFocus: false }
  stepText: { type: text, yieldsFocus: product }
"#;
    assert_eq!(findings_of("yields-good", &[("ui.yaml", good)])[0].1, Vec::<String>::new());
    assert_eq!(
        findings_of("yields-bad", &[("ui.yaml", bad)])[0].1,
        ["6:40 nodes.doneText.yieldsFocus: must be true", "7:40 nodes.stepText.yieldsFocus: must be true"]
    );
}

#[test]
fn a_file_is_read_in_parts_where_its_schema_checks_keys_apart_from_values() {
    // the schemas whose top has no if, anyOf, oneOf or not: a top-level key's value is checked alone
    for kind in [SchemaKind::Flow, SchemaKind::Ui, SchemaKind::Domain, SchemaKind::Needs, SchemaKind::Gaps] {
        assert!(splits(kind, None), "{}", kind.as_str());
    }
    // a nav's and a binding's top choose by an if; a catalog is JSON, read whole
    for kind in [SchemaKind::Nav, SchemaKind::Binding, SchemaKind::Catalog] {
        assert!(!splits(kind, None), "{}", kind.as_str());
    }
    for (kind, key) in [(SchemaKind::Domain, "actions"), (SchemaKind::Domain, "entities"), (SchemaKind::Flow, "states")]
    {
        assert!(splits(kind, Some(key)), "{} {key}", kind.as_str());
    }
}

#[test]
fn a_pruned_validation_gives_the_whole_ones_errors_above_the_parts_left_out() {
    let text = "schema: delurio-graph/0\nkind: domain\nid: d\nbilinmeyen: 1\nactions:\n  'bad name': { route: 'GET /x', yanlış: 1 }\n  ok: { route: 'GET /y' }\n";
    let data = read_yaml(text).expect("YAML");
    let v = validator(SchemaKind::Domain);
    let all: Vec<(String, &str)> = v.validate(&data).iter().map(|e| (e.instance_path.clone(), e.keyword)).collect();
    let parts = ["/actions/bad name", "/actions/ok"];
    let pruned: Vec<(String, &str)> = v
        .validate_pruned(&data, &|p| !parts.contains(&p))
        .iter()
        .map(|e| (e.instance_path.clone(), e.keyword))
        .collect();
    let above: Vec<(String, &str)> = all.iter().filter(|(p, _)| !parts.iter().any(|x| within(p, x))).cloned().collect();
    assert_eq!(pruned, above);
    // the unknown key and the action's name are said at the top; the key the action may not have, only in its part
    assert!(pruned.iter().any(|(p, k)| p.is_empty() && *k == "additionalProperties"), "{pruned:?}");
    assert!(all.iter().any(|(p, _)| p == "/actions/bad name"), "{all:?}");
    assert!(!pruned.iter().any(|(p, _)| p == "/actions/bad name"), "{pruned:?}");
}
