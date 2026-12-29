//! `delurio init`: makes a repository's graphs ready for delurio and its editor (SPEC.md §14). It writes the project's
//! file, `delurio.yaml`, where there is none, pinning this release; it writes the pinned release's schemas into
//! `.delurio/schemas/`, which git ignores; and it points VS Code's `.vscode/settings.json` at them. The settings name no
//! version: every command keeps `.delurio/schemas/` the pinned release's, so the editor moves when the pin moves. Told
//! nothing, VS Code's YAML extension takes a schema from SchemaStore by a file's name, and holds every flow.yaml to
//! Estuary Flow's catalog (README.md, Write a graph in an editor).

use crate::check::VERSION;
use crate::config::{self, DEFAULT_BASELINE, DEFAULT_GRAPHS, FILE};
use crate::js::{Object, Value, json_parse, stringify_pretty};
use crate::nodepath::{cwd, join2, normalize, relative, resolve};
use crate::schemas::EDITOR_SCHEMAS;

pub const INIT_USAGE: &str = "  delurio init [<graphs folder>...]
    writes delurio.yaml where there is none (this release, the folders, default: graphs; --strict; the baseline found),
    the pinned release's schemas into .delurio/schemas/ (git ignores it), and VS Code's .vscode/settings.json of the
    working directory (its other settings kept, and the patterns a delurio schema has there): every YAML file under the
    folders and every binding, by its kind; every catalog under them; delurio.yaml. The settings name no version, and
    follow the pin";

/// the folder of a project's own files, beside `delurio.yaml`; not committed
pub const OWN_FOLDER: &str = ".delurio";

/// the file in `.delurio/schemas/` that says which release wrote them
const RELEASE_MARK: &str = ".release";

/// whether a schema's address is one of delurio's, from unpkg, from node_modules or from `.delurio/schemas`: the
/// entries `init` points at `.delurio/schemas`, their patterns kept
fn is_delurio_schema(url: &str) -> bool {
    url.ends_with(".schema.json")
        && ((url.contains("@delurio/cli") && url.contains("/schemas/")) || url.contains(".delurio/schemas/"))
}

fn strings(xs: &[String]) -> Value {
    Value::Array(xs.iter().map(|x| Value::String(x.clone())).collect())
}

/// a setting's patterns: a list, or one alone
fn patterns(value: Option<&Value>) -> Vec<String> {
    match value {
        Some(Value::String(one)) => vec![one.clone()],
        Some(Value::Array(a)) => a.iter().filter_map(|v| v.as_str().map(String::from)).collect(),
        _ => Vec::new(),
    }
}

/// `kept` with each of `own` that it lacks: one it names, or names in any folder (`**/catalog/*.json` has
/// `graphs/**/catalog/*.json`), is there. Those added come first, so an exclusion (`!graphs/old/**`) still holds.
fn with_own(own: &[String], kept: Vec<String>) -> Value {
    let has = |o: &String| {
        kept.iter().any(|k| k == o || k.strip_prefix("**/").is_some_and(|rest| o.ends_with(&format!("/{rest}"))))
    };
    let mut out: Vec<String> = own.iter().filter(|o| !has(o)).cloned().collect();
    for k in kept {
        if !out.contains(&k) {
            out.push(k);
        }
    }
    strings(&out)
}

/// Writes this release's schemas into `<dir>/.delurio/schemas/`, and the mark that says it wrote them.
pub fn write_schemas(dir: &str) -> Result<(), String> {
    let schemas = join2(dir, &format!("{OWN_FOLDER}/schemas"));
    std::fs::create_dir_all(&schemas).map_err(|e| format!("cannot write {schemas}: {e}"))?;
    for (name, text) in EDITOR_SCHEMAS {
        let file = join2(&schemas, name);
        std::fs::write(&file, text).map_err(|e| format!("cannot write {file}: {e}"))?;
    }
    let mark = join2(&schemas, RELEASE_MARK);
    std::fs::write(&mark, format!("{VERSION}\n")).map_err(|e| format!("cannot write {mark}: {e}"))
}

