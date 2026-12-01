# Each dialog says where the focus goes when the node its returnsFocus names is gone: the edge's whenGone, a node the
# state it closes into draws, before a page's initialFocus and focus.<state> (SPEC.md §4). The members example's two
# dialogs close into the same page, each with its own notice
rm -rf "$TMPDIR_CASE/gone"
cp -r examples/members "$TMPDIR_CASE/gone"
u="$TMPDIR_CASE/gone/ui.yaml"
"$DELURIO" check "$TMPDIR_CASE/gone" --strict

# a whenGone that no state its dialog closes into shows is focus-not-shown, at the whenGone
sed -i 's/whenGone: removedNote }/whenGone: removeTitle }/' "$u"
code=0
"$DELURIO" check "$TMPDIR_CASE/gone" --strict > "$TMPDIR_CASE/gone.txt" || code=$?
cat "$TMPDIR_CASE/gone.txt"
test "$code" -eq 2
grep -F 'gone/ui.yaml:168:51: error: whenGone gives the focus of removeDialog to removeTitle where the node its returnsFocus names is gone, but no state removeDialog closes into shows it (listing) (SPEC.md §4) [focus-not-shown]' "$TMPDIR_CASE/gone.txt"

# a returnsFocus to a node no state the dialog closes into shows is held only where none of them shows the whenGone or
# has a focus
sed -i 's/returnsFocus: \[removeDialog, memberRemove\], whenGone: removeTitle }/returnsFocus: [removeDialog, removeKeep], whenGone: removedNote }/' "$u"
"$DELURIO" check "$TMPDIR_CASE/gone" --strict
sed -i 's/returnsFocus: \[removeDialog, removeKeep\], whenGone: removedNote }/returnsFocus: [removeDialog, removeKeep], whenGone: cancelTitle }/' "$u"
code=0
"$DELURIO" check "$TMPDIR_CASE/gone" --strict > "$TMPDIR_CASE/gone.txt" || code=$?
cat "$TMPDIR_CASE/gone.txt"
test "$code" -eq 2
grep -F 'returnsFocus gives the focus of removeDialog to removeKeep, but no state removeDialog closes into shows it (listing), and listing has no focus.<state> and does not show cancelTitle, the edge'"'"'s whenGone, which give the focus where the node is no longer drawn (SPEC.md §4) [focus-not-shown]' "$TMPDIR_CASE/gone.txt"
sed -i 's/^focus:.*//; s/^nodes:$/focus: { listing: title }\nnodes:/' "$u"
code=0
"$DELURIO" check "$TMPDIR_CASE/gone" --strict > "$TMPDIR_CASE/gone.txt" || code=$?
cat "$TMPDIR_CASE/gone.txt"
test "$code" -eq 2
! grep -F 'to removeKeep' "$TMPDIR_CASE/gone.txt"
grep -F 'whenGone gives the focus of removeDialog to cancelTitle' "$TMPDIR_CASE/gone.txt"

# a whenGone that is no node of the page keeps the graph from loading, at its place
sed -i 's/whenGone: cancelTitle }/whenGone: removedNode }/' "$u"
code=0
"$DELURIO" check "$TMPDIR_CASE/gone" --strict > "$TMPDIR_CASE/gone.txt" 2>&1 || code=$?
cat "$TMPDIR_CASE/gone.txt"
test "$code" -eq 1
grep -F 'gone/ui.yaml:169:49: error: ui edge 3: whenGone names the unknown node removedNode [load]' "$TMPDIR_CASE/gone.txt"

# only a returnsFocus says one
rm -rf "$TMPDIR_CASE/gone"
cp -r examples/members "$TMPDIR_CASE/gone"
sed -i 's/{ labelledBy: \[page, title\] }/{ labelledBy: [page, title], whenGone: title }/' "$u"
code=0
"$DELURIO" check "$TMPDIR_CASE/gone" --strict > "$TMPDIR_CASE/gone.txt" || code=$?
cat "$TMPDIR_CASE/gone.txt"
test "$code" -eq 2
grep -F 'edges.0.whenGone: is not allowed here (whenGone is only on a returnsFocus: where the focus goes when the dialog closes and the node it names is gone) [schema]' "$TMPDIR_CASE/gone.txt"
