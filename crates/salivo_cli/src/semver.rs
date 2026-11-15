// SPDX-License-Identifier: FSL-1.1-Apache-2.0
use std::fmt;
use std::hash::{Hash, Hasher};

#[derive(Debug, Clone)]
pub struct SemVer {
    pub major: u64,
    pub minor: u64,
    pub patch: u64,
    pub pre_release: Option<String>,
    pub build_metadata: Option<String>,
}

impl PartialEq for SemVer {
    fn eq(&self, other: &Self) -> bool {
        self.major == other.major
            && self.minor == other.minor
            && self.patch == other.patch
            && self.pre_release == other.pre_release
    }
}

impl Eq for SemVer {}

impl Hash for SemVer {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.major.hash(state);
        self.minor.hash(state);
        self.patch.hash(state);
        self.pre_release.hash(state);
    }
}

impl PartialOrd for SemVer {
    fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for SemVer {
    fn cmp(&self, other: &Self) -> std::cmp::Ordering {
        match self.major.cmp(&other.major) {
            std::cmp::Ordering::Equal => {}
            ord => return ord,
        }
        match self.minor.cmp(&other.minor) {
            std::cmp::Ordering::Equal => {}
            ord => return ord,
        }
        match self.patch.cmp(&other.patch) {
            std::cmp::Ordering::Equal => {}
            ord => return ord,
        }
        match (&self.pre_release, &other.pre_release) {
            (None, None) => std::cmp::Ordering::Equal,
            (Some(_), None) => std::cmp::Ordering::Less,
            (None, Some(_)) => std::cmp::Ordering::Greater,
            (Some(a), Some(b)) => compare_prerelease(a, b),
        }
    }
}

impl SemVer {
    pub fn new(major: u64, minor: u64, patch: u64) -> Self {
        Self {
            major,
            minor,
            patch,
            pre_release: None,
            build_metadata: None,
        }
    }

    pub fn parse(s: &str) -> Result<Self, String> {
        let s = s.trim();
        let (main_part, build_meta) = if let Some((m, b)) = s.split_once('+') {
            (m, Some(b.to_string()))
        } else {
            (s, None)
        };

        let (ver_part, pre_rel) = if let Some((v, p)) = main_part.split_once('-') {
            (v, Some(p.to_string()))
        } else {
            (main_part, None)
        };

        let parts: Vec<&str> = ver_part.split('.').collect();
        if parts.len() != 3 {
            return Err(format!("Invalid SemVer format: {}", s));
        }

        let major = parse_numeric_identifier(parts[0], "major", s)?;
        let minor = parse_numeric_identifier(parts[1], "minor", s)?;
        let patch = parse_numeric_identifier(parts[2], "patch", s)?;

        if let Some(pre) = &pre_rel {
            validate_identifiers(pre, true, s)?;
        }
        if let Some(build) = &build_meta {
            validate_identifiers(build, false, s)?;
        }

        Ok(SemVer {
            major,
            minor,
            patch,
            pre_release: pre_rel,
            build_metadata: build_meta,
        })
    }

