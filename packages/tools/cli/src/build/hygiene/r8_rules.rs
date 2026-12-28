//! ProGuard / R8 keep-rule verification and Compose release rule synthesis for `nv build`.
//!
//! Ensures every JNI entrypoint class (`Java_<pkg>_<Class>_<method>`) and every JNI-reflected
//! hybrid callback class (`FindClass("io/github/nativeview/...")`) is covered by shipped
//! `consumer.pro` / `consumer-rules.pro` / `proguard-rules.pro` rules so R8 release minification
//! never strips or renames native bridges.

use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};

/// One required JNI class / callback that R8 keep rules must preserve.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct RequiredJniKeep {
    /// Fully qualified JVM binary class name (dot-separated, `$` for nested classes).
    pub class_name: String,
    /// Why this class must be kept (e.g. `"native methods"`, `"JNI FindClass reflection"`).
    pub reason: &'static str,
    /// Whether full member retention (`{ *; }`) is needed rather than only `native <methods>;`.
    pub needs_all_members: bool,
}

/// ProGuard/R8 directive flavor distinguishing class retention from member-only retention.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum KeepDirectiveKind {
    /// `-keep`: retains matching classes and their listed members.
    Keep,
    /// `-keepclasseswithmembers`: retains matching classes if they contain the listed members.
    KeepClassesWithMembers,
    /// `-keepclassmembers`: retains listed members ONLY if the class itself is kept elsewhere.
    KeepClassMembers,
}

/// Parsed single `-keep*` ProGuard/R8 rule.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct KeepRule {
    pub kind: KeepDirectiveKind,
    pub class_pattern: String,
    pub keeps_native_methods: bool,
    pub keeps_all_members: bool,
}

/// Parses ProGuard/R8 `-keep` / `-keepclassmembers` / `-keepclasseswithmembers` directives.
pub(crate) fn parse_keep_rules(text: &str) -> Vec<KeepRule> {
    let mut cleaned = String::with_capacity(text.len());
    for line in text.lines() {
        let no_comment = line.split('#').next().unwrap_or("");
        cleaned.push_str(no_comment);
        cleaned.push('\n');
    }

    let mut rules = Vec::new();
    let bytes = cleaned.as_bytes();
    let mut i = 0usize;
    while i < bytes.len() {
        if bytes[i] == b'-' {
            let rest = &cleaned[i..];
            let directive = if rest.starts_with("-keepclasseswithmembers") {
                Some((23, KeepDirectiveKind::KeepClassesWithMembers))
            } else if rest.starts_with("-keepclassmembers") {
                Some((17, KeepDirectiveKind::KeepClassMembers))
            } else if rest.starts_with("-keep")
                && rest[5..].chars().next().is_some_and(|c| c.is_whitespace() || c == ',')
            {
                Some((5, KeepDirectiveKind::Keep))
            } else {
                None
            };
            if let Some((dlen, kind)) = directive {
                let body_start = i + dlen;
                let (header, members, next_i) = extract_rule_span(&cleaned, body_start);
                if header_has_weakening_keep_modifier(header) {
                    i = next_i;
                    continue;
                }
                if let Some(pattern) = extract_class_pattern(header) {
                    // Bare `-keep class Foo` (no `{ ... }` member specification) keeps only the
                    // class entry itself, NOT its methods/fields.
                    let keeps_all = members.is_some_and(|m| {
                        m.contains("*;") || m.contains("* ;") || m.trim() == "*"
                    });
                    let keeps_native =
                        keeps_all || members.is_some_and(|m| m.contains("native <methods>"));
                    rules.push(KeepRule {
                        kind,
                        class_pattern: pattern,
                        keeps_native_methods: keeps_native,
                        keeps_all_members: keeps_all,
                    });
                }
                i = next_i;
                continue;
            }
        }
        i += 1;
    }
    rules
}

fn extract_rule_span(text: &str, start: usize) -> (&str, Option<&str>, usize) {
    let bytes = text.as_bytes();
    let mut pos = start;
    while pos < bytes.len() {
        if bytes[pos] == b'{' {
            let header = &text[start..pos];
            let mut depth = 1usize;
            let member_start = pos + 1;
            pos += 1;
            while pos < bytes.len() && depth > 0 {
                if bytes[pos] == b'{' {
                    depth += 1;
                } else if bytes[pos] == b'}' {
                    depth -= 1;
                }
                pos += 1;
            }
            let member_end = pos.saturating_sub(1).max(member_start);
            return (header, Some(&text[member_start..member_end]), pos);
        }
        if bytes[pos] == b'\n' {
            let next_non_ws = text[pos + 1..]
                .find(|c: char| !c.is_whitespace())
                .map(|off| pos + 1 + off);
            if next_non_ws.is_none_or(|n| bytes[n] == b'-') {
                return (&text[start..pos], None, pos + 1);
            }
        }
        pos += 1;
    }
    (&text[start..], None, bytes.len())
}

