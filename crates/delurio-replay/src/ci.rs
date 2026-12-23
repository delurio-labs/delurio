//! A CI job's own proof of who it is (D:ci-holds-no-delurio-secret): the short-lived OIDC token its CI signs, made for
//! delurio's audience. Nothing of delurio's is stored in the CI.

use serde_json::json;
use url::Url;

use crate::panel::Panel;

/// a token the CI's configuration made for delurio's audience, by this name (GitLab's `id_tokens`, Bitbucket's)
const GIVEN: &str = "DELURIO_ID_TOKEN";

/// The CIs whose tokens the panel takes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Ci {
    /// GitHub Actions
    GitHub,
    /// GitLab CI
    GitLab,
    /// Bitbucket Pipelines
    Bitbucket,
    /// CircleCI
    CircleCi,
}

/// The CI this process runs in, if it is one of them.
pub fn detect(env: impl Fn(&str) -> Option<String>) -> Option<Ci> {
    let on = |name: &str| env(name).is_some_and(|v| !v.is_empty() && v != "false");
    [
        ("GITHUB_ACTIONS", Ci::GitHub),
        ("GITLAB_CI", Ci::GitLab),
        ("BITBUCKET_BUILD_NUMBER", Ci::Bitbucket),
        ("CIRCLECI", Ci::CircleCi),
    ]
    .into_iter()
    .find(|(name, _)| on(name))
    .map(|(_, ci)| ci)
}

/// The job's token for `audience`.
///
/// # Errors
/// When the CI gives none, and what to write in its configuration.
pub fn token(ci: Ci, panel: &Panel, env: impl Fn(&str) -> Option<String>) -> Result<String, String> {
    let audience = &panel.origin;
    let of = |name: &str| env(name).filter(|v| !v.is_empty());
    if let Some(given) = of(GIVEN) {
        return Ok(given);
    }
    match ci {
        Ci::GitHub => {
            let (Some(at), Some(bearer)) = (of("ACTIONS_ID_TOKEN_REQUEST_URL"), of("ACTIONS_ID_TOKEN_REQUEST_TOKEN"))
            else {
                return Err("this job may not ask GitHub for its token: give it `permissions: id-token: write`. GitHub gives none to a pull request from a fork, which is not replayed yet".into());
            };
            let mut at = Url::parse(&at).map_err(|e| format!("GitHub's token address cannot be read: {e}"))?;
            at.query_pairs_mut().append_pair("audience", audience);
            let answer = panel.get(at.as_str(), Some(&bearer)).map_err(|e| e.to_string())?;
            let status = answer.status;
            answer
                .text("value")
                .map(str::to_string)
                .ok_or_else(|| format!("GitHub gave no token: it answered {status}"))
        }
        Ci::GitLab => Err(format!(
            "this job has no token for delurio: add `id_tokens: {{ {GIVEN}: {{ aud: {audience} }} }}` to it"
        )),
        Ci::Bitbucket => of("BITBUCKET_STEP_OIDC_TOKEN").ok_or_else(|| {
            format!("this step has no token for delurio: add `oidc: {{ audiences: [{audience}] }}` to it")
        }),
        Ci::CircleCi => {
            let claims = json!({ "aud": audience }).to_string();
            let got = std::process::Command::new("circleci").args(["run", "oidc", "get", "--claims", &claims]).output();
            match got {
                Ok(o) if o.status.success() => Ok(String::from_utf8_lossy(&o.stdout).trim().to_string()),
                _ => Err("CircleCI gave no token: `circleci run oidc get` failed. It gives none to a pull request from a fork unless the project passes secrets to them".into()),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_ci_is_known_by_its_environment() {
        let env = |on: &'static str| move |n: &str| (n == on).then(|| "true".to_string());
        assert_eq!(detect(env("GITHUB_ACTIONS")), Some(Ci::GitHub));
        assert_eq!(detect(env("CIRCLECI")), Some(Ci::CircleCi));
        assert_eq!(detect(env("CI")), None);
    }

    #[test]
    fn a_job_with_no_token_is_told_what_to_write() {
        let panel = Panel::at("https://app.delur.io").unwrap();
        assert!(token(Ci::GitHub, &panel, |_| None).unwrap_err().contains("id-token: write"));
        assert!(token(Ci::GitLab, &panel, |_| None).unwrap_err().contains("aud: https://app.delur.io"));
        assert!(token(Ci::Bitbucket, &panel, |_| None).unwrap_err().contains("audiences"));
        assert_eq!(token(Ci::GitLab, &panel, |n| (n == GIVEN).then(|| "t".into())), Ok("t".into()));
    }
}