    pub fn parse_lenient(s: &str) -> Result<Self, String> {
        let s = s.trim();
        if let Ok(exact) = Self::parse(s) {
            return Ok(exact);
        }
        let parts: Vec<&str> = s.split('.').collect();
        match parts.len() {
            1 => {
                let major = parse_numeric_identifier(parts[0], "major", s)?;
                Ok(SemVer::new(major, 0, 0))
            }
            2 => {
                let major = parse_numeric_identifier(parts[0], "major", s)?;
                let minor = parse_numeric_identifier(parts[1], "minor", s)?;
                Ok(SemVer::new(major, minor, 0))
            }
            _ => Self::parse(s),
        }
    }
}

fn parse_numeric_identifier(value: &str, component: &str, input: &str) -> Result<u64, String> {
    if value.is_empty()
        || !value.bytes().all(|byte| byte.is_ascii_digit())
        || (value.len() > 1 && value.starts_with('0'))
    {
        return Err(format!("Invalid {component} version in {input}"));
    }
    value
        .parse::<u64>()
        .map_err(|e| format!("Invalid {component} version in {input}: {e}"))
}

fn validate_identifiers(identifiers: &str, is_prerelease: bool, input: &str) -> Result<(), String> {
    if identifiers.is_empty() {
        return Err(format!("Invalid SemVer identifier in {input}"));
    }

    for identifier in identifiers.split('.') {
        if identifier.is_empty() {
            return Err(format!("Invalid SemVer identifier in {input}"));
        }

        let is_ascii_alphanumeric_or_hyphen = identifier
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-');
        if !is_ascii_alphanumeric_or_hyphen {
            return Err(format!("Invalid SemVer identifier in {input}"));
        }

        if is_prerelease
            && identifier.bytes().all(|byte| byte.is_ascii_digit())
            && identifier.len() > 1
            && identifier.starts_with('0')
        {
            return Err(format!("Invalid SemVer identifier in {input}"));
        }
    }
    Ok(())
}

fn compare_prerelease(left: &str, right: &str) -> std::cmp::Ordering {
    use std::cmp::Ordering;

    for (left_id, right_id) in left.split('.').zip(right.split('.')) {
        let left_numeric = left_id.bytes().all(|byte| byte.is_ascii_digit());
        let right_numeric = right_id.bytes().all(|byte| byte.is_ascii_digit());
        let order = match (left_numeric, right_numeric) {
            (true, true) => left_id
                .parse::<u64>()
                .expect("validated numeric prerelease identifier")
                .cmp(
                    &right_id
                        .parse::<u64>()
                        .expect("validated numeric prerelease identifier"),
                ),
            (true, false) => Ordering::Less,
            (false, true) => Ordering::Greater,
            (false, false) => left_id.cmp(right_id),
        };
        if order != Ordering::Equal {
            return order;
        }
    }
    left.split('.').count().cmp(&right.split('.').count())
}

impl fmt::Display for SemVer {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}.{}.{}", self.major, self.minor, self.patch)?;
        if let Some(pre) = &self.pre_release {
            write!(f, "-{}", pre)?;
        }
        if let Some(b) = &self.build_metadata {
            write!(f, "+{}", b)?;
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CmpOp {
    Gt,
    GtEq,
    Lt,
    LtEq,
    Eq,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum VersionReq {
    Wildcard,
    Exact(SemVer),
    Caret(SemVer),
    Tilde(SemVer),
    Range(CmpOp, SemVer),
    Compound(Vec<VersionReq>),
}

impl VersionReq {
    pub fn parse(s: &str) -> Result<Self, String> {
        let s = s.trim();
        if s == "*" || s == "1.*" || s.is_empty() {
            return Ok(VersionReq::Wildcard);
        }

        if s.contains(',') {
            let mut reqs = Vec::new();
            for part in s.split(',') {
                let p = part.trim();
                if !p.is_empty() {
                    reqs.push(Self::parse_single(p)?);
                }
            }
            return Ok(VersionReq::Compound(reqs));
        }

        Self::parse_single(s)
    }

    fn parse_single(s: &str) -> Result<Self, String> {
        let s = s.trim();
        if s == "*" || s == "1.*" || s.is_empty() {
            return Ok(VersionReq::Wildcard);
        }

        if let Some(stripped) = s.strip_prefix('^') {
            let ver = SemVer::parse_lenient(stripped.trim())?;
            return Ok(VersionReq::Caret(ver));
        }

        if let Some(stripped) = s.strip_prefix('~') {
            let ver = SemVer::parse_lenient(stripped.trim())?;
            return Ok(VersionReq::Tilde(ver));
        }

        if let Some(stripped) = s.strip_prefix(">=") {
            let ver = SemVer::parse_lenient(stripped.trim())?;
            return Ok(VersionReq::Range(CmpOp::GtEq, ver));
        }

        if let Some(stripped) = s.strip_prefix('>') {
            let ver = SemVer::parse_lenient(stripped.trim())?;
            return Ok(VersionReq::Range(CmpOp::Gt, ver));
        }

        if let Some(stripped) = s.strip_prefix("<=") {
            let ver = SemVer::parse_lenient(stripped.trim())?;
            return Ok(VersionReq::Range(CmpOp::LtEq, ver));
        }

        if let Some(stripped) = s.strip_prefix('<') {
            let ver = SemVer::parse_lenient(stripped.trim())?;
            return Ok(VersionReq::Range(CmpOp::Lt, ver));
        }

        if let Some(stripped) = s.strip_prefix('=') {
            let ver = SemVer::parse_lenient(stripped.trim())?;
            return Ok(VersionReq::Exact(ver));
        }

        let ver = SemVer::parse_lenient(s)?;
        Ok(VersionReq::Exact(ver))
    }

    pub fn matches(&self, ver: &SemVer) -> bool {
        if let VersionReq::Compound(reqs) = self {
            return reqs.iter().all(|r| r.matches(ver));
        }

        if ver.pre_release.is_some() {
            let req_ver = match self {
                VersionReq::Exact(req)
                | VersionReq::Caret(req)
                | VersionReq::Tilde(req)
                | VersionReq::Range(_, req) => Some(req),
                VersionReq::Wildcard | VersionReq::Compound(_) => None,
            };
            if let Some(req) = req_ver {
                if req.pre_release.is_none() {
                    return false;
                }
                if ver.major != req.major || ver.minor != req.minor || ver.patch != req.patch {
                    return false;
                }
            } else {
                return false;
            }
        }

        match self {
            VersionReq::Wildcard => true,
            VersionReq::Compound(reqs) => reqs.iter().all(|r| r.matches(ver)),
            VersionReq::Exact(req) => ver == req,
            VersionReq::Caret(req) => {
                if ver < req {
                    return false;
                }
                if req.major > 0 {
                    ver.major == req.major
                } else if req.minor > 0 {
                    ver.major == 0 && ver.minor == req.minor
                } else {
                    ver.major == 0 && ver.minor == 0 && ver.patch == req.patch
                }
            }
            VersionReq::Tilde(req) => {
                if ver < req {
                    return false;
                }
                ver.major == req.major && ver.minor == req.minor
            }
            VersionReq::Range(op, req) => match op {
                CmpOp::Gt => ver > req,
                CmpOp::GtEq => ver >= req,
                CmpOp::Lt => ver < req,
                CmpOp::LtEq => ver <= req,
                CmpOp::Eq => ver == req,
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_semver_build_metadata_ignored_in_comparison() {
        let v1 = SemVer::parse("1.2.3+build.1").unwrap();
        let v2 = SemVer::parse("1.2.3+build.2").unwrap();
        assert_eq!(v1, v2);
        assert_eq!(v1.cmp(&v2), std::cmp::Ordering::Equal);

        let req = VersionReq::parse("=1.2.3").unwrap();
        assert!(req.matches(&v1));
        assert!(req.matches(&v2));
    }

    #[test]
    fn test_semver_prerelease_precedence_is_identifier_aware() {
        let versions = [
            "1.0.0-alpha",
            "1.0.0-alpha.1",
            "1.0.0-alpha.beta",
            "1.0.0-beta",
            "1.0.0-beta.2",
            "1.0.0-beta.11",
            "1.0.0-rc.1",
            "1.0.0",
        ];
        for pair in versions.windows(2) {
            assert!(SemVer::parse(pair[0]).unwrap() < SemVer::parse(pair[1]).unwrap());
        }
    }

    #[test]
    fn test_semver_rejects_invalid_identifiers() {
        for version in ["01.2.3", "1.2.3-01", "1.2.3-alpha..1", "1.2.3+"] {
            assert!(
                SemVer::parse(version).is_err(),
                "{version} should be rejected"
            );
        }
    }
}
