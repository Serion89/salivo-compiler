// SPDX-License-Identifier: FSL-1.1-Apache-2.0
//! Stage 34.6: cryptographic supply chain.
//!
//! A publisher signs an [`Attestation`] that binds canonical package identity (name, version,
//! publisher), the signing key, the algorithm, the artifact target/kind, the artifact digest,
//! the origin registry, provenance and the digests of locked dependencies. Verifiers never take
//! keys from package metadata: keys come only from the local [`TrustPolicy`], which records each
//! key's state (active, retired, revoked). Every failure is an error; nothing downgrades to a
//! warning.

use crate::diagnostics::CompilerError;
use salivo_common::ed25519::{Ed25519Keypair, Ed25519PublicKey, Ed25519Signature};
use salivo_common::sha256;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fmt;
use std::path::{Path, PathBuf};

pub const ALG_ED25519: &str = "ed25519";
const DOMAIN: &[u8] = b"salivo.attestation.v1\0";

/// Digest of raw artifact bytes (`sha256:<hex>`).
pub fn artifact_digest(bytes: &[u8]) -> String {
    format!("sha256:{}", sha256::digest(bytes))
}

/// Key id is derived locally from the public key bytes, never read from an artifact.
pub fn key_id(pubkey: &Ed25519PublicKey) -> String {
    format!("{}:{}", ALG_ED25519, sha256::digest(&pubkey.bytes))
}

#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
pub struct Provenance {
    pub source_repo: String,
    pub source_rev: String,
    pub builder: String,
    pub build_command: String,
    /// Only a claim by the publisher; verifiers record it but cannot prove it.
    pub reproducible: bool,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct Attestation {
    pub name: String,
    pub version: String,
    pub publisher: String,
    pub key_id: String,
    pub algorithm: String,
    /// `any` for source packages, else the artifact target (`wasm32`, `x86_64-windows`, ...).
    pub target: String,
    /// `package`, `wasm-module` or `native-executable`.
    pub artifact_kind: String,
    pub artifact_digest: String,
    pub registry: String,
    pub provenance: Provenance,
    /// Dependency name -> locked artifact digest.
    #[serde(default)]
    pub dependencies: BTreeMap<String, String>,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct SignedAttestation {
    pub attestation: Attestation,
    pub signature: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SecurityError {
    Malformed(String),
    Unsigned(String),
    DisallowedAlgorithm(String),
    UnknownKey(String),
    AlgorithmKeyMismatch {
        key: String,
        expected: String,
        observed: String,
    },
    PublisherMismatch {
        expected: String,
        observed: String,
    },
    RevokedKey(String),
    RetiredKey(String),
    MalformedSignature,
    BadSignature,
    Binding {
        field: &'static str,
        expected: String,
        observed: String,
    },
    UntrustedRegistry(String),
    InvalidProvenance(String),
    RegistryConflict(String),
    CacheCorrupt {
        expected: String,
        observed: String,
    },
}

impl fmt::Display for SecurityError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        use SecurityError::*;
        match self {
            Malformed(m) => write!(f, "non-canonical attestation: {}", m),
            Unsigned(p) => write!(f, "package {} has no signed attestation", p),
            DisallowedAlgorithm(a) => write!(
                f,
                "signature algorithm '{}' is not allowed by trust policy",
                a
            ),
            UnknownKey(k) => write!(f, "signing key {} is not in the trust policy", k),
            AlgorithmKeyMismatch {
                key,
                expected,
                observed,
            } => write!(
                f,
                "key {} is {} but attestation claims {}",
                key, expected, observed
            ),
            PublisherMismatch { expected, observed } => write!(
                f,
                "key belongs to publisher '{}' but attestation claims '{}'",
                expected, observed
            ),
            RevokedKey(k) => write!(f, "signing key {} is revoked", k),
            RetiredKey(k) => write!(
                f,
                "signing key {} is retired and policy rejects retired keys",
                k
            ),
            MalformedSignature => write!(f, "signature is not 64 bytes of hex"),
            BadSignature => write!(
                f,
                "signature does not verify over the canonical attestation"
            ),
            Binding {
                field,
                expected,
                observed,
            } => write!(
                f,
                "{} mismatch: expected '{}', observed '{}'",
                field, expected, observed
            ),
            UntrustedRegistry(r) => write!(f, "registry '{}' is not trusted", r),
            InvalidProvenance(m) => write!(f, "invalid provenance: {}", m),
            RegistryConflict(m) => write!(f, "registry conflict: {}", m),
            CacheCorrupt { expected, observed } => write!(
                f,
                "cache entry digest {} does not match attested {}",
                observed, expected
            ),
        }
    }
}

impl From<SecurityError> for CompilerError {
    fn from(e: SecurityError) -> Self {
        CompilerError::IoError(std::io::Error::new(
            std::io::ErrorKind::PermissionDenied,
            e.to_string(),
        ))
    }
}

fn is_ident(s: &str) -> bool {
    let b = s.as_bytes();
    !b.is_empty()
        && b.len() <= 128
        && (b[0].is_ascii_lowercase() || b[0].is_ascii_digit())
        && b.iter()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || *c == b'-' || *c == b'_')
}