fn header_has_weakening_keep_modifier(header: &str) -> bool {
    let Some(rest) = header.strip_prefix(',') else {
        return false;
    };
    let mods_end = rest.find(char::is_whitespace).unwrap_or(rest.len());
    rest[..mods_end].split(',').any(|m| {
        let t = m.trim();
        t.eq_ignore_ascii_case("allowobfuscation") || t.eq_ignore_ascii_case("allowshrinking")
    })
}

fn extract_class_pattern(header: &str) -> Option<String> {
    let tokens: Vec<&str> = header.split_whitespace().collect();
    for (idx, tok) in tokens.iter().enumerate() {
        if matches!(*tok, "class" | "interface" | "enum" | "@interface") {
            let next = tokens.get(idx + 1)?;
            let clean = next.trim_end_matches('{').trim();
            if !clean.is_empty() {
                return Some(clean.to_owned());
            }
        }
    }
    None
}

/// Matches a ProGuard class pattern (`**` matches any chars including `.`, `*` matches any chars
/// except `.`) against a JVM binary class name.
pub(crate) fn proguard_class_matches(pattern: &str, class_name: &str) -> bool {
    let p: Vec<char> = pattern.chars().collect();
    let s: Vec<char> = class_name.chars().collect();
    match_pg(&p, &s)
}

fn match_pg(p: &[char], s: &[char]) -> bool {
    match (p.first(), s.first()) {
        (None, None) => true,
        (Some('*'), _) if p.get(1) == Some(&'*') => {
            let rest = &p[2..];
            (0..=s.len()).any(|i| match_pg(rest, &s[i..]))
        }
        (Some('*'), _) => {
            let rest = &p[1..];
            if match_pg(rest, s) {
                return true;
            }
            for (i, &ch) in s.iter().enumerate() {
                if ch == '.' {
                    break;
                }
                if match_pg(rest, &s[i + 1..]) {
                    return true;
                }
            }
            false
        }
        (Some('?'), Some(&ch)) if ch != '.' => match_pg(&p[1..], &s[1..]),
        (Some(&pc), Some(&sc)) if pc == sc => match_pg(&p[1..], &s[1..]),
        _ => false,
    }
}

/// Checks whether `rules` satisfy `req`: requires BOTH class retention (`-keep` or
/// `-keepclasseswithmembers`, NOT `-keepclassmembers` alone) and required member retention.
pub(crate) fn rule_set_covers(rules: &[KeepRule], req: &RequiredJniKeep) -> bool {
    let mut class_kept = false;
    let mut members_kept = false;
    for r in rules {
        if !proguard_class_matches(&r.class_pattern, &req.class_name) {
            continue;
        }
        let matches_members = if req.needs_all_members {
            r.keeps_all_members
        } else {
            r.keeps_native_methods || r.keeps_all_members
        };
        if matches_members {
            members_kept = true;
        }
        match r.kind {
            KeepDirectiveKind::Keep => class_kept = true,
            KeepDirectiveKind::KeepClassesWithMembers if matches_members => class_kept = true,
            KeepDirectiveKind::KeepClassesWithMembers | KeepDirectiveKind::KeepClassMembers => {}
        }
        if class_kept && members_kept {
            return true;
        }
    }
    false
}

