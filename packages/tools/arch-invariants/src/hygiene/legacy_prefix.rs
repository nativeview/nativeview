//! Permanent `[INV:zero-legacy-prefix]` guard (see `docs/design/archive/rename-spec.md` §3).
//!
//! Enforces zero remaining occurrences of the retired three-letter legacy prefix across every
//! tracked repository path and non-binary tracked text file (plus any generated ABI outputs
//! present on disk under `packages/` or `cxx/`), with zero allowlist or self-exemptions.
//!
//! The retired three-letter pattern is constructed dynamically from byte arrays so this guard
//! source itself contains zero literal legacy tokens and passes its own scan cleanly.

use std::collections::BTreeSet;

use crate::{is_binary_ext, RepoIndex, Violation};

const LOWER: &[u8] = concat!("n", "ve").as_bytes();
const TITLE: &[u8] = concat!("N", "ve").as_bytes();
const UPPER: &[u8] = concat!("N", "VE").as_bytes();

/// Non-English lowercase compound suffixes immediately following `LOWER`.
const LOWER_COMPOUND_SUFFIXES: &[&[u8]] = &[
    b"state", b"reloc", b"snap", b"demo", b"wal", b"win", b"ctx", b"cam", b"2", b"q", b"v",
];

/// Fixed-width uppercase wire magic suffixes immediately following `UPPER`.
const UPPER_MAGIC_SUFFIXES: &[&[u8]] = &[
    b"OP001", b"STATE", b"RELOC", b"WIRE2", b"TBLS1", b"2", b"1", b"V", b"Q", b"S",
];

const EXTRA_BINARY_EXTS: &[&str] = &[
    ".icns", ".bz2", ".xz", ".7z", ".bin", ".exe", ".aar", ".mp4", ".mov", ".wav", ".mp3",
];

fn is_skipped_binary_ext(rel: &str) -> bool {
    is_binary_ext(rel)
        || EXTRA_BINARY_EXTS.iter().any(|ext| {
            rel.len() >= ext.len()
                && rel.as_bytes()[rel.len() - ext.len()..].eq_ignore_ascii_case(ext.as_bytes())
        })
}

fn is_ident(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_'
}

fn is_escaped_ws_before(bytes: &[u8], pos: usize) -> bool {
    if pos >= 2 && bytes[pos - 2] == b'\\' && matches!(bytes[pos - 1], b'n' | b'r' | b't') {
        return true;
    }
    if pos >= 6
        && &bytes[pos - 6..pos - 4] == b"\\u"
        && bytes[pos - 4..pos].iter().all(u8::is_ascii_hexdigit)
    {
        return true;
    }
    false
}

