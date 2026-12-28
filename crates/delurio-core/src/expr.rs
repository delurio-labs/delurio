//! The guard and assertion language: a small, fixed subset, interpreted without eval.
//!   or / and / not, == / != / in / not in, parentheses, [lists], 'strings', numbers, true / false / null, names.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::LazyLock;

use indexmap::IndexSet;
use regex::Regex;
use serde::Serialize;

use crate::js::{self, Value};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum Op {
    #[serde(rename = "==")]
    Eq,
    #[serde(rename = "!=")]
    Ne,
    #[serde(rename = "in")]
    In,
    #[serde(rename = "not in")]
    NotIn,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "k", rename_all = "lowercase")]
pub enum Expr {
    Lit { v: Value },
    Id { name: String },
    List { items: Vec<Expr> },
    Not { e: Box<Expr> },
    And { l: Box<Expr>, r: Box<Expr> },
    Or { l: Box<Expr>, r: Box<Expr> },
    Cmp { op: Op, l: Box<Expr>, r: Box<Expr> },
}

thread_local! {
    static CACHE: RefCell<HashMap<String, Rc<Expr>>> = RefCell::new(HashMap::new());
}

static TOKEN: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"^\s*(?:==|!=|[()\[\],]|'[^']*'|"[^"]*"|-?[0-9]+(?:\.[0-9]+)?|[A-Za-z_][A-Za-z0-9_.]*)"#)
        .expect("the token pattern compiles")
});

fn tokenize(src: &str) -> Result<Vec<String>, String> {
    let mut out = Vec::new();
    let mut i = 0;
    while i < src.len() {
        match TOKEN.find(&src[i..]) {
            None => {
                if js::trim(&src[i..]).is_empty() {
                    break;
                }
                return Err(format!("cannot read \"{}\" in: {src}", &src[i..]));
            }
            Some(m) => {
                out.push(js::trim(m.as_str()).to_string());
                i += m.end();
            }
        }
    }
    Ok(out)
}

/// How tall an expression's tree may be, and how many parentheses and lists may be open at once. Each `not`, `and`,
/// `or`, comparison and list is a level over its parts, and a chain (`a or b or c`) is one for each `or`. Reading an
/// expression recurses as deep as it nests, and so does everything that walks its tree or drops it, a named guard's tree
/// under that of the guard that names it (`Model::compile`), so a deeper one would run out of stack and end the process.
const MAX_DEPTH: usize = 100;

/// how much of an expression that nests too deep its error quotes
const QUOTED: usize = 60;

/// an expression and the height of its tree, 1 for a name or a literal
type Tall = (Expr, usize);

struct Reader<'a> {
    src: &'a str,
    toks: Vec<String>,
    i: usize,
    /// how many parentheses and lists are open
    open: usize,
}

