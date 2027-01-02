# Security policy

delurio is before 1.0. No outside party has audited it. This page says how to report a vulnerability, and what the
desktop editor (`desktop/`) runs, reads and shows to other programs.

## Reporting a vulnerability

Report it privately, through this repository's own form:

<https://github.com/delurio-labs/delurio/security/advisories/new>

Please open no public issue, discussion or pull request with the details. If you cannot use the form, open a public
issue that says only that you have a report, and ask for a channel.

A report is easiest to act on when it names the commit or release, what the attacker controls at the start (a folder
you opened, another account on the computer), and a way to see it happen: a failing test, or a small folder. Reports
made with a tool or a model are welcome in the same way, and count as unverified until one of us has seen it happen.

| Stage | When |
| --- | --- |
| We say that we have it | within 7 days |
| We say whether it is in scope, and how severe | within 30 days |
| The fix | by severity, with no fixed date |

Fixes go to `main` and to the latest release; earlier releases get none. We fix first, then publish an advisory here
that names the versions, the fix and, unless you would rather not be named, you.

## The desktop editor

The editor opens folders that may be anyone's: a repository you cloned to read is one. Nothing in a folder should run a
program, change a file outside it, or leave the computer. Where that does not hold, it is a vulnerability.

### What it runs

- **A folder runs no code of its own unless you say so,** in one of two questions that do not stand for each other: one
  about its copy of delurio, one about its replays.
- **The folder's copy of delurio runs only once you trust the folder.** When the release a folder pins cannot be had,
  you can ask for the copy of delurio installed in the folder's `node_modules`. That copy is code from the folder, run
  with the first `node` on your `PATH`, and nothing confines it: it can do what you can. So the app asks first, and
  "Don't run it" is the answer the keyboard starts on.
  - The trust is for the folder whose `node_modules` it is, by its path. That is the pinned folder or one above it, up
    to its repository's root. It covers what that folder holds later too, after a pull, say.
    The question names that folder by its whole path, which may not be the one you opened.
  - It is kept in the settings. A trusted folder's copy still runs only when you ask for it, each time you open the folder.
  - When you take the trust back in Settings, the copy is told to end, and is killed after two seconds. A program that
    the copy started and left behind is not found.
- **A replay on this computer runs the folder's commands, and only after a yes to each of them.** The graph view's
  "Replay on this computer" has a flow walked on your running app. What the flow's bindings have it do is read first, as
  data, and the app shows all of it, whole: each command, each address the browser opens, and each value of this
  computer that it reads and types into the app, by its name. A character that is not drawn, or that turns the order of
  the others, is shown as a replacement, and what is known only as the replay runs by its name in braces. "Don't replay"
  is the answer the keyboard starts on.
  - The yes covers what was shown, for the folder whose `delurio.yaml` it is, or the repository without one. A replay
    that would run, open or read anything else asks again, with what is new marked, so a pull brings no new command in
    silence. It is read and compared once more right before the replay starts. The program that replays then reads the
    files itself: another program that changes them in that moment is not seen. The list is made by this app, for the
    bindings it knows: a pinned release that is newer than the app may take from a binding what this app does not read.
  - **The yes does not cover what a command does.** `node seed.mjs` stays agreed to when `seed.mjs` changes, and nothing
    confines it: it can do what you can. The question says so.
  - What you agreed to is kept with the app's own state, in `replays.json`, never in the folder, with the project and
    the command that starts your app, which you type. Settings lists the folders and takes it back.
  - The release that the folder pins does the replaying, 0.32.0 or later, in a process of its own, from the cache and
    checked as below. The folder's own copy never does. It runs with your environment, but for what names an agent's
    session. Its engine, its signature and its browser are that release's own: see `delurio replay --here` in
    `README.md`.
  - When you stop it, close the window or quit, it is told to stop, as Ctrl+C does, and takes down what it started.
    After 20 seconds it is killed, and the app says that what it started may still run.