/// What every command does before it runs in a repository whose file pins this release: where `<dir>/.delurio/`
/// exists (init made it), its schemas are made this release's, once, so the editor follows the pin.
pub fn keep_schemas(dir: &str) -> Result<(), String> {
    let own = join2(dir, OWN_FOLDER);
    if !std::path::Path::new(&own).is_dir() {
        return Ok(());
    }
    let mark = join2(&own, &format!("schemas/{RELEASE_MARK}"));
    if std::fs::read_to_string(&mark).is_ok_and(|m| m.trim() == VERSION) {
        return Ok(());
    }
    write_schemas(dir)
}

/// `.gitignore` of the folder with `.delurio/` in it: None where it already ignores it
pub fn ignored(before: Option<&str>) -> Option<String> {
    let text = before.unwrap_or("");
    let ignores =
        text.lines().map(str::trim).any(|l| matches!(l, ".delurio" | ".delurio/" | "/.delurio" | "/.delurio/"));
    if ignores {
        return None;
    }
    let mut out = text.to_string();
    if !out.is_empty() && !out.ends_with('\n') {
        out.push('\n');
    }
    out.push_str("# delurio: the pinned release's schemas, for the editor (delurio init)\n.delurio/\n");
    Some(out)
}

/// The settings `init` writes for the folders, with the schemas at `schemas` (a path from the working directory,
/// `./.delurio/schemas`), over the settings there were (None: no file). The patterns the repository gave a delurio schema,
/// of whichever release, are kept, and `init`'s own are added where they are missing.
pub fn settings(before: Option<&Object>, schemas: &str, folders: &[String]) -> Object {
    let mut out = before.cloned().unwrap_or_default();
    let mut yaml_globs: Vec<String> = folders.iter().map(|f| format!("{f}/**/*.yaml")).collect();
    yaml_globs.extend(["**/binding.yaml", "**/binding.*.yaml", "**/*.binding.yaml"].map(String::from));
    let catalog_globs: Vec<String> = folders.iter().map(|f| format!("{f}/**/catalog/*.json")).collect();

    let mut yaml = match out.get("yaml.schemas") {
        Some(Value::Object(o)) => o.clone(),
        _ => Object::new(),
    };
    let (graph, config) = (format!("{schemas}/graph.schema.json"), format!("{schemas}/config.schema.json"));
    let (mut graph_kept, mut config_kept) = (Vec::new(), Vec::new());
    let named: Vec<String> = yaml.keys().filter(|k| is_delurio_schema(k)).cloned().collect();
    for k in named {
        // a schema of one kind (`flow.schema.json`): graph.schema.json chooses it by the file's `kind`
        let kept = if k.ends_with("/config.schema.json") { &mut config_kept } else { &mut graph_kept };
        kept.extend(patterns(yaml.get(&k)));
        if k != graph && k != config {
            yaml.remove(&k);
        }
    }
    yaml.insert(graph, with_own(&yaml_globs, graph_kept));
    yaml.insert(config, with_own(&[format!("**/{FILE}")], config_kept));
    out.insert("yaml.schemas", Value::Object(yaml));

    let catalog = format!("{schemas}/catalog.schema.json");
    let mut json: Vec<Value> = Vec::new();
    let mut catalog_kept = Vec::new();
    // the place of the catalogs' entry: the first there was, else the end
    let mut place = None;
    if let Some(Value::Array(entries)) = out.get("json.schemas") {
        for e in entries {
            if e.get_str("url").is_some_and(|u| is_delurio_schema(u) && u.ends_with("/catalog.schema.json")) {
                place.get_or_insert(json.len());
                catalog_kept.extend(patterns(e.as_object().and_then(|o| o.get("fileMatch"))));
            } else if !e.get_str("url").is_some_and(is_delurio_schema) {
                json.push(e.clone());
            }
        }
    }
    let mut entry = Object::new();
    entry.insert("fileMatch", with_own(&catalog_globs, catalog_kept));
    entry.insert("url", Value::String(catalog));
    json.insert(place.unwrap_or(json.len()), Value::Object(entry));
    out.insert("json.schemas", Value::Array(json));
    out
}

