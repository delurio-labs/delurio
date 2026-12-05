# A shared domain's change is said once, in its own diff: `diff <domain folder>` compares the domain alone, and a flow's
# diff given --without-domain says in one line that the domain it calls changed (SPEC.md §5; README, What a revision
# changes). A domain beside a flow is that flow's own and keeps its changes.
# `! grep` alone does not stop a `bash -e` script; a function's status does
absent() { ! grep -F "$@"; }
rm -rf "$TMPDIR_CASE/dom" && mkdir -p "$TMPDIR_CASE/dom"
cp -r examples/notes "$TMPDIR_CASE/dom/old" && cp -r examples/notes "$TMPDIR_CASE/dom/new"
sed -i 's/where: "the note is their own", write: \[Note\], do: \[editNote\]/where: "the note is their own or shared with them", write: [Note], do: [editNote]/' "$TMPDIR_CASE/dom/new/domain/note.yaml"
sed -i 's/      NOT_ARCHIVED: { status: 409 }/      NOT_ARCHIVED: { status: 409 }\n      GONE: { status: 410 }/' "$TMPDIR_CASE/dom/new/domain/note.yaml"
grep -F 'or shared with them' "$TMPDIR_CASE/dom/new/domain/note.yaml"
grep -F 'GONE: { status: 410 }' "$TMPDIR_CASE/dom/new/domain/note.yaml"

# the domain alone: what changed in it, and no behaviour of its own
"$DELURIO" diff "$TMPDIR_CASE/dom/old/domain" "$TMPDIR_CASE/dom/new/domain" > "$TMPDIR_CASE/dom/domain.md"
cat "$TMPDIR_CASE/dom/domain.md"
grep -Fx '## Notes: what this revision changes' "$TMPDIR_CASE/dom/domain.md"
grep -E '^Domain: `.*dom/old/domain` → `.*dom/new/domain`\.$' "$TMPDIR_CASE/dom/domain.md"
grep -Fx 'Compared domain.yaml, note.yaml; changed: note.yaml.' "$TMPDIR_CASE/dom/domain.md"
grep -Fx '**The API it describes**' "$TMPDIR_CASE/dom/domain.md"
grep -Fx -- '- 2 changes in the API description: policies and action restoreNote.' "$TMPDIR_CASE/dom/domain.md"
grep -F -- '- `domain › actions.restoreNote.refusals.GONE` added: `{"status":410}`' "$TMPDIR_CASE/dom/domain.md"
absent 'What it does differently' "$TMPDIR_CASE/dom/domain.md"
"$DELURIO" diff "$TMPDIR_CASE/dom/old/domain" "$TMPDIR_CASE/dom/new/domain" --json > "$TMPDIR_CASE/dom/domain.json"
node -e '
  const d = JSON.parse(require("fs").readFileSync(process.argv[1], "utf8"));
  if (d.kind !== "domain" || d.title !== "Notes" || d.behaviourChanged !== false || d.structure.length !== 2) process.exit(1);
  if (d.changedFiles.join() !== "note.yaml") process.exit(1);
' "$TMPDIR_CASE/dom/domain.json"
"$DELURIO" diff "$TMPDIR_CASE/dom/new/domain" "$TMPDIR_CASE/dom/new/domain" | grep -Fx 'Nothing.'

# a flow that calls it: every change of the domain, as before; with --without-domain, one line
"$DELURIO" diff "$TMPDIR_CASE/dom/old/edit" "$TMPDIR_CASE/dom/new/edit" > "$TMPDIR_CASE/dom/edit.md"
grep -F -- '- `domain › actions.restoreNote.refusals.GONE` added' "$TMPDIR_CASE/dom/edit.md"
grep -Fx -- '- 2 changes in the API description: policies and action restoreNote.' "$TMPDIR_CASE/dom/edit.md"
"$DELURIO" diff "$TMPDIR_CASE/dom/old/edit" "$TMPDIR_CASE/dom/new/edit" --without-domain > "$TMPDIR_CASE/dom/apart.md"
cat "$TMPDIR_CASE/dom/apart.md"
grep -E '^- 2 changes in the API it calls, said once in the diff of .*dom/new/domain\.$' "$TMPDIR_CASE/dom/apart.md"
grep -Fx 'Compared flow.yaml, ui.yaml, catalog/en.json, ../domain/domain.yaml, ../domain/note.yaml; changed: ../domain/note.yaml.' "$TMPDIR_CASE/dom/apart.md"
grep -Fx '<details><summary>Exact changes, by id (1)</summary>' "$TMPDIR_CASE/dom/apart.md"
grep -E '^- `domain`: 2 changes in the API it calls, said once in the diff of .*dom/new/domain\.$' "$TMPDIR_CASE/dom/apart.md"
absent '`domain ›' "$TMPDIR_CASE/dom/apart.md"
grep -F '### What it does differently' "$TMPDIR_CASE/dom/apart.md"
"$DELURIO" diff "$TMPDIR_CASE/dom/old/edit" "$TMPDIR_CASE/dom/new/edit" --without-domain --json > "$TMPDIR_CASE/dom/apart.json"
node -e '
  const d = JSON.parse(require("fs").readFileSync(process.argv[1], "utf8"));
  const dom = d.structure.filter((c) => c.key === "domain");
  if (dom.length !== 1 || dom[0].op !== "changed" || dom[0].field !== undefined || !/^2 changes in the API it calls/.test(dom[0].say)) process.exit(1);
' "$TMPDIR_CASE/dom/apart.json"
# a flow whose domain did not change says nothing of it either way
"$DELURIO" diff "$TMPDIR_CASE/dom/old/edit" "$TMPDIR_CASE/dom/old/edit" --without-domain | grep -Fx 'Nothing.'

# a domain beside the flow is the flow's own: --without-domain keeps its changes
cp -r examples/members "$TMPDIR_CASE/dom/members-old" && cp -r examples/members "$TMPDIR_CASE/dom/members-new"
sed -i 's/^title: Members$/title: Members API/' "$TMPDIR_CASE/dom/members-new/domain.yaml"
grep -Fx 'title: Members API' "$TMPDIR_CASE/dom/members-new/domain.yaml"
"$DELURIO" diff "$TMPDIR_CASE/dom/members-old" "$TMPDIR_CASE/dom/members-new" --without-domain > "$TMPDIR_CASE/dom/members.md"
grep -Fx -- '- `domain › title`: `"Members"` → `"Members API"`' "$TMPDIR_CASE/dom/members.md"
absent 'said once in the diff of' "$TMPDIR_CASE/dom/members.md"

# a folder with no graph and no domain
mkdir -p "$TMPDIR_CASE/dom/empty"
code=0
"$DELURIO" diff "$TMPDIR_CASE/dom/empty" "$TMPDIR_CASE/dom/empty" 2> "$TMPDIR_CASE/dom/empty.txt" || code=$?
test "$code" -eq 1
grep -E '^error: before \(.*dom/empty\) has no flow.yaml, nav.yaml or domain$' "$TMPDIR_CASE/dom/empty.txt"