impl Reader<'_> {
    fn peek(&self) -> Option<&str> {
        self.toks.get(self.i).map(String::as_str)
    }
    fn next(&mut self) -> Option<String> {
        let t = self.toks.get(self.i).cloned();
        self.i += 1;
        t
    }
    fn expect(&mut self, t: &str) -> Result<(), String> {
        if self.next().as_deref() != Some(t) {
            return Err(format!("expected \"{t}\" in: {}", self.src));
        }
        Ok(())
    }

    /// one level more than `depth`, an error where that is too deep
    fn deeper(&self, depth: usize) -> Result<usize, String> {
        if depth < MAX_DEPTH {
            return Ok(depth + 1);
        }
        let start: String = self.src.chars().take(QUOTED).collect();
        let cut = if start.len() < self.src.len() { "..." } else { "" };
        Err(format!("nested deeper than {MAX_DEPTH} levels in: {start}{cut}"))
    }

    fn atom(&mut self) -> Result<Tall, String> {
        let Some(t) = self.next() else { return Err(format!("unexpected end in: {}", self.src)) };
        if t == "(" {
            self.open = self.deeper(self.open)?;
            let e = self.or_expr()?;
            self.expect(")")?;
            self.open -= 1;
            return Ok(e);
        }
        if t == "[" {
            self.open = self.deeper(self.open)?;
            let mut items = Vec::new();
            let mut tallest = 0;
            while self.peek() != Some("]") {
                let (item, height) = self.atom()?;
                items.push(item);
                tallest = tallest.max(height);
                if self.peek() == Some(",") {
                    self.next();
                }
            }
            self.expect("]")?;
            self.open -= 1;
            return Ok((Expr::List { items }, self.deeper(tallest)?));
        }
        if t.starts_with('\'') || t.starts_with('"') {
            let inner = if t.len() >= 2 { &t[1..t.len() - 1] } else { "" };
            return Ok((Expr::Lit { v: Value::String(inner.to_string()) }, 1));
        }
        let first = t.as_bytes()[0];
        let second = t.as_bytes().get(1).copied();
        if first.is_ascii_digit() || (first == b'-' && second.is_some_and(|c| c.is_ascii_digit())) {
            return Ok((Expr::Lit { v: Value::Number(t.parse::<f64>().unwrap_or(f64::NAN)) }, 1));
        }
        match t.as_str() {
            "true" => return Ok((Expr::Lit { v: Value::Bool(true) }, 1)),
            "false" => return Ok((Expr::Lit { v: Value::Bool(false) }, 1)),
            "null" => return Ok((Expr::Lit { v: Value::Null }, 1)),
            _ => {}
        }
        if (first.is_ascii_alphabetic() || first == b'_') && !["and", "or", "not", "in"].contains(&t.as_str()) {
            return Ok((Expr::Id { name: t }, 1));
        }
        Err(format!("unexpected \"{t}\" in: {}", self.src))
    }

    fn cmp_expr(&mut self) -> Result<Tall, String> {
        let left = self.atom()?;
        let op = match self.peek() {
            Some("==") => Op::Eq,
            Some("!=") => Op::Ne,
            Some("in") => Op::In,
            Some("not") if self.toks.get(self.i + 1).map(String::as_str) == Some("in") => Op::NotIn,
            _ => return Ok(left),
        };
        self.i += if op == Op::NotIn { 2 } else { 1 };
        let right = self.atom()?;
        self.joined(left, right, |l, r| Expr::Cmp { op, l, r })
    }

    fn not_expr(&mut self) -> Result<Tall, String> {
        let mut nots = 0;
        while self.peek() == Some("not") {
            self.next();
            nots += 1;
        }
        let (mut e, mut height) = self.cmp_expr()?;
        for _ in 0..nots {
            height = self.deeper(height)?;
            e = Expr::Not { e: Box::new(e) };
        }
        Ok((e, height))
    }

    fn and_expr(&mut self) -> Result<Tall, String> {
        let mut left = self.not_expr()?;
        while self.peek() == Some("and") {
            self.next();
            let right = self.not_expr()?;
            left = self.joined(left, right, |l, r| Expr::And { l, r })?;
        }
        Ok(left)
    }

    fn or_expr(&mut self) -> Result<Tall, String> {
        let mut left = self.and_expr()?;
        while self.peek() == Some("or") {
            self.next();
            let right = self.and_expr()?;
            left = self.joined(left, right, |l, r| Expr::Or { l, r })?;
        }
        Ok(left)
    }

    /// two parts under one node
    fn joined(
        &self,
        (l, left): Tall,
        (r, right): Tall,
        node: impl FnOnce(Box<Expr>, Box<Expr>) -> Expr,
    ) -> Result<Tall, String> {
        let height = self.deeper(left.max(right))?;
        Ok((node(Box::new(l), Box::new(r)), height))
    }
}

/// the expression of a guard or an assertion; the error is the message the TS parser threw
pub fn parse_expr(src: &str) -> Result<Rc<Expr>, String> {
    if let Some(hit) = CACHE.with(|c| c.borrow().get(src).cloned()) {
        return Ok(hit);
    }
    let toks = tokenize(src)?;
    let mut r = Reader { src, toks, i: 0, open: 0 };
    let (e, _) = r.or_expr()?;
    if r.i != r.toks.len() {
        let t = r.toks.get(r.i).cloned().unwrap_or_else(|| "undefined".to_string());
        return Err(format!("unexpected \"{t}\" in: {src}"));
    }
    let e = Rc::new(e);
    CACHE.with(|c| c.borrow_mut().insert(src.to_string(), Rc::clone(&e)));
    Ok(e)
}