/// Returns the end byte offset of a genuine legacy-prefix match starting at `start` (where
/// `bytes[start..start + 3]` equals `LOWER`, `TITLE`, or `UPPER`), or `None` when the occurrence
/// is an ordinary English word or mixed-case compound.
///
/// The case-aware boundary rules of `docs/design/archive/rename-spec.md` §2.
fn match_legacy_at(bytes: &[u8], start: usize) -> Option<(usize, usize)> {
    let end = start + 3;
    let tok = &bytes[start..end];
    let prev = start.checked_sub(1).map(|i| bytes[i]);
    let nxt = bytes.get(end).copied();
    let esc_ws = is_escaped_ws_before(bytes, start);

    // ---- CASE 1: ALL-CAPS ----
    if tok == UPPER {
        // Explicit `C<UPPER>ABI` C-interop token.
        if prev == Some(b'C') && bytes[end..].starts_with(b"ABI") {
            return Some((start - 1, end + 3));
        }

        let left_ok = match prev {
            None => true,
            Some(p) if !p.is_ascii_alphabetic() => true,
            _ if esc_ws => true,
            Some(b'D') => start < 2 || !bytes[start - 2].is_ascii_alphabetic(),
            _ => false,
        };
        if !left_ok {
            return None;
        }

        // Explicit `<UPPER>CameraDemo` token.
        if bytes[end..].starts_with(b"CameraDemo")
            && !bytes.get(end + 10).copied().is_some_and(is_ident)
        {
            return Some((start, end + 10));
        }

        // Explicit fixed-width magic suffixes (longest first).
        for &suf in UPPER_MAGIC_SUFFIXES {
            if bytes[end..].starts_with(suf) {
                let after_idx = end + suf.len();
                if !bytes.get(after_idx).copied().is_some_and(|b| b.is_ascii_alphanumeric()) {
                    return Some((start, after_idx));
                }
            }
        }

        // Protect ALL-CAPS English words (`CONVERT`, `ENVELOPE`, `INVERSE`, `INVENTORY`, ...).
        if nxt.is_some_and(|b| b.is_ascii_alphabetic()) {
            return None;
        }
        return Some((start, end));
    }

    // ---- CASE 2: TitleCase ----
    if tok == TITLE {
        let left_ok = match prev {
            None => true,
            Some(p) if !p.is_ascii_alphabetic() => true,
            _ if esc_ws => true,
            Some(p) if p.is_ascii_lowercase() => true,
            Some(b'C') => start < 2 || !bytes[start - 2].is_ascii_alphabetic(),
            _ if start >= 3
                && &bytes[start - 3..start] == b"RCT"
                && (start == 3 || !bytes[start - 4].is_ascii_alphabetic()) =>
            {
                true
            }
            _ if start >= 2 && &bytes[start - 2..start] == b"Wm" => true,
            _ => false,
        };
        if !left_ok {
            return None;
        }

        if matches!(nxt, Some(b'2' | b'v'))
            && !bytes.get(end + 1).copied().is_some_and(|b| b.is_ascii_lowercase())
        {
            return Some((start, end + 1));
        }

        if nxt.is_some_and(|b| b.is_ascii_lowercase()) {
            return None;
        }
        return Some((start, end));
    }

    // ---- CASE 3: lowercase ----
    if tok == LOWER {
        // Protect `\nversion` / `\nvelope` where `\` directly precedes the first letter.
        if prev == Some(b'\\') {
            return None;
        }

        let left_lib = start >= 3
            && &bytes[start - 3..start] == b"lib"
            && (start == 3 || !is_ident(bytes[start - 4]));
        let left_flag = start >= 2
            && matches!(&bytes[start - 2..start], b"-l" | b"-P")
            && (start == 2 || !bytes[start - 3].is_ascii_alphanumeric());
        let left_ok = prev.is_none()
            || prev.is_some_and(|p| !p.is_ascii_alphabetic())
            || esc_ws
            || left_lib
            || left_flag;
        if !left_ok {
            return None;
        }

        if let Some(n) = nxt
            && (n.is_ascii_lowercase() || n == b'2')
        {
            for &suf in LOWER_COMPOUND_SUFFIXES {
                if bytes[end..].starts_with(suf) {
                    let after_idx = end + suf.len();
                    if !bytes.get(after_idx).copied().is_some_and(|b| b.is_ascii_lowercase()) {
                        return Some((start, after_idx));
                    }
                }
            }
            if n.is_ascii_lowercase() {
                return None;
            }
        }

        return Some((start, end));
    }

    None
}

fn find_matches_in_str<'a>(s: &'a str, out: &mut Vec<&'a str>) {
    let bytes = s.as_bytes();
    if bytes.len() < 3 {
        return;
    }
    let mut i = 0;
    let limit = bytes.len() - 2;
    while i < limit {
        let b0 = bytes[i];
        let is_candidate = (b0 == LOWER[0] && bytes[i + 1] == LOWER[1] && bytes[i + 2] == LOWER[2])
            || (b0 == TITLE[0]
                && ((bytes[i + 1] == TITLE[1] && bytes[i + 2] == TITLE[2])
                    || (bytes[i + 1] == UPPER[1] && bytes[i + 2] == UPPER[2])));
        if is_candidate
            && let Some((m_start, m_end)) = match_legacy_at(bytes, i)
        {
            out.push(&s[m_start..m_end]);
            i = m_end;
            continue;
        }
        i += 1;
    }
}

fn diagnostic_reason(tok: &str) -> String {
    format!(
        "[{tok}]: legacy prefix banned by [INV:zero-legacy-prefix]; use nativeview-* / NativeView* for packages or nv_* / Nv* / NV_* for ABI, CLI, macros, env vars, and types."
    )
}

