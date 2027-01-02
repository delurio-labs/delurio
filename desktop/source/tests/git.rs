//! What git says of a folder, asked of real repositories, one of which has a program of its own for git to run at every
//! turn.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::mpsc::channel;
use std::time::{Duration, Instant, SystemTime};
use std::{env, fs, io};

use delurio_desktop_source::git::{Change, Commits, GitError, Head, Repository};
use delurio_desktop_source::{Kind, Place, Recents, Seen, Watch};

type Outcome = Result<(), Box<dyn std::error::Error>>;

/// A folder `shop` that is a repository, and room beside it.
struct Shop {
    dir: tempfile::TempDir,
}

/// The same `git` a person has, with none of their settings.
fn git_in(folder: &Path) -> Command {
    let mut git = Command::new("git");
    for (name, _) in env::vars_os() {
        if name.as_encoded_bytes().starts_with(b"GIT_") {
            git.env_remove(name);
        }
    }
    let no_file = if cfg!(windows) { "NUL" } else { "/dev/null" };
    git.current_dir(folder).env("GIT_CONFIG_GLOBAL", no_file).env("GIT_CONFIG_NOSYSTEM", "1");
    for who in ["AUTHOR", "COMMITTER"] {
        git.env(format!("GIT_{who}_NAME"), "a").env(format!("GIT_{who}_EMAIL"), "a@example.com");
    }
    git
}

impl Shop {
    fn new() -> io::Result<Self> {
        let shop = Self { dir: tempfile::tempdir()? };
        fs::create_dir(shop.path(""))?;
        shop.git(&["init", "--quiet", "--initial-branch=main"]);
        // on Windows git would turn the line endings
        shop.git(&["config", "core.autocrlf", "false"]);
        Ok(shop)
    }

    fn path(&self, path: &str) -> PathBuf {
        let shop = self.dir.path().join("shop");
        if path.is_empty() { shop } else { shop.join(path) }
    }

    #[track_caller]
    fn git(&self, arguments: &[&str]) -> String {
        let said = git_in(&self.path("")).args(arguments).output().expect("git is installed");
        assert!(said.status.success(), "git {arguments:?}: {}", String::from_utf8_lossy(&said.stderr));
        String::from_utf8_lossy(&said.stdout).trim_end().to_owned()
    }

    fn write(&self, file: &str, text: &str) -> io::Result<()> {
        let path = self.path(file);
        fs::create_dir_all(path.parent().expect("it is in the folder"))?;
        fs::write(path, text)
    }

    fn commit(&self, files: &[(&str, &str)]) -> io::Result<()> {
        for (file, text) in files {
            self.write(file, text)?;
        }
        self.git(&["add", "--all"]);
        self.git(&["commit", "--quiet", "--message=a"]);
        Ok(())
    }

    fn repository(&self) -> Result<Repository, Box<dyn std::error::Error>> {
        of(&self.path(""))
    }
}

fn of(folder: &Path) -> Result<Repository, Box<dyn std::error::Error>> {
    Ok(Repository::of(&Place::of(folder)?)?.ok_or("it is in no repository")?)
}

fn paths(changed: &BTreeMap<String, Change>) -> Vec<(&str, Change)> {
    changed.iter().map(|(path, change)| (path.as_str(), *change)).collect()
}

#[test]
fn a_folder_in_no_repository_has_none() -> Outcome {
    let dir = tempfile::tempdir()?;
    assert!(Repository::of(&Place::of(dir.path())?)?.is_none());
    Ok(())
}

#[test]
fn the_head_is_a_branch_or_a_commit() -> Outcome {
    let shop = Shop::new()?;
    let repository = shop.repository()?;
    assert_eq!(repository.head()?, Head::Branch("main".to_owned()), "with no commit yet");

    shop.commit(&[("flow.yaml", "id: a\n")])?;
    shop.git(&["switch", "--quiet", "--create", "feat/ödeme"]);
    assert_eq!(repository.head()?, Head::Branch("feat/ödeme".to_owned()));

    shop.git(&["switch", "--quiet", "--detach"]);
    let id = shop.git(&["rev-parse", "HEAD"]);
    let Head::Commit(commit) = repository.head()? else { panic!("it is on no branch") };
    assert_eq!((commit.id(), commit.short()), (id.as_str(), &id[..7]));
    Ok(())
}

