//! delurio's panel and its realm, as this command line meets them over HTTPS.

use std::io::Read;
use std::sync::Arc;
use std::time::Duration;

use serde::de::DeserializeOwned;
use ureq::Agent;
use ureq::tls::{RootCerts, TlsConfig};
use url::{Host, Url};

/// the panel, unless `DELURIO_PANEL` names another
const PANEL: &str = "https://app.delur.io";
/// the most of an answer that is read
const MAX_ANSWER: u64 = 1024 * 1024;

/// Whether a URL is of this very machine, the one place plain http is taken.
pub fn is_loopback(url: &Url) -> bool {
    match url.host() {
        Some(Host::Domain(d)) => d == "localhost" || d.ends_with(".localhost"),
        Some(Host::Ipv4(ip)) => ip.is_loopback(),
        Some(Host::Ipv6(ip)) => ip.is_loopback(),
        None => false,
    }
}

/// Whether a request may go there: https, or http on this machine.
pub fn is_safe(url: &Url) -> bool {
    url.scheme() == "https" || (url.scheme() == "http" && is_loopback(url))
}

/// An answer: its status, and its body when it is JSON.
#[derive(Debug)]
pub struct Answer {
    /// the HTTP status
    pub status: u16,
    /// the JSON body, or null
    pub body: serde_json::Value,
}

impl Answer {
    /// whether it is a 2xx
    pub fn is_ok(&self) -> bool {
        (200..300).contains(&self.status)
    }
    /// a text of its body
    pub fn text(&self, key: &str) -> Option<&str> {
        self.body.get(key)?.as_str()
    }
    /// its body as a type, or None where it is not one
    pub fn read<T: DeserializeOwned>(self) -> Option<T> {
        serde_json::from_value(self.body).ok()
    }
}

/// Why no answer came: the host and the reason, never a token.
#[derive(Debug, thiserror::Error)]
#[error("{host} did not answer: {why}")]
pub struct NoAnswer {
    host: String,
    why: String,
}

/// The panel this command line talks to.
#[derive(Clone)]
pub struct Panel {
    /// its origin, with no slash at its end
    pub origin: String,
    agent: Agent,
}

fn agent() -> Agent {
    let tls = TlsConfig::builder()
        .unversioned_rustls_crypto_provider(Arc::new(rustls::crypto::aws_lc_rs::default_provider()))
        .root_certs(RootCerts::PlatformVerifier)
        .build();
    Agent::config_builder()
        .tls_config(tls)
        .timeout_global(Some(Duration::from_secs(60)))
        .timeout_connect(Some(Duration::from_secs(15)))
        .http_status_as_error(false)
        // a token goes where it was sent and nowhere a redirect says
        .max_redirects(0)
        .user_agent(concat!("delurio/", env!("CARGO_PKG_VERSION")))
        .build()
        .into()
}

impl Panel {
    /// The panel of this environment.
    ///
    /// # Errors
    /// When `DELURIO_PANEL` is no https origin.
    pub fn of_environment() -> Result<Self, String> {
        Self::at(&std::env::var("DELURIO_PANEL").ok().filter(|p| !p.is_empty()).unwrap_or_else(|| PANEL.into()))
    }

    /// The panel at an address.
    ///
    /// # Errors
    /// When it is no https origin (http is taken on this machine alone).
    pub fn at(address: &str) -> Result<Self, String> {
        let url = Url::parse(address).ok().filter(is_safe);
        let url = url.filter(|u| u.path() == "/" && u.query().is_none() && u.username().is_empty());
        match url {
            Some(u) => Ok(Self { origin: u.origin().ascii_serialization(), agent: agent() }),
            None => Err(format!("DELURIO_PANEL is an https origin such as {PANEL}, not {address}")),
        }
    }

    /// This command line's client metadata document, which is its client id at QAuth (D:readCliClient).
    pub fn client_id(&self) -> String {
        format!("{}/cli/client", self.origin)
    }
    /// The resource its tokens are for (RFC 8707).
    pub fn resource(&self) -> String {
        format!("{}/cli", self.origin)
    }