- **A check is this app itself,** started again as a process of its own.
- **A folder that pins another version is judged by that release,** from your cache (`~/.cache/delurio`, or where
  `DELURIO_CACHE` or `XDG_CACHE_HOME` says) and, but for the copy above, from nowhere else. A pin is a version number and can name no file.
  What is not in the cache is downloaded into it, by the app as by the `delurio` command. The app keeps it only when it
  matches the `SHA256SUMS` published with it and, for a release after 0.29.0, when its attestation says that this
  repository's `release.yml` built it at the tag of that version.
  - What came is no program, and is not in the release's place in the cache, before both hold.
  - The attestation is a Sigstore bundle, published with the release. The app checks its certificate, its signature and
    its entry in the public log, with no connection, against the certificates and keys of Sigstore that the app was
    built with (`crates/delurio-attest`). When Sigstore replaces those, an older app refuses the releases attested with
    the new ones, until it is updated. No release of delurio is built with others than Sigstore publishes that day.
  - A release after 0.29.0 with no attestation is refused, on GitHub as on a mirror. So a mirror that holds the
    binaries has to hold `attestation.sigstore.json` too, and cannot choose what runs.
  - The attestation says where a release was built, not that it is good: whoever can push a version's tag to this
    repository can have one attested.
  - Up to 0.29.0 the releases have no attestation, and the window says so. The checksum comes from the same place as the
    binary, so for these whoever can change what is released, or what a mirror holds, can choose what runs.
  - The `delurio` command shares the cache and checks the same two. Up to 0.31.1 it checked the checksum alone, and what
    it put there then runs in the app too.
  - Neither is checked again before each run. On Linux and macOS the app looks instead at who could have put the binary
    there: it runs none from the cache when somebody other than you and root owns or can write the binary, its folder or
    a folder above it up to the cache's own, and it downloads none into such a folder. Who can write the folders above
    the cache is not looked at, nor access control lists, and on Windows nothing of this. The `delurio` command does not
    look: when `DELURIO_CACHE` names a folder that others can write, they can choose what it runs.
- **git is asked about the folder, and git's configured commands are never run.** File system monitors, filters,
  external diffs, text converters, hooks and fetches are turned off each time git is asked, whatever the repository's
  configuration says. A `git` that does not answer within a minute is ended. The `git` that runs is the first one on your `PATH` that is not in the folder.

### What it reads and writes

- It reads the folder's graphs, and what git says of the folder. A graph may name other files, which are looked up
  where it says.
- **What a folder holds should not hang the app or end it.** Only a file is read, never a pipe or a device, and none
  over 16 MiB. A folder that a link leads to is not searched for graphs, since links can lead round in circles; a file
  that a link leads to is read. YAML and JSON nested deeper than 1,000 levels are refused,
  and an expression nested deeper than 100.
- It writes a file of the folder when you save it. One that a link leads to outside the folder opens read-only.
  - On Linux and macOS the save opens the file's folder step by step from the one you opened, through no link, and does
    the rest in there. So somebody else who can write in the folder cannot lead a save out of it by putting a link in a
    folder's place meanwhile. On Windows the path is looked at and then used, and between the two they could.
- **A read-only file is protected in the document itself,** not only in how it is drawn. A screen reader, or any program
  that uses the accessibility tree, can ask to set a text. For a file that is generated, outside the folder or not yours
  to write, that is refused, and a save looks at the file again.
- **The app itself opens a connection for one thing: to download the release a folder pins,** when that is another
  version than the app's and not in the cache. Opening the folder is enough for that. It asks GitHub, over HTTPS, for
  the release's checksums, its attestation and its binary, and GitHub learns your address and that version, and nothing
  of the folder. While GitHub cannot be reached it is asked again every 30 seconds. A replay that you agreed to has the
  release of the app's own version downloaded too, when that is what it needs.
  - Settings turn it off, and then the app opens no connection. A download under way then ends first. A replay is
    another program's, and has connections of its own.
  - `releases_mirror` in the settings' file names a mirror instead, an `https://` address or a folder by its whole path.
    The `delurio` command's `DELURIO_RELEASES` is not read.
- **A replay sends delurio what the question before it says:** the flow's graph files and bindings, deleted when it
  ends, and its report, kept in the project you named. Pictures of the steps that differ go with it only when you ask
  for them.
  - The release sends them, signed in as the `delurio` command is. The app never has that sign-in: it runs `delurio
    whoami` and looks at how that ends, and "Sign in" runs `delurio login`, which opens your browser. What these
    programs write is not logged.
  - The report is in the folder too, under `.delurio/replay`. "Open the report in delurio" opens the `https://` address
    that the release gave, in your browser.
- The settings are in `~/.config/delurio/desktop.toml`. The journal of edits you have not saved, the log, the crash
  files, the folders you opened, what you agreed to for replays and the number of days with a save are in
  `~/.local/state/delurio`. The journal holds the text of your edits. The log and the crash files leave out what looks
  like a token, and home folders. On Linux and macOS a crash file can be read by you alone.

### What other programs can see and do

- **On Linux the accessibility tree is on the session bus, so any process of the same user can read the open text and
  press the app's buttons.** The tree holds the whole text and not only the lines on screen, since that is what makes
  the app usable with a screen reader or an agent. Programs of other users cannot reach it.
- A program of yours can also have the app open a folder, as starting it a second time does.

So the editor protects you from the folders you open. It does not protect you from programs that already run as you:
they can read the same files without it.

### Installed for one user

`desktop/install-local` builds the app from this source and installs it on Linux for the person who runs it, without
root. `desktop/install-local --uninstall` removes it and what it kept, but for the settings and the journal. The
licences of everything in it are in `~/.local/share/doc/delurio-desktop/licences.html`.