/// the expression's value, its names read through `lookup`
pub fn evaluate(e: &Expr, lookup: &dyn Fn(&str) -> Value) -> Value {
    match e {
        Expr::Lit { v } => v.clone(),
        Expr::Id { name } => lookup(name),
        Expr::List { items } => Value::Array(items.iter().map(|x| evaluate(x, lookup)).collect()),
        Expr::Not { e } => Value::Bool(!evaluate(e, lookup).truthy()),
        Expr::And { l, r } => Value::Bool(evaluate(l, lookup).truthy() && evaluate(r, lookup).truthy()),
        Expr::Or { l, r } => Value::Bool(evaluate(l, lookup).truthy() || evaluate(r, lookup).truthy()),
        Expr::Cmp { op, l, r } => {
            let l = evaluate(l, lookup);
            let r = evaluate(r, lookup);
            match op {
                Op::Eq => Value::Bool(l.strict_eq(&r)),
                Op::Ne => Value::Bool(!l.strict_eq(&r)),
                Op::In | Op::NotIn => {
                    let in_list = r.as_array().is_some_and(|items| items.iter().any(|x| x.strict_eq(&l)));
                    Value::Bool(if *op == Op::In { in_list } else { !in_list })
                }
            }
        }
    }
}

/// the expression written out again in the language it was read from, every compound part in parentheses, so that
/// `parse_expr` reads back the same tree
pub fn source(e: &Expr) -> String {
    let part = |x: &Expr| match x {
        Expr::Lit { .. } | Expr::Id { .. } | Expr::List { .. } => source(x),
        _ => format!("({})", source(x)),
    };
    match e {
        Expr::Lit { v: Value::String(s) } if s.contains('\'') => format!("\"{s}\""),
        Expr::Lit { v: Value::String(s) } => format!("'{s}'"),
        Expr::Lit { v } => js::to_js_string(v),
        Expr::Id { name } => name.clone(),
        Expr::List { items } => format!("[{}]", items.iter().map(part).collect::<Vec<_>>().join(", ")),
        Expr::Not { e } => format!("not {}", part(e)),
        Expr::And { l, r } => format!("{} and {}", part(l), part(r)),
        Expr::Or { l, r } => format!("{} or {}", part(l), part(r)),
        Expr::Cmp { op, l, r } => {
            let op = match op {
                Op::Eq => "==",
                Op::Ne => "!=",
                Op::In => "in",
                Op::NotIn => "not in",
            };
            format!("{} {op} {}", part(l), part(r))
        }
    }
}

/// An expression that holds where `e` comes out `want` whatever the names that `unknown` picks out hold. Those names
/// are read as unknown, as in Kleene's three-valued logic: a part that reads one decides nothing, and `not`, `and`
/// and `or` keep what the rest decides. With no such name in it, the result is `e` itself (or `not e`). So a repeat
/// node's `disabledWhen` that reads its place among the rows (SPEC.md §4) disables it in a situation only where it
/// holds in every row.
pub fn surely(e: &Expr, unknown: &dyn Fn(&str) -> bool, want: bool) -> Expr {
    if !identifiers(e).iter().any(|n| unknown(n)) {
        return if want { e.clone() } else { Expr::Not { e: Box::new(e.clone()) } };
    }
    let both = |l: &Expr, r: &Expr, w: bool| (Box::new(surely(l, unknown, w)), Box::new(surely(r, unknown, w)));
    match e {
        Expr::Not { e } => surely(e, unknown, !want),
        Expr::And { l, r } if want => {
            let (l, r) = both(l, r, true);
            Expr::And { l, r }
        }
        Expr::And { l, r } => {
            let (l, r) = both(l, r, false);
            Expr::Or { l, r }
        }
        Expr::Or { l, r } if want => {
            let (l, r) = both(l, r, true);
            Expr::Or { l, r }
        }
        Expr::Or { l, r } => {
            let (l, r) = both(l, r, false);
            Expr::And { l, r }
        }
        // a name, a comparison or a list that reads an unknown name: neither surely true nor surely false
        _ => Expr::Lit { v: Value::Bool(false) },
    }
}

/// How deep evaluation follows named guards: a guard named at this depth is read, one it names is an error.
const MOST_FOLLOWED: usize = 8;

/// How many names and values evaluating a named guard may read, the guards it names followed each time it names them.
/// Guards that name the next a dozen times each multiply: nine of them, in a file of under a kilobyte, are more reads
/// than any run ends (12 to the 8th). Every walk of a guard (the model's, the navigation's, the wireframe's) follows them
/// one by one, so the limit is held once, where the file is loaded.
const MOST_READ: u64 = 10_000;

