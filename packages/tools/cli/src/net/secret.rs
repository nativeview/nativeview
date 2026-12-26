//! Redacted secret values and injectable environment lookups shared across signing, release,
//! HTTP transport, and deployment subsystems.

use std::collections::BTreeMap;
use std::env;
use std::fmt;

/// Opaque secret container that redacts itself in `Debug` and `Display`.
#[derive(Clone, PartialEq, Eq)]
pub struct SecretValue {
    source_env: String,
    value: String,
}

impl SecretValue {
    /// Wraps `value` originating from `source_env` (used only for redacted placeholders).
    pub fn new(source_env: impl Into<String>, value: impl Into<String>) -> Self {
        Self { source_env: source_env.into(), value: value.into() }
    }

    /// Returns the source label (typically an environment variable name).
    #[must_use]
    pub fn source_env(&self) -> &str {
        &self.source_env
    }

    /// Returns a safe placeholder string (`<redacted:ENV_VAR>`) for logs and errors.
    #[must_use]
    pub fn redacted_placeholder(&self) -> String {
        format!("<redacted:{}>", self.source_env)
    }

    /// Exposes the underlying secret string for direct consumption by crypto or stdin pipes.
    #[must_use]
    pub fn expose_secret(&self) -> &str {
        &self.value
    }
}

impl fmt::Debug for SecretValue {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "SecretValue(<redacted:{}>)", self.source_env)
    }
}

impl fmt::Display for SecretValue {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "<redacted:{}>", self.source_env)
    }
}

/// Environment lookup abstraction for deterministic, race-free credential resolution and tests.
pub trait EnvLookup {
    /// Returns the non-empty value for environment variable `key`, or `None` when unset/blank.
    fn get_var(&self, key: &str) -> Option<String>;
}

/// Live OS environment lookup.
#[derive(Debug, Default, Clone, Copy)]
pub struct OsEnv;

impl EnvLookup for OsEnv {
    fn get_var(&self, key: &str) -> Option<String> {
        env::var(key).ok().filter(|v| !v.trim().is_empty())
    }
}

/// In-memory environment map for deterministic unit tests.
#[derive(Debug, Default, Clone)]
pub struct MapEnv(pub BTreeMap<String, String>);

impl MapEnv {
    /// Builds a [`MapEnv`] from `(key, value)` pairs.
    #[must_use]
    pub fn from_pairs(pairs: &[(&str, &str)]) -> Self {
        Self(pairs.iter().map(|(k, v)| ((*k).to_owned(), (*v).to_owned())).collect())
    }
}

impl EnvLookup for MapEnv {
    fn get_var(&self, key: &str) -> Option<String> {
        self.0.get(key).filter(|v| !v.trim().is_empty()).cloned()
    }
}

/// Scrubs any secret value occurrences from `text`, replacing them with `<redacted:ENV_VAR>`.
#[must_use]
pub fn sanitize_secrets(text: &str, secrets: &[&SecretValue]) -> String {
    let mut out = text.to_owned();
    for secret in secrets {
        let raw = secret.expose_secret();
        if !raw.is_empty() && out.contains(raw) {
            out = out.replace(raw, &secret.redacted_placeholder());
        }
    }
    out
}

/// Redacts query parameters from signed/credential-bearing URLs (such as Azure SAS `fileUploadUrl`,
/// Google Play resumable upload `Location` URIs, or pre-signed S3 URLs) before logging or `Debug`.
#[must_use]
pub fn redact_signed_url(url: &str) -> String {
    match url.split_once('?') {
        Some((base, _)) => format!("{base}?<redacted-query>"),
        None => url.to_owned(),
    }
}
