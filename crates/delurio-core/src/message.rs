//! A catalog's message read as ICU MessageFormat (SPEC.md §4, Catalog), the syntax of ICU's MessageFormat that
//! FormatJS and next-intl read too. A message is text with arguments in braces:
//! - `{name}`, and `{name, number}` and ICU's other types that write one value (`date`, `time`, `spellout`,
//!   `ordinal`, `duration`, with a style or without), each written as the value is given;
//! - `{name, plural, ..}` and `{name, selectordinal, ..}`, which choose one of their messages by a number: the first
//!   whose `=n` is the number, else the one of the CLDR plural category of the number less the `offset` in the
//!   catalog's language (cardinal or ordinal), else `other`; a `#` in the chosen message is that number;
//! - `{name, select, ..}`, which chooses the message of the value's text, else `other`.
//!
//! Every choice has an `other`. An apostrophe quotes, as ICU's default (`ApostropheMode.DOUBLE_OPTIONAL`) reads it:
//! `''` is one apostrophe, and one before `{`, `}`, or before `#` in a plural's message, starts text that runs to
//! the next one; any other apostrophe is itself.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use fixed_decimal::Decimal;
use icu_locale_core::Locale;
use icu_plurals::{PluralCategory, PluralOperands, PluralRules};

use crate::js;

/// One part of a message.
#[derive(Debug, Clone, PartialEq)]
pub enum Part {
    Text(String),
    /// an argument that writes its value: `{name}`, `{name, date, short}` and ICU's other types but `number`
    Arg(String),
    /// `{name, number}` and `{name, number, <style>}`: an argument that writes its value, a number
    NumberArg(String),
    /// `#` in a message of a plural: its number, less the plural's offset
    Number,
    /// `{name, plural, ..}` (`ordinal`: `selectordinal`), its offset, and each case's key (`=<number>` or a
    /// category) and message
    Plural {
        name: String,
        ordinal: bool,
        offset: f64,
        cases: Vec<(String, Vec<Part>)>,
    },
    /// `{name, select, ..}`: each case's key and message
    Select {
        name: String,
        cases: Vec<(String, Vec<Part>)>,
    },
}

/// The kind of an argument a message names: one whose value is written, a plural's number, or a select's choice.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ArgKind {
    Value,
    Plural,
    Select,
}

/// A message as ICU MessageFormat reads it.
#[derive(Debug, Clone, PartialEq)]
pub struct Message {
    pub parts: Vec<Part>,
}

/// What a message shows with the values given: its words, when every argument it shows has a value, or a pattern
/// (JavaScript's regular expression syntax, `^…$`) that each form it may take matches, where an argument it shows has
/// none: a plural or a select whose value is not known matches each of its cases, a number not known (a plural's, a
/// `number` argument's) matches any number, and any other value not known any text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Words {
    Text(String),
    Pattern(String),
}

const TYPES: [&str; 6] = ["number", "date", "time", "spellout", "ordinal", "duration"];
const MOST_DEPTH: usize = 32;

/// Unicode's Pattern_White_Space
fn is_white(c: char) -> bool {
    matches!(c, '\u{9}'..='\u{d}' | ' ' | '\u{85}' | '\u{200e}' | '\u{200f}' | '\u{2028}' | '\u{2029}')
}

/// Unicode's Pattern_Syntax (PropList.txt), which an argument's name may not hold
fn is_syntax(c: char) -> bool {
    matches!(c,
        '\u{21}'..='\u{2f}' | '\u{3a}'..='\u{40}' | '\u{5b}'..='\u{5e}' | '\u{60}' | '\u{7b}'..='\u{7e}'
        | '\u{a1}'..='\u{a7}' | '\u{a9}' | '\u{ab}' | '\u{ac}' | '\u{ae}' | '\u{b0}' | '\u{b1}' | '\u{b6}' | '\u{bb}'
        | '\u{bf}' | '\u{d7}' | '\u{f7}' | '\u{2010}'..='\u{2027}' | '\u{2030}'..='\u{203e}' | '\u{2041}'..='\u{2053}'
        | '\u{2055}'..='\u{205e}' | '\u{2190}'..='\u{245f}' | '\u{2500}'..='\u{2775}' | '\u{2794}'..='\u{2bff}'
        | '\u{2e00}'..='\u{2e7f}' | '\u{3001}'..='\u{3003}' | '\u{3008}'..='\u{3020}' | '\u{3030}' | '\u{fd3e}'
        | '\u{fd3f}' | '\u{fe45}' | '\u{fe46}')
}

/// what the message being read is a part of: its top, a plural's case (where `#` is its number), or another's
#[derive(Clone, Copy, PartialEq, Eq)]
enum Within {
    Top,
    Plural,
    Other,
}

