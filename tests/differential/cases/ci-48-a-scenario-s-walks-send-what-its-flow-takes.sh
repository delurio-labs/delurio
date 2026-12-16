# A flow with no screen is replayed over HTTP (SPEC.md §7): a scenario may list its walks, each the events it sends in
# order, send requests in its setup and keep values of their answers, give vars in the binding, send its own request
# over the events', or be skipped with why. check holds each walk to the flow: an event no state takes, or one the
# binding does not bind, and a value the binding keeps that a request uses before a step of the walk keeps it, with no
# var that gives it, is binding-walks, at its place in the binding
d="$TMPDIR_CASE/walks"
mkdir -p "$d"
cat > "$d/flow.yaml" <<'YAML'
schema: delurio-graph/0
kind: flow
id: example.signInPage
status: proposed
title: Sign in on the page
summary: A browser gets the sign-in page and posts its form back, with the value the page gave it.
context:
  csrf:
    values: [matches, other]
    initial: any
    say: { matches: "the form carries the page's value", other: "the form carries another value" }
initial: idle
states:
  idle:
    title: Nothing asked yet
    on:
      SHOW: { target: rendered, say: the browser asks for the page }
      SUBMIT: { target: checking, say: a form is posted with no page before it }
      RESUME: { target: resumed, say: the browser comes back to a parked request }
  rendered:
    title: The page is shown
    response: { status: 200 }
    on:
      SUBMIT: { target: checking, say: the person posts the form }
  checking:
    title: Check the form's value
    always:
      - { target: forbidden, guard: "csrf == 'other'" }
      - { target: signed_in }
  forbidden: { type: final, title: The form is refused, response: { status: 403 } }
  signed_in: { type: final, title: Signed in, response: { status: 303 } }
  resumed: { type: final, title: Resumed, response: { status: 302 } }
YAML
cat > "$d/binding.yaml" <<'YAML'
schema: delurio-graph/0
kind: binding
flow: example.signInPage
apps: { app: "http://127.0.0.1:9" }
vars:
  password: a-throwaway-password
  pkce: { verifier: v, challenge: c }
accounts:
  ada: { email: ada@example.test }
scenarios:
  signsIn:
    given: { csrf: matches }
    as: ada
    walks: [[SHOW, SUBMIT]]
  forged:
    given: { csrf: other }
    walks: [[SUBMIT]]
    request: { form: { csrf_token: another-value } }
  afterAPage:
    given: { csrf: other }
    walks: [[SUBMIT]]
    setup:
      - request: { url: /sign-in }
        keep: { csrfToken: { css: 'form input[name="csrf_token"]', attribute: value } }
      - request: { method: POST, url: /sign-in, form: { csrf_token: wrong } }
        repeat: 3
  resumes:
    given: { csrf: matches }
    walks: [[RESUME]]
    vars: { resumePath: /resume/abc }
  storeFailure:
    given: { csrf: matches }
    skip: the replay cannot make the store fail
events:
  SHOW:
    - request: { url: /sign-in, query: { challenge: "{pkce.challenge}" } }
      keep: { csrfToken: { css: 'form input[name="csrf_token"]', attribute: value } }
  SUBMIT:
    - request:
        method: POST
        url: /sign-in
        form: { email: "{account.email}", password: "{password}", csrf_token: "{csrfToken}" }
  RESUME:
    - request: { url: "{resumePath}" }
YAML
"$DELURIO" check "$d" --strict --no-app > "$TMPDIR_CASE/walks.txt" 2>&1
cat "$TMPDIR_CASE/walks.txt"
grep -Fx 'delurio check: 1 graph, 0 errors, 0 warnings; exit 0' "$TMPDIR_CASE/walks.txt"