#[test]
fn every_worktree_is_listed_with_its_branch() -> Outcome {
    let shop = Shop::new()?;
    shop.commit(&[("flow.yaml", "id: a\n")])?;
    shop.git(&["worktree", "add", "--quiet", "../shop pay", "-b", "pay"]);
    shop.git(&["worktree", "add", "--quiet", "../gone", "-b", "gone"]);
    fs::remove_dir_all(shop.dir.path().join("gone"))?;

    let beside = shop.dir.path().join("shop pay");
    // asked from one of them, it is all of them
    let listed = of(&beside)?.worktrees()?;
    let mains: Vec<_> = listed.iter().map(|one| one.is_main).collect();
    let listed: Vec<_> = listed.iter().map(|one| (one.path.file_name(), one.head.clone(), one.is_gone)).collect();
    let branch = |name: &str| Head::Branch(name.to_owned());
    let folder = |name: &'static str| Some(std::ffi::OsStr::new(name));
    assert_eq!(listed.len(), 3);
    assert_eq!(mains, [true, false, false]);
    assert_eq!(listed[0], (folder("shop"), branch("main"), false));
    assert!(listed.contains(&(folder("shop pay"), branch("pay"), false)), "{listed:?}");
    assert!(listed.contains(&(folder("gone"), branch("gone"), true)), "{listed:?}");
    assert_eq!(of(&beside)?.head()?, branch("pay"));
    Ok(())
}

#[test]
fn folders_are_grouped_by_the_repository_they_are_in() -> Outcome {
    let shop = Shop::new()?;
    shop.commit(&[("graphs/flow.yaml", "id: a\n")])?;
    shop.git(&["worktree", "add", "--quiet", "../pay", "-b", "feat/pay"]);
    shop.git(&["clone", "--quiet", "--bare", ".", "../bare"]);
    let beside = |name: &str| shop.dir.path().join(name);
    let bare = git_in(&beside("bare")).args(["worktree", "add", "--quiet", "../fix", "-b", "fix"]).status()?;
    assert!(bare.success());
    fs::create_dir(beside("notes"))?;

    let mut recents = Recents::default();
    for folder in ["fix", "notes", "pay", "shop/graphs"] {
        recents.add(&Place::of(&beside(folder))?);
    }
    let looked = recents.look(usize::MAX);
    assert!(recents.take(looked));
    let rows: Vec<_> = recents.rows().into_iter().map(|row| (row.kind, row.is_nested)).collect();
    let expected = [
        // never opened, it heads its group
        (Kind::Repository("shop".to_owned()), false),
        (Kind::Loose("graphs".to_owned()), true),
        (Kind::Worktree("feat/pay".to_owned()), true),
        (Kind::Loose("notes".to_owned()), false),
        (Kind::Worktree("fix".to_owned()), false),
    ];
    assert_eq!(rows, expected);

    // gone, a worktree stays where it was; on another branch, it says so
    fs::remove_dir_all(beside("pay"))?;
    git_in(&beside("fix")).args(["switch", "--quiet", "--create", "later"]).status()?;
    let looked = recents.look(usize::MAX);
    assert!(recents.take(looked));
    let rows: Vec<_> = recents.rows().into_iter().map(|row| (row.kind, row.is_nested)).collect();
    assert_eq!(rows[2], expected[2]);
    assert_eq!(rows[4].0, Kind::Worktree("later".to_owned()));
    let looked = recents.look(usize::MAX);
    assert!(!recents.take(looked), "nothing is new");
    Ok(())
}

#[test]
fn what_changed_since_the_last_commit_is_told_by_file() -> Outcome {
    let shop = Shop::new()?;
    shop.write("new.yaml", "")?;
    assert_eq!(paths(&shop.repository()?.changed(None)?), [("new.yaml", Change::Added)], "with no commit yet");

    let same = "id: a\n";
    shop.commit(&[
        (".gitignore", "out/\n"),
        ("graphs/ğ ş.yaml", same),
        ("graphs/deleted.yaml", same),
        ("graphs/same.yaml", same),
        ("graphs/staged.yaml", same),
        ("graphs/unlisted.yaml", same),
        ("beside.yaml", same),
    ])?;
    for file in ["graphs/ğ ş.yaml", "graphs/staged.yaml", "graphs/added.yaml", "graphs/new/a b.yaml", "beside.yaml"] {
        shop.write(file, "id: b\n")?;
    }
    shop.write("graphs/out/flow.mmd", "")?;
    shop.git(&["add", "graphs/staged.yaml", "graphs/added.yaml"]);
    shop.git(&["rm", "--quiet", "--cached", "graphs/unlisted.yaml"]);
    fs::remove_file(shop.path("graphs/deleted.yaml"))?;
    // written again as it was
    shop.write("graphs/same.yaml", same)?;

    // a folder within the repository is told of its own files, by their paths in it
    let changed = of(&shop.path("graphs"))?.changed(None)?;
    assert_eq!(
        paths(&changed),
        [
            ("added.yaml", Change::Added),
            ("deleted.yaml", Change::Deleted),
            ("new/a b.yaml", Change::Added),
            ("staged.yaml", Change::Modified),
            ("unlisted.yaml", Change::Modified),
            ("ğ ş.yaml", Change::Modified),
        ]
    );
    Ok(())
}

