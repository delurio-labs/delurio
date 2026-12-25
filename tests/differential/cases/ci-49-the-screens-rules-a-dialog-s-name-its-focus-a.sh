# The rules of the screens (SPEC.md §4, Rules of the screens): one graph that holds them all, and for each rule a copy
# that breaks it alone, which gives that one error at its line of ui.yaml. A dialog has a name and says where the focus
# goes when it closes, a control has a name, a destructive action runs only once it is confirmed whichever way the
# question is left, a node is shown somewhere or says why it is not, and a rule that says what it holds is held
base="$TMPDIR_CASE/screen-rules/base"
mkdir -p "$base/catalog"
cat > "$base/flow.yaml" <<'YAML'
schema: delurio-graph/0
kind: flow
id: example.removeNote
status: proposed
title: Remove a note
summary: A note is removed once the person says yes.
context:
  tried: { values: [false, true], initial: false }
effects:
  try: { set: { tried: true } }
  forget: { set: { tried: false } }
initial: listing
states:
  listing:
    title: The note is shown
    on:
      REMOVE: { target: asking, say: the person presses Remove }
  asking:
    title: Ask before it is removed
    on:
      CONFIRM: { target: removing, say: the person says yes }
      CANCEL: { target: listing, effect: [forget], say: the person says no }
      SKIP: { target: listing, effect: [forget], say: the person puts it off }
  removing:
    title: Remove it
    invoke: { external: notes }
    on:
      DONE: { target: removed, say: the note is gone }
      FAIL: { target: asking, effect: [try], say: the notes did not answer }
  removed: { type: final, title: The note is removed }
main: [REMOVE, CONFIRM, DONE]
YAML
cat > "$base/ui.yaml" <<'YAML'
schema: delurio-graph/0
kind: ui
id: example.removeNote
flow: example.removeNote
status: proposed
catalog: catalog/en.json
nodes:
  page: { type: page, component: Page, role: main, name: { labelledBy: title }, in: [listing, asking, removing, removed], initialFocus: title }
  title: { type: text, component: Heading, role: heading, text: { key: title }, in: [listing, asking, removing, removed] }
  remove: { type: action, component: Button, role: button, intent: destructive, text: { key: remove }, name: { key: removeName }, in: [listing], emits: REMOVE }
  ask: { type: page, component: Page, role: alertdialog, name: { labelledBy: askTitle }, in: [asking, removing], initialFocus: cancel }
  askTitle: { type: text, component: Heading, role: heading, text: { key: ask }, in: [asking, removing] }
  failed: { type: alert, component: Alert, role: alert, text: { key: failed }, in: [asking], when: tried }
  confirm: { type: action, component: Button, role: button, intent: confirm, text: { key: confirm }, in: [asking], emits: CONFIRM }
  cancel: { type: action, component: Button, role: button, intent: dismiss, text: { key: cancel }, in: [asking], emits: CANCEL }
  later: { type: action, component: Button, role: button, text: { key: later }, in: [asking], emits: SKIP }
edges:
  - { returnsFocus: [ask, remove] }
rules:
  - { id: no-default-yes, rule: "a page never opens with the focus on what removes", holds: no-default-confirm }
  - { id: say-what-you-see, rule: "the visible text is in the name", holds: label-in-name }
  - { id: calm-words, rule: "the question says what is removed, and no more" }
YAML
printf '{ "title": "Notes", "remove": "Remove", "removeName": "Remove the note", "ask": "Remove this note?", "failed": "It was not removed.", "confirm": "Yes, remove it", "cancel": "Keep it", "later": "Not now" }\n' > "$base/catalog/en.json"
"$DELURIO" check "$base" --strict --no-app > "$TMPDIR_CASE/screen-rules.txt" 2>&1 || { cat "$TMPDIR_CASE/screen-rules.txt"; exit 1; }
grep -Fx 'delurio check: 1 graph, 0 errors, 0 warnings; exit 0' "$TMPDIR_CASE/screen-rules.txt"