/// Extracts JVM class names exported as `Java_io_github_nativeview_<pkg>_<Class>_<method>` or
/// looked up via `FindClass("io/github/nativeview/...")` from a C/C++ JNI source file.
pub(crate) fn extract_jni_requirements_from_cpp(src: &str) -> Vec<RequiredJniKeep> {
    let mut out = BTreeSet::new();

    // 1. `Java_io_github_nativeview_..._<Method>(` JNI native method exports.
    let mut scan = src;
    while let Some(pos) = scan.find("Java_io_github_nativeview_") {
        let tail = &scan[pos + 5..];
        let end = tail
            .find(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
            .unwrap_or(tail.len());
        let sym = &tail[..end];
        let after = tail[end..].trim_start();
        if after.starts_with('(')
            && let Some(class_name) = jni_symbol_to_class_name(sym)
            && !class_name.contains("Test")
        {
            out.insert(RequiredJniKeep {
                class_name,
                reason: "JNI native entrypoint",
                needs_all_members: false,
            });
        }
        scan = &tail[end..];
    }

    // 2. `FindClass("io/github/nativeview/...")` reflected callback / data classes.
    let mut fscan = src;
    while let Some(pos) = fscan.find("FindClass(\"io/github/nativeview/") {
        let tail = &fscan[pos + 11..];
        if let Some(end) = tail.find('"') {
            let raw = &tail[..end];
            if !raw.is_empty() && !raw.contains("Test") {
                out.insert(RequiredJniKeep {
                    class_name: raw.replace('/', "."),
                    reason: "JNI FindClass reflection",
                    needs_all_members: true,
                });
            }
            fscan = &tail[end + 1..];
        } else {
            break;
        }
    }

    out.into_iter().collect()
}

/// Converts a JNI mangled symbol body (`io_github_nativeview_modules_gpu_1canvas_GpuSurfaceNative_nativeFoo`
/// or overloaded `io_github_nativeview_host_NativeRuntime_completeHostRequest__JJI`)
/// into its JVM class name (`io.github.nativeview.modules.gpu_canvas.GpuSurfaceNative` /
/// `io.github.nativeview.host.NativeRuntime`).
fn jni_symbol_to_class_name(sym: &str) -> Option<String> {
    // Strip JNI overloaded-method signature suffix (`__<arg-types>`).
    let base = sym.split("__").next().unwrap_or(sym);
    // Unescape `_1` -> literal `_`, `_00024` -> `$`, while splitting unescaped `_` segments.
    let mut segments: Vec<String> = Vec::new();
    let mut cur = String::new();
    let bytes = base.as_bytes();
    let mut i = 0usize;
    while i < bytes.len() {
        if bytes[i] == b'_' {
            if bytes.get(i + 1) == Some(&b'1') {
                cur.push('_');
                i += 2;
                continue;
            }
            if base[i..].starts_with("_00024") {
                cur.push('$');
                i += 6;
                continue;
            }
            segments.push(std::mem::take(&mut cur));
            i += 1;
            continue;
        }
        cur.push(bytes[i] as char);
        i += 1;
    }
    if !cur.is_empty() {
        segments.push(cur);
    }
    // Need at least `<pkg...>.<Class>.<method>`.
    if segments.len() < 4 {
        return None;
    }
    segments.pop(); // drop method name
    Some(segments.join("."))
}

/// Verifies `requirements` against the parsed `rules`, returning an actionable error listing every
/// uncovered class and the exact `-keep` rule needed.
pub(crate) fn verify_keep_rules_cover(
    rules: &[KeepRule],
    requirements: &[RequiredJniKeep],
    context_label: &str,
) -> Result<(), String> {
    let missing: Vec<&RequiredJniKeep> = requirements
        .iter()
        .filter(|req| !rule_set_covers(rules, req))
        .collect();
    if missing.is_empty() {
        return Ok(());
    }
    let mut msg = format!(
        "R8/ProGuard keep-rule verification failed ({context_label}): {} JNI class(es) would be stripped under release minification:\n",
        missing.len()
    );
    for item in missing {
        let body = if item.needs_all_members { "{ *; }" } else { "{ native <methods>; }" };
        msg.push_str(&format!(
            "  - {} ({})\n    add: -keep class {} {}\n",
            item.class_name, item.reason, item.class_name, body
        ));
    }
    Err(msg)
}

fn collect_cpp_files(dir: &Path) -> Vec<PathBuf> {
    if !dir.is_dir() {
        return Vec::new();
    }
    let mut out = Vec::new();
    let mut stack = vec![dir.to_path_buf()];
    while let Some(cur) = stack.pop() {
        let Ok(entries) = fs::read_dir(&cur) else {
            continue;
        };
        for entry in entries.flatten() {
            let p = entry.path();
            if p.is_dir() {
                if p.file_name().and_then(|n| n.to_str()) != Some("tests") {
                    stack.push(p);
                }
            } else if p.is_file()
                && matches!(
                    p.extension().and_then(|e| e.to_str()),
                    Some("cpp" | "cc" | "c" | "hpp" | "h")
                )
            {
                out.push(p);
            }
        }
    }
    out.sort();
    out
}

/// Audits core `packages/core/host-java` and every active module in `sdk_root` (all modules when
/// `active_modules` is empty, matching Compose pack builds) to verify their shipped ProGuard/R8
/// rules cover all JNI entrypoints and `FindClass` callbacks.
pub(crate) fn verify_sdk_android_r8_keep_rules(
    sdk_root: &Path,
    active_modules: &[String],
) -> Result<Vec<KeepRule>, String> {
    let mut all_rules = Vec::new();
    let mut all_reqs = BTreeSet::new();

    // 1. Core host-java JNI + consumer.pro.
    let core_pro = sdk_root.join("packages/core/host-java/src/main/resources/META-INF/proguard/consumer.pro");
    if core_pro.is_file() {
        let text = fs::read_to_string(&core_pro)
            .map_err(|e| format!("failed to read '{}': {e}", core_pro.display()))?;
        all_rules.extend(parse_keep_rules(&text));
    }
    for cpp in collect_cpp_files(&sdk_root.join("packages/core/host-java/jni")) {
        if let Ok(src) = fs::read_to_string(&cpp) {
            for req in extract_jni_requirements_from_cpp(&src) {
                all_reqs.insert(req);
            }
        }
    }

    // 2. Active (or all) modules with `android/jni/` sources.
    let modules_root = sdk_root.join("packages/modules");
    if modules_root.is_dir() {
        let filter_set: BTreeSet<String> = active_modules
            .iter()
            .map(|m| {
                m.trim()
                    .chars()
                    .map(|c| if c == '_' { '-' } else { c.to_ascii_lowercase() })
                    .collect()
            })
            .collect();
        let mut mod_dirs: Vec<PathBuf> = fs::read_dir(&modules_root)
            .map_err(|e| format!("failed to read '{}': {e}", modules_root.display()))?
            .flatten()
            .map(|e| e.path())
            .filter(|p| p.is_dir())
            .collect();
        mod_dirs.sort();
        for mod_dir in mod_dirs {
            let Some(name) = mod_dir.file_name().and_then(|n| n.to_str()) else {
                continue;
            };
            let norm: String = name
                .chars()
                .map(|c| if c == '_' { '-' } else { c.to_ascii_lowercase() })
                .collect();
            if !filter_set.is_empty() && !filter_set.contains(&norm) {
                continue;
            }
            let jni_dir = mod_dir.join("android/jni");
            if !jni_dir.is_dir() {
                continue;
            }
            let mut mod_reqs = Vec::new();
            for cpp in collect_cpp_files(&jni_dir) {
                if let Ok(src) = fs::read_to_string(&cpp) {
                    mod_reqs.extend(extract_jni_requirements_from_cpp(&src));
                }
            }
            if mod_reqs.is_empty() {
                continue;
            }
            let pro_path = mod_dir.join("android/consumer-rules.pro");
            let mod_rules = if pro_path.is_file() {
                let text = fs::read_to_string(&pro_path)
                    .map_err(|e| format!("failed to read '{}': {e}", pro_path.display()))?;
                parse_keep_rules(&text)
            } else {
                Vec::new()
            };
            verify_keep_rules_cover(
                &mod_rules,
                &mod_reqs,
                &format!("module '{name}' ({})", pro_path.display()),
            )?;
            all_rules.extend(mod_rules);
            for req in mod_reqs {
                all_reqs.insert(req);
            }
        }
    }

    let reqs_vec: Vec<RequiredJniKeep> = all_reqs.into_iter().collect();
    verify_keep_rules_cover(&all_rules, &reqs_vec, "Android core + linked modules")?;
    Ok(all_rules)
}

/// Renders a baseline `proguard-rules.pro` for synthesized Compose Android release builds so core
/// JNI entrypoints, `ParagraphView`, and hybrid callbacks stay intact under R8 minification.
pub(crate) fn render_compose_proguard_rules() -> &'static str {
    "# Generated by `nv build` — keeps NV JNI entrypoints and hybrid callbacks intact under R8.\n\
     -keep class io.github.nativeview.host.NativeRuntime { native <methods>; }\n\
     -keep class io.github.nativeview.host.BoxShapeNative { native <methods>; }\n\
     -keep class io.github.nativeview.host.ParagraphView { *; }\n\
     -keep class io.github.nativeview.host.NativeRuntime$* { *; }\n\
     -keep interface io.github.nativeview.host.NativeRuntime$* { *; }\n\
     -keep class io.github.nativeview.hybrid.** { *; }\n"
}