/// the folders as patterns from the working directory, `graphs`, `apps/engine/test`; or the folder that cannot be one:
/// the working directory itself, or one outside it, would hold every YAML file there to delurio's schema, away from
/// the schemas SchemaStore gives the rest (a workflow, a compose file)
fn folder_globs(root: &str, folders: &[String]) -> Result<Vec<String>, String> {
    folders
        .iter()
        .map(|f| {
            let rel = normalize(&relative(root, &resolve(&[root, f]))).trim_end_matches('/').to_string();
            if rel.is_empty() || rel == "." || rel == ".." || rel.starts_with("../") { Err(f.clone()) } else { Ok(rel) }
        })
        .collect()
}

/// the baseline a new file names: none where delurio.baseline.sarif is beside it (read without a key), else the one
/// SARIF file named for a baseline in the folder or a graphs folder (`graphs/delurio-baseline.sarif`)
fn baseline_in(root: &str, folders: &[String]) -> Option<String> {
    if std::path::Path::new(&join2(root, DEFAULT_BASELINE)).is_file() {
        return None;
    }
    let mut found: Vec<String> = Vec::new();
    for folder in std::iter::once(".".to_string()).chain(folders.iter().cloned()) {
        let Ok(entries) = std::fs::read_dir(join2(root, &folder)) else { continue };
        let mut names: Vec<String> = entries.flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect();
        names.sort();
        for name in names {
            if name.ends_with(".sarif") && name.contains("baseline") {
                found.push(normalize(&join2(&folder, &name)));
            }
        }
    }
    if found.len() == 1 { found.pop() } else { None }
}

/// The project's file `init` writes: this release, the folders, `check.strict`, and the baseline it found.
pub fn new_file(folders: &[String], baseline: Option<&str>) -> String {
    let mut out = String::from(
        "# The release of delurio this repository's graphs are held to, and how they are checked (SPEC.md §14).\n# Every delurio runs this release; move it here, and only here.\n",
    );
    out.push_str(&format!("delurio: {VERSION}\n"));
    out.push_str(&format!("graphs: [{}]\n", folders.join(", ")));
    out.push_str("check:\n  strict: true\n");
    if let Some(b) = baseline {
        out.push_str(&format!("  baseline: {b}\n"));
    }
    out
}