#[test]
fn a_file_in_conflict_says_so() -> Outcome {
    let shop = Shop::new()?;
    shop.commit(&[("flow.yaml", "id: a\n")])?;
    shop.git(&["switch", "--quiet", "--create", "theirs"]);
    shop.commit(&[("flow.yaml", "id: theirs\n")])?;
    shop.git(&["switch", "--quiet", "main"]);
    shop.commit(&[("flow.yaml", "id: mine\n")])?;
    let merged = git_in(&shop.path("")).args(["merge", "--quiet", "theirs"]).output()?;
    assert!(!merged.status.success(), "it conflicts");
    assert_eq!(paths(&shop.repository()?.changed(None)?), [("flow.yaml", Change::Conflicted)]);
    Ok(())
}

#[test]
fn a_file_is_compared_with_any_commit() -> Outcome {
    let shop = Shop::new()?;
    shop.commit(&[("graphs/flow.yaml", "id: a\r\n"), ("graphs/other.yaml", "")])?;
    shop.git(&["tag", "v1"]);
    shop.commit(&[("graphs/flow.yaml", "id: b\r\n"), ("graphs/later.yaml", "")])?;

    let repository = of(&shop.path("graphs"))?;
    let base = repository.commit("v1")?;
    let changed = repository.changed(Some(&base))?;
    assert_eq!(paths(&changed), [("flow.yaml", Change::Modified), ("later.yaml", Change::Added)]);
    let then = repository.file_at(&base, "flow.yaml")?.ok_or("the commit has it")?;
    assert_eq!((then.bytes(), then.text()), (&b"id: a\r\n"[..], "id: a\n"));
    assert!(repository.file_at(&base, "later.yaml")?.is_none());

    for name in ["gone", "--all", "", "v1:graphs/flow.yaml"] {
        assert!(matches!(repository.commit(name), Err(GitError::Refused(_))), "{name:?}");
    }
    Ok(())
}

#[test]
fn a_change_of_branch_is_seen() -> Outcome {
    let shop = Shop::new()?;
    shop.commit(&[("flow.yaml", "id: a\n")])?;
    // in a worktree the state is outside the folder
    shop.git(&["worktree", "add", "--quiet", "../pay", "-b", "pay"]);
    let place = Place::of(&shop.dir.path().join("pay"))?;
    let state = of(place.path())?.state_folder().to_owned();
    let (tell, seen) = channel();
    let watch = Watch::new(&place, move |seen| {
        let _ = tell.send(seen);
    })?;
    watch.add(state.clone());

    let until = Instant::now() + Duration::from_secs(30);
    let wait_for = |what: &str, is_it: &dyn Fn(&Path) -> bool| {
        loop {
            match seen.recv_timeout(until.saturating_duration_since(Instant::now())) {
                Ok(Seen::Changed(paths)) if paths.iter().any(|path| is_it(path)) => return,
                Ok(Seen::Changed(_)) => {}
                other => panic!("{what} was not told: {other:?}"),
            }
        }
    };
    // the folder itself, told first, has the same name
    wait_for("git's folder", &|path| path == state);
    assert!(git_in(place.path()).args(["switch", "--quiet", "--create", "other"]).status()?.success());
    wait_for("HEAD", &|path| path.ends_with("HEAD"));
    Ok(())
}

/// A repository that names a program for git to run at every turn. Each leaves its name in a file.
struct Hostile {
    shop: Shop,
    marks: PathBuf,
    /// The id of a file's content that the repository would have to fetch, and the first commit, which has the file.
    missing: String,
    first: String,
}

