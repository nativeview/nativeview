//! DWARF debug-info mode and WebAssembly `.wasm.map` `sourceMappingURL` validation/rewriting.

use std::path::{Path, PathBuf};

use wasm_encoder::{CustomSection, Encode as _, Module, RawSection};
use wasmparser::{Parser, Payload};

/// Controls how DWARF debug info and WebAssembly `.wasm.map` source maps are handled by
/// `wasm-opt`.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum WasmDebugInfo {
    /// Strip debug sections (`--strip-debug`) for smallest production bundles (default).
    #[default]
    Strip,
    /// Preserve DWARF debug and `name` sections (`-g`, omitting `--strip-debug` and skipping
    /// `sort_funcs` so code offsets remain valid for the preserved DWARF sections).
    Dwarf,
    /// Emit a companion `.wasm.map` source map via `wasm-opt --output-source-map` and
    /// `--output-source-map-url` (preserving `-g` and skipping `sort_funcs` so `wasm-opt` can
    /// read input DWARF sections to generate mappings).
    SourceMap {
        /// Optional explicit URL or directory prefix (ending in `/`) embedded in the `.wasm`
        /// `sourceMappingURL` custom section. When `None`, defaults to the companion map filename
        /// (`<name>.wasm.map`).
        source_map_url: Option<String>,
    },
}

impl WasmDebugInfo {
    /// Parses a manifest/CLI value (`"strip"`, `"dwarf"`, `"source-map"` / `"sourcemap"`).
    pub fn parse(raw: &str, source_map_url: Option<String>) -> Result<Self, String> {
        let trimmed = raw.trim();
        if trimmed.eq_ignore_ascii_case("strip") {
            if source_map_url.is_some() {
                return Err(
                    "source_map_url cannot be set when wasm_debug is \"strip\"".to_owned(),
                );
            }
            Ok(Self::Strip)
        } else if trimmed.eq_ignore_ascii_case("dwarf") {
            if source_map_url.is_some() {
                return Err(
                    "source_map_url cannot be set when wasm_debug is \"dwarf\"".to_owned(),
                );
            }
            Ok(Self::Dwarf)
        } else if trimmed.eq_ignore_ascii_case("source-map")
            || trimmed.eq_ignore_ascii_case("sourcemap")
        {
            if let Some(ref url) = source_map_url {
                validate_source_map_url(url)?;
            }
            Ok(Self::SourceMap { source_map_url })
        } else {
            Err(format!(
                "invalid wasm debug mode '{trimmed}' (expected one of: strip, dwarf, source-map)"
            ))
        }
    }

    /// Returns `true` when debug sections must be preserved rather than stripped.
    #[must_use]
    pub const fn preserves_debug_info(&self) -> bool {
        !matches!(self, Self::Strip)
    }

    /// Returns `true` when a companion `.wasm.map` file should be emitted.
    #[must_use]
    pub const fn emits_source_map(&self) -> bool {
        matches!(self, Self::SourceMap { .. })
    }
}

/// Validates a `sourceMappingURL` string:
/// - non-empty with no whitespace (leading, trailing, or internal), ASCII control chars, or `\`
/// - rejects protocol-relative `//...` URLs
/// - rejects dangerous schemes (`javascript:`, `data:`, `file:`, `vbscript:`, etc.) — allows only
///   `http://` / `https://` with a non-empty host, or safe schemeless relative / root-relative paths
/// - rejects `..` path-traversal segments (including percent-encoded dot variants)
pub fn validate_source_map_url(url: &str) -> Result<&str, String> {
    if url.is_empty() || url.chars().any(char::is_whitespace) {
        return Err("source_map_url must be non-empty without whitespace".into());
    }
    if url.bytes().any(|b| b < 0x20 || b == 0x7f) {
        return Err("source_map_url must not contain ASCII control characters".into());
    }
    if url.contains('\\') {
        return Err("source_map_url must not contain backslashes".into());
    }
    if url.starts_with("//") {
        return Err("source_map_url must not be protocol-relative ('//')".into());
    }

    let (base, _) = split_url_suffix(url);
    let path_to_check = if let Some(colon) = base.find(':') {
        let first_slash = base.find('/').unwrap_or(base.len());
        if colon < first_slash {
            let scheme = &base[..colon];
            if !scheme.eq_ignore_ascii_case("http") && !scheme.eq_ignore_ascii_case("https") {
                return Err(format!(
                    "source_map_url scheme '{scheme}:' is not allowed (use http://, https://, or a relative path)"
                ));
            }
            let after_scheme = base[colon..].strip_prefix("://").ok_or_else(|| {
                "source_map_url with http/https scheme must include '://' and a host".to_owned()
            })?;
            let (authority, rest) = match after_scheme.find('/') {
                Some(idx) => (&after_scheme[..idx], &after_scheme[idx..]),
                None => (after_scheme, ""),
            };
            if authority.is_empty() {
                return Err("source_map_url with http/https scheme must include a host".into());
            }
            rest
        } else {
            base
        }
    } else {
        base
    };

    for seg in path_to_check.split('/') {
        if is_dotdot_segment(seg) {
            return Err("source_map_url must not contain '..' path traversal segments".into());
        }
    }

    Ok(url)
}

