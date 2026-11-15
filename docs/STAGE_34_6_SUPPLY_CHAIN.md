# Stage 34.6 — Cryptographic Supply Chain

Stage 34.6 was first delivered as registry governance: accounts, tokens, owners, organizations,
malware filters, server-side key revocation and audit logs. That version left two gaps:

- Package signatures covered only the archive checksum.
- Clients trusted whatever publisher key the registry returned.

The module `crates/salivo_cli/src/supply_chain.rs` closes both gaps.

Verification: `python scripts/stage34_6_37_1.py 34.6` writes
`STAGE_34_6_VERIFICATION_REPORT.json`.

## Attestation

A publisher signs an `Attestation`. It contains the following fields:

| Field | Rule |
| --- | --- |
| `name` | Lowercase ASCII, with an optional `@scope/` prefix. Unicode and uppercase are rejected, not normalized. |
| `version` | `MAJOR.MINOR.PATCH[-pre]`, with no leading zeros and no build metadata. |
| `publisher` | Lowercase registry username. |
| `key_id` | `ed25519:` followed by sha256 of the public key. |
| `algorithm` | `ed25519` |
| `target` | `any` for source packages, `wasm32`, `x86_64-windows`, and so on. |
| `artifact_kind` | `package`, `wasm-module` or `native-executable`. |
| `artifact_digest` | `sha256:<64 lowercase hex>` over the artifact bytes. For a package, the bytes are the canonical archive stream. |
| `registry` | The registry the package was published to. |
| `provenance` | Source repository, revision, builder and build command, plus a `reproducible` flag. The flag is a claim by the publisher; verifiers record it but do not check it. |
| `dependencies` | Dependency name mapped to the locked artifact digest. |

The signed payload is built as follows:

- It starts with the tag `salivo.attestation.v1\0`.
- Every field follows in a fixed order, each written as a u32 big-endian length and then the bytes.
- Dependencies are written in sorted order.

The payload never depends on JSON formatting, map order or the platform. A field that has more
than one spelling is rejected before signing and before verifying.

Signatures use Ed25519 with strict verification. Strict verification rejects non-canonical
signatures and small-order keys.

## Trust policy

Keys come only from the local policy. The policy is read from `SALIVO_TRUST_POLICY`, or from
`~/.salivo/trust_policy.json` when that variable is not set. Keys are never taken from package
metadata, URLs or archives.

```json
{
  "allowed_algorithms": ["ed25519"],
  "keys": [{ "key_id": "ed25519:…", "publisher": "acme", "algorithm": "ed25519",
             "public_key_hex": "…", "state": "active" }],
  "trusted_registries": [],
  "require_provenance": false,
  "accept_retired_keys": true
}
```

Key states:

- `active`: the key is currently trusted.
- `retired`: the key was rotated out. Artifacts it signed are historically valid. They verify as
  `Historical` unless `accept_retired_keys` is false.
- `revoked`: the key is never trusted again, and it cannot be rotated.
- A key that is not in the policy is unknown. It is always rejected.

`TrustPolicy::rotate` retires a key and adds its successor for the same publisher.
`TrustPolicy::revoke` revokes a key. When a policy is loaded, each key's id is checked against a
fresh hash of its public key.

## Verification order

Each step rejects the attestation when it fails:

1. The fields must be in canonical form.
2. The algorithm must be on the allowlist.
3. The key must be in the policy. Its algorithm and publisher must match the attestation.
4. The key must not be revoked. A retired key is accepted only if the policy allows retired keys.
5. The signature must be 64 bytes, and strict Ed25519 verification must succeed over the payload.
6. The name, version, digest and target must equal what the verifier independently knows.
7. The origin registry must be trusted, if the policy lists trusted registries.
8. Provenance must be complete, if the policy requires it.

Errors state what was expected and what was observed.

## Integration

- **Publish.** `spm publish` signs an attestation with the developer key and uploads it with the
  package metadata. The registry server rejects an attestation that is not signed by the
  uploader's key, as the uploader, for exactly this name, version and archive.
- **Install.** Both the registry client and the federated client verify the archive checksum,
  then call `enforce_install` before anything reaches the cache. When a trust policy is
  configured, an attestation is mandatory and must verify. When no policy is configured, the
  legacy publisher-signature check stays in force and the install is audited as
  `install_without_policy`.
- **Federation.** The digest a mirror serves must equal the authoritative registry's digest. A
  disagreement is rejected and audited as `registry_conflict`.
- **Cache.** Cached packages are re-hashed against the authoritative digest. `verify_cached`
  checks raw artifacts against their attestation.
- **Dependency chain.** `verify_chain` verifies every package of a resolved graph. It also checks
  that each attested dependency digest matches the artifact actually resolved for that dependency.
- **Lockfiles.** Lockfiles keep their checksum and signature pins. The attested dependency digests
  add a second binding.
- **Advisories.** `advisory_applies` matches on publisher, name and version together.
- **Offline.** A policy file plus a cached attestation is all verification needs.
- **Audit.** Every event is written as one JSON line to `SALIVO_SECURITY_AUDIT_LOG`, or to
  `~/.salivo/security_audit.log` when that variable is not set. Only identities, key ids, digests
  and reasons are written. Signatures and secrets never are.

## Limitations

- Enforcement is opt-in through the trust policy file, so the existing ecosystem keeps working.
  Deployments that need a guarantee must ship a policy.
- `spm publish` does not yet fill in `dependencies` with locked digests. The resolver does not
  carry them at publish time.
- Provenance is signed and required fields can be enforced, but reproducibility is not
  independently re-built.