/// Scans a repository-relative path segment-by-segment for legacy prefix tokens.
pub fn scan_legacy_prefix_in_path(rel: &str, out: &mut Vec<Violation>) {
    let mut hits = Vec::new();
    for seg in rel.split('/') {
        hits.clear();
        find_matches_in_str(seg, &mut hits);
        for tok in &hits {
            out.push(Violation::new(rel, 0, seg, diagnostic_reason(tok)));
        }
    }
}

/// Scans text content line-by-line for legacy prefix tokens.
pub fn scan_legacy_prefix_in_text(rel: &str, text: &str, out: &mut Vec<Violation>) {
    let mut hits = Vec::new();
    for (idx, line) in text.lines().enumerate() {
        hits.clear();
        find_matches_in_str(line, &mut hits);
        for tok in &hits {
            out.push(Violation::new(rel, idx + 1, line, diagnostic_reason(tok)));
        }
    }
}

fn is_generated_abi_path(rel: &str) -> bool {
    rel.contains(".generated.") || (rel.ends_with(".java") && rel.contains("/host/generated/"))
}

/// Enforces `[INV:zero-legacy-prefix]` across every tracked repository path and non-binary
/// tracked text file (plus any generated ABI artifacts present on disk), with zero exemptions.
pub fn check_zero_legacy_prefix(idx: &RepoIndex) -> Vec<Violation> {
    let mut violations = Vec::new();
    let mut scanned = 0usize;
    let mut seen: BTreeSet<String> = BTreeSet::new();

    for rel in &idx.tracked {
        seen.insert(rel.clone());
        scan_legacy_prefix_in_path(rel, &mut violations);
        if is_skipped_binary_ext(rel) {
            continue;
        }
        let Some(content) = idx.read_text_arc(rel) else {
            continue;
        };
        if content.as_bytes().iter().take(8192).any(|&b| b == 0) {
            continue;
        }
        scanned += 1;
        let hits = crate::source::memo::memo_file_scan("zero_legacy_prefix", rel, &content, |r, text| {
            let mut local = Vec::new();
            scan_legacy_prefix_in_text(r, text, &mut local);
            local
        });
        violations.extend(hits.iter().cloned());
    }

    // Also scan any untracked gitignored generated ABI outputs materialized on disk.
    for root in ["packages", "cxx"] {
        for rel in idx.files_under(root) {
            if !is_generated_abi_path(&rel) || !seen.insert(rel.clone()) {
                continue;
            }
            scan_legacy_prefix_in_path(&rel, &mut violations);
            if is_skipped_binary_ext(&rel) {
                continue;
            }
            let Some(content) = idx.read_text_arc(&rel) else {
                continue;
            };
            if content.as_bytes().iter().take(8192).any(|&b| b == 0) {
                continue;
            }
            scanned += 1;
            let hits = crate::source::memo::memo_file_scan("zero_legacy_prefix", &rel, &content, |r, text| {
                let mut local = Vec::new();
                scan_legacy_prefix_in_text(r, text, &mut local);
                local
            });
            violations.extend(hits.iter().cloned());
        }
    }

    assert!(
        scanned > 100,
        "[INV:zero-legacy-prefix] must scan the tracked repository so it cannot pass vacuously (scanned {scanned})"
    );
    violations
}

#[cfg(test)]
mod tests {
    use super::{scan_legacy_prefix_in_path, scan_legacy_prefix_in_text, LOWER, TITLE, UPPER};

    /// Expands `@L@`, `@C@`, `@U@` placeholders into the dynamically constructed retired prefix so
    /// this test file itself contains zero literal legacy tokens.
    fn leg(template: &str) -> String {
        let lo = std::str::from_utf8(LOWER).expect("ascii");
        let ti = std::str::from_utf8(TITLE).expect("ascii");
        let up = std::str::from_utf8(UPPER).expect("ascii");
        template
            .replace("@L@", lo)
            .replace("@C@", ti)
            .replace("@U@", up)
    }

