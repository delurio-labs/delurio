//! `domain.extract.yaml`: the modules a domain is read from, and the names and types they are given.

use delurio_core::config::shown;
use delurio_core::js::{Object, Value};
use delurio_core::nodepath::join2;
use delurio_core::schemas::validate_file;
use delurio_core::yaml::read_yaml;
use regex::Regex;

/// the names a configuration gives in place of the rules', as it writes them
#[derive(Debug, Default)]
pub struct Renames(Vec<(String, String)>);

impl Renames {
    pub fn get(&self, key: &str) -> Option<&str> {
        self.0.iter().find(|(k, _)| k == key).map(|(_, v)| v.as_str())
    }
    pub fn keys(&self) -> impl Iterator<Item = &str> {
        self.0.iter().map(|(k, _)| k.as_str())
    }
}

#[derive(Debug)]
pub struct Drizzle {
    pub modules: Vec<String>,
    pub casing: Option<String>,
    pub strip: Vec<String>,
    pub singular: bool,
    pub names: Renames,
    pub refs: Renames,
    pub except: Vec<String>,
    pub types: Object,
}

#[derive(Debug)]
pub struct Zod {
    pub modules: Vec<String>,
    pub names: Renames,
    pub except: Vec<String>,
}

#[derive(Debug)]
pub struct Config {
    pub id: String,
    pub drizzle: Option<Drizzle>,
    pub zod: Option<Zod>,
}

fn strings(v: &Value, key: &str) -> Vec<String> {
    v.get_array(key).into_iter().flatten().filter_map(Value::as_str).map(str::to_string).collect()
}

fn renames(v: &Value, key: &str) -> Renames {
    let given = v.get_object(key).into_iter().flat_map(Object::iter);
    Renames(given.filter_map(|(k, x)| Some((k.clone(), x.as_str()?.to_string()))).collect())
}

impl Config {
    /// The file, held to its schema; the error is its GNU error lines.
    pub fn read(file: &str) -> Result<Config, Vec<String>> {
        let name = shown(".", file);
        let wrong = validate_file(file);
        if !wrong.is_empty() {
            let line = |f: &delurio_core::schemas::SchemaFinding| {
                format!("{name}:{}:{}: error: {} [schema]", f.line, f.column, f.message)
            };
            return Err(wrong.iter().map(line).collect());
        }
        let text = std::fs::read_to_string(file).map_err(|e| vec![format!("{name}: cannot be read: {e}")])?;
        let v = read_yaml(&text).map_err(|e| vec![format!("{name}: {e}")])?;
        // a file of another format is not held to this one's schema (validate_file), and is none of extract's
        let Some(id) = v.get_str("id").filter(|_| v.get_str("schema") == Some(delurio_core::schemas::FORMAT)) else {
            return Err(vec![format!("{name}: is not a file of {}", delurio_core::schemas::FORMAT)]);
        };
        Ok(Config {
            id: id.to_string(),
            drizzle: v.get("drizzle").map(|d| Drizzle {
                modules: strings(d, "modules"),
                casing: d.get_str("casing").map(str::to_string),
                strip: strings(d, "strip"),
                singular: d.get("singular").and_then(Value::as_bool).unwrap_or(true),
                names: renames(d, "names"),
                refs: renames(d, "refs"),
                except: strings(d, "except"),
                types: d.get_object("types").cloned().unwrap_or_default(),
            }),
            zod: v.get("zod").map(|z| Zod {
                modules: strings(z, "modules"),
                names: renames(z, "names"),
                except: strings(z, "except"),
            }),
        })
    }
}

/// a pattern of `modules` as a regular expression over a path from the root: `**/` any folders, `*` any part of a name
fn pattern(glob: &str) -> Result<Regex, String> {
    let mut re = String::from("^");
    let mut rest = glob;
    while let Some(c) = rest.chars().next() {
        if let Some(after) = rest.strip_prefix("**/") {
            re.push_str("(?:[^/]+/)*");
            rest = after;
        } else if c == '*' {
            re.push_str("[^/]*");
            rest = rest.trim_start_matches('*');
        } else {
            re.push_str(&regex::escape(&c.to_string()));
            rest = &rest[c.len_utf8()..];
        }
    }
    re.push('$');
    Regex::new(&re).map_err(|e| format!("{glob}: {e}"))
}

/// a file a pattern does not mean, though it matches: a test or a declaration
fn left_out(path: &str) -> bool {
    let name = path.rsplit('/').next().unwrap_or(path);
    name.contains(".test.")
        || name.contains(".spec.")
        || [".d.ts", ".d.mts", ".d.cts"].iter().any(|e| name.ends_with(e))
}

fn walk(root: &str, dir: &str, re: &Regex, out: &mut Vec<String>) {
    let Ok(entries) = std::fs::read_dir(join2(root, dir)) else { return };
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        let path = if dir.is_empty() { name.clone() } else { format!("{dir}/{name}") };
        if entry.file_type().is_ok_and(|kind| kind.is_dir()) {
            if name != "node_modules" && !name.starts_with('.') {
                walk(root, &path, re, out);
            }
        } else if re.is_match(&path) && !left_out(&path) {
            out.push(path);
        }
    }
}

/// The files `modules` names, from the root, each once: a pattern's in the order of their names, which no file system
/// changes. A path or a pattern that finds nothing is an error, as a module that moved would else leave its tables out
/// without a word.
pub fn modules(root: &str, given: &[String]) -> Result<Vec<String>, String> {
    let mut out: Vec<String> = Vec::new();
    for glob in given {
        let glob = glob.strip_prefix("./").unwrap_or(glob);
        let mut found = Vec::new();
        if glob.contains('*') {
            let folder = glob[..glob.find('*').unwrap_or(0)].rsplit_once('/').map_or("", |(dir, _)| dir);
            walk(root, folder, &pattern(glob)?, &mut found);
            found.sort();
        } else if std::path::Path::new(&join2(root, glob)).is_file() {
            found.push(glob.to_string());
        }
        if found.is_empty() {
            return Err(format!("modules: {glob} finds no file in {}", shown(".", root)));
        }
        for file in found {
            if !out.contains(&file) {
                out.push(file);
            }
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_a_pattern_finds() {
        let matches = |glob: &str, path: &str| pattern(glob).unwrap().is_match(path);
        assert!(matches("src/db/*.ts", "src/db/users.ts"));
        assert!(!matches("src/db/*.ts", "src/db/deep/users.ts"));
        assert!(!matches("src/db/*.ts", "src/db/users.tsx"));
        assert!(matches("src/**/schema*.ts", "src/schema.ts"));
        assert!(matches("src/**/schema*.ts", "src/a/b/schema-billing.ts"));
        assert!(!matches("src/**/schema*.ts", "lib/src/schema.ts"));
        assert!(left_out("src/db/users.test.ts") && left_out("src/db/env.d.ts") && !left_out("src/db/users.ts"));
    }

    #[cfg(unix)]
    #[test]
    fn a_pattern_goes_into_no_folder_that_a_link_leads_to() {
        let root = std::env::temp_dir().join(format!("delurio-extract-links-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("src/db")).unwrap();
        std::fs::write(root.join("src/db/users.ts"), "").unwrap();
        // two that lead back up: a walk through them would not end
        for name in ["a", "b"] {
            std::os::unix::fs::symlink(root.join("src"), root.join("src/db").join(name)).unwrap();
        }
        let found = modules(&root.to_string_lossy(), &["src/**/*.ts".to_string()]);
        assert_eq!(found, Ok(vec!["src/db/users.ts".to_string()]));
        std::fs::remove_dir_all(&root).unwrap();
    }
}
