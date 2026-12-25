//! A generated file's YAML, the same bytes for the same value: maps in blocks down to the fields, each field a line of
//! its own where it fits, so that a change of the code reads as a change of a line.

use delurio_core::js::{Object, Value, number_to_string, quote_string};

/// how wide a map or a list written on one line may make it
const WIDTH: usize = 140;
/// how deep the file's maps are always blocks: the file, `entities`, an entity, its `fields`
const BLOCKS: usize = 4;

/// whether a text is written with no quotes: it starts as a name does and holds nothing YAML reads as more than text,
/// in a map on one line too
fn plain(text: &str) -> bool {
    let inside = |c: char| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.' | '/' | ' ' | '(' | ')' | '$');
    let word = |w: &&str| w.eq_ignore_ascii_case(text);
    text.starts_with(|c: char| c.is_ascii_alphabetic() || matches!(c, '_' | '$'))
        && text.chars().all(inside)
        && !text.ends_with(' ')
        && !["true", "false", "null", "yes", "no", "on", "off", "y", "n"].iter().any(word)
}

fn text(s: &str) -> String {
    if plain(s) { s.to_string() } else { quote_string(s) }
}

fn on_one_line(v: &Value) -> String {
    match v {
        Value::Object(o) if o.is_empty() => "{}".to_string(),
        Value::Object(o) => {
            let entries: Vec<String> = o.iter().map(|(k, x)| format!("{}: {}", text(k), on_one_line(x))).collect();
            format!("{{ {} }}", entries.join(", "))
        }
        Value::Array(a) => format!("[{}]", a.iter().map(on_one_line).collect::<Vec<_>>().join(", ")),
        Value::String(s) => text(s),
        Value::Number(n) => number_to_string(*n),
        Value::Bool(b) => b.to_string(),
        _ => "null".to_string(),
    }
}

/// `v` after what is already on its line (`used` characters of it): on that line, or in a block under it
fn put(out: &mut String, v: &Value, indent: usize, used: usize, blocks: usize) {
    let line = on_one_line(v);
    let block = match v {
        Value::Object(o) => !o.is_empty() && (blocks > 0 || used + line.chars().count() > WIDTH),
        Value::Array(a) => !a.is_empty() && used + line.chars().count() > WIDTH,
        _ => false,
    };
    if !block {
        out.push(' ');
        out.push_str(&line);
        out.push('\n');
        return;
    }
    out.push('\n');
    match v {
        Value::Object(o) => entries(out, o, indent, blocks.saturating_sub(1)),
        Value::Array(a) => {
            for x in a {
                let mut item = String::new();
                put(&mut item, x, indent + 2, indent + 2, 0);
                // a block's first line stands beside the dash
                let item = item.trim_start();
                out.push_str(&format!("{}- {item}", " ".repeat(indent)));
            }
        }
        _ => {}
    }
}

fn entries(out: &mut String, o: &Object, indent: usize, blocks: usize) {
    for (k, x) in o.iter() {
        let key = format!("{}{}:", " ".repeat(indent), text(k));
        out.push_str(&key);
        put(out, x, indent + 2, key.chars().count() + 1, blocks);
    }
}

/// the file: its header and the value as YAML
pub fn document(header: &str, doc: &Object) -> String {
    let mut out = format!("{header}\n");
    entries(&mut out, doc, 0, BLOCKS - 1);
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use delurio_core::js::json_parse;
    use delurio_core::yaml::read_yaml;

    #[test]
    fn what_is_written_is_read_back_the_same() {
        let long = "x".repeat(150);
        let json = format!(
            r##"{{"a":{{"b":{{"fields":{{"id":{{"type":["string","null"],"default":null}},"on":{{"enum":["true","1","", " x","a: b","a #b","-","é","{long}"]}},"n":{{"minimum":-1.5,"multipleOf":0.1,"maximum":315360000,"e":[],"o":{{}}}}}},"sql":"a ~ '^[0-9]+$' AND \"b\" <> '\\n'"}}}},"list":[{{"x":"{long}","y":[1,2]}},"no",["{long}",["{long}"]]]}}"##
        );
        let value = json_parse(&json).unwrap();
        let Value::Object(o) = &value else { panic!("a map") };
        let yaml = document("# header", o);
        assert_eq!(read_yaml(&yaml).unwrap(), value, "{yaml}");
        assert!(yaml.contains("\n      id: { type: [string, \"null\"], default: null }\n"), "{yaml}");
    }
}