/// Package names: lowercase ASCII, optional `@scope/`. Unicode and uppercase are rejected rather
/// than normalized, so two distinct strings can never name the same package.
pub fn is_canonical_name(s: &str) -> bool {
    match s.strip_prefix('@') {
        Some(rest) => {
            matches!(rest.split_once('/'), Some((scope, n)) if is_ident(scope) && is_ident(n))
        }
        None => is_ident(s),
    }
}

/// Semver `MAJOR.MINOR.PATCH[-pre]` without leading zeros or build metadata.
pub fn is_canonical_version(s: &str) -> bool {
    let (core, pre) = match s.split_once('-') {
        Some((c, p)) => (c, Some(p)),
        None => (s, None),
    };
    let nums: Vec<&str> = core.split('.').collect();
    nums.len() == 3
        && nums.iter().all(|n| {
            !n.is_empty()
                && n.bytes().all(|c| c.is_ascii_digit())
                && (n.len() == 1 || !n.starts_with('0'))
        })
        && pre.map_or(true, |p| {
            p.split('.')
                .all(|x| !x.is_empty() && x.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'-'))
        })
}

fn is_digest(s: &str) -> bool {
    s.strip_prefix("sha256:").map_or(false, |h| {
        h.len() == 64
            && h.bytes()
                .all(|c| c.is_ascii_digit() || (b'a'..=b'f').contains(&c))
    })
}

fn printable(s: &str) -> bool {
    s.bytes().all(|c| (0x20..0x7f).contains(&c))
}

impl Attestation {
    pub fn canonical_id(&self) -> String {
        format!("{}/{}@{}", self.publisher, self.name, self.version)
    }

    /// Rejects every field form that has an alternative spelling for the same meaning.
    pub fn validate(&self) -> Result<(), SecurityError> {
        let bad = |m: &str| Err(SecurityError::Malformed(m.to_string()));
        if !is_canonical_name(&self.name) {
            return bad("package name");
        }
        if !is_canonical_version(&self.version) {
            return bad("version");
        }
        if !is_ident(&self.publisher.replace('.', "_")) {
            return bad("publisher");
        }
        if !is_digest(&self.artifact_digest) {
            return bad("artifact digest");
        }
        if !is_ident(&self.target) {
            return bad("target");
        }
        if !matches!(
            self.artifact_kind.as_str(),
            "package" | "wasm-module" | "native-executable"
        ) {
            return bad("artifact kind");
        }
        if !(printable(&self.key_id) && printable(&self.algorithm) && printable(&self.registry)) {
            return bad("key id, algorithm or registry");
        }
        let p = &self.provenance;
        if ![&p.source_repo, &p.source_rev, &p.builder, &p.build_command]
            .iter()
            .all(|s| printable(s))
        {
            return bad("provenance");
        }
        for (n, d) in &self.dependencies {
            if !is_canonical_name(n) || !is_digest(d) {
                return bad("dependency lock");
            }
        }
        Ok(())
    }

    /// Length-prefixed fields in fixed order behind a domain tag: one byte string per attestation.
    pub fn signing_payload(&self) -> Vec<u8> {
        let mut out = DOMAIN.to_vec();
        let mut put = |s: &str| {
            out.extend_from_slice(&(s.len() as u32).to_be_bytes());
            out.extend_from_slice(s.as_bytes());
        };
        let p = &self.provenance;
        for s in [
            &self.name,
            &self.version,
            &self.publisher,
            &self.key_id,
            &self.algorithm,
            &self.target,
            &self.artifact_kind,
            &self.artifact_digest,
            &self.registry,
            &p.source_repo,
            &p.source_rev,
            &p.builder,
            &p.build_command,
        ] {
            put(s);
        }
        put(if p.reproducible { "1" } else { "0" });
        put(&self.dependencies.len().to_string());
        for (n, d) in &self.dependencies {
            put(n);
            put(d);
        }
        out
    }

