# A scenario's then gives an effect a list of entries, read in order, or one entry, a map in place of the list, that
# holds every time the walk applies it (SPEC.md §7). check holds each one in a binding beside the flow that binds it
# to the flow: an effect it does not have, a variable the effect's havoc does not list, or a value the variable does not
# have is binding-then, at its place in the binding
cp -r examples/qauth-authorize "$TMPDIR_CASE/then"
b="$TMPDIR_CASE/then/binding.yaml"
cat > "$b" <<'YAML'
schema: delurio-graph/0
kind: binding
flow: qauth.authorize
apps:
  qauth: http://127.0.0.1:3000
scenarios:
  again:
    open: "{qauth}/authorize"
    then: { markFresh: { grantCovers: false } }
  inOrder:
    open: "{qauth}/authorize"
    then: { markFresh: [ { grantCovers: false }, { grantCovers: true } ] }
YAML
"$DELURIO" check "$TMPDIR_CASE/then" --strict --no-app > "$TMPDIR_CASE/then.txt" 2>&1
cat "$TMPDIR_CASE/then.txt"
grep -Fx 'delurio check: 1 graph, 0 errors, 0 warnings; exit 0' "$TMPDIR_CASE/then.txt"

# an effect the flow does not have, a variable its havoc does not list, a value that is not the variable's
sed -i 's/then: { markFresh: { grantCovers: false } }/then: { markFresh: { grantCovers: maybe, fresh: true }, signIn: { fresh: true } }/' "$b"
code=0
"$DELURIO" check "$TMPDIR_CASE/then" --strict --no-app > "$TMPDIR_CASE/then.txt" 2>&1 || code=$?
cat "$TMPDIR_CASE/then.txt"
test "$code" -eq 2
line=$(grep -n 'signIn: { fresh: true }' "$b" | cut -d: -f1)
grep -F "then/binding.yaml:$line:" "$TMPDIR_CASE/then.txt" | grep -F "scenario again: then.markFresh, which holds each time markFresh is applied, gives grantCovers maybe, which is not one of its values (false, true) (SPEC.md §7) [binding-then]"
grep -F "scenario again: then.markFresh, which holds each time markFresh is applied, gives fresh a value, and fresh is not a variable markFresh's havoc lists (grantCovers): then says how what a step leaves to chance comes out (SPEC.md §7) [binding-then]" "$TMPDIR_CASE/then.txt"
grep -F "scenario again: then names signIn, which is not an effect of qauth.authorize (SPEC.md §7) [binding-then]" "$TMPDIR_CASE/then.txt"
grep -Fx 'delurio check: 1 graph, 3 errors, 0 warnings; exit 2' "$TMPDIR_CASE/then.txt"

# a binding that binds another flow is that flow's to hold
sed -i 's/^flow: qauth.authorize$/flow: another.flow/' "$b"
"$DELURIO" check "$TMPDIR_CASE/then" --strict --no-app > "$TMPDIR_CASE/then.txt" 2>&1
grep -Fx 'delurio check: 1 graph, 0 errors, 0 warnings; exit 0' "$TMPDIR_CASE/then.txt"