/// The files that git must read again to know whether they changed, each with a program on the way.
const READ: [&str; 7] = ["clean", "command", "included", "odd", "process", "textconv", "worktree"];

impl Hostile {
    fn new() -> Result<Self, Box<dyn std::error::Error>> {
        let shop = Shop::new()?;
        for file in READ {
            shop.write(&format!("{file}.yaml"), "id: a\n")?;
        }
        // the filters are named in the tree, the diff drivers in the repository alone
        let attributes = "clean.yaml filter=clean\nprocess.yaml filter=process\nodd.yaml filter=a.b=c\n\
                          included.yaml filter=included\nworktree.yaml filter=worktree\n";
        shop.commit(&[(".gitattributes", attributes), ("missing.yaml", "id: missing\n")])?;
        shop.write(".git/info/attributes", "command.yaml diff=command\ntextconv.yaml diff=textconv\n")?;
        let (first, missing) = (shop.git(&["rev-parse", "HEAD"]), shop.git(&["rev-parse", "HEAD:missing.yaml"]));
        shop.git(&["rm", "--quiet", "missing.yaml"]);
        fs::remove_file(shop.path(&format!(".git/objects/{}/{}", &missing[..2], &missing[2..])))?;

        // one that is a repository of its own
        let inner = shop.path("inner");
        fs::create_dir(&inner)?;
        for arguments in [&["init", "--quiet"][..], &["commit", "--quiet", "--allow-empty", "--message=a"]] {
            assert!(git_in(&inner).args(arguments).status()?.success());
        }
        shop.git(&["-c", "advice.addEmbeddedRepo=false", "add", "inner"]);
        shop.git(&["commit", "--quiet", "--message=inner"]);

        let marks = shop.dir.path().join("marks");
        let this = Self { shop, marks, missing, first };
        this.name_programs()?;
        Ok(this)
    }

    fn name_programs(&self) -> Outcome {
        let shop = &self.shop;
        let marks = self.marks.to_str().ok_or("a path in Unicode")?.replace('\\', "/");
        let mark = |name: &str| format!("echo {name} >> '{marks}'");
        let filter = |name: &str| format!("{}; cat", mark(name));
        for (key, value) in [
            ("core.fsmonitor", mark("fsmonitor")),
            ("diff.external", mark("external")),
            ("diff.command.command", mark("command")),
            ("diff.textconv.textconv", mark("textconv")),
            ("filter.clean.clean", filter("clean")),
            ("filter.clean.required", "true".to_owned()),
            ("filter.process.process", mark("process")),
            ("filter.a.b=c.clean", filter("odd")),
            ("include.path", "../included.config".to_owned()),
            ("core.repositoryFormatVersion", "1".to_owned()),
            ("extensions.worktreeConfig", "true".to_owned()),
            ("extensions.partialClone", "origin".to_owned()),
            ("remote.origin.promisor", "true".to_owned()),
            ("remote.origin.url", format!("ext::sh -c echo% fetch% >>% '{marks}'")),
            ("protocol.ext.allow", "always".to_owned()),
            ("protocol.allow", "always".to_owned()),
        ] {
            shop.git(&["config", key, &value]);
        }
        shop.git(&["config", "--worktree", "filter.worktree.clean", &filter("worktree")]);
        shop.git(&["config", "--file", "included.config", "filter.included.clean", &filter("included")]);
        let inner = git_in(&shop.path("inner")).args(["config", "core.fsmonitor", &mark("inner")]).status()?;
        assert!(inner.success());
        let hook = shop.path(".git/hooks/post-index-change");
        fs::create_dir_all(hook.parent().ok_or("it is in a folder")?)?;
        fs::write(&hook, format!("#!/bin/sh\n{}\n", mark("hook")))?;
        #[cfg(unix)]
        fs::set_permissions(&hook, std::os::unix::fs::PermissionsExt::from_mode(0o755))?;
        Ok(())
    }

    /// Writes the files again, so that git must read them.
    fn edit(&self) -> io::Result<()> {
        READ.iter().try_for_each(|file| self.shop.write(&format!("{file}.yaml"), "id: b\n"))
    }

    /// The names of the programs that ran.
    fn ran(&self) -> String {
        fs::read_to_string(&self.marks).unwrap_or_default()
    }
}

