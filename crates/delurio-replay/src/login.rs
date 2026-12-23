//! `delurio login`, `whoami` and `logout` (F(cli.login)): QAuth's authorization code with PKCE, as a public client
//! named by its metadata document, for a token bound to the panel's address for this command line.

use std::io::{BufRead, IsTerminal, Read, Write};
use std::net::{Ipv4Addr, TcpListener, TcpStream};
use std::sync::mpsc;
use std::time::{Duration, Instant};

use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use serde::Deserialize;
use sha2::{Digest, Sha256};
use url::Url;

use crate::keep::{Keep, SignIn};
use crate::panel::{NoAnswer, Panel, is_safe};

/// how long a sign-in waits for its person (F(cli.login) `GAVE_UP`)
const WAIT: Duration = Duration::from_secs(600);

/// Why nobody is signed in.
#[derive(Debug, thiserror::Error)]
pub enum LoginError {
    /// QAuth or the person said no
    #[error("{0}")]
    Refused(String),
    /// no sign-in is kept, or it no longer works
    #[error("nobody is signed in: run delurio login")]
    Nobody,
    /// nothing answered
    #[error(transparent)]
    NoAnswer(#[from] NoAnswer),
    /// the machine could not keep or read a sign-in
    #[error("the sign-in could not be kept: {0}")]
    Keep(#[from] std::io::Error),
}

fn refused<T>(why: impl Into<String>) -> Result<T, LoginError> {
    Err(LoginError::Refused(why.into()))
}

/// QAuth's realm, as its discovery document says it.
#[derive(Debug, Clone, Deserialize)]
struct Realm {
    issuer: String,
    authorization_endpoint: String,
    token_endpoint: String,
    #[serde(default)]
    revocation_endpoint: Option<String>,
}

#[derive(Deserialize)]
struct Tokens {
    access_token: String,
    #[serde(default)]
    refresh_token: Option<String>,
}

/// 32 random bytes of the system's, as text
fn random() -> String {
    let mut bytes = [0; 32];
    getrandom::fill(&mut bytes).expect("the system gives random bytes");
    URL_SAFE_NO_PAD.encode(bytes)
}

fn realm_at(panel: &Panel, issuer: &str) -> Result<Realm, LoginError> {
    let found = panel.get(&format!("{issuer}/.well-known/openid-configuration"), None)?;
    let safe = |a: &str| Url::parse(a).is_ok_and(|u| is_safe(&u));
    match found.read::<Realm>() {
        // the document must be the issuer's own (RFC 8414 §3.3), and send nothing in the clear
        Some(r)
            if r.issuer == issuer
                && safe(&r.authorization_endpoint)
                && safe(&r.token_endpoint)
                && r.revocation_endpoint.as_deref().is_none_or(safe) =>
        {
            Ok(r)
        }
        _ => refused(format!("{issuer} does not describe itself as a sign-in this delurio can use")),
    }
}

/// The realm the panel takes tokens of (RFC 9728).
fn realm(panel: &Panel) -> Result<Realm, LoginError> {
    #[derive(Deserialize)]
    struct Resource {
        resource: String,
        authorization_servers: Vec<String>,
    }
    let at = format!("{}/.well-known/oauth-protected-resource/cli", panel.origin);
    let said = panel.get(&at, None)?.read::<Resource>().filter(|r| r.resource == panel.resource());
    match said.as_ref().and_then(|r| r.authorization_servers.first()) {
        Some(issuer) if Url::parse(issuer).is_ok_and(|u| is_safe(&u)) => realm_at(panel, issuer.trim_end_matches('/')),
        _ => refused(format!("{} does not say where to sign in: it may not take this command line yet", panel.origin)),
    }
}

/// One sign-in under way.
struct Attempt {
    verifier: String,
    state: String,
    redirect: String,
}

impl Attempt {
    fn new(redirect: String) -> Self {
        Self { verifier: random(), state: random(), redirect }
    }

    fn address(&self, panel: &Panel, realm: &Realm) -> Result<Url, LoginError> {
        let challenge = URL_SAFE_NO_PAD.encode(Sha256::digest(self.verifier.as_bytes()));
        let Ok(mut url) = Url::parse(&realm.authorization_endpoint) else { return refused("the realm has no address") };
        url.query_pairs_mut()
            .append_pair("response_type", "code")
            .append_pair("client_id", &panel.client_id())
            .append_pair("redirect_uri", &self.redirect)
            .append_pair("resource", &panel.resource())
            .append_pair("state", &self.state)
            .append_pair("code_challenge", &challenge)
            .append_pair("code_challenge_method", "S256");
        Ok(url)
    }

    fn exchange(&self, panel: &Panel, realm: &Realm, code: &str) -> Result<Tokens, LoginError> {
        // a code is spent once: this is never sent again
        let answer = panel.post_form(
            &realm.token_endpoint,
            &[
                ("grant_type", "authorization_code"),
                ("code", code),
                ("redirect_uri", &self.redirect),
                ("client_id", &panel.client_id()),
                ("code_verifier", &self.verifier),
                ("resource", &panel.resource()),
            ],
        )?;
        let why = answer.text("error").unwrap_or("no reason").to_string();
        match answer.is_ok().then(|| answer.read::<Tokens>()).flatten() {
            Some(t) => Ok(t),
            None => {
                refused(format!("QAuth did not take the code ({why}): it is another sign-in's, was used or ran out"))
            }
        }
    }
}

/// Whether this machine can open a browser its person sees.
fn has_browser(env: impl Fn(&str) -> bool) -> bool {
    let remote = env("SSH_CONNECTION") || env("SSH_TTY") || env("CI");
    !remote && (cfg!(any(windows, target_os = "macos")) || env("DISPLAY") || env("WAYLAND_DISPLAY"))
}

fn open_browser(url: &Url) -> bool {
    // the address goes as one argument, never through a shell
    let (program, args): (&str, &[&str]) = if cfg!(target_os = "macos") {
        ("open", &[])
    } else if cfg!(windows) {
        ("rundll32", &["url.dll,FileProtocolHandler"])
    } else {
        ("xdg-open", &[])
    };
    let mut command = std::process::Command::new(program);
    command.args(args).arg(url.as_str());
    command.stdin(std::process::Stdio::null()).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null());
    command.spawn().is_ok()
}

enum Came {
    Code(String),
    Error(String),
    /// something else asked: a favicon, another sign-in's state, a page that guesses at ports
    Other,
}

/// What a request to the loopback port brings, held to this sign-in's state and realm (RFC 9207).
fn came(target: &str, state: &str, issuer: &str) -> Came {
    let Ok(url) = Url::parse(&format!("http://127.0.0.1{target}")) else { return Came::Other };
    let of = |name: &str| url.query_pairs().find(|(k, _)| k == name).map(|(_, v)| v.into_owned());
    if url.path() != "/callback" || of("state").as_deref() != Some(state) || of("iss").is_some_and(|i| i != issuer) {
        return Came::Other;
    }
    match (of("code"), of("error")) {
        (Some(code), None) => Came::Code(code),
        (_, Some(error)) => Came::Error(of("error_description").unwrap_or(error)),
        _ => Came::Other,
    }
}

fn target_of(stream: &mut TcpStream) -> Option<String> {
    stream.set_read_timeout(Some(Duration::from_secs(5))).ok()?;
    let mut head = Vec::new();
    let mut chunk = [0; 2048];
    while !head.windows(4).any(|w| w == b"\r\n\r\n") && head.len() < 16 * 1024 {
        match stream.read(&mut chunk).ok()? {
            0 => break,
            n => head.extend_from_slice(&chunk[..n]),
        }
    }
    let head = String::from_utf8(head).ok()?;
    let mut first = head.lines().next()?.split(' ');
    (first.next() == Some("GET")).then(|| first.next().map(str::to_string)).flatten()
}

fn page(stream: &mut TcpStream, status: &str, words: &str) {
    let body = format!("<!doctype html><meta charset=utf-8><title>delurio</title><p>{words}</p>");
    let _ = write!(
        stream,
        "HTTP/1.1 {status}\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nCache-Control: no-store\r\n\
         Referrer-Policy: no-referrer\r\nContent-Security-Policy: default-src 'none'\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
}

/// Waits on the loopback port for the browser to come back with a code.
fn wait_here(listener: &TcpListener, state: &str, issuer: &str, wait: Duration) -> Result<String, LoginError> {
    listener.set_nonblocking(true)?;
    let until = Instant::now() + wait;
    while Instant::now() < until {
        let Ok((mut stream, _)) = listener.accept() else {
            std::thread::sleep(Duration::from_millis(50));
            continue;
        };
        let _ = stream.set_nonblocking(false);
        match target_of(&mut stream).map_or(Came::Other, |t| came(&t, state, issuer)) {
            Came::Code(code) => {
                page(&mut stream, "200 OK", "You can close this page and go back to the terminal.");
                return Ok(code);
            }
            Came::Error(why) => {
                page(&mut stream, "200 OK", "The sign-in was not completed. The terminal says why.");
                return refused(format!("not signed in: {why}"));
            }
            Came::Other => page(&mut stream, "404 Not Found", "There is nothing here."),
        }
    }
    refused("not signed in: 10 minutes passed with no answer")
}

/// The code of what was pasted, `<code>.<state>` as the panel's page shows it.
fn pasted_code(pasted: &str, state: &str) -> Option<String> {
    let (code, its) = pasted.trim().rsplit_once('.')?;
    (its == state && !code.is_empty()).then(|| code.to_string())
}

fn wait_for_paste(state: &str) -> Result<String, LoginError> {
    let (tx, rx) = mpsc::channel();
    // a read of the terminal cannot be given a time: its thread ends with the process
    std::thread::spawn(move || {
        let mut line = String::new();
        let _ = std::io::stdin().lock().read_line(&mut line);
        let _ = tx.send(line);
    });
    match rx.recv_timeout(WAIT) {
        Ok(line) if line.trim().is_empty() => refused("not signed in: no code was pasted"),
        Ok(line) => match pasted_code(&line, state) {
            Some(code) => Ok(code),
            None => refused("not signed in: that code is not of this sign-in"),
        },
        Err(_) => refused("not signed in: 10 minutes passed with no code"),
    }
}

/// Takes a grant back at QAuth (RFC 7009), or says why it was not: no answer, or a refusal. QAuth 0.3.1 refuses every
/// client with no secret, which this one is.
fn revoke(panel: &Panel, realm: &Realm, token: &str) -> Result<(), String> {
    let Some(at) = &realm.revocation_endpoint else { return Err(format!("{} has no way to", realm.issuer)) };
    let form = [("token", token), ("token_type_hint", "refresh_token"), ("client_id", &panel.client_id())];
    match panel.post_form(at, &form) {
        Ok(a) if a.is_ok() => Ok(()),
        Ok(a) => Err(format!("{} refused with {}", realm.issuer, a.status)),
        Err(e) => Err(e.to_string()),
    }
}

/// The access token of the person signed in here: the refresh token is spent for it, and the next one kept.
///
/// # Errors
/// When nobody is, or QAuth does not answer.
pub fn access_token(panel: &Panel, keep: &Keep) -> Result<String, LoginError> {
    let _held = keep.lock()?;
    let kept = keep.get(&panel.origin).ok_or(LoginError::Nobody)?;
    let realm = realm_at(panel, &kept.issuer)?;
    let answer = panel.post_form(
        &realm.token_endpoint,
        &[
            ("grant_type", "refresh_token"),
            ("refresh_token", &kept.refresh_token),
            ("client_id", &panel.client_id()),
            ("resource", &panel.resource()),
        ],
    )?;
    if answer.text("error") == Some("invalid_grant") {
        // revoked or run out: what is kept is of no use to anyone
        keep.remove(&panel.origin)?;
        return Err(LoginError::Nobody);
    }
    let status = answer.status;
    match answer.is_ok().then(|| answer.read::<Tokens>()).flatten() {
        Some(tokens) => {
            if let Some(refresh_token) = tokens.refresh_token {
                keep.put(&panel.origin, &SignIn { issuer: kept.issuer, refresh_token })?;
            }
            Ok(tokens.access_token)
        }
        None => refused(format!("QAuth answered {status} when asked for a fresh token: try again")),
    }
}

/// who a token's person is, as the panel says it (their name), if it does
fn account(panel: &Panel, token: &str) -> Option<String> {
    let a =
        panel.get(&format!("{}/cli/account", panel.origin), Some(token)).ok().filter(super::panel::Answer::is_ok)?;
    a.text("name").map(str::to_string)
}

fn who(panel: &Panel, token: &str) -> String {
    account(panel, token).map_or_else(|| "signed in".into(), |name| format!("signed in as {name}"))
}

fn sign_in(panel: &Panel, keep: &Keep, browser: bool) -> Result<String, LoginError> {
    let realm = realm(panel)?;
    let (attempt, code) = if browser {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))?;
        let attempt = Attempt::new(format!("http://127.0.0.1:{}/callback", listener.local_addr()?.port()));
        let address = attempt.address(panel, &realm)?;
        if open_browser(&address) {
            eprintln!("Your browser is open at delurio's sign-in. If it is not, open this address:\n\n  {address}\n");
        } else {
            eprintln!("Open this address in a browser on this machine:\n\n  {address}\n");
        }
        let code = wait_here(&listener, &attempt.state, &realm.issuer, WAIT)?;
        (attempt, code)
    } else {
        let attempt = Attempt::new(format!("{}/cli/code", panel.origin));
        eprintln!(
            "Open this address on any device, sign in, and paste the code it shows here within a minute:\n\n  {}\n",
            attempt.address(panel, &realm)?
        );
        eprint!("Code: ");
        let code = wait_for_paste(&attempt.state)?;
        (attempt, code)
    };
    let tokens = attempt.exchange(panel, &realm, &code)?;
    let Some(refresh_token) = tokens.refresh_token else {
        return refused(
            "QAuth gave nothing to keep the sign-in with: leave \"Remember this decision\" ticked on the consent page, and run delurio login again",
        );
    };
    let _held = keep.lock()?;
    let before = keep.get(&panel.origin);
    let place =
        match keep.put(&panel.origin, &SignIn { issuer: realm.issuer.clone(), refresh_token: refresh_token.clone() }) {
            Ok(place) => place,
            Err(e) => {
                // one that cannot be kept is not left standing at QAuth
                let _ = revoke(panel, &realm, &refresh_token);
                return Err(e.into());
            }
        };
    if let Some(old) = before.filter(|b| b.issuer == realm.issuer) {
        // where QAuth does not, the older one runs out by itself: this machine has forgotten it
        let _ = revoke(panel, &realm, &old.refresh_token);
    }
    Ok(format!("{} at {}\nkept in {place}", who(panel, &tokens.access_token), panel.origin))
}

