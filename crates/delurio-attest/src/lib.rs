//! Whether a binary is delurio's own release: its Sigstore attestation says that this repository's `release.yml` built
//! it, at the tag of its version. The CLI and the desktop editor ask this of a release they fetched, before they keep it.
//!
//! It is checked with no connection, against the certificates and keys of Sigstore in `trusted_root.json`. Sigstore
//! replaces those from time to time, and a delurio built before that refuses the releases attested with the new ones; so
//! `tests/supply-chain/sigstore-root.mjs` holds the file to Sigstore's own, and no release is built with an older one.

use sigstore_verify::{
    IdentityMatcher, VerificationPolicy, Verifier,
    trust_root::TrustedRoot,
    types::{Bundle, Sha256Hash},
};

/// Who may build a release, but for its tag.
const BUILDER: &str = "https://github.com/delurio-labs/delurio/.github/workflows/release.yml@refs/tags/v";

/// Who says that it was them.
const ISSUER: &str = "https://token.actions.githubusercontent.com";

/// Sigstore's certificates and keys, as it publishes them.
const TRUSTED_ROOT: &str = include_str!("trusted_root.json");

/// Why a binary is not taken for a release.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum NotAttested {
    /// What was given is no attestation.
    #[error("its attestation cannot be read: {0}")]
    Unreadable(#[source] sigstore_verify::types::Error),
    /// This delurio's own copy of Sigstore's certificates is no good.
    #[error("the certificates of Sigstore that this delurio came with cannot be read: {0}")]
    Root(#[from] sigstore_verify::trust_root::Error),
    /// It does not say so, or nothing shows that it is right.
    #[error("{0}")]
    Refused(#[from] sigstore_verify::Error),
}

/// Checks that this attestation (the asset `attestation.sigstore.json` of a release) says that the binary with this
/// SHA-256 digest is the release of this version.
///
/// # Errors
///
/// Why it does not.
pub fn verify(digest: [u8; 32], version: &str, attestation: &str) -> Result<(), NotAttested> {
    let bundle = Bundle::from_json(attestation).map_err(NotAttested::Unreadable)?;
    let builder = IdentityMatcher::Uri(format!("{BUILDER}{version}"));
    // the certificate, its log, the transparency log and the signature are all checked, as a policy does by default
    let policy = VerificationPolicy::new(builder, ISSUER);
    let root = TrustedRoot::from_json(TRUSTED_ROOT)?;
    Verifier::new(&root)?.verify(Sha256Hash::from(digest), &bundle, &policy)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use sha2::{Digest as _, Sha256};
    use sigstore_verify::types::{PayloadBytes, SignatureContent};

    use super::*;

    /// The index of the 0.29.0 image: the one small file that delurio's `release.yml` attested at a tag, and with that
    /// attestation, as GitHub gave it (`gh api repos/delurio-labs/delurio/attestations/sha256:<digest>`). It stands for
    /// a binary, which is attested the same way.
    const ATTESTED: &[u8] = include_bytes!("../tests/attested/v0.29.0-image.json");
    const ITS_ATTESTATION: &str = include_str!("../tests/attested/v0.29.0-image.sigstore.json");
    const ANOTHER: &[u8] = b"another binary";

    fn digest(binary: &[u8]) -> [u8; 32] {
        Sha256::digest(binary).into()
    }

    fn hex(binary: &[u8]) -> String {
        digest(binary).iter().map(|byte| format!("{byte:02x}")).collect()
    }

    /// The attestation with a change; it still has the certificate that names delurio's workflow at the tag.
    fn changed(change: impl Fn(&mut Bundle)) -> String {
        let mut bundle = Bundle::from_json(ITS_ATTESTATION).expect("GitHub gave it");
        change(&mut bundle);
        bundle.to_json().expect("it is one still")
    }

    #[test]
    fn what_the_release_workflow_built_at_the_tag_is_attested() {
        verify(digest(ATTESTED), "0.29.0", ITS_ATTESTATION).expect("it is the one attested");
        verify(digest(ATTESTED), "0.29.0", &changed(|_| ())).expect("written again it says the same");
    }

    #[test]
    fn what_does_not_show_it_is_refused() {
        let forged = changed(|bundle| {
            let SignatureContent::DsseEnvelope(envelope) = &mut bundle.content else { panic!("it says something") };
            let says = String::from_utf8(envelope.payload.as_bytes().to_vec()).expect("it is JSON");
            assert!(says.contains(&hex(ATTESTED)));
            envelope.payload = PayloadBytes::from_bytes(says.replace(&hex(ATTESTED), &hex(ANOTHER)).as_bytes());
        });
        let unlogged = changed(|bundle| bundle.verification_material.tlog_entries.clear());
        for (what, version, binary, attestation, why) in [
            ("none at all", "0.29.0", ATTESTED, "{}", "cannot be read"),
            ("that of another binary", "0.29.0", ANOTHER, ITS_ATTESTATION, "does not match"),
            ("that of another version", "0.29.1", ATTESTED, ITS_ATTESTATION, "identity mismatch"),
            ("one changed to name this binary", "0.29.0", ANOTHER, &forged, "signature invalid"),
            ("one in no public log", "0.29.0", ATTESTED, &unlogged, "inclusion proof"),
        ] {
            let refused = verify(digest(binary), version, attestation).expect_err(what).to_string();
            assert!(refused.contains(why), "{what}: {refused}");
        }
    }
}