struct Reader {
    s: Vec<char>,
    i: usize,
}

impl Reader {
    fn peek(&self) -> Option<char> {
        self.s.get(self.i).copied()
    }
    fn at(&self, k: usize) -> Option<char> {
        self.s.get(self.i + k).copied()
    }
    fn skip_white(&mut self) {
        while self.peek().is_some_and(is_white) {
            self.i += 1;
        }
    }
    /// a name: an argument's, a type's or a case's key, as ICU reads one (no Pattern_Syntax, no white space)
    fn name(&mut self) -> String {
        let start = self.i;
        while self.peek().is_some_and(|c| !is_white(c) && !is_syntax(c)) {
            self.i += 1;
        }
        self.s[start..self.i].iter().collect()
    }
    /// a number of a plural's `=n` or `offset:`, as its text
    fn number(&mut self) -> Option<String> {
        let start = self.i;
        if self.peek() == Some('-') {
            self.i += 1;
        }
        let digits = self.i;
        while self.peek().is_some_and(|c| c.is_ascii_digit()) {
            self.i += 1;
        }
        if self.i == digits {
            self.i = start;
            return None;
        }
        if self.peek() == Some('.') && self.at(1).is_some_and(|c| c.is_ascii_digit()) {
            self.i += 1;
            while self.peek().is_some_and(|c| c.is_ascii_digit()) {
                self.i += 1;
            }
        }
        Some(self.s[start..self.i].iter().collect())
    }

    /// The parts of a message up to its end, or, inside an argument (`depth` > 0), up to the `}` that closes it,
    /// which is left for the argument to read.
    fn message(&mut self, depth: usize, within: Within) -> Result<Vec<Part>, String> {
        if depth > MOST_DEPTH {
            return Err(format!("its arguments nest more than {MOST_DEPTH} deep"));
        }
        let mut parts = Vec::new();
        let mut text = String::new();
        let flush = |text: &mut String, parts: &mut Vec<Part>| {
            if !text.is_empty() {
                parts.push(Part::Text(std::mem::take(text)));
            }
        };
        while let Some(c) = self.peek() {
            match c {
                '\'' => {
                    let next = self.at(1);
                    if next == Some('\'') {
                        text.push('\'');
                        self.i += 2;
                    } else if matches!(next, Some('{' | '}')) || (next == Some('#') && within == Within::Plural) {
                        // quoted text, to the next single apostrophe or the end
                        self.i += 1;
                        while let Some(q) = self.peek() {
                            if q == '\'' {
                                if self.at(1) == Some('\'') {
                                    text.push('\'');
                                    self.i += 2;
                                    continue;
                                }
                                self.i += 1;
                                break;
                            }
                            text.push(q);
                            self.i += 1;
                        }
                    } else {
                        text.push('\'');
                        self.i += 1;
                    }
                }
                '{' => {
                    flush(&mut text, &mut parts);
                    parts.push(self.argument(depth + 1)?);
                }
                '}' if depth > 0 => break,
                '#' if within == Within::Plural => {
                    flush(&mut text, &mut parts);
                    parts.push(Part::Number);
                    self.i += 1;
                }
                _ => {
                    text.push(c);
                    self.i += 1;
                }
            }
        }
        if depth > 0 && self.peek().is_none() {
            return Err("an argument is opened with { and never closed with }".to_string());
        }
        flush(&mut text, &mut parts);
        Ok(parts)
    }

    /// an argument, from its `{` to its `}`
    fn argument(&mut self, depth: usize) -> Result<Part, String> {
        self.i += 1;
        self.skip_white();
        let name = self.name();
        if name.is_empty() {
            let what = self.peek().map_or_else(|| "the end".to_string(), |c| format!("\"{c}\""));
            return Err(format!(
                "an argument names nothing: {{ is followed by {what}, where a name is, such as {{count}}"
            ));
        }
        self.skip_white();
        match self.peek() {
            Some('}') => {
                self.i += 1;
                return Ok(Part::Arg(name));
            }
            Some(',') => self.i += 1,
            None => return Err(format!("the argument {{{name} is never closed with }}")),
            Some(c) => return Err(format!("the argument {{{name} is followed by \"{c}\", where a }} or a , is")),
        }
        self.skip_white();
        let kind = self.name();
        self.skip_white();
        match kind.as_str() {
            "plural" | "selectordinal" | "select" => {
                if self.peek() != Some(',') {
                    return Err(format!("{{{name}, {kind}}} gives no cases: a , and its cases follow {kind}"));
                }
                self.i += 1;
                self.choice(depth, name, &kind)
            }
            k if TYPES.contains(&k) => {
                let number = k == "number";
                match self.peek() {
                    Some('}') => {}
                    Some(',') => {
                        // the style: text up to the argument's own }, its braces paired and its quotes kept
                        self.i += 1;
                        let mut open = 0usize;
                        loop {
                            match self.peek() {
                                None => {
                                    return Err(format!("the argument {{{name}, {kind}, ..}} is never closed with }}"));
                                }
                                Some('\'') => {
                                    self.i += 1;
                                    while self.peek().is_some_and(|q| q != '\'') {
                                        self.i += 1;
                                    }
                                    self.i += 1;
                                }
                                Some('{') => {
                                    open += 1;
                                    self.i += 1;
                                }
                                Some('}') if open == 0 => break,
                                Some('}') => {
                                    open -= 1;
                                    self.i += 1;
                                }
                                Some(_) => self.i += 1,
                            }
                        }
                    }
                    _ => return Err(format!("the argument {{{name}, {kind}}} is never closed with }}")),
                }
                self.i += 1;
                Ok(if number { Part::NumberArg(name) } else { Part::Arg(name) })
            }
            "" => Err(format!("{{{name}, ..}} names no type after its ,")),
            other => Err(format!(
                "{{{name}, {other}}}: {other} is not a type of an argument (number, date, time, spellout, ordinal, duration, plural, selectordinal or select)"
            )),
        }
    }

