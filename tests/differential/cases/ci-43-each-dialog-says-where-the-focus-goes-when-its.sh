# Each dialog says where the focus goes when the node its returnsFocus names is gone: the edge's whenGone, one node or
# the first of a list that the state it closes into draws, before a page's initialFocus and focus.<state>; a node
# pressed with no dialog says it on its own node (its whenGone); and focus.<state> gives one node or the first of a
# list drawn (SPEC.md §4). The members example's two dialogs close into the same page, each with its own notice, Send
# again moves its row away, and its page gives the focus to the notice drawn
rm -rf "$TMPDIR_CASE/gone"
cp -r examples/members "$TMPDIR_CASE/gone"
u="$TMPDIR_CASE/gone/ui.yaml"
"$DELURIO" check "$TMPDIR_CASE/gone" --strict

# a node of a whenGone list that no state its dialog closes into shows is focus-not-shown, at its place in the list
sed -i 's/whenGone: \[removedNote, goneAlert\] }/whenGone: [removedNote, removeTitle] }/' "$u"
code=0
"$DELURIO" check "$TMPDIR_CASE/gone" --strict > "$TMPDIR_CASE/gone.txt" || code=$?
cat "$TMPDIR_CASE/gone.txt"
test "$code" -eq 2
grep -F 'gone/ui.yaml:263:75: error: whenGone gives the focus of removeDialog to removeTitle where the node its returnsFocus names is gone, but no state removeDialog closes into shows it (listing) (SPEC.md §4) [focus-not-shown]' "$TMPDIR_CASE/gone.txt"
test "$(grep -c 'focus-not-shown' "$TMPDIR_CASE/gone.txt")" -eq 1

# a returnsFocus to a node no state the dialog closes into shows is held only where none of them shows a node of the
# whenGone or has a focus
sed -i 's/returnsFocus: \[removeDialog, memberRemove\], whenGone: \[removedNote, removeTitle\] }/returnsFocus: [removeDialog, removeKeep], whenGone: [removedNote, goneAlert] }/' "$u"
"$DELURIO" check "$TMPDIR_CASE/gone" --strict
sed -i '/^focus:$/,/^  listing: /d' "$u"
"$DELURIO" check "$TMPDIR_CASE/gone" --strict
sed -i 's/whenGone: \[removedNote, goneAlert\] }/whenGone: [cancelTitle, cancelKeep] }/' "$u"
code=0
"$DELURIO" check "$TMPDIR_CASE/gone" --strict > "$TMPDIR_CASE/gone.txt" || code=$?
cat "$TMPDIR_CASE/gone.txt"
test "$code" -eq 2
grep -F 'returnsFocus gives the focus of removeDialog to removeKeep, but no state removeDialog closes into shows it (listing), and listing has no focus.<state> and does not show cancelTitle or cancelKeep, the edge'"'"'s whenGone, which give the focus where the node is no longer drawn (SPEC.md §4) [focus-not-shown]' "$TMPDIR_CASE/gone.txt"

# a whenGone that is no node of the page keeps the graph from loading, at its place
sed -i 's/whenGone: \[cancelTitle, cancelKeep\] }/whenGone: [removedNote, removedNode] }/' "$u"
code=0
"$DELURIO" check "$TMPDIR_CASE/gone" --strict > "$TMPDIR_CASE/gone.txt" 2>&1 || code=$?
cat "$TMPDIR_CASE/gone.txt"
test "$code" -eq 1
grep -F 'gone/ui.yaml:261:73: error: ui edge 3: whenGone names the unknown node removedNode [load]' "$TMPDIR_CASE/gone.txt"

# each node of a focus.<state> list is held as one node is, at its place
rm -rf "$TMPDIR_CASE/gone"
cp -r examples/members "$TMPDIR_CASE/gone"
sed -i 's/^  listing: \[goneAlert, limitAlert, unreadAlert\]/  listing: [goneAlert, removeTitle, nosuchNote]/' "$u"
code=0
"$DELURIO" check "$TMPDIR_CASE/gone" --strict > "$TMPDIR_CASE/gone.txt" || code=$?
cat "$TMPDIR_CASE/gone.txt"
test "$code" -eq 2
grep -F 'gone/ui.yaml:23:24: error: focus.listing gives the focus to removeTitle, which listing does not show: a node has focus only where it is shown (its in and unless, SPEC.md §4) [focus-not-shown]' "$TMPDIR_CASE/gone.txt"
grep -F 'gone/ui.yaml:23:37: error: focus.listing names nosuchNote, which is no node of ui.yaml [focus-not-shown]' "$TMPDIR_CASE/gone.txt"

