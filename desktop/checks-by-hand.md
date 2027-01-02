# Checks by hand

What the headless tests cannot see: a real keyboard, an input method and a screen reader. About 30 minutes, on a Linux
laptop, before a release of the desktop editor. Write the result under the release's pull request: the commit, the
desktop (GNOME, Hyprland), and each line that did not hold.

## Before

```sh
desktop/install-local
cp -r examples/notes ~/notes-check      # a folder to edit
chmod a-w ~/notes-check/restore/flow.yaml
```

It needs rustup and GPUI's libraries: `desktop/ci/linux-libraries.sh` on Debian and Ubuntu; on Arch `pkgconf fontconfig
wayland libxcb libxkbcommon libxkbcommon-x11`.

## The launcher

- [ ] "delurio" is in the desktop's launcher with its icon, and starts from there.
- [ ] The start window's Open folder shows the system's chooser, and `~/notes-check` opens.
- [ ] The running window has the same icon in the dock or the task switcher.

## By keyboard alone (put the mouse away)

- [ ] The window opens on the folder's files. The arrows go through them, Left and Right close and open a folder, and
      Enter opens `edit/flow.yaml`.
- [ ] F6 and Shift+F6 go through every part of the window, and one can always see where the keyboard is.
- [ ] F10 opens the menu bar; the arrows reach every item of every menu, and Escape goes back.
- [ ] With a name spoilt in a file, Ctrl+Shift+M lists the problem, and Enter opens its place.
- [ ] F12, Shift+F12, F2 and Ctrl+I work on the name at the caret, and Ctrl+Space offers names.
- [ ] Ctrl+S saves, Ctrl+Z and Ctrl+Shift+Z undo and redo, Ctrl+Tab changes the file, Ctrl+W closes it.
- [ ] Closing with an edit that is not saved asks, and each answer can be given by keyboard.
- [ ] `restore/flow.yaml` takes no letter, no paste and no cut, and says why.
- [ ] With `edit/flow.yaml` in front, Ctrl+Shift+G shows its graph: the arrows go through the steps and the transitions,
      Enter chooses one, F6 reaches its detail and Escape leaves it.
- [ ] Ctrl+Shift+D shows its screens: Up and Down go through what is on them, Page Up and Page Down from screen to
      screen, and what the keyboard is on is always in view. Enter opens the detail, "Show in the text" its line, and
      Ctrl+Shift+T goes back to the text.
- [ ] With an edit not saved, Ctrl+Shift+A shows the agents: Tab goes through the two lists, the arrows through each, and
      Enter chooses one, whose job, person and reason stand beside them. An act recorded meanwhile comes into the list and
      moves nothing else. Ctrl+Shift+T goes back to the text, its edit and its caret where they were.
- [ ] Beside the agent chosen is its graph, with the steps it works on lit and in view. F6 goes on to the graph and to the
      detail of a step, which says who works on it and what was done. An act recorded meanwhile lights its step, and the
      drawing, the step chosen and the keyboard stay where they are.
- [ ] "Acts" beside "Graph" lists what the agent did, and the act chosen has its piece of the repository and its clause side
      by side; in a narrow window one is under the other. An act with no evidence stands out without its colour too. An
      act of a step opens from the step's detail, and "Show … in the graph" goes back to the step; F6 goes through the list
      and the act, and Up and Down scroll a long one.
- [ ] Ctrl+Shift+L shows every graph, those agents are at work on first, each with a small drawing that has its lit steps.
      With the pointer or the keyboard on the lists, an act recorded meanwhile changes what a row says and moves none.
      Enter opens one with everybody at work on it beside it, and "All graphs" goes back to its row.
- [ ] On Linux, with a flow that has a binding in front in its graph, "Replay on this computer" asks first, with the
      keyboard on "Don't replay": Tab reaches the project, the command, the pictures and "Agree and replay", and the
      whole list can be read. F6 reaches the panel; a step that differs is brought into view by Enter; "Stop" leaves no
      process.
- [ ] Ctrl+comma opens the settings; the language and the theme change there.

## With a screen reader (Orca, on GNOME: on Hyprland it is not told of keys)

- [ ] The start window, each part of a folder's window and each menu item say their name and role.
- [ ] In a file, the lines, words and letters are read as the caret goes through them, below the last line on screen too.
- [ ] A finding is said when the caret comes to its line.
- [ ] The question on closing is read with its first button.
- [ ] In a folder that pins 0.28.0, with `~/.cache/delurio/cli/0.28.0` moved away, the status bar says that it is
      downloaded, and then that the folder is checked with it. With the network off it says so, and once the network is
      back it is downloaded with nothing pressed.
- [ ] In a folder that pins 0.10.0 and has `@delurio/cli@0.10.0` installed, "Run the folder's own copy…" asks first: the
      question is read whole, with "Don't run it" as its first button. Settings lists the folder once it is trusted.
- [ ] In the graph, each step and each transition is read with its name, and the detail as F6 comes to it.
- [ ] In the screens, a button is read as a button, a heading as a heading and a field as a field, each with its name; in a
      table the row and the column are said. Opening them reads no alert or status that is only drawn there.
- [ ] Among the agents, each is read in one sentence: what it was asked, what it does and for how long, and where; one
      that an act has no evidence for says so.
- [ ] In an agent's graph, a lit step is read with who works on it and how; where a step or a graph is unknown, that is read
      once, and not again as the agent goes on.
- [ ] In what an agent did, each act is read with when it was and whether its evidence holds, and each answer as a whole
      sentence; its mark alone is never read.
- [ ] Among the graphs, each is read in one sentence with who works on it, and its small drawing is never read. In one
      opened, the warning that an agent edits what another works from is read once.
- [ ] Before a replay, each command, address and value is read whole, and each field with its name and its hint. While
      it runs each change is said once, and the keyboard stays where it was. Then each step is read with what the replay
      found.
- [ ] `restore/flow.yaml` is said to be read-only, in the files and once it is open.
- [ ] In Turkish, the app's own words are read with a Turkish voice, and the checker's with an English one.

## Input

- [ ] Turkish layout: `ğ ü ş ı ö ç İ I i` go into a title as they are typed, and Ctrl+Z takes them back.
- [ ] Ctrl+S and Ctrl+Z are where they are on the Turkish layout, F and Q.
- [ ] Japanese (fcitx5 or ibus with Mozc): the word being composed shows at the caret, the candidates beside it, Enter
      takes the word and adds no line, and Escape leaves nothing behind.
- [ ] After a Japanese word, Ctrl+Z takes back the word and not half of it.
- [ ] A file with both, saved and opened again, has the same text.

## After

- [ ] `desktop/install-local --uninstall` beside the running app refuses; after Ctrl+Q it removes it.
- [ ] The launcher no longer has it, and of its files only `~/.config/delurio/desktop.toml` and
      `~/.local/state/delurio/journal` are left.