/// `delurio init <args>`: the exit code. 0 written or already so; 1 a folder that cannot be one, a file that pins
/// another release run here with --no-switch, or settings that are not plain JSON (the keys to put in them are
/// printed). Run by the release the file pins (the command line switches to it first).
pub fn init_main(args: &[String], no_switch: bool) -> i32 {
    if let Some(unknown) = args.iter().find(|a| a.starts_with("--")) {
        eprintln!("unknown option {unknown}\nusage:\n{INIT_USAGE}");
        return 1;
    }
    let root = cwd();
    let read = match config::find(&root).as_deref().map(config::read) {
        Some(Ok(c)) => Some(c),
        Some(Err(e)) => {
            eprintln!("{}", e.line("."));
            return 1;
        }
        None => None,
    };
    if let Some(c) = &read
        && c.version != VERSION
    {
        let mode = if no_switch { "--no-switch runs" } else { "runs" };
        eprintln!(
            "{} pins {}, and init {mode} {VERSION}: it would write {VERSION}'s schemas for graphs held to {}'s. Run delurio init without --no-switch, or move the pin.",
            c.pin_place("."),
            c.version,
            c.version
        );
        return 1;
    }
    // the folders: those given, else the file's, else graphs
    let folders: Vec<String> = if !args.is_empty() {
        args.to_vec()
    } else if let Some(c) = &read {
        c.graph_folders().iter().map(|g| relative(&root, g)).collect()
    } else {
        vec![DEFAULT_GRAPHS.to_string()]
    };
    let globs = match folder_globs(&root, &folders) {
        Ok(globs) => globs,
        Err(f) => {
            eprintln!(
                "{f} is not a folder of graphs inside the working directory: init would hold every YAML file there to delurio's schemas, and take SchemaStore's from the others (a workflow, a compose file). Name the folders the graphs are in.\nusage:\n{INIT_USAGE}"
            );
            return 1;
        }
    };

    let mut said: Vec<String> = Vec::new();
    // the project's file: written where there is none; a pin that is written is never moved
    let dir = match &read {
        Some(c) => {
            said.push(format!("{} pins delurio {VERSION}; it is kept as it is", c.pin_place(".")));
            c.dir.clone()
        }
        None => {
            let baseline = baseline_in(&root, &globs);
            let file = join2(&root, FILE);
            if let Err(e) = std::fs::write(&file, new_file(&globs, baseline.as_deref())) {
                eprintln!("cannot write {file}: {e}");
                return 1;
            }
            said.push(format!(
                "wrote {FILE}: delurio {VERSION}, graphs [{}], check.strict{}; every delurio runs {VERSION} here now, and it is moved there alone",
                globs.join(", "),
                baseline.map(|b| format!(", check.baseline {b}")).unwrap_or_default()
            ));
            root.clone()
        }
    };
    if let Err(why) = write_schemas(&dir) {
        eprintln!("{why}");
        return 1;
    }
    let own = normalize(&relative(&root, &join2(&dir, OWN_FOLDER)));
    said.push(format!(
        "wrote {own}/schemas: the schemas of delurio {VERSION}, kept the pinned release's by every command"
    ));
    let gitignore = join2(&dir, ".gitignore");
    if let Some(text) = ignored(std::fs::read_to_string(&gitignore).ok().as_deref()) {
        if let Err(e) = std::fs::write(&gitignore, text) {
            eprintln!("cannot write {gitignore}: {e}");
            return 1;
        }
        said.push(format!("added .delurio/ to {}", normalize(&relative(&root, &gitignore))));
    }

    let schemas = format!("./{own}/schemas");
    let vscode = join2(&root, ".vscode");
    let path = join2(&vscode, "settings.json");
    let before = match std::fs::read_to_string(&path) {
        Err(_) => None,
        Ok(text) => match json_parse(&text) {
            Ok(Value::Object(o)) => Some(o),
            _ => {
                for s in &said {
                    println!("{s}");
                }
                let block = stringify_pretty(&Value::Object(settings(None, &schemas, &globs)), 2);
                eprintln!(
                    ".vscode/settings.json is not plain JSON (comments or a trailing comma, which VS Code takes), and init does not rewrite what it cannot read whole. Put these keys in it, in place of any other delurio schema, whose patterns move to them:\n{block}"
                );
                return 1;
            }
        },
    };
    let after = settings(before.as_ref(), &schemas, &globs);
    if before.as_ref() == Some(&after) {
        said.push(".vscode/settings.json already points the editor at them".to_string());
    } else {
        if let Err(e) = std::fs::create_dir_all(&vscode)
            .and_then(|()| std::fs::write(&path, stringify_pretty(&Value::Object(after), 2) + "\n"))
        {
            eprintln!("cannot write {path}: {e}");
            return 1;
        }
        said.push(format!(
            "wrote .vscode/settings.json: VS Code holds {} and every binding to them, graph.schema.json choosing each file's by its kind, and {FILE} to config.schema.json; the patterns delurio's schemas had there are kept, and the settings name no version",
            globs.iter().map(|g| format!("{g}/**/*.yaml")).collect::<Vec<_>>().join(", ")
        ));
    }
    for s in &said {
        println!("{s}");
    }
    0
}

#[cfg(test)]
mod tests {
    use super::*;

    fn obj(text: &str) -> Object {
        match json_parse(text).unwrap() {
            Value::Object(o) => o,
            _ => panic!("not an object"),
        }
    }

    const SCHEMAS: &str = "./.delurio/schemas";

