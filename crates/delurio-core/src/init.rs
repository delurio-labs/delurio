//! `delurio init`: points the editor at the schemas of the release the repository pins (pin.rs), in VS Code's
//! `.vscode/settings.json`. The settings name no version: they read `schemas/` from the package the pin installs in
//! node_modules, so the editor holds a graph to the rules `check` holds it to, and moves when the pin moves. Told
//! nothing, VS Code's YAML extension takes a schema from SchemaStore by a file's name, and holds every flow.yaml to
//! Estuary Flow's catalog (README.md, Write a graph in an editor).

use crate::check::VERSION;
use crate::js::{Object, Value, json_parse, stringify_pretty};
use crate::nodepath::{cwd, join2, normalize, relative};
use crate::pin::{CLI_PACKAGE, Pin, find_pin, mismatch, numbers};

pub const INIT_USAGE: &str = "  delurio init [<graphs folder>...]
    points VS Code at the schemas of the @delurio/cli the repository pins in package.json, in .vscode/settings.json
    of the working directory (its other settings kept): every YAML file under the folders (default: graphs) and every
    binding, by its kind; every catalog under them. The settings name no version, and follow the pin";

/// the first release with schemas/graph.schema.json
const GRAPH_SCHEMA_SINCE: (u64, u64, u64) = (0, 26, 1);

/// whether a schema's address is one of @delurio/cli's, from unpkg or from node_modules: the entries `init` replaces
fn is_delurio_schema(url: &str) -> bool {
    url.contains(CLI_PACKAGE) && url.contains("/schemas/") && url.ends_with(".schema.json")
}

fn strings(xs: &[String]) -> Value {
    Value::Array(xs.iter().map(|x| Value::String(x.clone())).collect())
}

/// The settings `init` writes for the folders, with the pinned package's schemas at `schemas` (a path from the
/// working directory, `./node_modules/@delurio/cli/schemas`), over the settings there were (None: no file).
pub fn settings(before: Option<&Object>, schemas: &str, folders: &[String]) -> Object {
    let mut out = before.cloned().unwrap_or_default();
    let mut yaml_globs: Vec<String> = folders.iter().map(|f| format!("{f}/**/*.yaml")).collect();
    yaml_globs.extend(["**/binding.yaml", "**/binding.*.yaml", "**/*.binding.yaml"].map(String::from));
    let catalog_globs: Vec<String> = folders.iter().map(|f| format!("{f}/**/catalog/*.json")).collect();

    let mut yaml = match out.get("yaml.schemas") {
        Some(Value::Object(o)) => o.clone(),
        _ => Object::new(),
    };
    let stale: Vec<String> = yaml.keys().filter(|k| is_delurio_schema(k)).cloned().collect();
    for k in stale {
        yaml.remove(&k);
    }
    yaml.insert(format!("{schemas}/graph.schema.json"), strings(&yaml_globs));
    out.insert("yaml.schemas", Value::Object(yaml));

    let mut json: Vec<Value> = match out.get("json.schemas") {
        Some(Value::Array(a)) => {
            a.iter().filter(|e| !e.get_str("url").is_some_and(is_delurio_schema)).cloned().collect()
        }
        _ => Vec::new(),
    };
    let mut catalog = Object::new();
    catalog.insert("fileMatch", strings(&catalog_globs));
    catalog.insert("url", Value::String(format!("{schemas}/catalog.schema.json")));
    json.push(Value::Object(catalog));
    out.insert("json.schemas", Value::Array(json));
    out
}

/// the folders as patterns from the working directory, `graphs`, `apps/engine/test`; or the folder that cannot be one:
/// the working directory itself, or one outside it, would hold every YAML file there to delurio's schema, away from
/// the schemas SchemaStore gives the rest (a workflow, a compose file)
fn folder_globs(root: &str, args: &[&String]) -> Result<Vec<String>, String> {
    let folders: Vec<String> =
        if args.is_empty() { vec!["graphs".into()] } else { args.iter().map(|a| a.to_string()).collect() };
    folders
        .iter()
        .map(|f| {
            let rel =
                normalize(&relative(root, &crate::nodepath::resolve(&[root, f]))).trim_end_matches('/').to_string();
            if rel.is_empty() || rel == "." || rel == ".." || rel.starts_with("../") { Err(f.clone()) } else { Ok(rel) }
        })
        .collect()
}