    /// a plural's, a selectordinal's or a select's cases, after the `,` that follows its type, to its `}`
    fn choice(&mut self, depth: usize, name: String, kind: &str) -> Result<Part, String> {
        let plural = kind != "select";
        let mut offset = 0.0;
        let mut cases: Vec<(String, Vec<Part>)> = Vec::new();
        self.skip_white();
        if plural && self.s[self.i..].starts_with(&['o', 'f', 'f', 's', 'e', 't', ':']) {
            self.i += 7;
            self.skip_white();
            let Some(n) = self.number() else {
                return Err(format!("{{{name}, {kind}}}: its offset: is followed by no number"));
            };
            offset = n.parse().unwrap_or(0.0);
        }
        loop {
            self.skip_white();
            match self.peek() {
                None => return Err(format!("{{{name}, {kind}, ..}} is never closed with }}")),
                Some('}') => {
                    self.i += 1;
                    break;
                }
                _ => {}
            }
            let key = if plural && self.peek() == Some('=') {
                self.i += 1;
                match self.number() {
                    Some(n) => format!("={n}"),
                    None => return Err(format!("{{{name}, {kind}}}: a case = is followed by no number")),
                }
            } else {
                self.name()
            };
            if key.is_empty() {
                let c = self.peek().map_or_else(String::new, |c| c.to_string());
                return Err(format!("{{{name}, {kind}}}: \"{c}\" stands where a case's key is, such as other"));
            }
            self.skip_white();
            if self.peek() != Some('{') {
                return Err(format!("{{{name}, {kind}}}: its case {key} has no message in {{ }}"));
            }
            self.i += 1;
            let within = if plural { Within::Plural } else { Within::Other };
            let message = self.message(depth + 1, within)?;
            self.i += 1; // its }
            if cases.iter().any(|(k, _)| *k == key) {
                return Err(format!("{{{name}, {kind}}}: its case {key} is given twice"));
            }
            cases.push((key, message));
        }
        if !cases.iter().any(|(k, _)| k == "other") {
            return Err(format!("{{{name}, {kind}}} has no case other, which every {kind} has"));
        }
        Ok(if plural {
            Part::Plural { name, ordinal: kind == "selectordinal", offset, cases }
        } else {
            Part::Select { name, cases }
        })
    }
}

/// A message read as ICU MessageFormat; Err says why it is not one.
pub fn parse(text: &str) -> Result<Message, String> {
    let mut r = Reader { s: text.chars().collect(), i: 0 };
    let parts = r.message(0, Within::Top)?;
    Ok(Message { parts })
}

thread_local! {
    static RULES: RefCell<HashMap<(String, bool), Rc<PluralRules>>> = RefCell::new(HashMap::new());
}

/// the CLDR plural rules of a language, cardinal or ordinal; a locale that is no BCP 47 tag, or one CLDR has no
/// rules of, has the root's, by which every number is `other`
fn rules(locale: &str, ordinal: bool) -> Rc<PluralRules> {
    RULES.with(|cache| {
        let key = (locale.to_string(), ordinal);
        if let Some(r) = cache.borrow().get(&key) {
            return r.clone();
        }
        let loc = Locale::try_from_str(locale).unwrap_or(Locale::UNKNOWN);
        let made = if ordinal {
            PluralRules::try_new_ordinal((&loc).into())
        } else {
            PluralRules::try_new_cardinal((&loc).into())
        };
        let made = made
            .or_else(|_| {
                let root = Locale::UNKNOWN;
                if ordinal {
                    PluralRules::try_new_ordinal((&root).into())
                } else {
                    PluralRules::try_new_cardinal((&root).into())
                }
            })
            .expect("the root's plural rules are compiled in");
        let r = Rc::new(made);
        cache.borrow_mut().insert(key, r.clone());
        r
    })
}