/// The first of a file's named guards that reads more than `MOST_READ`, and the words that say so. One that does not
/// parse counts as nothing here: its own error is said where it is read.
pub fn reads_too_much<'a>(guards: impl Iterator<Item = (&'a str, &'a Value)>) -> Option<(&'a str, String)> {
    let mut mentions: Vec<(&str, u64, HashMap<String, u64>)> = Vec::new();
    for (name, src) in guards {
        let (mut names, mut values) = (HashMap::new(), 0);
        if let Some(Ok(e)) = src.as_str().map(parse_expr) {
            count(&e, &mut names, &mut values);
        }
        mentions.push((name, values, names));
    }
    // what each guard reads when it is named at a depth, from the deepest followed up to the first
    let mut below: HashMap<&str, u64> = HashMap::new();
    for _ in 0..=MOST_FOLLOWED {
        below = mentions
            .iter()
            .map(|(name, values, names)| {
                let read = names.iter().fold(*values, |sum, (n, times)| {
                    sum.saturating_add(below.get(n.as_str()).unwrap_or(&1).saturating_mul(*times))
                });
                (*name, read.max(1))
            })
            .collect();
    }
    let name = mentions.iter().map(|(name, ..)| *name).find(|name| below.get(name).is_some_and(|&n| n > MOST_READ))?;
    Some((
        name,
        format!(
            "guard {name} reads more than {MOST_READ} names and values, each guard it names followed every time it is named (SPEC.md §3)"
        ),
    ))
}

/// how many times each name is written in an expression, and how many values are
fn count(e: &Expr, names: &mut HashMap<String, u64>, values: &mut u64) {
    match e {
        Expr::Lit { .. } => *values += 1,
        Expr::Id { name } => *names.entry(name.clone()).or_default() += 1,
        Expr::List { items } => items.iter().for_each(|x| count(x, names, values)),
        Expr::Not { e } => count(e, names, values),
        Expr::And { l, r } | Expr::Or { l, r } | Expr::Cmp { l, r, .. } => {
            count(l, names, values);
            count(r, names, values);
        }
    }
}

/// every name the expression reads, in the order it reads them
pub fn identifiers(e: &Expr) -> IndexSet<String> {
    let mut out = IndexSet::new();
    collect(e, &mut out);
    out
}

