//! `[INV:apple-five-os-manifests]`: every SwiftPM manifest (`Package.swift`) under `packages/`
//! (excluding macOS-only `example/` harnesses and codegen `templates/`) declares all 5 Apple OS
//! platforms (`.macOS(`, `.iOS(`, `.tvOS(`, `.watchOS(`, `.visionOS(`) in its top-level
//! `Package(platforms: [...])` list.

use crate::source::lexer::{strip, Lang, Strip};
use crate::{RepoIndex, Violation};

/// The 5 Apple OS platforms every `packages/**/Package.swift` manifest must declare.
pub const REQUIRED_APPLE_PLATFORMS: &[&str] = &[
    ".macOS(",
    ".iOS(",
    ".tvOS(",
    ".watchOS(",
    ".visionOS(",
];

/// Minimum number of non-example, non-template `Package.swift` manifests under `packages/` so
/// the guard can never silently go vacuous.
const MIN_EXPECTED_MANIFESTS: usize = 48;

fn is_checked_package_manifest(rel: &str) -> bool {
    if !rel.starts_with("packages/") {
        return false;
    }
    if !(rel.ends_with("/Package.swift") || rel == "Package.swift") {
        return false;
    }
    if rel.contains("/example/") || rel.contains("/templates/") {
        return false;
    }
    true
}

/// Enforces `[INV:apple-five-os-manifests]` across every `Package.swift` under `packages/`.
pub fn check_apple_five_os_manifests(idx: &RepoIndex) -> Vec<Violation> {
    let mut violations = Vec::new();
    let mut checked = 0usize;

    for rel in idx.files_under("packages") {
        if !is_checked_package_manifest(&rel) {
            continue;
        }
        let Some(src) = idx.read_text(&rel) else {
            continue;
        };
        checked += 1;
        scan_package_swift_platforms(&rel, &src, &mut violations);
    }

    assert!(
        checked >= MIN_EXPECTED_MANIFESTS,
        "expected >= {MIN_EXPECTED_MANIFESTS} Package.swift manifests under packages/, found {checked} ([INV:apple-five-os-manifests])"
    );
    violations
}

/// Extracts the byte range `(start, end)` of the `[...]` array passed as the top-level
/// `platforms:` argument to `Package(...)` in comment/string-stripped Swift source.
fn find_top_level_platforms_array(code: &str) -> Option<(usize, usize)> {
    let bytes = code.as_bytes();
    let mut pos = 0usize;

    while let Some(rel) = code[pos..].find("Package") {
        let start = pos + rel;
        let prev_ok = start == 0 || !is_swift_ident_byte(bytes[start - 1]);
        let after_ident = start + "Package".len();
        pos = after_ident;
        if !prev_ok {
            continue;
        }
        let mut i = skip_ws(bytes, after_ident);
        if bytes.get(i) != Some(&b'(') {
            continue;
        }
        // Walk inside `Package(...)` tracking nesting depth.
        let mut paren_depth = 1usize;
        let mut bracket_depth = 0usize;
        let mut brace_depth = 0usize;
        i += 1;

        while i < bytes.len() && paren_depth > 0 {
            if paren_depth == 1
                && bracket_depth == 0
                && brace_depth == 0
                && code[i..].starts_with("platforms")
                && (i == 0 || !is_swift_ident_byte(bytes[i - 1]))
            {
                let after_kw = i + "platforms".len();
                if !bytes.get(after_kw).is_some_and(|&b| is_swift_ident_byte(b)) {
                    let colon = skip_ws(bytes, after_kw);
                    if bytes.get(colon) == Some(&b':') {
                        let open_bracket = skip_ws(bytes, colon + 1);
                        if bytes.get(open_bracket) == Some(&b'[') {
                            let close_bracket = find_matching_bracket(bytes, open_bracket)?;
                            return Some((open_bracket, close_bracket + 1));
                        }
                    }
                }
            }
            match bytes[i] {
                b'(' => paren_depth += 1,
                b')' => paren_depth -= 1,
                b'[' => bracket_depth += 1,
                b']' => bracket_depth = bracket_depth.saturating_sub(1),
                b'{' => brace_depth += 1,
                b'}' => brace_depth = brace_depth.saturating_sub(1),
                _ => {}
            }
            i += 1;
        }
    }
    None
}

fn is_swift_ident_byte(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_'
}

fn skip_ws(bytes: &[u8], mut i: usize) -> usize {
    while i < bytes.len() && bytes[i].is_ascii_whitespace() {
        i += 1;
    }
    i
}

