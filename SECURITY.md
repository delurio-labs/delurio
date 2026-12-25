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

- **A folder runs no code of its own unless you trust it.** When the release a folder pins cannot be had, you can ask
  for the copy of delurio installed in the folder's `node_modules`. That copy is code from the folder, run with the first
  `node` on your `PATH`, and nothing confines it: it can do what you can. So the app asks first, and "Don't run it" is
  the answer the keyboard starts on.
  - The trust is for the folder whose `node_modules` it is, by its path. That is the pinned folder or one above it, up
    to its repository's root. It covers what that folder holds later too, after a pull, say.
  - It is kept in the settings. A trusted folder's copy still runs only when you ask for it, each time you open the folder.
  - When you take the trust back in Settings, the copy is told to end, and is killed after two seconds. A program that
    the copy started and left behind is not found.
- **A check is this app itself,** started again as a process of its own.
- **A folder that pins another version is judged by that release,** from your cache (`~/.cache/delurio`, or where
  `DELURIO_CACHE` or `XDG_CACHE_HOME` says) and, but for the copy above, from nowhere else. A pin is a version number and can name no file.
  The app downloads nothing. It runs what the `delurio` command put in the cache, and that command keeps a release only
  when it matches the `SHA256SUMS` published with it. The checksum is not checked again before each run, and the
  release carries no signature that is checked, so whoever can write to your cache can choose what runs.
- **git is asked about the folder, and git's configured commands are never run.** File system monitors, filters,
  external diffs, text converters, hooks and fetches are turned off each time git is asked, whatever the repository's
  configuration says. The `git` that runs is the first one on your `PATH` that is not in the folder.

### What it reads and writes

- It reads the folder's graphs, and what git says of the folder. A graph may name other files, which are looked up
  where it says.
- It writes a file of the folder when you save it. One that a link leads to outside the folder opens read-only.
- **A read-only file is protected in the document itself,** not only in how it is drawn. A screen reader, or any program
  that uses the accessibility tree, can ask to set a text. For a file that is generated, outside the folder or not yours
  to write, that is refused, and a save looks at the file again.
- It opens no connection. The settings are in `~/.config/delurio/desktop.toml`. The journal of edits you have not saved,
  the log, the crash files, the folders you opened and the number of days with a save are in `~/.local/state/delurio`.
  The journal holds the text of your edits. The log and the crash files leave out what looks like a token, and home
  folders.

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