fn sign_out(panel: &Panel, keep: &Keep) -> Result<String, LoginError> {
    let _held = keep.lock()?;
    let Some(kept) = keep.get(&panel.origin) else {
        return Ok(format!("no sign-in to {} is kept on this machine", panel.origin));
    };
    let taken_back =
        realm_at(panel, &kept.issuer).map_err(|e| e.to_string()).and_then(|r| revoke(panel, &r, &kept.refresh_token));
    keep.remove(&panel.origin)?;
    match taken_back {
        Ok(()) => Ok(format!("signed out of {}: no sign-in is kept on this machine", panel.origin)),
        Err(why) => refused(format!(
            "signed out on this machine, but the grant was not taken back ({why}) and may still stand until it runs out: to end it now, sign out everywhere at {}/ui/account",
            kept.issuer.trim_end_matches('/')
        )),
    }
}

/// `delurio login`'s usage
pub const LOGIN_USAGE: &str = "  delurio login [--no-browser]
    sign in to delurio, for delurio replay; --no-browser prints an address to open on another device
  delurio whoami | logout
    say who is signed in; sign out and forget the sign-in";

/// `delurio login`, `whoami` and `logout`: the exit code.
pub fn login_main(command: &str, args: &[String]) -> i32 {
    let no_browser = args.iter().any(|a| a == "--no-browser");
    if let Some(odd) = args.iter().find(|a| command != "login" || *a != "--no-browser") {
        eprintln!("delurio {command}: {odd} is not known here\n{LOGIN_USAGE}");
        return 1;
    }
    let done = Panel::of_environment().map_err(LoginError::Refused).and_then(|panel| {
        let keep = Keep::of_environment();
        match command {
            "login" => {
                let browser = !no_browser && has_browser(|n| std::env::var_os(n).is_some());
                if !browser && !std::io::stdin().is_terminal() {
                    return refused("not signed in: with no browser, delurio login needs a terminal to paste the code into. A CI job does not sign in: delurio replay uses its CI's own token");
                }
                sign_in(&panel, &keep, browser)
            }
            "logout" => sign_out(&panel, &keep),
            _ => access_token(&panel, &keep).map(|t| format!("{} at {}", who(&panel, &t), panel.origin)),
        }
    });
    match done {
        Ok(said) => {
            let _ = writeln!(std::io::stdout().lock(), "{said}");
            0
        }
        Err(e) => {
            eprintln!("delurio {command}: {e}");
            1
        }
    }
}