# breaks <copy> <file> <sed script> <rule> <the node or the rule the error is at> <what the error says>
breaks() {
  copy="$TMPDIR_CASE/screen-rules/$1"
  cp -r "$base" "$copy"
  sed -i "$3" "$copy/$2"
  ! cmp -s "$base/$2" "$copy/$2"
  code=0
  "$DELURIO" check "$copy" --strict --no-app > "$copy.txt" 2>&1 || code=$?
  cat "$copy.txt"
  test "$code" -eq 2
  line=$(grep -nE "^  ($5:|- \{ id: $5,)" "$copy/ui.yaml" | cut -d: -f1)
  grep -E "$1/ui\.yaml:$line:[0-9]+: error: .*\[$4\]$" "$copy.txt" | grep -F "$6"
  grep -Fx 'delurio check: 1 graph, 1 error, 0 warnings; exit 2' "$copy.txt"
}
breaks no-name ui.yaml '/^  ask:/s/ name: { labelledBy: askTitle },//' dialog-labelled ask 'has no name'
breaks no-words ui.yaml '/^  later:/s/ text: { key: later },//' accessible-name-missing later 'neither a text nor a name'
breaks no-return ui.yaml '/returnsFocus/s/returnsFocus: \[ask, remove\]/labelledBy: [ask, askTitle]/' focus-return ask 'listing'
breaks no-question flow.yaml 's/REMOVE: { target: asking/REMOVE: { target: removing/; s/^main: .*/main: [REMOVE, DONE]/' destructive-needs-confirm remove 'removing'
breaks another-way flow.yaml 's/SKIP: { target: listing, effect: \[forget\]/SKIP: { target: removing/' destructive-needs-confirm remove 'SKIP'
breaks no-is-yes flow.yaml 's/CANCEL: { target: listing, effect: \[forget\]/CANCEL: { target: removing/' destructive-needs-confirm remove 'CANCEL'
breaks never-shown ui.yaml '/^  failed:/s/when: tried/when: "tried and not tried"/' node-never-shown failed 'is never shown'
breaks shown-after-all ui.yaml '/^  failed:/s/when: tried/when: tried, neverShown: nothing fails here/' node-never-shown failed 'says it is never shown (nothing fails here)'
breaks default-yes ui.yaml '/^  ask:/s/initialFocus: cancel/initialFocus: confirm/' ui-rule 'ask|- \{ id: no-default-yes' 'no-default-yes'
breaks other-words catalog/en.json 's/Remove the note/Take the note away/' ui-rule remove 'say-what-you-see'

# the way to the step is in the notes, and in SARIF's codeFlows
grep -E 'another-way/ui\.yaml:[0-9]+:[0-9]+: note: step 2: SKIP' "$TMPDIR_CASE/screen-rules/another-way.txt"
"$DELURIO" check "$TMPDIR_CASE/screen-rules/another-way" --strict --no-app --format sarif --output "$TMPDIR_CASE/screen-rules.sarif" || true
grep -q '"codeFlows"' "$TMPDIR_CASE/screen-rules.sarif"

# a node that says why nothing shows it passes, and a rule that holds what check does not know is refused by the schema
sed '/^  failed:/s/when: tried/when: "tried and not tried", neverShown: the app does not say it yet/' "$base/ui.yaml" > "$TMPDIR_CASE/ui.yaml"
cp "$TMPDIR_CASE/ui.yaml" "$TMPDIR_CASE/screen-rules/shown-after-all/ui.yaml"
"$DELURIO" check "$TMPDIR_CASE/screen-rules/shown-after-all" --strict --no-app
sed 's/holds: label-in-name/holds: something-else/' "$base/ui.yaml" > "$TMPDIR_CASE/screen-rules/shown-after-all/ui.yaml"
"$DELURIO" check "$TMPDIR_CASE/screen-rules/shown-after-all" --strict --no-app > "$TMPDIR_CASE/screen-rules.txt" 2>&1 && exit 1
grep -E 'error: .*\[schema\]$' "$TMPDIR_CASE/screen-rules.txt"