fn split_url_suffix(url: &str) -> (&str, &str) {
    match url.find(['?', '#']) {
        Some(idx) => (&url[..idx], &url[idx..]),
        None => (url, ""),
    }
}

fn is_dotdot_segment(seg: &str) -> bool {
    seg == ".."
        || seg.eq_ignore_ascii_case("%2e%2e")
        || seg.eq_ignore_ascii_case(".%2e")
        || seg.eq_ignore_ascii_case("%2e.")
}

/// Resolves the `sourceMappingURL` embedded in a `.wasm` binary for a given companion map
/// filename (`map_filename`, e.g. `"app.a1b2c3d4e5f6.wasm.map"`).
///
/// - `configured == None` -> sibling filename `map_filename`.
/// - `configured` base ending with `'/'` -> `<base><map_filename><query/fragment>` (primary & chunks).
/// - `configured` base without trailing `'/'`:
///   - Primary (`!is_chunk`) -> exact `configured` string.
///   - Split chunk (`is_chunk`) -> strips/preserves `?query`/`#fragment`, then if base ends with
///     `.map`, resolves to its sibling directory + `map_filename`; otherwise `<base>/<map_filename>`.
pub fn resolve_source_map_url(
    configured: Option<&str>,
    map_filename: &str,
    is_chunk: bool,
) -> Result<String, String> {
    validate_source_map_url(map_filename)?;
    let Some(raw) = configured else {
        return Ok(map_filename.to_owned());
    };
    let clean = validate_source_map_url(raw)?;
    let (base, suffix) = split_url_suffix(clean);
    if base.ends_with('/') {
        return Ok(format!("{base}{map_filename}{suffix}"));
    }
    if !is_chunk {
        return Ok(clean.to_owned());
    }
    if base.ends_with(".map") {
        let authority_end = base
            .find("://")
            .map(|i| base[i + 3..].find('/').map_or(base.len(), |j| i + 3 + j));
        match base.rsplit_once('/') {
            Some((dir, _)) if authority_end.is_none_or(|a| dir.len() >= a) => {
                Ok(format!("{dir}/{map_filename}{suffix}"))
            }
            _ => Ok(format!("{map_filename}{suffix}")),
        }
    } else {
        Ok(format!("{base}/{map_filename}{suffix}"))
    }
}

/// Replaces (or appends) the WebAssembly `"sourceMappingURL"` custom section in `wasm` with `url`.
pub fn rewrite_source_mapping_url(wasm: &[u8], url: &str) -> Result<Vec<u8>, String> {
    let clean = validate_source_map_url(url)?;
    let mut module = Module::new();
    for payload in Parser::new(0).parse_all(wasm) {
        let payload =
            payload.map_err(|e| format!("failed to parse WASM for sourceMappingURL: {e}"))?;
        if let Payload::CustomSection(reader) = &payload
            && reader.name() == "sourceMappingURL"
        {
            continue;
        }
        if let Some((id, range)) = payload.as_section() {
            module.section(&RawSection {
                id,
                data: &wasm[range],
            });
        }
    }
    let mut data = Vec::with_capacity(clean.len() + 5);
    clean.encode(&mut data);
    module.section(&CustomSection {
        name: "sourceMappingURL".into(),
        data: data.into(),
    });
    Ok(module.finish())
}

/// Returns `<dst>.map` (e.g. `app.wasm` -> `app.wasm.map`).
#[must_use]
pub fn companion_source_map_path(dst: &Path) -> PathBuf {
    let mut os = dst.as_os_str().to_os_string();
    os.push(".map");
    PathBuf::from(os)
}