# only a returnsFocus says one
rm -rf "$TMPDIR_CASE/gone"
cp -r examples/members "$TMPDIR_CASE/gone"
sed -i 's/{ labelledBy: \[page, title\] }/{ labelledBy: [page, title], whenGone: title }/' "$u"
code=0
"$DELURIO" check "$TMPDIR_CASE/gone" --strict > "$TMPDIR_CASE/gone.txt" || code=$?
cat "$TMPDIR_CASE/gone.txt"
test "$code" -eq 2
grep -F 'edges.0.whenGone: is not allowed here (whenGone is only on a returnsFocus: where the focus goes when the dialog closes and the node it names is gone) [schema]' "$TMPDIR_CASE/gone.txt"

# a pressed node's whenGone: each node of it shown in a state its event leads to, past the step it starts; a node that
# is no node keeps the graph from loading; only a node that sends an event says one
rm -rf "$TMPDIR_CASE/gone"
cp -r examples/members "$TMPDIR_CASE/gone"
sed -i 's/    whenGone: \[resentNote, goneAlert\] # its row/    whenGone: [resentNote, removeTitle] # its row/' "$u"
code=0
"$DELURIO" check "$TMPDIR_CASE/gone" --strict > "$TMPDIR_CASE/gone.txt" || code=$?
cat "$TMPDIR_CASE/gone.txt"
test "$code" -eq 2
grep -F 'gone/ui.yaml:175:28: error: whenGone of expiredSendAgain gives the focus to removeTitle where expiredSendAgain, pressed, is gone, but no state its event SEND_AGAIN leads to shows it (resending and listing) (SPEC.md §4) [focus-not-shown]' "$TMPDIR_CASE/gone.txt"
sed -i 's/    whenGone: \[resentNote, removeTitle\] # its row/    whenGone: [resentNote, resentNode] # its row/' "$u"
code=0
"$DELURIO" check "$TMPDIR_CASE/gone" --strict > "$TMPDIR_CASE/gone.txt" 2>&1 || code=$?
cat "$TMPDIR_CASE/gone.txt"
test "$code" -eq 1
grep -F 'gone/ui.yaml:175:28: error: ui node expiredSendAgain: whenGone names the unknown node resentNode [load]' "$TMPDIR_CASE/gone.txt"
rm -rf "$TMPDIR_CASE/gone"
cp -r examples/members "$TMPDIR_CASE/gone"
sed -i 's/^    emits: SEND_AGAIN$//' "$u"
code=0
"$DELURIO" check "$TMPDIR_CASE/gone" --strict > "$TMPDIR_CASE/gone.txt" || code=$?
cat "$TMPDIR_CASE/gone.txt"
test "$code" -eq 2
grep -F 'nodes.expiredSendAgain.whenGone: is not allowed here (whenGone is only on a node that sends an event: where the focus goes when the node pressed is gone) [schema]' "$TMPDIR_CASE/gone.txt"

# a pressed node that stays says where the focus goes too (whenStays), and a target may be the first row a step added
# of a node drawn once per row; a row of a node with no repeat keeps the graph from loading
rm -rf "$TMPDIR_CASE/gone"
cp -r examples/members "$TMPDIR_CASE/gone"
"$DELURIO" check "$TMPDIR_CASE/gone" --strict
sed -i 's/    whenStays: { node: member, row: firstAdded }/    whenStays: { node: title, row: firstAdded }/' "$u"
code=0
"$DELURIO" check "$TMPDIR_CASE/gone" --strict > "$TMPDIR_CASE/gone.txt" 2>&1 || code=$?
cat "$TMPDIR_CASE/gone.txt"
test "$code" -eq 1
grep -F 'error: ui node moreMembers: whenStays names a row of title, which has no repeat: a row is of a node drawn once per row [load]' "$TMPDIR_CASE/gone.txt"