/// `delurio init <args>`: the exit code. 0 written or already so, 1 no exact pin, a pin older than graph.schema.json,
/// or settings that are not plain JSON (the settings to put in them are printed).
pub fn init_main(args: &[String]) -> i32 {
    if let Some(unknown) = args.iter().find(|a| a.starts_with("--")) {
        eprintln!("unknown option {unknown}\nusage:\n{INIT_USAGE}");
        return 1;
    }
    let root = cwd();
    let pin_line = format!(
        "npm install --save-dev --save-exact {CLI_PACKAGE}@{VERSION} (pnpm add -D -E, or a pnpm catalog entry)"
    );
    let Some(pin) = find_pin(&root) else {
        eprintln!(
            "No package.json here or above names {CLI_PACKAGE}, so the editor has no release to read the schemas from. The repository keeps the version in one place, its package.json: {pin_line}, then run delurio init again."
        );
        return 1;
    };
    let Pin { package_dir, file, spec, version } = pin;
    let file = relative(&root, &file);
    let Some(version) = version else {
        eprintln!(
            "{file} gives {CLI_PACKAGE} {spec}, not one version: pin it exactly, {pin_line}, then run delurio init again."
        );
        return 1;
    };
    if numbers(&version).is_some_and(|n| n < GRAPH_SCHEMA_SINCE) {
        eprintln!(
            "{file} pins {CLI_PACKAGE} {version}, which has no schemas/graph.schema.json (0.26.1 and later): move the pin, {pin_line}, then run delurio init again."
        );
        return 1;
    }
    if let Some(note) = mismatch(&root, VERSION) {
        eprintln!("{note}");
    }
    let from_root = relative(&root, &package_dir);
    let schemas = if from_root.is_empty() {
        "./node_modules/@delurio/cli/schemas".to_string()
    } else {
        format!("./{}/node_modules/@delurio/cli/schemas", normalize(&from_root))
    };
    let folders: Vec<&String> = args.iter().collect();
    let globs = match folder_globs(&root, &folders) {
        Ok(globs) => globs,
        Err(f) => {
            eprintln!(
                "{f} is not a folder of graphs inside the working directory: init would hold every YAML file there to delurio's schemas, and take SchemaStore's from the others (a workflow, a compose file). Name the folders the graphs are in.\nusage:\n{INIT_USAGE}"
            );
            return 1;
        }
    };

    let dir = join2(&root, ".vscode");
    let path = join2(&dir, "settings.json");
    let before = match std::fs::read_to_string(&path) {
        Err(_) => None,
        Ok(text) => match json_parse(&text) {
            Ok(Value::Object(o)) => Some(o),
            _ => {
                let block = stringify_pretty(&Value::Object(settings(None, &schemas, &globs)), 2);
                eprintln!(
                    ".vscode/settings.json is not plain JSON (comments or a trailing comma, which VS Code takes), and init does not rewrite what it cannot read whole. Put these keys in it, in place of any other {CLI_PACKAGE} schema:\n{block}"
                );
                return 1;
            }
        },
    };
    let after = settings(before.as_ref(), &schemas, &globs);
    let installed = std::path::Path::new(&join2(&root, &format!("{schemas}/graph.schema.json"))).is_file();
    let said_installed = if installed {
        String::new()
    } else {
        format!(" {schemas} is not there yet: the editor reads it once the package manager installs the pin.")
    };
    if before.as_ref() == Some(&after) {
        println!(
            ".vscode/settings.json already points the editor at the schemas of {CLI_PACKAGE} {version}, as {file} pins it.{said_installed}"
        );
        return 0;
    }
    if let Err(e) = std::fs::create_dir_all(&dir)
        .and_then(|()| std::fs::write(&path, stringify_pretty(&Value::Object(after), 2) + "\n"))
    {
        eprintln!("cannot write {path}: {e}");
        return 1;
    }
    println!(
        "wrote .vscode/settings.json: VS Code holds {} and every binding to the schemas of {CLI_PACKAGE} {version}, as {file} pins it, read from {schemas}; graph.schema.json chooses each file's by its kind. When the pin moves, the editor moves with it.{said_installed}",
        globs.iter().map(|g| format!("{g}/**/*.yaml")).collect::<Vec<_>>().join(", ")
    );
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

    const SCHEMAS: &str = "./node_modules/@delurio/cli/schemas";

    #[test]
    fn written_from_nothing() {
        let s = settings(None, SCHEMAS, &["graphs".into()]);
        assert_eq!(
            stringify_pretty(&Value::Object(s), 2),
            r#"{
  "yaml.schemas": {
    "./node_modules/@delurio/cli/schemas/graph.schema.json": [
      "graphs/**/*.yaml",
      "**/binding.yaml",
      "**/binding.*.yaml",
      "**/*.binding.yaml"
    ]
  },
  "json.schemas": [
    {
      "fileMatch": [
        "graphs/**/catalog/*.json"
      ],
      "url": "./node_modules/@delurio/cli/schemas/catalog.schema.json"
    }
  ]
}"#
        );
    }

    #[test]
    fn other_settings_are_kept_and_delurio_s_replaced() {
        let before = obj(r#"{
              "editor.formatOnSave": true,
              "yaml.schemas": {
                "https://unpkg.com/@delurio/cli@0.14.0/schemas/flow.schema.json": "graphs/**/flow.yaml",
                "./node_modules/@delurio/cli/schemas/ui.schema.json": "graphs/**/ui.yaml",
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
                "./node_modules/@delurio/cli/schemas/graph.schema.json"
            ]
        );
        assert_eq!(
            yaml.get("./node_modules/@delurio/cli/schemas/graph.schema.json").unwrap().as_array().unwrap()[..2],
            [Value::String("graphs/**/*.yaml".into()), Value::String("apps/engine/test/**/*.yaml".into())]
        );
        let json = after.get("json.schemas").unwrap().as_array().unwrap();
        assert_eq!(json.len(), 2);
        assert_eq!(json[0].get_str("url"), Some("https://json.schemastore.org/tsconfig.json"));
        assert_eq!(json[1].get_str("url"), Some("./node_modules/@delurio/cli/schemas/catalog.schema.json"));
        // a second run changes nothing
        assert_eq!(settings(Some(&after), SCHEMAS, &["graphs".into(), "apps/engine/test".into()]), after);
    }

    #[test]
    fn folders_from_the_working_directory() {
        let root = "/repo";
        let args = [String::from("graphs/"), String::from("./apps/engine/test")];
        assert_eq!(folder_globs(root, &args.iter().collect::<Vec<_>>()).unwrap(), ["graphs", "apps/engine/test"]);
        assert_eq!(folder_globs(root, &[]).unwrap(), ["graphs"]);
        for whole in [".", "./", "..", "../other/graphs", "/elsewhere"] {
            let arg = String::from(whole);
            assert_eq!(folder_globs(root, &[&arg]), Err(arg.clone()), "{whole}");
        }
    }
}