    #[test]
    fn written_from_nothing() {
        let s = settings(None, SCHEMAS, &["graphs".into()]);
        assert_eq!(
            stringify_pretty(&Value::Object(s), 2),
            r#"{
  "yaml.schemas": {
    "./.delurio/schemas/graph.schema.json": [
      "graphs/**/*.yaml",
      "**/binding.yaml",
      "**/binding.*.yaml",
      "**/*.binding.yaml"
    ],
    "./.delurio/schemas/config.schema.json": [
      "**/delurio.yaml"
    ]
  },
  "json.schemas": [
    {
      "fileMatch": [
        "graphs/**/catalog/*.json"
      ],
      "url": "./.delurio/schemas/catalog.schema.json"
    }
  ]
}"#
        );
    }

    #[test]
    fn other_settings_are_kept_and_delurio_s_point_at_the_folder() {
        let before = obj(r#"{
              "editor.formatOnSave": true,
              "yaml.schemas": {
                "https://unpkg.com/@delurio/cli@0.14.0/schemas/flow.schema.json": "graphs/**/flow.yaml",
                "./node_modules/@delurio/cli/schemas/graph.schema.json": "graphs/**/*.yaml",
                "https://json.schemastore.org/github-workflow.json": ".github/workflows/*.yml"
              },
              "json.schemas": [
                { "fileMatch": ["graphs/**/catalog/*.json"], "url": "https://unpkg.com/@delurio/cli@0.14.0/schemas/catalog.schema.json" },
                { "fileMatch": ["tsconfig.*.json"], "url": "https://json.schemastore.org/tsconfig.json" }
              ]
            }"#);
        let after = settings(Some(&before), SCHEMAS, &["graphs".into(), "apps/engine/test".into()]);
        assert_eq!(after.get("editor.formatOnSave"), Some(&Value::Bool(true)));
        let yaml = after.get("yaml.schemas").unwrap().as_object().unwrap();
        assert_eq!(
            yaml.keys().cloned().collect::<Vec<_>>(),
            [
                "https://json.schemastore.org/github-workflow.json",
                "./.delurio/schemas/graph.schema.json",
                "./.delurio/schemas/config.schema.json"
            ]
        );
        // the patterns of both releases' entries, after those that were missing
        assert_eq!(
            patterns(yaml.get("./.delurio/schemas/graph.schema.json")),
            [
                "apps/engine/test/**/*.yaml",
                "**/binding.yaml",
                "**/binding.*.yaml",
                "**/*.binding.yaml",
                "graphs/**/flow.yaml",
                "graphs/**/*.yaml"
            ]
        );
        let json = after.get("json.schemas").unwrap().as_array().unwrap();
        assert_eq!(json.len(), 2);
        assert_eq!(json[0].get_str("url"), Some("./.delurio/schemas/catalog.schema.json"));
        assert_eq!(json[1].get_str("url"), Some("https://json.schemastore.org/tsconfig.json"));
        // a second run changes nothing
        assert_eq!(settings(Some(&after), SCHEMAS, &["graphs".into(), "apps/engine/test".into()]), after);
    }

    #[test]
    fn the_repository_s_own_patterns_are_kept() {
        // a repository whose graphs are in more folders than graphs/: nothing is missing, so nothing changes
        let wide = obj(r#"{
              "yaml.schemas": {
                "./.delurio/schemas/graph.schema.json": [
                  "graphs/**/*.yaml", "**/flow.yaml", "**/binding.yaml", "**/binding.*.yaml", "**/*.binding.yaml",
                  "apps/engine/test/dev/**/*.yaml"
                ],
                "./.delurio/schemas/config.schema.json": ["**/delurio.yaml"],
                "https://json.schemastore.org/github-workflow.json": ".github/workflows/*.yml"
              },
              "json.schemas": [
                { "fileMatch": ["**/catalog/*.json"], "url": "./.delurio/schemas/catalog.schema.json" },
                { "fileMatch": ["tsconfig.*.json"], "url": "https://json.schemastore.org/tsconfig.json" }
              ]
            }"#);
        assert_eq!(settings(Some(&wide), SCHEMAS, &["graphs".into()]), wide);
        // one that is missing is added, before an exclusion; a pattern alone is a list of one
        let before = obj(r#"{
              "yaml.schemas": {
                "./.delurio/schemas/graph.schema.json": ["demo/**/*.yaml", "!graphs/old/**"],
                "./.delurio/schemas/config.schema.json": "conf/delurio.yaml"
              }
            }"#);
        let after = settings(Some(&before), SCHEMAS, &["graphs".into()]);
        let yaml = after.get("yaml.schemas").unwrap().as_object().unwrap();
        assert_eq!(
            patterns(yaml.get("./.delurio/schemas/graph.schema.json")),
            [
                "graphs/**/*.yaml",
                "**/binding.yaml",
                "**/binding.*.yaml",
                "**/*.binding.yaml",
                "demo/**/*.yaml",
                "!graphs/old/**"
            ]
        );
        assert_eq!(
            patterns(yaml.get("./.delurio/schemas/config.schema.json")),
            ["**/delurio.yaml", "conf/delurio.yaml"]
        );
        assert_eq!(settings(Some(&after), SCHEMAS, &["graphs".into()]), after);
    }

    #[test]
    fn folders_from_the_working_directory() {
        let root = "/repo";
        let args = [String::from("graphs/"), String::from("./apps/engine/test")];
        assert_eq!(folder_globs(root, &args).unwrap(), ["graphs", "apps/engine/test"]);
        for whole in [".", "./", "..", "../other/graphs", "/elsewhere"] {
            assert_eq!(folder_globs(root, &[whole.to_string()]), Err(whole.to_string()), "{whole}");
        }
    }

    #[test]
    fn gitignore_gains_the_folder_once() {
        assert_eq!(
            ignored(None).unwrap(),
            "# delurio: the pinned release's schemas, for the editor (delurio init)\n.delurio/\n"
        );
        assert!(ignored(Some("node_modules/\n.delurio\n")).is_none());
        assert!(ignored(Some("/.delurio/")).is_none());
        assert!(ignored(Some("dist")).unwrap().starts_with("dist\n# delurio"));
    }

    #[test]
    fn the_file_init_writes_reads_back() {
        let text = new_file(&["graphs".into(), "apps/web/test".into()], Some("graphs/delurio-baseline.sarif"));
        let dir = std::env::temp_dir().join(format!("delurio-init-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("delurio.yaml");
        std::fs::write(&file, &text).unwrap();
        let c = config::read(&file.to_string_lossy()).unwrap();
        assert_eq!(c.version, VERSION);
        assert_eq!(c.version_at.line, 3);
        assert_eq!(c.graphs, Some(vec!["graphs".into(), "apps/web/test".into()]));
        assert_eq!((c.strict, c.baseline.as_deref()), (Some(true), Some("graphs/delurio-baseline.sarif")));
        assert!(c.problems.is_empty(), "{:?}", c.problems);
    }

    #[test]
    fn schemas_are_kept_the_release_s_once_the_folder_exists() {
        let dir =
            std::env::temp_dir().join(format!("delurio-keep-{}", std::process::id())).to_string_lossy().into_owned();
        std::fs::create_dir_all(&dir).unwrap();
        // no .delurio: nothing is written
        keep_schemas(&dir).unwrap();
        assert!(!std::path::Path::new(&join2(&dir, ".delurio")).exists());
        // an older release's: rewritten, with the mark
        std::fs::create_dir_all(join2(&dir, ".delurio/schemas")).unwrap();
        std::fs::write(join2(&dir, ".delurio/schemas/.release"), "0.1.0\n").unwrap();
        keep_schemas(&dir).unwrap();
        assert_eq!(std::fs::read_to_string(join2(&dir, ".delurio/schemas/.release")).unwrap().trim(), VERSION);
        for (name, text) in EDITOR_SCHEMAS {
            assert_eq!(std::fs::read_to_string(join2(&dir, &format!(".delurio/schemas/{name}"))).unwrap(), text);
        }
    }
}