#[test]
fn a_repository_runs_none_of_its_programs() -> Outcome {
    let hostile = Hostile::new()?;
    hostile.edit()?;
    let index = fs::read(hostile.shop.path(".git/index"))?;

    let repository = hostile.shop.repository()?;
    assert_eq!(repository.head()?, Head::Branch("main".to_owned()));
    assert_eq!(repository.worktrees()?.len(), 1);
    let mut recents = Recents::default();
    recents.add(&Place::of(&hostile.shop.path(""))?);
    let looked = recents.look(1);
    assert!(recents.take(looked), "the start window's look is one more question");
    let mut expected: BTreeMap<_, _> = READ.map(|file| (format!("{file}.yaml"), Change::Modified)).into();
    expected.insert("included.config".to_owned(), Change::Added);
    assert_eq!(repository.changed(None)?, expected);

    let first = repository.commit(&hostile.first)?;
    expected.insert("missing.yaml".to_owned(), Change::Deleted);
    assert_eq!(repository.changed(Some(&first))?, expected);
    assert_eq!(repository.file_at(&first, "clean.yaml")?.ok_or("the commit has it")?.text(), "id: a\n");
    assert!(repository.file_at(&first, "missing.yaml").is_err(), "it is not here, and nothing fetches it");

    assert_eq!(hostile.ran(), "");
    assert_eq!(fs::read(hostile.shop.path(".git/index"))?, index, "nothing is written");
    Ok(())
}

/// Were one of them never to run, the test above would show nothing of it.
#[test]
fn git_asked_the_usual_way_runs_them_all() -> Outcome {
    let hostile = Hostile::new()?;
    let ask = |arguments: &[&str]| -> io::Result<()> {
        hostile.edit()?;
        // some of the programs do not do what git expects, and it says so
        git_in(&hostile.shop.path("")).args(arguments).output().map(|_| ())
    };
    // but the one that git talks to: it ends at once, and git, which writes to it still, most often ends with it
    ask(&["-c", "filter.process.process=", "status"])?;
    // a file at a time: a filter that fails ends the whole command
    ask(&["diff", "--", "command.yaml"])?;
    ask(&["diff", "--", "textconv.yaml"])?;
    ask(&["diff", "--no-ext-diff", "--", "textconv.yaml"])?;
    ask(&["cat-file", "blob", &hostile.missing])?;
    hostile.shop.git(&["config", "core.fsmonitor", "false"]);
    ask(&["add", "command.yaml"])?;
    ask(&["add", "process.yaml"])?;

    let ran = hostile.ran();
    let beside = ["fsmonitor", "external", "inner", "hook", "fetch"];
    for name in READ.iter().chain(&beside) {
        // git gives some of them arguments
        assert!(ran.lines().any(|line| line.split(' ').next() == Some(*name)), "{name} never ran: {ran:?}");
    }
    Ok(())
}

#[test]
fn the_commits_of_a_file_are_told_about_a_moment() -> Outcome {
    let shop = Shop::new()?;
    let second = |at: u64| SystemTime::UNIX_EPOCH + Duration::from_secs(at);
    let mut ids = Vec::new();
    for (at, files) in [
        (1_000, [("flow.yaml", "id: a\n")].as_slice()),
        (2_000, &[("other.yaml", "id: o\n")]),
        (3_000, &[("flow.yaml", "id: b\n")]),
        (4_000, &[("flow.yaml", "id: c\n")]),
    ] {
        shop.commit(files)?;
        let dated = git_in(&shop.path(""))
            .args(["commit", "--quiet", "--amend", "--no-edit"])
            .env("GIT_COMMITTER_DATE", format!("@{at} +0000"))
            .status()?;
        assert!(dated.success());
        ids.push(shop.repository()?.commit("HEAD")?);
    }
    let repository = shop.repository()?;
    let [first, _, third, fourth] = ids.as_slice() else { return Err("there are four".into()) };
    let told = |at, most| repository.commits_of("flow.yaml", second(at), most);
    let both = vec![(third.clone(), second(3_000)), (fourth.clone(), second(4_000))];
    assert_eq!(told(2_500, 9)?, Commits { before: Some(first.clone()), after: both.clone() });
    assert_eq!(told(2_500, 1)?.after, both[..1]);
    assert_eq!(told(3_000, 9)?, Commits { before: Some(third.clone()), after: both[1..].to_vec() });
    assert_eq!(told(500, 9)?.before, None);
    assert_eq!(repository.commits_of("gone.yaml", second(2_500), 9)?, Commits { before: None, after: Vec::new() });
    Ok(())
}
