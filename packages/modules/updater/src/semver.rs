//! Strict zero-dependency Semantic Versioning 2.0.0 parser and comparator.

use core::cmp::Ordering;
use core::fmt;

use crate::error::UpdaterError;

/// Parsed SemVer 2.0.0 version (`MAJOR.MINOR.PATCH[-PRERELEASE][+BUILD]`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SemVer {
    /// Major version number.
    pub major: u64,
    /// Minor version number.
    pub minor: u64,
    /// Patch version number.
    pub patch: u64,
    /// Optional dot-separated pre-release identifiers (e.g. `["rc", "1"]`).
    pub pre: Vec<String>,
    /// Optional build metadata (ignored for version precedence per SemVer 2.0.0 §10).
    pub build: Option<String>,
}

impl SemVer {
    /// Parses a SemVer string, accepting an optional leading `'v'` / `'V'` prefix.
    pub fn parse(raw: &str) -> Result<Self, UpdaterError> {
        let trimmed = raw.trim();
        let s = trimmed
            .strip_prefix('v')
            .or_else(|| trimmed.strip_prefix('V'))
            .unwrap_or(trimmed);
        if s.is_empty() {
            return Err(UpdaterError::InvalidArg("empty semver string".into()));
        }

        let (without_build, build) = match s.split_once('+') {
            Some((left, b)) => {
                if b.is_empty()
                    || !b
                        .split('.')
                        .all(|p| !p.is_empty() && p.bytes().all(is_ident_byte))
                {
                    return Err(UpdaterError::InvalidArg(format!(
                        "invalid semver build metadata in `{raw}`"
                    )));
                }
                (left, Some(b.to_owned()))
            }
            None => (s, None),
        };

        let (core_part, pre) = match without_build.split_once('-') {
            Some((left, pre_str)) => {
                if pre_str.is_empty() {
                    return Err(UpdaterError::InvalidArg(format!(
                        "empty prerelease in `{raw}`"
                    )));
                }
                let mut parts = Vec::new();
                for ident in pre_str.split('.') {
                    if ident.is_empty() || !ident.bytes().all(is_ident_byte) {
                        return Err(UpdaterError::InvalidArg(format!(
                            "invalid prerelease identifier `{ident}` in `{raw}`"
                        )));
                    }
                    if ident.len() > 1
                        && ident.starts_with('0')
                        && ident.bytes().all(|b| b.is_ascii_digit())
                    {
                        return Err(UpdaterError::InvalidArg(format!(
                            "leading zero in numeric prerelease `{ident}` in `{raw}`"
                        )));
                    }
                    parts.push(ident.to_owned());
                }
                (left, parts)
            }
            None => (without_build, Vec::new()),
        };

        let mut nums = core_part.split('.');
        let major = parse_numeric_part(nums.next(), raw)?;
        let minor = parse_numeric_part(nums.next(), raw)?;
        let patch = parse_numeric_part(nums.next(), raw)?;
        if nums.next().is_some() {
            return Err(UpdaterError::InvalidArg(format!(
                "too many version components in `{raw}`"
            )));
        }

        Ok(Self {
            major,
            minor,
            patch,
            pre,
            build,
        })
    }

    /// Returns `true` when this version has pre-release identifiers.
    #[must_use]
    pub fn is_prerelease(&self) -> bool {
        !self.pre.is_empty()
    }
}

fn is_ident_byte(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'-'
}

fn parse_numeric_part(part: Option<&str>, raw: &str) -> Result<u64, UpdaterError> {
    let Some(s) = part else {
        return Err(UpdaterError::InvalidArg(format!(
            "missing numeric version component in `{raw}`"
        )));
    };
    if s.is_empty() || !s.bytes().all(|b| b.is_ascii_digit()) {
        return Err(UpdaterError::InvalidArg(format!(
            "invalid numeric component `{s}` in `{raw}`"
        )));
    }
    if s.len() > 1 && s.starts_with('0') {
        return Err(UpdaterError::InvalidArg(format!(
            "leading zero in `{s}` in `{raw}`"
        )));
    }
    s.parse::<u64>()
        .map_err(|_| UpdaterError::InvalidArg(format!("version component overflow in `{raw}`")))
}

impl Ord for SemVer {
    fn cmp(&self, other: &Self) -> Ordering {
        self.major
            .cmp(&other.major)
            .then_with(|| self.minor.cmp(&other.minor))
            .then_with(|| self.patch.cmp(&other.patch))
            .then_with(|| compare_prerelease(&self.pre, &other.pre))
    }
}

impl PartialOrd for SemVer {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

fn compare_prerelease(a: &[String], b: &[String]) -> Ordering {
    match (a.is_empty(), b.is_empty()) {
        (true, true) => Ordering::Equal,
        (true, false) => Ordering::Greater,
        (false, true) => Ordering::Less,
        (false, false) => {
            for (x, y) in a.iter().zip(b.iter()) {
                let ord = match (x.parse::<u64>(), y.parse::<u64>()) {
                    (Ok(nx), Ok(ny)) => nx.cmp(&ny),
                    (Ok(_), Err(_)) => Ordering::Less,
                    (Err(_), Ok(_)) => Ordering::Greater,
                    (Err(_), Err(_)) => x.cmp(y),
                };
                if ord != Ordering::Equal {
                    return ord;
                }
            }
            a.len().cmp(&b.len())
        }
    }
}

impl fmt::Display for SemVer {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}.{}.{}", self.major, self.minor, self.patch)?;
        if !self.pre.is_empty() {
            write!(f, "-{}", self.pre.join("."))?;
        }
        if let Some(build) = &self.build {
            write!(f, "+{build}")?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn semver_ordering_follows_spec() {
        let chain = [
            "1.0.0-alpha",
            "1.0.0-alpha.1",
            "1.0.0-alpha.beta",
            "1.0.0-beta",
            "1.0.0-beta.2",
            "1.0.0-beta.11",
            "1.0.0-rc.1",
            "1.0.0",
            "v1.0.1",
            "2.0.0",
        ];
        for pair in chain.windows(2) {
            let a = SemVer::parse(pair[0]).expect("parse a");
            let b = SemVer::parse(pair[1]).expect("parse b");
            assert!(a < b, "expected {a} < {b}");
        }
        assert_eq!(
            SemVer::parse("1.2.3+build1").expect("parse"),
            SemVer {
                major: 1,
                minor: 2,
                patch: 3,
                pre: vec![],
                build: Some("build1".into()),
            }
        );
        assert_eq!(
            SemVer::parse("1.2.3+a").expect("a").cmp(&SemVer::parse("1.2.3+b").expect("b")),
            Ordering::Equal
        );
    }

    #[test]
    fn rejects_malformed_versions() {
        for bad in ["", "1.0", "01.0.0", "1.0.0-", "1.0.0+", "1.0.0-01", "1.2.3.4"] {
            assert!(SemVer::parse(bad).is_err(), "expected error for `{bad}`");
        }
    }
}
