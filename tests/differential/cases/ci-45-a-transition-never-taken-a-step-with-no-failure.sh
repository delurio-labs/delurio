# A transition no situation takes, unless it says why (neverTaken), and one that says so though a situation takes it; a
# step that handles no success or no failure; two exits that tell the outside world the same: each fails the check with
# its rule, at its line (SPEC.md §2, #2). The fixture passes; each mutated copy fails with its rule id.
mkdir -p "$TMPDIR_CASE/pay"
cat > "$TMPDIR_CASE/pay/flow.yaml" <<'EOF'
schema: delurio-graph/0
kind: flow
id: example.pay
status: proposed
title: Pay for an order
context:
  paid: { values: [false, true], initial: any }
  scope: { values: [write, read, blocked], initial: any }
initial: checking
states:
  checking:
    always:
      - { guard: "scope == 'read'", target: access_denied.scope }
      - { guard: "scope == 'blocked'", target: access_denied.blocked }
      - { guard: paid, target: already_paid }
      - { guard: "not paid", target: charging }
      - { target: charging, neverTaken: "paid is true or false wherever the order is checked; the last rule keeps the list whole" }
  charging:
    invoke: { external: payments }
    on:
      DONE: charged
      FAIL: failed
  charged: { type: final, response: { status: 200 } }
  already_paid: { type: final, response: { status: 409, code: already_paid } }
  access_denied.scope: { type: final, response: { status: 403, code: access_denied } }
  access_denied.blocked: { type: final, response: { status: 403, code: access_denied } }
  failed: { type: final, response: { status: 502, code: payment_failed } }
EOF
"$DELURIO" check "$TMPDIR_CASE/pay" --strict --no-app
mutate() {
  cp -r "$TMPDIR_CASE/pay" "$TMPDIR_CASE/$1"
  sed -i "$2" "$TMPDIR_CASE/$1/flow.yaml"
  code=0
  "$DELURIO" check "$TMPDIR_CASE/$1" --strict --no-app > "$TMPDIR_CASE/$1.txt" || code=$?
  cat "$TMPDIR_CASE/$1.txt"
  test "$code" -eq 2
}

mutate unmarked 's/, neverTaken: "[^"]*"//'
test "$(grep -c ': error: ' "$TMPDIR_CASE/unmarked.txt")" -eq 1
grep -F 'unmarked/flow.yaml:17:9: error: rule 5 of checking'"'"'s always, to charging, is taken by no situation the flow starts in, though checking is reached: wherever its guard holds in checking, a rule before it (rule 1, rule 2, rule 3, rule 4) holds too and is taken; take it out' "$TMPDIR_CASE/unmarked.txt" | grep -F '[transition-never-taken]'

mutate stale 's/{ guard: paid, target: already_paid }/{ guard: paid, target: already_paid, neverTaken: "said in error" }/'
test "$(grep -c ': error: ' "$TMPDIR_CASE/stale.txt")" -eq 1
grep -F 'stale/flow.yaml:15:9: error: rule 3 of checking'"'"'s always, to already_paid, says it is never taken (said in error)' "$TMPDIR_CASE/stale.txt" | grep -F '[transition-never-taken]'

mutate nofail 's/      FAIL: failed/      DECLINED: failed/'
test "$(grep -c ': error: ' "$TMPDIR_CASE/nofail.txt")" -eq 1
grep -F 'nofail/flow.yaml:18:3: error: state charging runs a step (invoke) and does not handle its failure' "$TMPDIR_CASE/nofail.txt" | grep -F '[effect-needs-failure]'

mutate nodone 's/      DONE: charged/      CHARGED: charged/'
test "$(grep -c ': error: ' "$TMPDIR_CASE/nodone.txt")" -eq 1
grep -F 'nodone/flow.yaml:18:3: error: state charging runs a step (invoke) and does not handle its success (DONE)' "$TMPDIR_CASE/nodone.txt" | grep -F '[effect-needs-failure]'

mutate alike 's/access_denied\.blocked/forbidden.scope/g'
test "$(grep -c ': error: ' "$TMPDIR_CASE/alike.txt")" -eq 1
grep -F 'alike/flow.yaml:26:3: error: exit forbidden.scope tells the outside world what exit access_denied.scope tells, status 403, code access_denied, and the rest of its response alike, with the cause scope in both names' "$TMPDIR_CASE/alike.txt" | grep -F '[duplicate-exit-response]'
grep -F 'alike/flow.yaml:25:3: note: exit access_denied.scope tells the same' "$TMPDIR_CASE/alike.txt"

# a guard whose two conditions exclude each other: the transition is never taken, and the exit it alone leads to is
# reached by no situation
mutate never 's/{ guard: paid, target: already_paid }/{ guard: "paid and not paid", target: already_paid }/'
grep -F 'never/flow.yaml:15:9: error: rule 3 of checking'"'"'s always, to already_paid, is taken by no situation the flow starts in, though checking is reached: its guard (paid and not paid) holds in no situation that reaches checking; take it out' "$TMPDIR_CASE/never.txt" | grep -F '[transition-never-taken]'
grep -F 'never/flow.yaml:24:3: error: state already_paid is reached by no situation' "$TMPDIR_CASE/never.txt" | grep -F '[state-unreachable]'

# a state that waits for another flow goes on by its outcomes, whatever their events (qauth-authorize's login): every
# example passes
"$DELURIO" check examples/qauth-authorize --strict --no-app
"$DELURIO" check examples --strict --no-app
