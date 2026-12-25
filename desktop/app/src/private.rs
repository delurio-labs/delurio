//! What a log line, a crash file and the copied diagnostics leave out: tokens, what a file holds, and whose home folder
//! a path is in. They are written without them, so that a person can send either to anybody.

use std::{path::Path, sync::LazyLock};

use regex::Regex;

/// What a token looks like, and what stands in its place.
const TOKENS: [(&str, &str); 6] = [
    // a private key, whole
    (r"(?s)-----BEGIN [^-]*PRIVATE KEY-----.*?(?:-----END [^-]*-----|\z)", "<secret>"),
    // the credentials in an address
    (r"(?i)([a-z][a-z0-9+.-]*://)[^/\s@]+@", "${1}<secret>@"),
    (r"(?i)\b(bearer|basic)\s+[^\s,;]+", "${1} <secret>"),
    // whatever something with such a name is set to
    (
        r"(?i)([\w-]*(?:token|secret|passwo?r?d|passphrase|api[_-]?key|access[_-]?key|private[_-]?key|credentials?|cookie|authorization)[\w-]*\s*[=:]\s*)[^\s,;&]+",
        "${1}<secret>",
    ),
    // by how their issuers begin them: GitHub, GitLab, npm, Anthropic and OpenAI, AWS, Slack, Google, and any JWT
    (r"\b(?:gh[a-z]_|github_pat_|glpat-|npm_|sk-|AKIA|ASIA|xox[a-z]-|AIza|eyJ)[\w.+/=-]{8,}", "<secret>"),
    // a long run of letters and digits, whatever it is
    (r"[A-Za-z0-9+/_=-]{32,}", "<secret>"),
];

/// Where people's home folders are.
const HOMES: &str = r"(?i)(?:/home/|/Users/|\b[a-z]:[\\/]+Users[\\/]+)[^/\\\s:]+";

static TOKEN_PATTERNS: LazyLock<Vec<(Regex, &'static str)>> =
    LazyLock::new(|| TOKENS.iter().filter_map(|(is, becomes)| Some((Regex::new(is).ok()?, *becomes))).collect());

static HOME_PATTERN: LazyLock<Option<Regex>> = LazyLock::new(|| Regex::new(HOMES).ok());

/// The words of a message, without what it quotes, tokens and home folders. A program quotes what it read: a parser the
/// text it stopped at, Rust the string that was cut in the middle of a letter.
pub(crate) fn scrubbed(text: &str) -> String {
    without_homes(&without_tokens(&without_quotes(text)))
}

/// The text without anybody's home folder.
pub(crate) fn without_homes(text: &str) -> String {
    without_home(text, std::env::home_dir().as_deref())
}

fn without_home(text: &str, home: Option<&Path>) -> String {
    // the person's own may be anywhere; one that is the root names nobody
    let own = home.filter(|home| home.parent().is_some()).and_then(Path::to_str);
    let text = own.map_or_else(|| text.to_owned(), |home| text.replace(home.trim_end_matches(['/', '\\']), "~"));
    match &*HOME_PATTERN {
        Some(pattern) => pattern.replace_all(&text, "~").into_owned(),
        None => text,
    }
}

fn without_tokens(text: &str) -> String {
    let mut text = text.to_owned();
    for (pattern, becomes) in &*TOKEN_PATTERNS {
        // a long word or a path is no token: that has digits too
        let is_run = *becomes == "<secret>" && pattern.as_str().starts_with("[A-Za-z0-9");
        text = pattern
            .replace_all(&text, |found: &regex::Captures<'_>| {
                let run = &found[0];
                if is_run && !(run.contains(|c: char| c.is_ascii_digit()) && run.contains(char::is_alphabetic)) {
                    return run.to_owned();
                }
                let mut said = String::new();
                found.expand(becomes, &mut said);
                said
            })
            .into_owned();
    }
    text
}

/// The text with all from its first quote to its last one left out: what is quoted may hold quotes itself.
fn without_quotes(text: &str) -> String {
    let is_quote = |c: char| matches!(c, '"' | '`');
    let Some(first) = text.find(is_quote) else { return text.to_owned() };
    match text.rfind(is_quote) {
        Some(last) if last > first => format!("{}\"…\"{}", &text[..first], &text[last + 1..]),
        // cut before it closes
        _ => format!("{}\"…", &text[..first]),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_pattern_is_one() {
        assert_eq!(TOKEN_PATTERNS.len(), TOKENS.len());
        assert!(HOME_PATTERN.is_some());
    }

    #[test]
    fn no_token_is_left() {
        // put together here, so that none stands in the code as a whole
        let body = "a1B2".repeat(9);
        for token in [
            format!("ghp_{body}"),
            format!("github_pat_{body}"),
            format!("npm_{body}"),
            format!("sk-ant-{body}"),
            format!("AKIA{}", "A1B2C3D4E5F6G7H8"),
            format!("eyJ{body}.eyJ{body}.{body}"),
            format!("{body}+/{body}=="),
            body.clone(),
        ] {
            for said in [format!("refused {token}"), format!("({token}), again"), format!("a/{token}/b")] {
                let left = scrubbed(&said);
                assert!(!left.contains(&token[..12]) && !left.contains(&body[..8]), "{said}: {left}");
            }
        }
        for (said, left) in [
            ("https://ali:hunter2@delur.io/x failed", "https://<secret>@delur.io/x failed"),
            ("Authorization: Bearer abc", "Authorization: <secret> <secret>"),
            ("DELURIO_TOKEN=abc, again", "DELURIO_TOKEN=<secret>, again"),
            ("password: hunter2", "password: <secret>"),
        ] {
            let got = scrubbed(said);
            assert!(!got.contains("hunter2") && !got.contains("abc"), "{got}");
            if !said.starts_with("Auth") {
                assert_eq!(got, left);
            }
        }
    }

    #[test]
    fn nothing_a_program_quotes_is_left() {
        for (said, left) in [
            ("byte index 5 is out of bounds of `id: \"pay\"\nsay: `x``", "byte index 5 is out of bounds of \"…\""),
            ("invalid type: string \"my text\", expected a map", "invalid type: string \"…\", expected a map"),
            ("cut in `id: pay", "cut in \"…"),
            ("nothing quoted", "nothing quoted"),
        ] {
            assert_eq!(scrubbed(said), left);
        }
    }

    #[test]
    fn no_path_says_whose_home_it_is_in() {
        let own = Path::new("/data/people/ayse");
        for (said, left) in [
            ("no /data/people/ayse/shop/a.yaml", "no ~/shop/a.yaml"),
            ("no /home/ali/shop: gone", "no ~/shop: gone"),
            ("no /Users/ali", "no ~"),
            (r"no C:\Users\ali\shop", r"no ~\shop"),
            ("no /srv/shop", "no /srv/shop"),
        ] {
            assert_eq!(without_home(said, Some(own)), left);
        }
        assert_eq!(without_home("/srv/shop", Some(Path::new("/"))), "/srv/shop");
    }

    #[test]
    fn plain_words_stay() {
        for said in
            ["the language server ended: exit status 1", "delurio-desktop 0.1.0", "gpui_renderer_wgpu::renderer_of_it"]
        {
            assert_eq!(scrubbed(said), said);
        }
    }
}
