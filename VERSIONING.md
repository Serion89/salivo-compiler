# Salivo Versioning & Release Channel Strategy

This document specifies the Semantic Versioning rules, release channels, compatibility guarantees, and edition policy for the **Salivo Programming Language**.

---

## 1. Semantic Versioning (SemVer 2.0.0)

Salivo strictly adheres to [Semantic Versioning 2.0.0](https://semver.org/):

$$\text{MAJOR}.\text{MINOR}.\text{PATCH}$$

* **MAJOR**: Incremented for breaking language syntax, breaking standard library changes, or compiler ABI breaking updates.
* **MINOR**: Incremented for backwards-compatible new language features, standard library additions, or performance optimizations.
* **PATCH**: Incremented for backwards-compatible bug fixes and diagnostic improvements.

---

## 2. Release Channels

Salivo distributes toolchains across 4 distinct release channels via `salivoup`:

```
┌──────────────┐      6 Weeks      ┌──────────────┐      6 Weeks      ┌──────────────┐
│   Nightly    │ ───────────────>  │     Beta     │ ───────────────>  │    Stable    │
│ (Daily Build)│                   │ (Staging)    │                   │  (Release)   │
└──────────────┘                   └──────────────┘                   └──────────────┘
                                                                             │
                                                                       Every 2 Years
                                                                             │
                                                                             ▼
                                                                      ┌──────────────┐
                                                                      │  LTS Release │
                                                                      │ (2 Year Support)
                                                                      └──────────────┘
```

### A. Nightly Channel
- **Frequency**: Built automatically every 24 hours from `main`.
- **Purpose**: Bleeding-edge testing for core contributors and experimental feature validation under `#[feature(...)]` flags.

### B. Beta Channel
- **Frequency**: Branch cut from `main` every 6 weeks.
- **Purpose**: Final validation and ecosystem integration testing before stable release.

### C. Stable Channel
- **Frequency**: Released every 6 weeks after beta testing.
- **Purpose**: General production use. Guarantees strict backwards compatibility.

### D. LTS Channel (Long Term Support)
- **Frequency**: Designated every 2 years (e.g., v1.0 LTS, v2.0 LTS).
- **Purpose**: Enterprise production deployments. Receives active security patches and critical bug fixes for **2 calendar years**.

---

## 3. Edition System (Compatibility Guarantees)

To allow the language to evolve without breaking existing codebases, Salivo implements an **Edition System** (e.g., `2026 Edition`):

- **Per-Package Opt-in**: Each package specifies its edition in `salivo.toml` (`edition = "2026"`).
- **Compiler Interoperability**: The compiler (`sf`) can compile and link modules written in different editions into the same binary executable.
- **Deprecations**: Features deprecated in Edition $N$ are removed in Edition $N+1$, but existing Edition $N$ code continues to compile indefinitely on newer compiler toolchains.

---

## 4. The Standard Library: What Stays and How Something Goes

- **Within 1.x nothing public is removed or renamed, and nothing changes its meaning.** Public is every `pub` function, type, enum value and constant in `std/`, except in `std/runtime/`. An enum gets no new value, because an old `match` over it must stay complete. A wrong result is a defect, not a promise, and is fixed.
- **A function that has a better successor is marked**, with a comment line right above it: `/// Deprecated since 1.4: use pathJoin`. It names the version and the successor. The function goes on working.
- **It is removed at the earliest in 2.0**, and not before it was marked for a full minor version. The changelog lists it twice: when it is marked and when it goes.
- **Old spellings** (`pathjoin` beside `pathJoin`) are kept as they are. New functions get one spelling only.
- **Limits of a system** may shrink in any version: what gave `Unsupported` may work in the next one.