fn category_name(c: PluralCategory) -> &'static str {
    match c {
        PluralCategory::Zero => "zero",
        PluralCategory::One => "one",
        PluralCategory::Two => "two",
        PluralCategory::Few => "few",
        PluralCategory::Many => "many",
        PluralCategory::Other => "other",
    }
}

/// A value read as a number, as a plural reads it: an optional `-`, digits, and an optional fraction after a `.`
/// (`9`, `1.50`); its value, and its text. None for any other text.
pub fn as_number(text: &str) -> Option<f64> {
    let digits = text.strip_prefix('-').unwrap_or(text);
    let (int, frac) = digits.split_once('.').map_or((digits, None), |(i, f)| (i, Some(f)));
    let all_digits = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit());
    if !all_digits(int) || frac.is_some_and(|f| !all_digits(f)) {
        return None;
    }
    text.parse().ok()
}

/// The case of a plural that a number chooses (its text, as the value gives it): the first whose `=n` is the number,
/// else the one of its category less the offset, else `other`; and the text its `#` writes. None when the text is no
/// number.
fn plural_case<'m>(
    cases: &'m [(String, Vec<Part>)],
    locale: &str,
    ordinal: bool,
    offset: f64,
    text: &str,
) -> Option<(&'m [Part], String)> {
    let n = as_number(text)?;
    let shown = if offset == 0.0 { text.to_string() } else { js::number_to_string(n - offset) };
    let other = || cases.iter().find(|(k, _)| k == "other").map(|(_, m)| m.as_slice()).unwrap_or(&[]);
    if let Some((_, m)) = cases.iter().find(|(k, _)| k.strip_prefix('=').and_then(|x| x.parse::<f64>().ok()) == Some(n))
    {
        return Some((m, shown));
    }
    let category = Decimal::try_from_str(&shown)
        .ok()
        .map(|d| category_name(rules(locale, ordinal).category_for(PluralOperands::from(&d))))
        .unwrap_or("other");
    let chosen = cases.iter().find(|(k, _)| k == category).map_or_else(other, |(_, m)| m.as_slice());
    Some((chosen, shown))
}

fn select_case<'m>(cases: &'m [(String, Vec<Part>)], text: Option<&str>) -> &'m [Part] {
    let find = |k: &str| cases.iter().find(|(key, _)| key == k).map(|(_, m)| m.as_slice());
    text.and_then(find).or_else(|| find("other")).unwrap_or(&[])
}

/// escapes the characters of a JavaScript regular expression's syntax, as `s.replace(/[.*+?^${}()|[\]\\]/g, '\\$&')`
pub fn escape_pattern(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        if matches!(c, '.' | '*' | '+' | '?' | '^' | '$' | '{' | '}' | '(' | ')' | '|' | '[' | ']' | '\\') {
            out.push('\\');
        }
        out.push(c);
    }
    out
}

/// what a pattern matches any text with, where a value is not known
const ANY: &str = ".+?";

/// what a pattern matches a number with, where a plural's or a `number` argument's value is not known: digits, after a
/// sign or not, grouped by threes as ICU groups them (`1,234`, `1.234`, `1 234` with a space or a no-break one,
/// `1’234`) or not, and with a fraction after a `.` or a `,` or not
const NUMBER: &str = r"(?:[-+\u2212]?(?:\d{1,3}(?:[,.\u00a0\u202f\u2019 ]\d{3})+|\d+)(?:[.,]\d+)?)";

impl Message {
    /// Every argument the message names, in the order it writes them, each time it names one, in every case of its
    /// plurals and selects: its name, and its kind.
    pub fn arguments(&self) -> Vec<(&str, ArgKind)> {
        fn walk<'m>(parts: &'m [Part], out: &mut Vec<(&'m str, ArgKind)>) {
            for p in parts {
                match p {
                    Part::Text(_) | Part::Number => {}
                    Part::Arg(name) | Part::NumberArg(name) => out.push((name, ArgKind::Value)),
                    Part::Plural { name, cases, .. } => {
                        out.push((name, ArgKind::Plural));
                        cases.iter().for_each(|(_, m)| walk(m, out));
                    }
                    Part::Select { name, cases } => {
                        out.push((name, ArgKind::Select));
                        cases.iter().for_each(|(_, m)| walk(m, out));
                    }
                }
            }
        }
        let mut out = Vec::new();
        walk(&self.parts, &mut out);
        out
    }

