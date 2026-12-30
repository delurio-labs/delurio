//! The blocks of a file of code: its functions, and what stands at its top. They are told by indentation and by how a
//! line begins, so one reading serves every language a repository holds; no language is parsed. What it cannot tell is
//! a larger block, never a wrong one.

use std::ops::RangeInclusive;
use std::sync::LazyLock;

use regex::Regex;

/// A function, a declaration at the top of a file, or a member of one that is no function (a field of a type, an entry of
/// a table), with the comments and attributes right above it; 1-based lines. A table's entries are told apart since what
/// is said of one is not said of the next.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Block {
    /// its name; a member's is that of what it is a member of
    pub name: Option<String>,
    pub lines: RangeInclusive<usize>,
    /// its line with its name; what is above it in `lines` is said of it
    pub header: usize,
    /// it only brings names in (`import`, `use`)
    pub is_import: bool,
}

fn compiled(pattern: &str) -> Regex {
    Regex::new(pattern).expect("the pattern compiles")
}

static IMPORT: LazyLock<Regex> = LazyLock::new(|| {
    compiled(
        r"^(?:import\b|from\s+\S+\s+import\b|(?:pub(?:\([^)]*\))?\s+)?use\s|#include\b|export\s+(?:type\s+)?(?:\*|\{).*)",
    )
});
/// a declaration in any language, and its name
static DECLARED: LazyLock<Regex> = LazyLock::new(|| {
    compiled(
        r"^(?:(?:export|default|pub(?:\([^)]*\))?|public|private|protected|internal|static|abstract|final|sealed|declare|async|const|unsafe|extern|override)\s+)*(?:function\*?|fn|def|func|class|interface|type|enum|struct|trait|impl(?:<[^>]*>)?|mod|macro_rules!|const|let|var|static)\s+(?:mut\s+)?([\w$]+)",
    )
});
static FUNCTION: LazyLock<Regex> = LazyLock::new(|| {
    compiled(
        r"^(?:(?:export|default|pub(?:\([^)]*\))?|async|const|unsafe|extern|static)\s+)*(?:function\*?|fn|def|func)\s+([\w$]+)",
    )
});
/// `const send = async (`, `const Row = memo(function`
static HELD: LazyLock<Regex> = LazyLock::new(|| {
    compiled(
        r"^(?:export\s+)?(?:const|let|var)\s+([\w$]+)\s*(?::[^=]+)?=\s*(?:\S.*(?:=>|\bfunction\b)|(?:async\s*)?(?:<[^>]*>)?\($|(?:use[A-Z]\w*|memo|forwardRef)\($)",
    )
});
/// a method of a class: `async send(id: string): Promise<void> {`
static METHOD: LazyLock<Regex> = LazyLock::new(|| {
    compiled(
        r"^(?:(?:public|private|protected|static|async|override|get|set|readonly)\s+)*([#\w$]+)\s*(?:<[^>]*>)?\([^=]*\)\s*(?::[^=]+)?\{$",
    )
});
static TEST: LazyLock<Regex> =
    LazyLock::new(|| compiled(r#"^(?:describe|it|test)(?:\.\w+)*(?:\([^)]*\))?\(\s*['"`]([^'"`]*)"#));

/// words that begin a line as a method's name does
const NO_METHOD: [&str; 9] = ["if", "for", "while", "switch", "catch", "return", "with", "function", "match"];

/// what a function is called, where the line begins one
fn function(line: &str) -> Option<String> {
    let name = |r: &Regex| r.captures(line)?.get(1).map(|m| m.as_str().to_string());
    name(&FUNCTION)
        .or_else(|| name(&TEST))
        .or_else(|| name(&HELD))
        .or_else(|| name(&METHOD).filter(|n| !NO_METHOD.contains(&n.as_str())))
}

/// whether the line is a comment, or an attribute or decorator, which is said of what follows it
fn is_said_of_next(line: &str) -> bool {
    let l = line.trim_start();
    ["//", "/*", "*/", "* ", "#", "@", "<!--", "{/*", "-- "].iter().any(|s| l.starts_with(s)) || l == "*"
}

/// whether the line closes or goes on with what is open, and begins nothing
fn goes_on(line: &str) -> bool {
    let l = line.trim_start();
    l.starts_with(['}', ')', ']', '>', '|', '&', '.', '?', ':']) || l == "end" || l.starts_with("else")
}

/// whether the line only opens what follows, as the object in a call's arguments does
fn opens_only(line: &str) -> bool {
    line.trim().chars().all(|c| matches!(c, '{' | '[' | '('))
}

fn indent(line: &str) -> usize {
    line.len() - line.trim_start().len()
}

/// The longest file, in lines, whose blocks are looked for: a longer one is a program's work, and to read it would hold
/// the agent up. A change of it is about the lines changed alone.
const LONGEST: usize = 10_000;

/// Every block of a text, in the order they begin; one inside another comes after it. In prose (`.md`) a block is what
/// stands under a heading.
pub fn blocks(path: &str, text: &str) -> Vec<Block> {
    let lines: Vec<&str> = text.lines().collect();
    if lines.len() > LONGEST {
        return Vec::new();
    }
    if [".md", ".mdx"].iter().any(|e| path.ends_with(e)) {
        return headed(&lines);
    }
    let mut out: Vec<Block> = Vec::new();
    // the declarations that a line is in and that are no function: the last line, how far in their members begin, and
    // the name
    let mut open: Vec<(usize, Option<usize>, Option<String>)> = Vec::new();
    for (i, line) in lines.iter().enumerate() {
        open.retain(|(last, ..)| i <= *last);
        let said = line.trim_end();
        let is_top = !line.starts_with([' ', '\t']);
        if said.is_empty() || is_said_of_next(line) || is_top && goes_on(line) {
            continue;
        }
        let own = indent(line);
        let called = function(said.trim_start());
        let mut member_of = None;
        if let Some((_, members, name)) = open.last_mut() {
            let first = *members.get_or_insert(own);
            if own == first && !goes_on(line) {
                member_of = Some(name.clone());
            }
        }
        if called.is_none() && !is_top && member_of.is_none() {
            continue;
        }
        // to the last line before one that is as far out and begins something else
        let mut last = i;
        for (j, below) in lines.iter().enumerate().skip(i + 1) {
            if below.trim().is_empty() {
                continue;
            }
            if indent(below) <= own && (!goes_on(below) || indent(below) < own) {
                break;
            }
            last = j;
        }
        let mut first = i;
        while first > 0 && is_said_of_next(lines[first - 1]) && !lines[first - 1].starts_with("#!") {
            first -= 1;
        }
        let is_function = called.is_some();
        let declared = || Some(DECLARED.captures(said)?.get(1)?.as_str().to_string());
        let name = called.or_else(|| member_of.clone().unwrap_or_else(declared));
        if is_function {
            // what is inside a function is the function's
            open.push((last, Some(usize::MAX), None));
        } else if (member_of.is_none() || opens_only(said)) && last > i {
            open.push((last, None, name.clone()));
        }
        out.push(Block { name, lines: first + 1..=last + 1, header: i + 1, is_import: IMPORT.is_match(said) });
    }
    out
}

fn headed(lines: &[&str]) -> Vec<Block> {
    let is_heading = |l: &&str| l.starts_with('#') && l.trim_start_matches('#').starts_with(' ');
    let starts: Vec<usize> = (0..lines.len()).filter(|&i| i == 0 || is_heading(&lines[i])).collect();
    let block = |(n, &i): (usize, &usize)| {
        let name = is_heading(&lines[i]).then(|| lines[i].trim_start_matches('#').trim().to_string());
        let end = starts.get(n + 1).copied().unwrap_or(lines.len());
        Block { name, lines: i + 1..=end, header: i + 1, is_import: false }
    };
    starts.iter().enumerate().map(block).collect()
}

/// the innermost block a line is in, by its place in `all`
pub fn innermost(all: &[Block], line: usize) -> Option<usize> {
    (0..all.len()).rev().find(|&i| all[i].lines.contains(&line))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(path: &str, text: &str) -> Vec<(Option<String>, RangeInclusive<usize>)> {
        blocks(path, text).into_iter().map(|b| (b.name, b.lines)).collect()
    }

    fn named(name: &str, lines: RangeInclusive<usize>) -> (Option<String>, RangeInclusive<usize>) {
        (Some(name.to_string()), lines)
    }

    #[test]
    fn functions_with_what_is_said_above_them() {
        let text = "\
import { a } from './a';

/** who may */
export async function send(
  id: string,
): Promise<void> {
  const row = async () => {
    await a(id);
  };

  if (id) {
    row();
  }
}

export const LIMIT = 3;
";
        let got = at("a.ts", text);
        assert_eq!(got, [(None, 1..=1), named("send", 3..=14), named("row", 7..=9), named("LIMIT", 16..=16)]);
        let all = blocks("a.ts", text);
        assert!(all[0].is_import && !all[1].is_import);
        assert_eq!(innermost(&all, 8), Some(2));
        assert_eq!(innermost(&all, 12), Some(1));
        assert_eq!(innermost(&all, 2), None);
    }

    #[test]
    fn a_class_has_its_methods_and_a_suite_its_tests() {
        let class = "class Mail {\n  size = 1;\n  async send(to: string): Promise<void> {\n    go(() => {\n      x();\n    });\n  }\n}\n";
        // a member that is no function is told apart, under the class's name
        assert_eq!(at("a.ts", class), [named("Mail", 1..=8), named("Mail", 2..=2), named("send", 3..=7)]);
        let suite = "describe('mail', () => {\n  it('is sent', () => {\n    x();\n  });\n});\n";
        assert_eq!(at("a.test.ts", suite), [named("mail", 1..=5), named("is sent", 2..=4)]);
    }

    #[test]
    fn a_table_has_its_entries() {
        let text = "\
const video = table(
  'video',
  {
    /** its id */
    id: text(),
    /** its state */
    state: text({
      length: 3,
    }),
  },
);
";
        let of = |line| {
            let all = blocks("a.ts", text);
            innermost(&all, line).map(|b| all[b].clone()).map(|b| (b.name, b.lines))
        };
        assert_eq!(of(4), Some(named("video", 4..=5)));
        assert_eq!(of(8), Some(named("video", 6..=9)));
        assert_eq!(of(2), Some(named("video", 2..=2)));
    }

    #[test]
    fn other_languages() {
        let rust = "impl Mail {\n    /// sends\n    #[must_use]\n    pub fn send(&self) -> u8 {\n        1\n    }\n}\n";
        assert_eq!(at("a.rs", rust), [named("Mail", 1..=7), named("send", 2..=6)]);
        let python = "import os\n\n@cached\ndef send(to):\n    # who\n    return to\n\nLIMIT = 3\n";
        assert_eq!(at("a.py", python), [(None, 1..=1), named("send", 3..=6), (None, 8..=8)]);
        let prose = "intro\n# One\ntext\n## Two\ntext\n";
        assert_eq!(at("a.md", prose), [(None, 1..=1), named("One", 2..=3), named("Two", 4..=5)]);
        assert_eq!(at("a.ts", ""), []);
    }
}