fn collect(e: &Expr, out: &mut IndexSet<String>) {
    match e {
        Expr::Id { name } => {
            out.insert(name.clone());
        }
        Expr::List { items } => items.iter().for_each(|x| collect(x, out)),
        Expr::Not { e } => collect(e, out),
        Expr::And { l, r } | Expr::Or { l, r } | Expr::Cmp { l, r, .. } => {
            collect(l, out);
            collect(r, out);
        }
        Expr::Lit { .. } => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ctx(name: &str) -> Value {
        match name {
            "a" => Value::from("x"),
            "n" => Value::Number(2.0),
            "t" => Value::Bool(true),
            _ => Value::Null,
        }
    }

    #[test]
    fn reads_and_evaluates() {
        let e = parse_expr("a == 'x' and not (n in [1, 3]) or t").unwrap();
        assert_eq!(evaluate(&e, &ctx), Value::Bool(true));
        assert_eq!(identifiers(&e).into_iter().collect::<Vec<_>>(), ["a", "n", "t"]);
        assert_eq!(evaluate(&parse_expr("n not in [2]").unwrap(), &ctx), Value::Bool(false));
        assert_eq!(evaluate(&parse_expr("[1] == [1]").unwrap(), &ctx), Value::Bool(false));
        assert_eq!(evaluate(&parse_expr("-2.5").unwrap(), &ctx), Value::Number(-2.5));
    }

    #[test]
    fn errors_as_the_ts_parser_words_them() {
        // node --input-type=module -e "import {parseExpr} from './dist/expr.js'; try { parseExpr(x) } catch (e) { console.log(e.message) }"
        assert_eq!(parse_expr("a ==").unwrap_err(), "unexpected end in: a ==");
        assert_eq!(parse_expr("a = b").unwrap_err(), "cannot read \" = b\" in: a = b");
        assert_eq!(parse_expr("[1, 2").unwrap_err(), "unexpected end in: [1, 2");
        assert_eq!(parse_expr("a b").unwrap_err(), "unexpected \"b\" in: a b");
        assert_eq!(parse_expr("(a").unwrap_err(), "expected \")\" in: (a");
        assert_eq!(parse_expr("and").unwrap_err(), "unexpected \"and\" in: and");
        assert_eq!(parse_expr("a   ").unwrap(), Rc::new(Expr::Id { name: "a".into() }));
    }

    /// `run` on the stack Rust gives a thread, 2 MB: a build without optimization, as the tests are, takes several times
    /// what a release takes, and the smallest first thread of a process is 1 MB, on Windows
    fn on_little(run: impl FnOnce() + Send + 'static) {
        std::thread::Builder::new().stack_size(2 * 1024 * 1024).spawn(run).unwrap().join().unwrap();
    }

    /// expressions of each form that nests, as many times as asked
    fn nested(n: usize) -> [(&'static str, String); 6] {
        [
            ("parentheses", format!("{}t{}", "(".repeat(n), ")".repeat(n))),
            ("lists", format!("{}{}", "[".repeat(n), "]".repeat(n))),
            ("not", format!("{}t", "not ".repeat(n - 1))),
            ("and", vec!["t"; n].join(" and ")),
            ("or", vec!["t"; n].join(" or ")),
            ("a mix", format!("{}t{}", "not (t and ".repeat(n / 2), ")".repeat(n / 2)).replacen("not (", "(", 1)),
        ]
    }

    #[test]
    fn as_deep_as_may_be_every_walk_ends_on_a_small_stack() {
        on_little(|| {
            for (form, src) in nested(MAX_DEPTH) {
                let e = parse_expr(&src).unwrap_or_else(|m| panic!("{form}: {m}"));
                evaluate(&e, &ctx);
                identifiers(&e);
                assert_eq!(parse_expr(&source(&e)).as_ref(), Ok(&e), "{form}");
                // what a repeat's row leaves of it is read again (`ui_check::every_row`), so it may not grow too deep
                let left = source(&surely(&e, &|n| n == "t", true));
                assert!(parse_expr(&left).is_ok(), "{form}");
            }
        });
    }

    #[test]
    fn nested_too_deep_is_an_error() {
        on_little(|| {
            for n in [MAX_DEPTH + 2, 100_000] {
                for (form, src) in nested(n) {
                    let said = parse_expr(&src).expect_err(form);
                    let start = &src[..QUOTED];
                    assert_eq!(said, format!("nested deeper than {MAX_DEPTH} levels in: {start}..."), "{form}, {n}");
                }
                // opened and never closed
                assert!(parse_expr(&"(".repeat(n)).unwrap_err().starts_with("nested deeper than"));
                assert!(parse_expr(&"[".repeat(n)).unwrap_err().starts_with("nested deeper than"));
            }
        });
        // side by side is not deep
        assert!(parse_expr(&format!("t in [{}]", "(t), [t], ".repeat(5000))).is_ok());
    }

    #[test]
    fn written_out_it_reads_back_the_same() {
        for src in [
            "a == 'x' and not (n in [1, 3]) or t",
            "n not in [2, 'b'] and \"it's\" != a",
            "not not t or (a and (b or c))",
            "-2.5 == n and null == a and false",
        ] {
            let e = parse_expr(src).unwrap();
            assert_eq!(parse_expr(&source(&e)).unwrap(), e, "{src}: {}", source(&e));
        }
    }

    #[test]
    fn surely_reads_the_unknown_names_as_deciding_nothing() {
        let place = |n: &str| n.starts_with("repeat.");
        let s = |src: &str, want: bool| source(&surely(&parse_expr(src).unwrap(), &place, want));
        // without an unknown name: the expression, or its negation
        assert_eq!(s("busy", true), "busy");
        assert_eq!(s("busy", false), "not busy");
        // a part that reads one decides nothing
        assert_eq!(s("repeat.first", true), "false");
        assert_eq!(s("repeat.index == 1", false), "false");
        assert_eq!(s("busy or repeat.first", true), "busy or false");
        assert_eq!(s("busy and repeat.last", true), "busy and false");
        assert_eq!(s("busy and repeat.last", false), "(not busy) or false");
        assert_eq!(s("not (busy or repeat.first)", true), "(not busy) and false");
        let holds = |src: &str, busy: bool| {
            let e = surely(&parse_expr(src).unwrap(), &place, true);
            evaluate(&e, &|n| if n == "busy" { Value::Bool(busy) } else { Value::Null }).truthy()
        };
        assert!(holds("busy or repeat.first", true));
        assert!(!holds("busy or repeat.first", false));
        assert!(!holds("busy and repeat.first", true));
        assert!(holds("not (not busy and repeat.first)", true));
        assert!(!holds("not (not busy and repeat.first)", false));
    }
}