    pub fn sign(mut self, keypair: &Ed25519Keypair) -> Result<SignedAttestation, SecurityError> {
        self.key_id = key_id(&keypair.public_key);
        self.algorithm = ALG_ED25519.to_string();
        self.validate()?;
        let signature = keypair.sign(&self.signing_payload()).to_hex();
        Ok(SignedAttestation {
            attestation: self,
            signature,
        })
    }
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum KeyState {
    /// Currently trusted for new and historical artifacts.
    Active,
    /// Rotated out: historically valid, accepted only when policy allows retired keys.
    Retired,
    /// Never trusted again.
    Revoked,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct TrustedKey {
    pub key_id: String,
    pub publisher: String,
    pub algorithm: String,
    pub public_key_hex: String,
    pub state: KeyState,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeyTrust {
    Current,
    Historical,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct TrustPolicy {
    pub allowed_algorithms: Vec<String>,
    pub keys: Vec<TrustedKey>,
    /// Empty means any origin registry is accepted (signature and key still required).
    #[serde(default)]
    pub trusted_registries: Vec<String>,
    #[serde(default)]
    pub require_provenance: bool,
    #[serde(default = "yes")]
    pub accept_retired_keys: bool,
}

fn yes() -> bool {
    true
}

impl Default for TrustPolicy {
    fn default() -> Self {
        Self {
            allowed_algorithms: vec![ALG_ED25519.to_string()],
            keys: Vec::new(),
            trusted_registries: Vec::new(),
            require_provenance: false,
            accept_retired_keys: true,
        }
    }
}

/// What the verifier independently knows about the artifact it holds.
pub struct Expected<'a> {
    pub name: &'a str,
    pub version: &'a str,
    pub artifact_digest: &'a str,
    pub target: Option<&'a str>,
}

impl TrustPolicy {
    /// `SALIVO_TRUST_POLICY` or `~/.salivo/trust_policy.json`.
    pub fn path() -> PathBuf {
        if let Ok(p) = std::env::var("SALIVO_TRUST_POLICY") {
            return PathBuf::from(p);
        }
        let home = std::env::var("USERPROFILE")
            .or_else(|_| std::env::var("HOME"))
            .unwrap_or_else(|_| ".".into());
        PathBuf::from(home)
            .join(".salivo")
            .join("trust_policy.json")
    }

    /// The configured policy, `None` when the user has not configured one.
    pub fn load_configured() -> Result<Option<Self>, CompilerError> {
        let p = Self::path();
        if !p.exists() {
            return Ok(None);
        }
        let text = std::fs::read_to_string(&p)?;
        serde_json::from_str(&text).map(Some).map_err(|e| {
            CompilerError::IoError(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                format!("trust policy {}: {}", p.display(), e),
            ))
        })
    }

    pub fn save(&self, path: &Path) -> Result<(), CompilerError> {
        if let Some(d) = path.parent() {
            std::fs::create_dir_all(d)?;
        }
        std::fs::write(path, serde_json::to_string_pretty(self).unwrap_or_default())?;
        Ok(())
    }

    pub fn add_key(&mut self, publisher: &str, pubkey: &Ed25519PublicKey) -> String {
        let id = key_id(pubkey);
        self.keys.retain(|k| k.key_id != id);
        self.keys.push(TrustedKey {
            key_id: id.clone(),
            publisher: publisher.to_string(),
            algorithm: ALG_ED25519.to_string(),
            public_key_hex: pubkey.to_hex(),
            state: KeyState::Active,
        });
        id
    }

    /// Retires `old_key_id` and trusts `successor` for the same publisher.
    pub fn rotate(
        &mut self,
        old_key_id: &str,
        successor: &Ed25519PublicKey,
    ) -> Result<String, SecurityError> {
        let k = self
            .keys
            .iter_mut()
            .find(|k| k.key_id == old_key_id)
            .ok_or_else(|| SecurityError::UnknownKey(old_key_id.to_string()))?;
        if k.state == KeyState::Revoked {
            return Err(SecurityError::RevokedKey(old_key_id.to_string()));
        }
        k.state = KeyState::Retired;
        let publisher = k.publisher.clone();
        Ok(self.add_key(&publisher, successor))
    }

    pub fn revoke(&mut self, key_id: &str) -> bool {
        self.keys
            .iter_mut()
            .filter(|k| k.key_id == key_id)
            .map(|k| k.state = KeyState::Revoked)
            .count()
            > 0
    }

    pub fn verify(&self, s: &SignedAttestation, exp: &Expected) -> Result<KeyTrust, SecurityError> {
        let a = &s.attestation;
        a.validate()?;
        if !self.allowed_algorithms.iter().any(|x| x == &a.algorithm) {
            return Err(SecurityError::DisallowedAlgorithm(a.algorithm.clone()));
        }
        let key = self
            .keys
            .iter()
            .find(|k| k.key_id == a.key_id)
            .ok_or_else(|| SecurityError::UnknownKey(a.key_id.clone()))?;
        if key.algorithm != a.algorithm {
            return Err(SecurityError::AlgorithmKeyMismatch {
                key: key.key_id.clone(),
                expected: key.algorithm.clone(),
                observed: a.algorithm.clone(),
            });
        }
        if key.publisher != a.publisher {
            return Err(SecurityError::PublisherMismatch {
                expected: key.publisher.clone(),
                observed: a.publisher.clone(),
            });
        }
        let trust = match key.state {
            KeyState::Active => KeyTrust::Current,
            KeyState::Retired if self.accept_retired_keys => KeyTrust::Historical,
            KeyState::Retired => return Err(SecurityError::RetiredKey(key.key_id.clone())),
            KeyState::Revoked => return Err(SecurityError::RevokedKey(key.key_id.clone())),
        };
        let pubkey = Ed25519PublicKey::from_hex(&key.public_key_hex)
            .map_err(|_| SecurityError::UnknownKey(key.key_id.clone()))?;
        // The stored key must hash to its id; a hand-edited policy entry cannot alias another key.
        if key_id(&pubkey) != key.key_id {
            return Err(SecurityError::UnknownKey(key.key_id.clone()));
        }
        if s.signature.len() != 128 {
            return Err(SecurityError::MalformedSignature);
        }
        let sig = Ed25519Signature::from_hex(&s.signature)
            .map_err(|_| SecurityError::MalformedSignature)?;
        if !pubkey.verify_strict(&a.signing_payload(), &sig) {
            return Err(SecurityError::BadSignature);
        }
        let bind = |field, expected: &str, observed: &str| {
            if expected == observed {
                Ok(())
            } else {
                Err(SecurityError::Binding {
                    field,
                    expected: expected.to_string(),
                    observed: observed.to_string(),
                })
            }
        };
        bind("package name", exp.name, &a.name)?;
        bind("version", exp.version, &a.version)?;
        bind("artifact digest", exp.artifact_digest, &a.artifact_digest)?;
        if let Some(t) = exp.target {
            bind("target", t, &a.target)?;
        }
        if !self.trusted_registries.is_empty() && !self.trusted_registries.contains(&a.registry) {
            return Err(SecurityError::UntrustedRegistry(a.registry.clone()));
        }
        let p = &a.provenance;
        if self.require_provenance
            && (p.source_repo.is_empty() || p.source_rev.is_empty() || p.builder.is_empty())
        {
            return Err(SecurityError::InvalidProvenance(format!(
                "{} lacks source repository, revision or builder",
                a.canonical_id()
            )));
        }
        Ok(trust)
    }

    /// Verifies every package of a resolved graph and that each attested dependency digest is the
    /// digest of the artifact actually resolved for that dependency.
    pub fn verify_chain(
        &self,
        graph: &[(SignedAttestation, Vec<u8>)],
    ) -> Result<(), SecurityError> {
        let mut resolved = BTreeMap::new();
        for (s, bytes) in graph {
            let digest = artifact_digest(bytes);
            let a = &s.attestation;
            self.verify(
                s,
                &Expected {
                    name: &a.name,
                    version: &a.version,
                    artifact_digest: &digest,
                    target: None,
                },
            )?;
            resolved.insert(a.name.clone(), digest);
        }
        for (s, _) in graph {
            for (dep, want) in &s.attestation.dependencies {
                let got = resolved
                    .get(dep)
                    .ok_or_else(|| SecurityError::Unsigned(dep.clone()))?;
                if got != want {
                    return Err(SecurityError::Binding {
                        field: "dependency digest",
                        expected: want.clone(),
                        observed: got.clone(),
                    });
                }
            }
        }
        Ok(())
    }
}

/// Same package/version served by several registries must carry one digest.
pub fn check_registry_agreement(pkg: &str, seen: &[(String, String)]) -> Result<(), SecurityError> {
    match seen.iter().find(|(_, d)| *d != seen[0].1) {
        Some((reg, d)) => Err(SecurityError::RegistryConflict(format!(
            "{}: {} serves {} but {} serves {}",
            pkg, seen[0].0, seen[0].1, reg, d
        ))),
        None => Ok(()),
    }
}

/// A cache entry is trusted only if its bytes still hash to the attested digest.
pub fn verify_cached(s: &SignedAttestation, cached: &[u8]) -> Result<(), SecurityError> {
    let got = artifact_digest(cached);
    if got != s.attestation.artifact_digest {
        return Err(SecurityError::CacheCorrupt {
            expected: s.attestation.artifact_digest.clone(),
            observed: got,
        });
    }
    Ok(())
}

/// Advisories match on publisher-qualified identity so a same-named package from another
/// publisher can neither dodge nor inherit an advisory.
pub fn advisory_applies(
    adv_publisher: &str,
    adv_name: &str,
    affected: &[&str],
    a: &Attestation,
) -> bool {
    adv_publisher == a.publisher && adv_name == a.name && affected.contains(&a.version.as_str())
}

/// Appends one JSON line per security event (`SALIVO_SECURITY_AUDIT_LOG` or
/// `~/.salivo/security_audit.log`). Only identities, key ids and digests are written.
pub fn audit(event: &str, subject: &str, detail: &str) {
    let path = std::env::var("SALIVO_SECURITY_AUDIT_LOG")
        .map(PathBuf::from)
        .unwrap_or_else(|_| TrustPolicy::path().with_file_name("security_audit.log"));
    let ts = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let line =
        serde_json::json!({ "ts": ts, "event": event, "subject": subject, "detail": detail })
            .to_string();
    if let Some(d) = path.parent() {
        let _ = std::fs::create_dir_all(d);
    }
    use std::io::Write;
    if let Ok(mut f) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(&path)
    {
        let _ = writeln!(f, "{}", line);
    }
}

/// Install gate shared by the registry and federation clients. With a configured trust policy an
/// attestation is mandatory and must verify; without one the legacy publisher signature check
/// (performed by the caller) stays in force and the install is audited as policy-less.
pub fn enforce_install(
    name: &str,
    version: &str,
    digest: &str,
    attestation: Option<&SignedAttestation>,
) -> Result<(), CompilerError> {
    let subject = format!("{}@{}", name, version);
    let Some(policy) = TrustPolicy::load_configured()? else {
        audit("install_without_policy", &subject, digest);
        return Ok(());
    };
    let result = attestation
        .ok_or_else(|| SecurityError::Unsigned(subject.clone()))
        .and_then(|s| {
            policy.verify(
                s,
                &Expected {
                    name,
                    version,
                    artifact_digest: digest,
                    target: None,
                },
            )
        });
    match result {
        Ok(t) => {
            audit(
                "verify_ok",
                &subject,
                &format!(
                    "{:?} {}",
                    t,
                    attestation
                        .map(|s| s.attestation.key_id.as_str())
                        .unwrap_or("")
                ),
            );
            Ok(())
        }
        Err(e) => {
            audit("verify_fail", &subject, &e.to_string());
            Err(e.into())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn att(digest: &str) -> Attestation {
        Attestation {
            name: "@acme/http".into(),
            version: "1.2.3".into(),
            publisher: "acme".into(),
            key_id: String::new(),
            algorithm: String::new(),
            target: "any".into(),
            artifact_kind: "package".into(),
            artifact_digest: digest.into(),
            registry: "https://registry.salivo.dev".into(),
            provenance: Provenance {
                source_repo: "https://git.example/acme/http".into(),
                source_rev: "abc123".into(),
                builder: "spm 1.0".into(),
                build_command: "spm build".into(),
                reproducible: false,
            },
            dependencies: BTreeMap::new(),
        }
    }

    fn setup() -> (TrustPolicy, Ed25519Keypair, Vec<u8>, SignedAttestation) {
        let kp = Ed25519Keypair::generate();
        let mut pol = TrustPolicy::default();
        pol.add_key("acme", &kp.public_key);
        let bytes = b"artifact bytes".to_vec();
        let s = att(&artifact_digest(&bytes)).sign(&kp).unwrap();
        (pol, kp, bytes, s)
    }

    fn exp<'a>(s: &'a SignedAttestation, d: &'a str) -> Expected<'a> {
        Expected {
            name: &s.attestation.name,
            version: &s.attestation.version,
            artifact_digest: d,
            target: Some("any"),
        }
    }

    #[test]
    fn accepts_valid() {
        let (pol, _, bytes, s) = setup();
        assert_eq!(
            pol.verify(&s, &exp(&s, &artifact_digest(&bytes))),
            Ok(KeyTrust::Current)
        );
    }

    #[test]
    fn tampered_artifact_bytes_rejected() {
        let (pol, _, bytes, s) = setup();
        let mut variants = vec![
            bytes.clone(),
            bytes[..bytes.len() - 1].to_vec(),
            [bytes.clone(), b"x".to_vec()].concat(),
            b"replacement".to_vec(),
            Vec::new(),
        ];
        variants[0][0] ^= 1;
        for v in variants {
            let d = artifact_digest(&v);
            assert!(matches!(
                pol.verify(&s, &exp(&s, &d)),
                Err(SecurityError::Binding {
                    field: "artifact digest",
                    ..
                })
            ));
            assert!(verify_cached(&s, &v).is_err());
        }
    }

    #[test]
    fn signature_binds_every_security_field() {
        let (pol, _, bytes, s) = setup();
        let d = artifact_digest(&bytes);
        let mutations: Vec<fn(&mut Attestation)> = vec![
            |a| a.name = "@acme/https".into(),
            |a| a.version = "1.2.4".into(),
            |a| a.artifact_digest = artifact_digest(b"other"),
            |a| a.target = "wasm32".into(),
            |a| a.artifact_kind = "wasm-module".into(),
            |a| a.registry = "https://evil.example".into(),
            |a| a.provenance.source_rev = "def456".into(),
            |a| a.provenance.reproducible = true,
            |a| {
                a.dependencies.insert("dep".into(), artifact_digest(b"d"));
            },
        ];
        for m in mutations {
            let mut t = s.clone();
            m(&mut t.attestation);
            let e = Expected {
                name: &t.attestation.name,
                version: &t.attestation.version,
                artifact_digest: &t.attestation.artifact_digest,
                target: None,
            };
            assert_eq!(pol.verify(&t, &e), Err(SecurityError::BadSignature));
        }
        // Signature valid but for a different package than the verifier asked for
        assert!(matches!(
            pol.verify(
                &s,
                &Expected {
                    name: "@acme/other",
                    version: "1.2.3",
                    artifact_digest: &d,
                    target: None
                }
            ),
            Err(SecurityError::Binding {
                field: "package name",
                ..
            })
        ));
        assert!(matches!(
            pol.verify(
                &s,
                &Expected {
                    name: "@acme/http",
                    version: "9.9.9",
                    artifact_digest: &d,
                    target: None
                }
            ),
            Err(SecurityError::Binding {
                field: "version",
                ..
            })
        ));
        assert!(matches!(
            pol.verify(
                &s,
                &Expected {
                    name: "@acme/http",
                    version: "1.2.3",
                    artifact_digest: &d,
                    target: Some("wasm32")
                }
            ),
            Err(SecurityError::Binding {
                field: "target",
                ..
            })
        ));
    }

    #[test]
    fn publisher_substitution_rejected() {
        let (mut pol, _, _, s) = setup();
        let mut t = s.clone();
        t.attestation.publisher = "mallory".into();
        assert_eq!(
            pol.verify(&t, &exp(&t, &t.attestation.artifact_digest.clone())),
            Err(SecurityError::PublisherMismatch {
                expected: "acme".into(),
                observed: "mallory".into()
            })
        );
        // Mallory's own key cannot sign as acme
        let mk = Ed25519Keypair::generate();
        pol.add_key("mallory", &mk.public_key);
        let forged = att(&s.attestation.artifact_digest).sign(&mk).unwrap();
        assert!(matches!(
            pol.verify(&forged, &exp(&forged, &s.attestation.artifact_digest)),
            Err(SecurityError::PublisherMismatch { .. })
        ));
    }

    #[test]
    fn key_policy() {
        let (mut pol, kp, bytes, s) = setup();
        let d = artifact_digest(&bytes);
        // Unknown key
        let other = att(&d).sign(&Ed25519Keypair::generate()).unwrap();
        assert!(matches!(
            pol.verify(&other, &exp(&other, &d)),
            Err(SecurityError::UnknownKey(_))
        ));
        // Rotation: old artifacts stay historically valid, new key current
        let next = Ed25519Keypair::generate();
        let old_id = key_id(&kp.public_key);
        pol.rotate(&old_id, &next.public_key).unwrap();
        assert_eq!(pol.verify(&s, &exp(&s, &d)), Ok(KeyTrust::Historical));
        let s2 = att(&d).sign(&next).unwrap();
        assert_eq!(pol.verify(&s2, &exp(&s2, &d)), Ok(KeyTrust::Current));
        pol.accept_retired_keys = false;
        assert!(matches!(
            pol.verify(&s, &exp(&s, &d)),
            Err(SecurityError::RetiredKey(_))
        ));
        // Revocation
        assert!(pol.revoke(&key_id(&next.public_key)));
        assert!(matches!(
            pol.verify(&s2, &exp(&s2, &d)),
            Err(SecurityError::RevokedKey(_))
        ));
        assert!(pol
            .rotate(&key_id(&next.public_key), &kp.public_key)
            .is_err());
        // Policy entry whose key does not hash to its id
        let mut p2 = TrustPolicy::default();
        p2.add_key("acme", &kp.public_key);
        p2.keys[0].public_key_hex = Ed25519Keypair::generate().public_key.to_hex();
        assert!(matches!(
            p2.verify(&s, &exp(&s, &d)),
            Err(SecurityError::UnknownKey(_))
        ));
    }

    #[test]
    fn algorithm_policy_and_signature_shape() {
        let (mut pol, _, bytes, s) = setup();
        let d = artifact_digest(&bytes);
        let mut t = s.clone();
        t.attestation.algorithm = "rsa-sha1".into();
        assert!(matches!(
            pol.verify(&t, &exp(&t, &d)),
            Err(SecurityError::DisallowedAlgorithm(_))
        ));
        pol.allowed_algorithms.push("rsa-sha1".into());
        assert!(matches!(
            pol.verify(&t, &exp(&t, &d)),
            Err(SecurityError::AlgorithmKeyMismatch { .. })
        ));
        pol.allowed_algorithms = vec![];
        assert!(matches!(
            pol.verify(&s, &exp(&s, &d)),
            Err(SecurityError::DisallowedAlgorithm(_))
        ));
        let (pol, _, _, s) = setup();
        for sig in [
            String::new(),
            "00".repeat(63),
            "zz".repeat(64),
            "00".repeat(65),
        ] {
            let mut t = s.clone();
            t.signature = sig;
            assert!(matches!(
                pol.verify(&t, &exp(&t, &d)),
                Err(SecurityError::MalformedSignature | SecurityError::BadSignature)
            ));
        }
        let mut t = s.clone();
        t.signature = "00".repeat(64);
        assert!(matches!(
            pol.verify(&t, &exp(&t, &t.attestation.artifact_digest.clone())),
            Err(SecurityError::BadSignature)
        ));
    }

    #[test]
    fn canonicalization() {
        for n in ["@acme/http", "http", "a-b_c9"] {
            assert!(is_canonical_name(n));
        }
        for n in [
            "Http",
            "@Acme/http",
            "һttp",
            "http ",
            "",
            "@acme/",
            "@/x",
            "a/b",
            "ｈttp",
        ] {
            assert!(!is_canonical_name(n), "{}", n);
        }
        for v in ["0.0.0", "1.2.3", "10.20.30-rc.1"] {
            assert!(is_canonical_version(v));
        }
        for v in [
            "01.2.3",
            "1.2",
            "1.2.3+build",
            "v1.2.3",
            "1.2.3-",
            "1.2.3-é",
            " 1.2.3",
        ] {
            assert!(!is_canonical_version(v), "{}", v);
        }
        let kp = Ed25519Keypair::generate();
        let d = artifact_digest(b"x");
        let mut a = att(&d);
        a.name = "@acme/Http".into();
        assert!(matches!(
            a.clone().sign(&kp),
            Err(SecurityError::Malformed(_))
        ));
        a.name = "@acme/http".into();
        a.artifact_digest = d.to_uppercase();
        assert!(a.clone().sign(&kp).is_err());
        a.artifact_digest = d.clone();
        a.provenance.builder = "tab\there".into();
        assert!(a.clone().sign(&kp).is_err());
        // Same logical metadata, built in a different order, has identical bytes
        let mut x = att(&d);
        x.dependencies.insert("b".into(), d.clone());
        x.dependencies.insert("a".into(), d.clone());
        let mut y = att(&d);
        y.dependencies.insert("a".into(), d.clone());
        y.dependencies.insert("b".into(), d.clone());
        assert_eq!(x.signing_payload(), y.signing_payload());
        // Length prefixes: moving bytes between adjacent fields changes the payload
        let mut p = att(&d);
        p.provenance.source_repo = "ab".into();
        p.provenance.source_rev = "c".into();
        let mut q = att(&d);
        q.provenance.source_repo = "a".into();
        q.provenance.source_rev = "bc".into();
        assert_ne!(p.signing_payload(), q.signing_payload());
        // Empty optional fields are still distinct from absent dependencies
        let mut e = att(&d);
        e.provenance = Provenance::default();
        assert_ne!(e.signing_payload(), att(&d).signing_payload());
        // JSON whitespace / field order does not matter: payload is rebuilt from parsed fields
        let s = att(&d).sign(&kp).unwrap();
        let pretty = serde_json::to_string_pretty(&s).unwrap();
        let back: SignedAttestation = serde_json::from_str(&pretty).unwrap();
        assert_eq!(
            back.attestation.signing_payload(),
            s.attestation.signing_payload()
        );
    }

    #[test]
    fn provenance_and_registry_policy() {
        let (mut pol, kp, bytes, _) = setup();
        let d = artifact_digest(&bytes);
        pol.require_provenance = true;
        let mut a = att(&d);
        a.provenance.source_rev.clear();
        let s = a.sign(&kp).unwrap();
        assert!(matches!(
            pol.verify(&s, &exp(&s, &d)),
            Err(SecurityError::InvalidProvenance(_))
        ));
        pol.trusted_registries = vec!["https://mirror.example".into()];
        let s = att(&d).sign(&kp).unwrap();
        assert!(matches!(
            pol.verify(&s, &exp(&s, &d)),
            Err(SecurityError::UntrustedRegistry(_))
        ));
    }

    #[test]
    fn transitive_chain() {
        let kp = Ed25519Keypair::generate();
        let mut pol = TrustPolicy::default();
        pol.add_key("acme", &kp.public_key);
        let mk = |name: &str, bytes: &[u8], deps: &[(&str, &[u8])]| {
            let mut a = att(&artifact_digest(bytes));
            a.name = name.into();
            for (n, b) in deps {
                a.dependencies.insert(n.to_string(), artifact_digest(b));
            }
            (a.sign(&kp).unwrap(), bytes.to_vec())
        };
        let c = mk("c", b"C", &[]);
        let b = mk("b", b"B", &[("c", b"C")]);
        let a = mk("a", b"A", &[("b", b"B")]);
        assert!(pol.verify_chain(&[a.clone(), b.clone(), c.clone()]).is_ok());
        // C swapped for different bytes: its own signature binds digest, so the chain fails
        assert!(pol
            .verify_chain(&[a.clone(), b.clone(), (c.0.clone(), b"EVIL".to_vec())])
            .is_err());
        // C re-signed validly by a trusted key but not the version B locked
        let c2 = mk("c", b"C2", &[]);
        assert!(matches!(
            pol.verify_chain(&[a.clone(), b.clone(), c2]),
            Err(SecurityError::Binding {
                field: "dependency digest",
                ..
            })
        ));
        // Unsigned transitive dependency (missing from graph)
        assert!(matches!(
            pol.verify_chain(&[a, b]),
            Err(SecurityError::Unsigned(_))
        ));
    }

    #[test]
    fn registry_conflict_cache_and_advisory() {
        let d1 = artifact_digest(b"1");
        assert!(check_registry_agreement(
            "x@1.0.0",
            &[("r1".into(), d1.clone()), ("r2".into(), d1.clone())]
        )
        .is_ok());
        assert!(matches!(
            check_registry_agreement(
                "x@1.0.0",
                &[("r1".into(), d1), ("r2".into(), artifact_digest(b"2"))]
            ),
            Err(SecurityError::RegistryConflict(_))
        ));
        let a = att(&artifact_digest(b"z"));
        assert!(advisory_applies("acme", "@acme/http", &["1.2.3"], &a));
        assert!(!advisory_applies("mallory", "@acme/http", &["1.2.3"], &a));
        assert!(!advisory_applies("acme", "@acme/http", &["1.2.4"], &a));
    }

    #[test]
    fn install_gate_offline_and_audit() {
        let dir = std::env::temp_dir().join(format!("salivo_346_{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let log = dir.join("audit.log");
        let polp = dir.join("policy.json");
        std::env::set_var("SALIVO_SECURITY_AUDIT_LOG", &log);
        std::env::set_var("SALIVO_TRUST_POLICY", &polp);
        let (pol, _, bytes, s) = setup();
        let d = artifact_digest(&bytes);
        pol.save(&polp).unwrap();
        // Offline: policy file + cached attestation are all that is needed; no network
        assert!(enforce_install("@acme/http", "1.2.3", &d, Some(&s)).is_ok());
        assert!(enforce_install("@acme/http", "1.2.3", &d, None).is_err());
        assert!(enforce_install("@acme/http", "1.2.3", &artifact_digest(b"t"), Some(&s)).is_err());
        let text = std::fs::read_to_string(&log).unwrap();
        assert!(text.contains("verify_ok") && text.contains("verify_fail"));
        assert!(
            !text.contains(&s.signature),
            "audit log must not carry signing material"
        );
        std::env::remove_var("SALIVO_TRUST_POLICY");
        std::env::remove_var("SALIVO_SECURITY_AUDIT_LOG");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
