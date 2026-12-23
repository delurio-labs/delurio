//! The app under replay, where the caller has delurio bring it up (F(cli.replay) `startingApp`): `--start "<command>"`,
//! waited for at each `--ready` address, and taken down with everything it started.

use std::time::Duration;

use tokio::time::Instant;
use ureq::Agent;
use ureq::tls::{RootCerts, TlsConfig};
use url::Url;

use crate::command::{Group, shell};
use crate::panel::is_loopback;

/// how long the app is waited for
pub const READY_WITHIN: Duration = Duration::from_secs(120);

/// An address to wait at: `--ready`'s, with http where it names no scheme. None unless it is one.
pub fn ready_address(text: &str) -> Option<Url> {
    let url = if text.contains("://") { text.to_string() } else { format!("http://{text}") };
    Url::parse(&url).ok().filter(|u| matches!(u.scheme(), "http" | "https") && u.has_host())
}

/// whether an address answers below 500
fn answers(url: &Url) -> bool {
    let tls = TlsConfig::builder()
        .unversioned_rustls_crypto_provider(std::sync::Arc::new(rustls::crypto::aws_lc_rs::default_provider()))
        .root_certs(RootCerts::PlatformVerifier)
        // a development certificate of this machine's own app: nothing is sent to it but the question
        .disable_verification(is_loopback(url))
        .build();
    let agent: Agent = Agent::config_builder()
        .tls_config(tls)
        .timeout_global(Some(Duration::from_secs(10)))
        .http_status_as_error(false)
        .max_redirects(0)
        // it is on this side: never through the environment's proxy
        .proxy(None)
        .build()
        .into();
    agent.get(url.as_str()).call().is_ok_and(|r| r.status().as_u16() < 500)
}

/// Starts `line` and waits until every address answers.
///
/// # Errors
/// When it cannot be started, ends with an error, or an address does not answer within `within`; it is taken down then.
pub async fn start(line: &str, ready: &[Url], within: Duration) -> Result<Group, String> {
    let mut command = shell(line);
    // its output is this command's error output: what delurio prints on stdout stays its own
    command.stdin(std::process::Stdio::null()).stdout(std::io::stderr()).stderr(std::process::Stdio::inherit());
    let mut group = Group::start(command).map_err(|e| format!("--start could not be started: {e}"))?;
    let until = Instant::now() + within;
    let mut exited = false;
    for url in ready {
        loop {
            let one = url.clone();
            if tokio::task::spawn_blocking(move || answers(&one)).await.unwrap_or(false) {
                break;
            }
            let why = if Instant::now() >= until {
                Some(format!("{url} did not answer within {} seconds", within.as_secs()))
            } else {
                None
            };
            tokio::select! {
                // one that ends well has left the app running behind it (docker compose up --detach)
                ended = group.exited(), if !exited => match ended {
                    Ok(status) if status.success() => exited = true,
                    Ok(status) => {
                        group.end().await;
                        return Err(format!("--start ended before {url} answered: {status}"));
                    }
                    Err(e) => return Err(format!("--start: {e}")),
                },
                () = tokio::time::sleep(Duration::from_millis(300)) => {}
            }
            if let Some(why) = why {
                group.end().await;
                return Err(why);
            }
        }
    }
    Ok(group)
}

#[cfg(all(test, unix))]
mod tests {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;

    use super::*;

    /// a server that answers 503 `not_yet` times, then 404
    async fn server(not_yet: usize) -> Url {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = ready_address(&listener.local_addr().unwrap().to_string()).unwrap();
        tokio::spawn(async move {
            for i in 0..=usize::MAX {
                let (mut c, _) = listener.accept().await.unwrap();
                let _ = c.read(&mut [0; 1024]).await;
                let status = if i < not_yet { "503 No" } else { "404 No" };
                let said = format!("HTTP/1.1 {status}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
                let _ = c.write_all(said.as_bytes()).await;
            }
        });
        url
    }

    #[tokio::test]
    async fn the_app_is_up_once_it_answers_below_500() {
        let url = server(2).await;
        let mut group = start("sleep 300", &[url], Duration::from_secs(60)).await.unwrap();
        group.end().await;
        // a command that leaves the app behind it and ends well is waited past
        let url = server(3).await;
        assert!(start("true", &[url], Duration::from_secs(60)).await.is_ok());
    }

    #[tokio::test]
    async fn an_app_that_does_not_come_up_is_said_why() {
        let nobody = ready_address("127.0.0.1:1").unwrap();
        let said = start("exit 3", std::slice::from_ref(&nobody), Duration::from_secs(60)).await.err().unwrap();
        assert!(said.contains("ended before") && said.contains('3'), "{said}");
        let said = start("sleep 300", &[nobody], Duration::from_millis(500)).await.err().unwrap();
        assert!(said.contains("did not answer"), "{said}");
    }

    #[test]
    fn an_address_may_leave_its_scheme_out() {
        assert_eq!(ready_address("localhost:5173").unwrap().as_str(), "http://localhost:5173/");
        assert_eq!(ready_address("https://a.test/up").unwrap().as_str(), "https://a.test/up");
        assert_eq!(ready_address("ftp://a.test"), None);
    }
}