    /// The message's words with the values given, in a language: `value` gives an argument's value as its text, and
    /// `missing` the text that stands for one it does not give. A plural whose value is not given or is no number,
    /// and a select whose value is not given, show their `other`; a `#` then writes the value as it is given, or
    /// `missing` of the plural's name.
    pub fn format(
        &self,
        locale: &str,
        value: &dyn Fn(&str) -> Option<String>,
        missing: &dyn Fn(&str) -> String,
    ) -> String {
        fn write(
            parts: &[Part],
            locale: &str,
            value: &dyn Fn(&str) -> Option<String>,
            missing: &dyn Fn(&str) -> String,
            number: Option<&str>,
            out: &mut String,
        ) {
            for p in parts {
                match p {
                    Part::Text(t) => out.push_str(t),
                    Part::Arg(name) | Part::NumberArg(name) => {
                        out.push_str(&value(name).unwrap_or_else(|| missing(name)))
                    }
                    Part::Number => out.push_str(number.unwrap_or("#")),
                    Part::Plural { name, ordinal, offset, cases } => {
                        let v = value(name);
                        let (case, shown) =
                            match v.as_deref().and_then(|t| plural_case(cases, locale, *ordinal, *offset, t)) {
                                Some((case, shown)) => (case, shown),
                                None => (select_case(cases, None), v.unwrap_or_else(|| missing(name))),
                            };
                        write(case, locale, value, missing, Some(&shown), out);
                    }
                    Part::Select { name, cases } => {
                        write(select_case(cases, value(name).as_deref()), locale, value, missing, number, out);
                    }
                }
            }
        }
        let mut out = String::new();
        write(&self.parts, locale, value, missing, None, &mut out);
        out
    }

    /// What the message shows with the values given, in a language, for a replay to expect (`Words`): a plural with
    /// a value that is a number, and a select with a value, show the case it chooses; one without, each of its cases,
    /// and a plural whose value is no number, its `other`, as `format` writes it. A number not known, a plural's (its
    /// `#`, and its argument written as `{name}`) or a `number` argument's, is any number (`NUMBER`); any other value not
    /// known is any text.
    pub fn words(&self, locale: &str, value: &dyn Fn(&str) -> Option<String>) -> Words {
        /// a form's pattern, and its words where it has no pattern of its own
        struct Form {
            pattern: String,
            text: Option<String>,
        }
        fn join(a: Form, b: Form) -> Form {
            Form { pattern: a.pattern + &b.pattern, text: a.text.zip(b.text).map(|(x, y)| x + &y) }
        }
        fn exact(t: &str) -> Form {
            Form { pattern: escape_pattern(t), text: Some(t.to_string()) }
        }
        fn any() -> Form {
            Form { pattern: ANY.to_string(), text: None }
        }
        fn any_number() -> Form {
            Form { pattern: NUMBER.to_string(), text: None }
        }
        // the arguments the message reads as numbers: a plural's, a selectordinal's, a `number` argument's
        fn numbers<'m>(parts: &'m [Part], out: &mut Vec<&'m str>) {
            for p in parts {
                match p {
                    Part::NumberArg(name) => out.push(name),
                    Part::Plural { name, cases, .. } => {
                        out.push(name);
                        cases.iter().for_each(|(_, m)| numbers(m, out));
                    }
                    Part::Select { cases, .. } => cases.iter().for_each(|(_, m)| numbers(m, out)),
                    Part::Text(_) | Part::Arg(_) | Part::Number => {}
                }
            }
        }
        fn one_of(forms: Vec<Form>) -> Form {
            let mut seen: Vec<Form> = Vec::new();
            for f in forms {
                if !seen.iter().any(|s| s.pattern == f.pattern) {
                    seen.push(f);
                }
            }
            if seen.len() == 1 {
                return seen.pop().unwrap_or_else(any);
            }
            let pattern = format!("(?:{})", seen.iter().map(|f| f.pattern.as_str()).collect::<Vec<_>>().join("|"));
            Form { pattern, text: None }
        }
        fn form(
            parts: &[Part],
            locale: &str,
            value: &dyn Fn(&str) -> Option<String>,
            numeric: &[&str],
            number: Option<Option<&str>>,
        ) -> Form {
            let mut out = exact("");
            for p in parts {
                let next = match p {
                    Part::Text(t) => exact(t),
                    Part::Arg(name) => match value(name) {
                        Some(v) => exact(&v),
                        None if numeric.contains(&name.as_str()) => any_number(),
                        None => any(),
                    },
                    Part::NumberArg(name) => value(name).map_or_else(any_number, |v| exact(&v)),
                    Part::Number => match number {
                        Some(Some(n)) => exact(n),
                        Some(None) => any_number(),
                        None => exact("#"),
                    },
                    Part::Plural { name, ordinal, offset, cases } => match value(name) {
                        Some(v) => match plural_case(cases, locale, *ordinal, *offset, &v) {
                            Some((case, shown)) => form(case, locale, value, numeric, Some(Some(&shown))),
                            None => form(select_case(cases, None), locale, value, numeric, Some(Some(&v))),
                        },
                        None => {
                            one_of(cases.iter().map(|(_, m)| form(m, locale, value, numeric, Some(None))).collect())
                        }
                    },
                    Part::Select { name, cases } => match value(name) {
                        Some(v) => form(select_case(cases, Some(&v)), locale, value, numeric, number),
                        None => one_of(cases.iter().map(|(_, m)| form(m, locale, value, numeric, number)).collect()),
                    },
                };
                out = join(out, next);
            }
            out
        }
        let mut numeric = Vec::new();
        numbers(&self.parts, &mut numeric);
        let f = form(&self.parts, locale, value, &numeric, None);
        match f.text {
            Some(t) => Words::Text(t),
            None => Words::Pattern(format!("^{}$", f.pattern)),
        }
    }
}