#[cfg(all(test, unix))]
mod tests {
    use std::sync::{Arc, Mutex};

    use super::*;
    use crate::testing::Folder;

    /// A panel and its realm on one port, as QAuth answers: a code is good once and with its verifier, a refresh token
    /// is good once, and a revoked one is not good.
    #[derive(Default)]
    struct Stand {
        challenge: String,
        refresh: Option<u32>,
        next: u32,
        silent: bool,
        asked: Vec<String>,
    }

    fn stand() -> (Panel, Arc<Mutex<Stand>>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let origin = format!("http://127.0.0.1:{}", listener.local_addr().unwrap().port());
        let state = Arc::new(Mutex::new(Stand::default()));
        let (s, o) = (state.clone(), origin.clone());
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let mut stream = stream.unwrap();
                let mut head = Vec::new();
                let mut byte = [0];
                while !head.ends_with(b"\r\n\r\n") && stream.read(&mut byte).unwrap_or(0) == 1 {
                    head.push(byte[0]);
                }
                let head = String::from_utf8(head).unwrap().to_lowercase();
                let length =
                    head.lines().find_map(|l| l.strip_prefix("content-length: ")).map_or(0, |n| n.parse().unwrap());
                let mut body = vec![0; length];
                stream.read_exact(&mut body).unwrap();
                let form: BTreeMap = url::form_urlencoded::parse(&body).into_owned().collect();
                let path = head.split(' ').nth(1).unwrap_or_default().to_string();
                let mut s = s.lock().unwrap();
                s.asked.push(path.clone());
                let (status, answer) = s.answer(&path, &form, &o);
                let answer = answer.to_string();
                let _ = write!(
                    stream,
                    "HTTP/1.1 {status} X\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{answer}",
                    answer.len()
                );
            }
        });
        (Panel::at(&origin).unwrap(), state)
    }
    type BTreeMap = std::collections::BTreeMap<String, String>;

    impl Stand {
        fn answer(&mut self, path: &str, form: &BTreeMap, o: &str) -> (u16, serde_json::Value) {
            use serde_json::json;
            let given = |s: &mut Self| {
                s.next += 1;
                s.refresh = Some(s.next);
                (200, json!({ "access_token": format!("a{}", s.next), "refresh_token": format!("r{}", s.next) }))
            };
            match path {
                "/.well-known/oauth-protected-resource/cli" => {
                    (200, json!({ "resource": format!("{o}/cli"), "authorization_servers": [o] }))
                }
                "/.well-known/openid-configuration" => (
                    200,
                    json!({ "issuer": o, "authorization_endpoint": format!("{o}/authorize"), "token_endpoint": format!("{o}/token"), "revocation_endpoint": format!("{o}/revoke") }),
                ),
                "/revoke" if self.silent => (503, json!({})),
                "/revoke" => {
                    self.refresh = None;
                    (200, json!({}))
                }
                "/token" if form["grant_type"] == "authorization_code" => {
                    let its = URL_SAFE_NO_PAD.encode(Sha256::digest(form["code_verifier"].as_bytes()));
                    if form["code"] == "c1" && its == self.challenge {
                        given(self)
                    } else {
                        (400, json!({ "error": "invalid_grant" }))
                    }
                }
                "/token" => {
                    let good = self.refresh.is_some_and(|r| form["refresh_token"] == format!("r{r}"));
                    if good { given(self) } else { (400, json!({ "error": "invalid_grant" })) }
                }
                "/cli/account" => (200, json!({ "name": "Ada" })),
                _ => (404, json!({})),
            }
        }
    }

    fn signed_in(panel: &Panel, state: &Arc<Mutex<Stand>>) -> SignIn {
        let mut s = state.lock().unwrap();
        s.next += 1;
        s.refresh = Some(s.next);
        SignIn { issuer: panel.origin.clone(), refresh_token: format!("r{}", s.next) }
    }

    #[test]
    fn the_request_names_the_client_the_resource_and_a_challenge() {
        let (panel, state) = stand();
        let realm = realm(&panel).unwrap();
        let attempt = Attempt::new("http://127.0.0.1:9/callback".into());
        let url = attempt.address(&panel, &realm).unwrap();
        let q: BTreeMap = url.query_pairs().into_owned().collect();
        assert_eq!(q["client_id"], format!("{}/cli/client", panel.origin));
        assert_eq!(q["resource"], format!("{}/cli", panel.origin));
        assert_eq!((q["code_challenge_method"].as_str(), q["state"].len()), ("S256", 43));
        assert!(!url.as_str().contains(&attempt.verifier));
        state.lock().unwrap().challenge = q["code_challenge"].clone();
        assert!(attempt.exchange(&panel, &realm, "c1").is_ok());
        // another sign-in's code, with this one's verifier
        let other = Attempt::new("http://127.0.0.1:9/callback".into());
        assert!(matches!(other.exchange(&panel, &realm, "c1"), Err(LoginError::Refused(_))));
    }

    #[test]
    fn each_refresh_token_is_spent_once_and_the_next_one_kept() {
        let (f, (panel, state)) = (Folder::with(&[]), stand());
        let keep = Keep::in_folder(f.path("c"));
        assert!(matches!(access_token(&panel, &keep), Err(LoginError::Nobody)));
        keep.put(&panel.origin, &signed_in(&panel, &state)).unwrap();
        // commands at the same moment: each waits for the one before, or QAuth would end the sign-in
        std::thread::scope(|s| {
            for _ in 0..4 {
                s.spawn(|| access_token(&panel, &Keep::in_folder(f.path("c"))).unwrap());
            }
        });
        // revoked elsewhere: nobody, and nothing left
        state.lock().unwrap().refresh = None;
        assert!(matches!(access_token(&panel, &keep), Err(LoginError::Nobody)));
        assert_eq!(keep.get(&panel.origin), None);
    }

    #[test]
    fn signing_out_keeps_nothing_whether_or_not_qauth_answers() {
        let (f, (panel, state)) = (Folder::with(&[]), stand());
        let keep = Keep::in_folder(f.path("c"));
        assert!(sign_out(&panel, &keep).unwrap().contains("no sign-in"));
        keep.put(&panel.origin, &signed_in(&panel, &state)).unwrap();
        assert!(sign_out(&panel, &keep).is_ok());
        assert_eq!((keep.get(&panel.origin), state.lock().unwrap().refresh), (None, None));
        keep.put(&panel.origin, &signed_in(&panel, &state)).unwrap();
        state.lock().unwrap().silent = true;
        // it answered, and says so: never "did not answer"
        let Err(LoginError::Refused(why)) = sign_out(&panel, &keep) else { panic!("signed out at QAuth") };
        assert!(why.contains("refused with 503") && why.contains("/ui/account"), "{why}");
        assert_eq!(keep.get(&panel.origin), None);
    }

    #[test]
    fn only_this_sign_in_s_answer_is_taken() {
        let is_code = |t: &str| matches!(came(t, "s1", "https://id.test"), Came::Code(c) if c == "c");
        assert!(is_code("/callback?code=c&state=s1&iss=https%3A%2F%2Fid.test"));
        assert!(is_code("/callback?code=c&state=s1"));
        for t in [
            "/callback?code=c&state=s2",
            "/callback?code=c",
            "/callback?code=c&state=s1&iss=https%3A%2F%2Fevil.test",
            "/?code=c&state=s1",
            "/callback?state=s1",
            "//x",
        ] {
            assert!(matches!(came(t, "s1", "https://id.test"), Came::Other), "{t}");
        }
        assert!(
            matches!(came("/callback?error=access_denied&state=s1", "s1", "x"), Came::Error(e) if e == "access_denied")
        );
        assert_eq!(pasted_code(" a.b.s1\n", "s1").as_deref(), Some("a.b"));
        for p in ["a.s2", "a", ".s1", ""] {
            assert_eq!(pasted_code(p, "s1"), None, "{p}");
        }
    }

    #[test]
    fn the_loopback_port_waits_past_what_is_not_its_answer() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let at = listener.local_addr().unwrap();
        let ask = std::thread::spawn(move || {
            ["/favicon.ico", "/callback?code=x&state=no", "/callback?code=c9&state=s1"].map(|t| {
                let mut c = TcpStream::connect(at).unwrap();
                write!(c, "GET {t} HTTP/1.1\r\nHost: x\r\n\r\n").unwrap();
                let mut said = String::new();
                c.read_to_string(&mut said).unwrap();
                said.split(' ').nth(1).unwrap().to_string()
            })
        });
        assert_eq!(wait_here(&listener, "s1", "i", Duration::from_secs(20)).unwrap(), "c9");
        assert_eq!(ask.join().unwrap(), ["404", "404", "200"]);
        assert!(wait_here(&listener, "s1", "i", Duration::from_millis(80)).is_err());
    }

    #[test]
    fn a_session_with_no_screen_has_no_browser() {
        assert!(!has_browser(|n| n == "SSH_CONNECTION" || n == "DISPLAY"));
        assert_eq!(has_browser(|_| false), cfg!(target_os = "macos"));
        assert!(has_browser(|n| n == "DISPLAY"));
    }
}