    fn answered(url: &str, got: Result<ureq::http::Response<ureq::Body>, ureq::Error>) -> Result<Answer, NoAnswer> {
        let host = Url::parse(url).ok().and_then(|u| u.host_str().map(str::to_string)).unwrap_or_default();
        let mut got = got.map_err(|e| NoAnswer { host: host.clone(), why: e.to_string() })?;
        let status = got.status().as_u16();
        let mut text = Vec::new();
        let read = got.body_mut().as_reader().take(MAX_ANSWER).read_to_end(&mut text);
        read.map_err(|e| NoAnswer { host, why: e.to_string() })?;
        Ok(Answer { status, body: serde_json::from_slice(&text).unwrap_or_default() })
    }

    /// GET, with a bearer token where one is given.
    ///
    /// # Errors
    /// When nothing answered.
    pub fn get(&self, url: &str, bearer: Option<&str>) -> Result<Answer, NoAnswer> {
        let mut ask = self.agent.get(url).header("accept", "application/json");
        if let Some(token) = bearer {
            ask = ask.header("authorization", format!("Bearer {token}"));
        }
        Self::answered(url, ask.call())
    }

    /// PUT of JSON with a bearer token.
    ///
    /// # Errors
    /// When nothing answered.
    pub fn put_json(&self, url: &str, bearer: &str, body: &serde_json::Value) -> Result<Answer, NoAnswer> {
        let ask = self.agent.put(url).header("accept", "application/json");
        let ask = ask.header("authorization", format!("Bearer {bearer}")).header("content-type", "application/json");
        Self::answered(url, ask.send(body.to_string()))
    }

    /// GET of a file of at most `most` bytes, whole, with a bearer token. It is given ten minutes.
    ///
    /// # Errors
    /// When it did not come, or is larger.
    pub fn download(&self, url: &str, bearer: &str, most: u64) -> Result<Vec<u8>, String> {
        let ask = self.agent.get(url).config().timeout_global(Some(Duration::from_secs(600))).build();
        let mut got = ask.header("authorization", format!("Bearer {bearer}")).call().map_err(|e| e.to_string())?;
        if !got.status().is_success() {
            return Err(format!("the panel answered {}", got.status().as_u16()));
        }
        crate::engine::read_whole(got.body_mut().as_reader(), most).map_err(|e| e.to_string())
    }

    /// POST of a form, as an OAuth endpoint takes it.
    ///
    /// # Errors
    /// When nothing answered.
    pub fn post_form(&self, url: &str, form: &[(&str, &str)]) -> Result<Answer, NoAnswer> {
        let body = url::form_urlencoded::Serializer::new(String::new()).extend_pairs(form).finish();
        let ask = self.agent.post(url).header("accept", "application/json");
        Self::answered(url, ask.header("content-type", "application/x-www-form-urlencoded").send(body))
    }

    /// POST of JSON with a bearer token.
    ///
    /// # Errors
    /// When nothing answered.
    pub fn post_json(&self, url: &str, bearer: &str, body: &serde_json::Value) -> Result<Answer, NoAnswer> {
        let ask = self.agent.post(url).header("accept", "application/json");
        let ask = ask.header("authorization", format!("Bearer {bearer}")).header("content-type", "application/json");
        Self::answered(url, ask.send(body.to_string()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_panel_is_an_https_origin_or_one_of_this_machine() {
        for good in ["https://app.delur.io", "https://app.delur.io/", "http://localhost:5173", "http://127.0.0.1:1"] {
            assert!(Panel::at(good).is_ok(), "{good}");
        }
        for bad in [
            "http://app.delur.io",
            "https://app.delur.io/x",
            "app.delur.io",
            "https://a@app.delur.io",
            "ftp://localhost",
        ] {
            assert!(Panel::at(bad).is_err(), "{bad}");
        }
        assert_eq!(Panel::at("https://app.delur.io/").unwrap().client_id(), "https://app.delur.io/cli/client");
    }
}