fn find_matching_bracket(bytes: &[u8], open: usize) -> Option<usize> {
    let mut depth = 0usize;
    let mut i = open;
    while i < bytes.len() {
        match bytes[i] {
            b'[' => depth += 1,
            b']' => {
                depth -= 1;
                if depth == 0 {
                    return Some(i);
                }
            }
            _ => {}
        }
        i += 1;
    }
    None
}

fn line_number_at(src: &str, byte_offset: usize) -> usize {
    src[..byte_offset.min(src.len())]
        .bytes()
        .filter(|&b| b == b'\n')
        .count()
        + 1
}

/// Scans one `Package.swift` source and appends violations if `Package(platforms: [...])` is
/// missing or omits any of the 5 Apple OS platforms.
pub fn scan_package_swift_platforms(rel: &str, src: &str, out: &mut Vec<Violation>) {
    let code = strip(Lang::Swift, src, Strip::CommentsAndStrings);
    let Some((start, end)) = find_top_level_platforms_array(&code) else {
        out.push(Violation::new(
            rel,
            1,
            "",
            "Package.swift is missing a top-level `platforms: [...]` list inside `Package(...)` ([INV:apple-five-os-manifests])",
        ));
        return;
    };

    let platforms_slice = &code[start..end];
    let missing: Vec<&str> = REQUIRED_APPLE_PLATFORMS
        .iter()
        .copied()
        .filter(|needle| !platforms_slice.contains(needle))
        .collect();

    if !missing.is_empty() {
        let line = line_number_at(src, start);
        out.push(Violation::at(
            rel,
            src,
            line,
            format!(
                "Package.swift `platforms:` is missing Apple OS declaration(s): {} ([INV:apple-five-os-manifests])",
                missing.join(", ")
            ),
        ));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MANIFEST: &str = "packages/modules/demo/Package.swift";

    #[test]
    fn accepts_single_and_multiline_five_os_manifests() {
        let single_line = r#"
// swift-tools-version: 6.0
import PackageDescription

let package = Package(
    name: "NativeViewDemoApple",
    platforms: [.macOS(.v13), .iOS(.v16), .tvOS(.v16), .watchOS(.v9), .visionOS(.v1)],
    products: [],
    targets: []
)
"#;
        let mut out = Vec::new();
        scan_package_swift_platforms(MANIFEST, single_line, &mut out);
        assert!(out.is_empty(), "{out:?}");

        let multiline = r#"
// swift-tools-version: 6.0
import PackageDescription

let package = Package(
    name: "NativeViewDemoApple",
    platforms: [
        .iOS(.v17),
        .macOS(.v14),
        .tvOS(.v17),
        .watchOS(.v10),
        .visionOS(.v2),
    ],
    targets: []
)
"#;
        let mut out = Vec::new();
        scan_package_swift_platforms(MANIFEST, multiline, &mut out);
        assert!(out.is_empty(), "{out:?}");
    }

    #[test]
    fn flags_missing_platform_commented_platform_and_nested_when_clause() {
        let missing_vision = r#"
let package = Package(
    name: "Demo",
    platforms: [.macOS(.v13), .iOS(.v16), .tvOS(.v16), .watchOS(.v9)],
    targets: [
        .target(
            name: "Demo",
            linkerSettings: [.linkedFramework("UIKit", .when(platforms: [.visionOS]))]
        ),
    ]
)
"#;
        let mut out = Vec::new();
        scan_package_swift_platforms(MANIFEST, missing_vision, &mut out);
        assert_eq!(out.len(), 1, "{out:?}");
        assert!(out[0].reason.contains(".visionOS("), "{out:?}");

        let commented_out = r#"
let package = Package(
    name: "Demo",
    platforms: [
        .macOS(.v13),
        .iOS(.v16),
        // .tvOS(.v16),
        /* .watchOS(.v9), */
        .visionOS(.v1),
    ],
    targets: []
)
"#;
        let mut out = Vec::new();
        scan_package_swift_platforms(MANIFEST, commented_out, &mut out);
        assert_eq!(out.len(), 1, "{out:?}");
        assert!(out[0].reason.contains(".tvOS(") && out[0].reason.contains(".watchOS("), "{out:?}");

        let no_platforms = r#"
let package = Package(
    name: "Demo",
    targets: [
        .target(name: "Demo", linkerSettings: [.linkedFramework("AppKit", .when(platforms: [.macOS]))]),
    ]
)
"#;
        let mut out = Vec::new();
        scan_package_swift_platforms(MANIFEST, no_platforms, &mut out);
        assert_eq!(out.len(), 1, "{out:?}");
        assert!(out[0].reason.contains("missing a top-level `platforms:"), "{out:?}");
    }
}