    #[test]
    fn flags_all_legacy_prefix_surfaces() {
        let text_cases = [
            ("Cargo.toml", r#"name = "@L@-engine""#),
            ("src/lib.rs", "use @L@_abi::@C@SceneView;"),
            ("include/abi.h", "uint32_t @L@_get_interface(uint32_t id);"),
            ("src/Main.java", "package dev.@L@.host;"),
            ("package.json", r#""name": "@@L@/host""#),
            ("CMakeLists.txt", "target_compile_definitions(app PRIVATE -D@U@_BUILD=1)"),
            ("Package.swift", r#"module C@U@ABI {}"#),
            ("Sources/Host.swift", "import C@C@Abi"),
            ("src/ObjC.mm", "@interface RCT@C@ComponentView : UIView"),
            ("src/wire.rs", r#"const MAGIC: &[u8; 4] = b"@U@2";"#),
            ("src/events.rs", r#"const EV: &[u8; 4] = b"@U@V";"#),
            ("src/state.rs", r#"const ST: &[u8; 8] = b"@U@STATE";"#),
            ("src/ext.rs", "let ext = \".@L@2\";"),
            ("src/file.rs", "let name = \"frame0.@L@state\";"),
            ("src/link.sh", "cc -l@L@_runtime lib@L@_runtime.a"),
            ("src/esc.rs", r#"let s = "line1\n@L@_abi";"#),
            ("src/demo.swift", "struct @U@CameraDemo {}"),
        ];
        for (path, tmpl) in text_cases {
            let input = leg(tmpl);
            let mut v = Vec::new();
            scan_legacy_prefix_in_text(path, &input, &mut v);
            assert!(
                !v.is_empty(),
                "expected [INV:zero-legacy-prefix] to flag `{tmpl}` in {path}"
            );
            assert!(
                v[0].reason.contains("[INV:zero-legacy-prefix]"),
                "unexpected diagnostic: {}",
                v[0].reason
            );
        }

        let path_cases = [
            "packages/core/host-java/src/main/java/dev/@L@/host/Runtime.java",
            "packages/core/host-swift/Sources/@C@Host/Scene.swift",
            "cxx/cmake/@C@Runtime.cmake",
            "examples/embed-card/@L@.toml",
            "docs/content/getting-started/why-@L@.mdx",
        ];
        for tmpl in path_cases {
            let p = leg(tmpl);
            let mut v = Vec::new();
            scan_legacy_prefix_in_path(&p, &mut v);
            assert!(
                !v.is_empty(),
                "expected [INV:zero-legacy-prefix] to flag legacy path `{tmpl}`"
            );
        }
    }

    #[test]
    fn zero_false_positives_on_english_words_and_mixed_case_compounds() {
        let clean_lines = [
            "convert conversion convenience convention converge",
            "inverse invert invent inventory envelope unverified reinvent canvas",
            "CONVERT CONVERSION ENVELOPE INVERSE INVENTORY",
            "VersionVector SystemEnvEvent ValidationVector TokenVerifier",
            "liveEnvEvents kotlinVersion runVerticalAlign MinVersion kWidgetActionVerb",
            r#"let escaped = "\nversion \nvelope";"#,
            "nativeview-engine nativeview_abi NativeViewHost nv_get_interface NvSceneView NV_MOD_OK",
            "NV02 NV0V NV0Q NV_STATE NV_OP001 io.github.nativeview @nativeview/host",
        ];
        let joined = clean_lines.join("\n");
        let mut v = Vec::new();
        scan_legacy_prefix_in_text("src/clean.rs", &joined, &mut v);
        assert!(v.is_empty(), "unexpected false positives: {v:#?}");

        let clean_paths = [
            "packages/core/codec/src/convert.rs",
            "packages/core/host-java/src/main/java/io/github/nativeview/host/SceneReader.java",
            "packages/modules/system-env/src/lib.rs",
            "docs/design/archive/rename-spec.md",
        ];
        for p in clean_paths {
            let mut pv = Vec::new();
            scan_legacy_prefix_in_path(p, &mut pv);
            assert!(pv.is_empty(), "unexpected false positive on path `{p}`: {pv:#?}");
        }
    }
}
