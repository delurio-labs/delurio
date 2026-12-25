//! Whether a binary is delurio's own release: its Sigstore attestation says that this repository's `release.yml` built
//! it, at the tag of its version. It is checked against Sigstore's certificate authority and logs as this app was built
//! knowing them, with no connection.

use sigstore_verify::{
    IdentityMatcher, VerificationPolicy, Verifier,
    trust_root::{SigstoreInstance, TrustedRoot},
    types::{Bundle, Sha256Hash},
};

/// Who may build a release, but for its tag.
const BUILDER: &str = "https://github.com/delurio-labs/delurio/.github/workflows/release.yml@refs/tags/v";

/// Who says that it was them.
const ISSUER: &str = "https://token.actions.githubusercontent.com";

/// Why a binary is not taken for a release.
#[derive(Debug, thiserror::Error)]
pub(crate) enum NotAttested {
    #[error("its attestation cannot be read: {0}")]
    Unreadable(#[source] sigstore_verify::types::Error),
    #[error("the certificates this app came with cannot be read: {0}")]
    Root(#[from] sigstore_verify::trust_root::Error),
    #[error("{0}")]
    Refused(#[from] sigstore_verify::Error),
}

/// Checks that this attestation (`release::ATTESTATION`) says that the binary with this digest is the release of this
/// version.
///
/// # Errors
///
/// Why it does not.
pub(crate) fn verify(digest: [u8; 32], version: &str, attestation: &str) -> Result<(), NotAttested> {
    let bundle = Bundle::from_json(attestation).map_err(NotAttested::Unreadable)?;
    let builder = IdentityMatcher::Uri(format!("{BUILDER}{version}"));
    // the certificate, its log, the transparency log and the signature are all checked, as a policy does by default
    let policy = VerificationPolicy::new(builder, ISSUER);
    let root = TrustedRoot::from_embedded(SigstoreInstance::PublicGood)?;
    Verifier::new(&root)?.verify(Sha256Hash::from(digest), &bundle, &policy)?;
    Ok(())
}