# a walk that sends an event the flow does not take, one the binding does not bind, a value used before it is kept, and
# a setup that uses a value before a step of it keeps it
sed -i 's/^    walks: \[\[SHOW, SUBMIT\]\]$/    walks: [[SHOW, SUBMIT], [SHOW, CANCEL], [SUBMIT]]/' "$d/binding.yaml"
sed -i 's/^    vars: { resumePath: \/resume\/abc }$/    vars: { resumePath: \/resume\/abc }\n    setup: [ { request: { url: "\/sign-in", form: { csrf_token: "{csrfToken}" } } } ]/' "$d/binding.yaml"
sed -i 's/^  RESUME:$/  RESUMED:/' "$d/binding.yaml"
code=0
"$DELURIO" check "$d" --strict --no-app > "$TMPDIR_CASE/walks.txt" 2>&1 || code=$?
cat "$TMPDIR_CASE/walks.txt"
test "$code" -eq 2
line=$(grep -n 'walks: \[\[SHOW, SUBMIT\], \[SHOW, CANCEL\]' "$d/binding.yaml" | cut -d: -f1)
grep -F "walks/binding.yaml:$line:" "$TMPDIR_CASE/walks.txt" | grep -F 'scenario signsIn: walk 2 sends CANCEL, which no state of example.signInPage takes (SPEC.md §7) [binding-walks]'
grep -F 'scenario signsIn: walk 3 sends SUBMIT, whose request uses {csrfToken} before a step of the walk keeps it; give it in the scenario'"'"'s vars, or send the step that keeps it first (SPEC.md §7) [binding-walks]' "$TMPDIR_CASE/walks.txt"
grep -F 'scenario resumes: step 1 of its setup uses {csrfToken} before a step of the setup keeps it, and no var gives it (SPEC.md §7) [binding-walks]' "$TMPDIR_CASE/walks.txt"
grep -F "scenario resumes: walk 1 sends RESUME, which the binding's events do not bind (SPEC.md §7) [binding-walks]" "$TMPDIR_CASE/walks.txt"
grep -F 'scenario forged:' "$TMPDIR_CASE/walks.txt" && exit 1
grep -Fx 'delurio check: 1 graph, 4 errors, 0 warnings; exit 2' "$TMPDIR_CASE/walks.txt"

# the events of a binding it extends bind its walks too; and where a binding it extends cannot be read, what that one
# could bind or give is not reported missing
sed -i 's/^  RESUMED:$/  RESUME:/' "$d/binding.yaml"
sed -i 's/^    walks: \[\[SHOW, SUBMIT\], \[SHOW, CANCEL\], \[SUBMIT\]\]$/    walks: [[SHOW, SUBMIT], [SUBMIT]]/' "$d/binding.yaml"
sed -i 's/^    setup: \[ { request: { url: "\/sign-in", form: { csrf_token: "{csrfToken}" } } } \]$//' "$d/binding.yaml"
mkdir -p "$TMPDIR_CASE/walks-shared"
sed -n '/^events:$/,$p' "$d/binding.yaml" > "$TMPDIR_CASE/walks-events.yaml"
{ printf 'schema: delurio-graph/0\nkind: binding\n'; cat "$TMPDIR_CASE/walks-events.yaml"; } > "$TMPDIR_CASE/walks-shared/server.binding.yaml"
sed -i '/^events:$/,$d' "$d/binding.yaml"
sed -i 's/^flow: example.signInPage$/flow: example.signInPage\nextends: ..\/walks-shared\/server.binding.yaml/' "$d/binding.yaml"
code=0
"$DELURIO" check "$d" --strict --no-app > "$TMPDIR_CASE/walks.txt" 2>&1 || code=$?
cat "$TMPDIR_CASE/walks.txt"
test "$code" -eq 2
grep -F 'scenario signsIn: walk 2 sends SUBMIT, whose request uses {csrfToken} before a step of the walk keeps it' "$TMPDIR_CASE/walks.txt"
grep -Fx 'delurio check: 1 graph, 1 error, 0 warnings; exit 2' "$TMPDIR_CASE/walks.txt"
sed -i 's/^extends: ..\/walks-shared\/server.binding.yaml$/extends: ..\/walks-shared\/missing.binding.yaml/' "$d/binding.yaml"
"$DELURIO" check "$d" --strict --no-app > "$TMPDIR_CASE/walks.txt" 2>&1
cat "$TMPDIR_CASE/walks.txt"
grep -Fx 'delurio check: 1 graph, 0 errors, 0 warnings; exit 0' "$TMPDIR_CASE/walks.txt"
