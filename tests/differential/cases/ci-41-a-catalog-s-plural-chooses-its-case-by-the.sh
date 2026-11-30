# A catalog's messages are ICU MessageFormat (SPEC.md §4, Catalog): a plural chooses its case by the CLDR plural
# category of its number in the catalog's own language, a locale may write the same words with other cases or with
# none, a plural whose sample is no number and an argument of any case with no sample are sample-missing, and a message
# that is not ICU MessageFormat is catalog-message-invalid, at its key in its catalog
cp -r examples/notes "$TMPDIR_CASE/plural"
ui="$TMPDIR_CASE/plural/edit/ui.yaml"
en="$TMPDIR_CASE/plural/edit/catalog/en.json"
tr="$TMPDIR_CASE/plural/edit/catalog/tr.json"
python3 - "$ui" "$en" "$tr" <<'EOF'
import json, sys
def edit(p, old, new):
    s = open(p).read()
    assert s.count(old) == 1, old
    open(p, "w").write(s.replace(old, new))
ui, en, tr = sys.argv[1:]
edit(ui, "locales: [en]\n", "locales: [en, tr]\n")
edit(ui, 'samples: { body: "Milk, eggs, bread" }\n', 'samples: { body: "Milk, eggs, bread", count: "1", by: "Ada" }\n')
edit(ui, "  bodyField:\n", "  words:\n    type: text\n    component: Text\n    text: { key: Edit.words, params: { count: note.words } }\n    in: [editing, saving, saved]\n  bodyField:\n")
c = json.load(open(en))
c["Edit.words"] = "{count, plural, one {# word, by {by}} other {# words, by {by}}}"
json.dump(c, open(en, "w"), indent=2, ensure_ascii=False)
c["Edit.words"] = "{count} kelime, {by} yazdı"
json.dump(c, open(tr, "w"), indent=2, ensure_ascii=False)
EOF
"$DELURIO" check "$TMPDIR_CASE/plural" --strict --no-app > "$TMPDIR_CASE/plural.txt" 2>&1
cat "$TMPDIR_CASE/plural.txt"
grep -Fx 'delurio check: 3 graphs, 0 errors, 0 warnings, 1 gap of 4 needs; exit 0' "$TMPDIR_CASE/plural.txt"

# the page draws the case that the sample's number chooses in English
"$DELURIO" page "$TMPDIR_CASE/plural/edit" --out "$TMPDIR_CASE/plural-page" > /dev/null
grep -F '1 word, by Ada' "$TMPDIR_CASE/plural-page/index.html"
! grep -F '1 words' "$TMPDIR_CASE/plural-page/index.html"
sed -i 's/count: "1"/count: "12"/' "$ui"
"$DELURIO" page "$TMPDIR_CASE/plural/edit" --out "$TMPDIR_CASE/plural-page" > /dev/null
grep -F '12 words, by Ada' "$TMPDIR_CASE/plural-page/index.html"

# a plural's sample that is no number, and an argument of a case with no sample
sed -i 's/count: "12"/count: "twelve"/' "$ui"
code=0
"$DELURIO" check "$TMPDIR_CASE/plural" --strict --no-app > "$TMPDIR_CASE/plural.txt" 2>&1 || code=$?
cat "$TMPDIR_CASE/plural.txt"
test "$code" -eq 2
grep -F 'error: the sample value of {count} in Edit.words is no number, which its plural chooses by: twelve [sample-missing]' "$TMPDIR_CASE/plural.txt"
sed -i 's/count: "twelve", by: "Ada"/count: "12"/' "$ui"
code=0
"$DELURIO" check "$TMPDIR_CASE/plural" --strict --no-app > "$TMPDIR_CASE/plural.txt" 2>&1 || code=$?
cat "$TMPDIR_CASE/plural.txt"
test "$code" -eq 2
grep -F 'error: no sample value for {by} in Edit.words [sample-missing]' "$TMPDIR_CASE/plural.txt"
sed -i 's/count: "12"/count: "12", by: "Ada"/' "$ui"

# a plural with no case other, in the Turkish catalog: at its key there
python3 - "$tr" <<'EOF'
import json, sys
c = json.load(open(sys.argv[1]))
c["Edit.words"] = "{count, plural, one {# kelime}}"
json.dump(c, open(sys.argv[1], "w"), indent=2, ensure_ascii=False)
EOF
code=0
"$DELURIO" check "$TMPDIR_CASE/plural" --strict --no-app > "$TMPDIR_CASE/plural.txt" 2>&1 || code=$?
cat "$TMPDIR_CASE/plural.txt"
test "$code" -eq 2
line=$(grep -n '"Edit.words"' "$tr" | cut -d: -f1)
grep -F "edit/catalog/tr.json:$line:3: error: catalog message Edit.words in catalog/tr.json is not ICU MessageFormat: {count, plural} has no case other, which every plural has [catalog-message-invalid]" "$TMPDIR_CASE/plural.txt"
grep -Fx 'delurio check: 3 graphs, 1 error, 0 warnings, 1 gap of 4 needs; exit 2' "$TMPDIR_CASE/plural.txt"