/// What a catalog key's message shows with the values a walk has, for a replay to expect of a node's words and name
/// (SPEC.md §4, Catalog): `values` gives each argument the walk knows, as its text (a sample of the binding, a value
/// of its data), in the catalog's language (`locale`, else the graph's). A message that is not ICU MessageFormat is
/// read as such a message was before: each `{name}` it has is its value, or any text. None where the catalog has no
/// such message.
pub fn catalog_words(g: &crate::graph::Graph, key: &str, values: &js::Object, locale: Option<&str>) -> Option<Words> {
    let raw = g.message(key)?;
    let value = |p: &str| values.get(p).filter(|v| !v.is_null()).map(js::to_js_string);
    let locale = locale.map_or_else(|| g.catalog_locale(), str::to_string);
    if let Ok(m) = parse(raw) {
        return Some(m.words(&locale, &value));
    }
    let mut parts = Vec::new();
    let mut rest = raw;
    while let Some(open) = rest.find('{') {
        let name_len = rest[open + 1..].find(|c: char| !(c.is_ascii_alphanumeric() || c == '_')).unwrap_or(0);
        if name_len > 0 && rest[open + 1 + name_len..].starts_with('}') {
            parts.push(Part::Text(rest[..open].to_string()));
            parts.push(Part::Arg(rest[open + 1..open + 1 + name_len].to_string()));
            rest = &rest[open + 2 + name_len..];
        } else {
            parts.push(Part::Text(rest[..=open].to_string()));
            rest = &rest[open + 1..];
        }
    }
    parts.push(Part::Text(rest.to_string()));
    Some(Message { parts }.words(&locale, &value))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn values<'a>(pairs: &'a [(&'a str, &'a str)]) -> impl Fn(&str) -> Option<String> + 'a {
        move |k| pairs.iter().find(|(n, _)| *n == k).map(|(_, v)| v.to_string())
    }

    fn shown(text: &str, locale: &str, pairs: &[(&str, &str)]) -> String {
        parse(text).expect("the message parses").format(locale, &values(pairs), &|p| format!("⟨{p}⟩"))
    }

    const FINDINGS: &str = "{count, plural, one {# finding} other {# findings}}";

    #[test]
    fn a_plural_chooses_by_the_languages_cldr_category() {
        assert_eq!(shown(FINDINGS, "en", &[("count", "1")]), "1 finding");
        assert_eq!(shown(FINDINGS, "en", &[("count", "9")]), "9 findings");
        assert_eq!(shown(FINDINGS, "en", &[("count", "0")]), "0 findings");
        // en: one is i = 1 and v = 0, so 1.0 is other; tr: one is n = 1
        assert_eq!(shown(FINDINGS, "en", &[("count", "1.0")]), "1.0 findings");
        assert_eq!(shown(FINDINGS, "tr", &[("count", "1.0")]), "1.0 finding");
        // Polish has few and many, and a case a language does not use is never chosen
        let pl = "{n, plural, one {# plik} few {# pliki} many {# plików} other {# pliku}}";
        assert_eq!(shown(pl, "pl", &[("n", "1")]), "1 plik");
        assert_eq!(shown(pl, "pl", &[("n", "3")]), "3 pliki");
        assert_eq!(shown(pl, "pl", &[("n", "5")]), "5 plików");
        assert_eq!(shown(pl, "pl", &[("n", "1.5")]), "1.5 pliku");
        assert_eq!(shown(pl, "en", &[("n", "3")]), "3 pliku");
        // a locale CLDR does not know reads every number as other
        assert_eq!(shown(FINDINGS, "not a locale", &[("count", "1")]), "1 findings");
    }

    #[test]
    fn an_exact_case_wins_and_the_offset_counts_from_it() {
        let m = "{n, plural, offset:1 =0 {nobody} =1 {{who}} one {{who} and # other} other {{who} and # others}}";
        assert_eq!(shown(m, "en", &[("n", "0"), ("who", "Ada")]), "nobody");
        assert_eq!(shown(m, "en", &[("n", "1"), ("who", "Ada")]), "Ada");
        assert_eq!(shown(m, "en", &[("n", "2"), ("who", "Ada")]), "Ada and 1 other");
        assert_eq!(shown(m, "en", &[("n", "5"), ("who", "Ada")]), "Ada and 4 others");
        assert_eq!(shown("{n, plural, =1.0 {just one} other {#}}", "en", &[("n", "1")]), "just one");
    }

    #[test]
    fn selectordinal_reads_the_ordinal_rules_and_select_the_text() {
        let m = "{n, selectordinal, one {#st} two {#nd} few {#rd} other {#th}}";
        let at = |n: &str| shown(m, "en", &[("n", n)]);
        assert_eq!(
            [at("1"), at("2"), at("3"), at("4"), at("11"), at("21"), at("112")],
            ["1st", "2nd", "3rd", "4th", "11th", "21st", "112th"]
        );
        assert_eq!(shown(m, "tr", &[("n", "1")]), "1th");
        let s = "{role, select, admin {Admin} owner {Owner} other {Member}}";
        assert_eq!(shown(s, "en", &[("role", "owner")]), "Owner");
        assert_eq!(shown(s, "en", &[("role", "guest")]), "Member");
        assert_eq!(shown(s, "en", &[]), "Member");
        // a # is the plural's number in the plural's own cases only, as ICU reads it: inside a select inside them, and
        // outside any plural, it is a #
        let nested = "{n, plural, one {# {kind, select, file {file} other {item #}}} other {# {kind, select, file {files} other {items}}}} #1";
        assert_eq!(shown(nested, "en", &[("n", "1"), ("kind", "file")]), "1 file #1");
        assert_eq!(shown(nested, "en", &[("n", "1"), ("kind", "x")]), "1 item # #1");
        assert_eq!(shown(nested, "en", &[("n", "4"), ("kind", "x")]), "4 items #1");
    }

    #[test]
    fn a_value_not_given_or_no_number_shows_other() {
        assert_eq!(shown(FINDINGS, "en", &[]), "⟨count⟩ findings");
        assert_eq!(shown(FINDINGS, "en", &[("count", "nine")]), "nine findings");
        assert_eq!(shown(FINDINGS, "en", &[("count", "1,000")]), "1,000 findings");
        assert_eq!(as_number("-2.50"), Some(-2.5));
        for t in ["", "-", "1.", ".5", "1e3", "+1", " 1", "0x10"] {
            assert_eq!(as_number(t), None, "{t:?}");
        }
    }

    #[test]
    fn apostrophes_quote_as_icu_reads_them() {
        assert_eq!(shown("It''s {n}", "en", &[("n", "1")]), "It's 1");
        assert_eq!(shown("Taha'nın {n}", "en", &[("n", "1")]), "Taha'nın 1");
        assert_eq!(shown("register('{ navigate }')", "en", &[]), "register({ navigate })");
        assert_eq!(shown("'{a}' and {a}", "en", &[("a", "x")]), "{a} and x");
        assert_eq!(shown("'{it''s}'", "en", &[]), "{it's}");
        assert_eq!(shown("{n, plural, other {'#' is #}}", "en", &[("n", "3")]), "# is 3");
        assert_eq!(shown("'# and '} {n}", "en", &[("n", "3")]), "'# and } {n}");
        assert_eq!(shown("a } b", "en", &[]), "a } b");
        assert_eq!(shown("open '{ to the end", "en", &[]), "open { to the end");
    }

    #[test]
    fn simple_types_write_the_value_and_names_may_have_spaces_around() {
        assert_eq!(
            shown(
                "{ n , number } / {d, date, short} / {x, number, ::currency/EUR}",
                "en",
                &[("n", "1234"), ("d", "today"), ("x", "5")]
            ),
            "1234 / today / 5"
        );
        assert_eq!(shown("{n, number, '{'#'}'}", "en", &[("n", "7")]), "7");
        let m = parse("{project} {count, plural, one {# finding in {where}} other {# findings}}").unwrap();
        assert_eq!(m.arguments(), [("project", ArgKind::Value), ("count", ArgKind::Plural), ("where", ArgKind::Value)]);
    }

    #[test]
    fn what_is_not_icu_messageformat_says_why() {
        let why = |t: &str| parse(t).unwrap_err();
        assert_eq!(why("{count"), "the argument {count is never closed with }");
        assert_eq!(
            why("{\"a\": 1}"),
            "an argument names nothing: { is followed by \"\"\", where a name is, such as {count}"
        );
        assert_eq!(why("{a b}"), "the argument {a is followed by \"b\", where a } or a , is");
        assert_eq!(why("{n, plural, one {# x}}"), "{n, plural} has no case other, which every plural has");
        assert_eq!(why("{n, select, a {x} a {y} other {z}}"), "{n, select}: its case a is given twice");
        assert_eq!(
            why("{n, choice, 0#none|1#one}"),
            "{n, choice}: choice is not a type of an argument (number, date, time, spellout, ordinal, duration, plural, selectordinal or select)"
        );
        assert_eq!(why("{n, plural, one # other {x}}"), "{n, plural}: its case one has no message in { }");
        assert_eq!(why("{n, plural, other {x}"), "{n, plural, ..} is never closed with }");
        assert_eq!(why("{n, plural, other {x"), "an argument is opened with { and never closed with }");
        assert_eq!(why("{n, plural}"), "{n, plural} gives no cases: a , and its cases follow plural");
        assert_eq!(why("{n, plural, offset: other {x}}"), "{n, plural}: its offset: is followed by no number");
        assert_eq!(why("{n, plural, = {x} other {y}}"), "{n, plural}: a case = is followed by no number");
    }

    #[test]
    fn a_replay_expects_the_form_a_known_count_chooses_and_any_form_of_one_not_known() {
        let words = |t: &str, pairs: &[(&str, &str)]| parse(t).unwrap().words("en", &values(pairs));
        let n = NUMBER;
        assert_eq!(words(FINDINGS, &[("count", "1")]), Words::Text("1 finding".into()));
        // a count not known is any number, so the message's forms are told from other words that end alike
        assert_eq!(words(FINDINGS, &[]), Words::Pattern(format!("^(?:{n} finding|{n} findings)$")));
        assert_eq!(
            words("{project} {count, plural, one {# finding} other {# findings}}", &[("project", "Shop (EU)")]),
            Words::Pattern(format!("^Shop \\(EU\\) (?:{n} finding|{n} findings)$"))
        );
        // a plain argument and a select not known are any text; a number argument and a plural's own argument, any
        // number
        assert_eq!(words("{project}: {count}", &[("project", "a.b")]), Words::Pattern("^a\\.b: .+?$".into()));
        assert_eq!(words("{count, number} left", &[]), Words::Pattern(format!("^{n} left$")));
        assert_eq!(words("{count, number, integer} left", &[("count", "4")]), Words::Text("4 left".into()));
        assert_eq!(
            words("{n, plural, offset:1 =0 {nobody} other {{who} and {n} in all}}", &[]),
            Words::Pattern(format!("^(?:nobody|.+? and {n} in all)$"))
        );
        assert_eq!(words("Plain words", &[]), Words::Text("Plain words".into()));
        // cases that read the same are one form, and a select not known is each of its cases
        assert_eq!(words("{n, plural, one {#} other {#}}", &[]), Words::Pattern(format!("^{n}$")));
        assert_eq!(words("{r, select, a {Admin} other {Member}}", &[]), Words::Pattern("^(?:Admin|Member)$".into()));
        assert_eq!(words("{r, select, a {Admin} other {Member}}", &[("r", "a")]), Words::Text("Admin".into()));
        assert_eq!(words("{n, plural, =0 {none} other {# left}}", &[("n", "0")]), Words::Text("none".into()));
        // a plural's value that is no number shows its other, as the page draws it
        assert_eq!(words(FINDINGS, &[("count", "some")]), Words::Text("some findings".into()));
    }

    // delurio's project.browse: a group of flows is named "3 flows" or "1 flow", and a row named "Edit this flow" is
    // another node, which a count not known no longer matches (it did when the count was any text)
    #[test]
    fn a_count_not_known_matches_a_number_and_nothing_else() {
        let Words::Pattern(p) = parse("{count, plural, one {# flow} other {# flows}}").unwrap().words("en", &|_| None)
        else {
            panic!("a pattern")
        };
        let re = regex::Regex::new(&p).expect("the pattern is one the regex crate reads too");
        for yes in
            ["3 flows", "1 flow", "12 flows", "1,234 flows", "1.234 flows", "1\u{a0}234 flows", "2.5 flows", "-1 flows"]
        {
            assert!(re.is_match(yes), "{yes} matches {p}");
        }
        for no in ["Edit this flow", "flows", " flows", "many flows", "1 2 flows", "3 flowsx", "3 flow 4"] {
            assert!(!re.is_match(no), "{no} does not match {p}");
        }
    }
}
