//! Word model of `[INV:no-stutter-names]`: how file stems and path components split into words,
//! which spellings name the same word, and which file names tools dictate.

use std::collections::BTreeSet;

/// The project prefix, canonical form of `nv` and `nativeview`.
pub const PROJECT: &str = "nv";
/// Canonical form of `test` / `tests` (`Tests` for SwiftPM).
pub const TEST: &str = "test";
/// Two-word domain terms whose last word is also a directory word: `tests/hit_test.mm` tests hit
/// testing, so its `test` is part of the term, not a stutter of `tests/`.
const SUFFIX_TERMS: &[[&str; 2]] = &[["hit", TEST]];

/// Whether `prev` + `last` (canonical words) form one domain term, so `last` stays.
pub fn is_suffix_term(prev: &str, last: &str) -> bool {
    SUFFIX_TERMS.iter().any(|[p, l]| *p == prev && *l == last)
}

/// Source-layout directories a build tool dictates (Cargo / Gradle `src/main/`, SwiftPM
/// `Sources/`, Dart `lib/`): they name no content, so their words are no context
/// (`Sources/NativeViewImageApple/ImageSource.swift` keeps its `Source`).
pub const LAYOUT_DIRS: &[&str] = &["src", "main", "Sources", "lib"];

/// Extensions whose CamelCase stems are judged too: C, C++, Objective-C(++), and Swift, where a
/// file name is free. Java and Kotlin stay exempt: the JVM dictates `<PublicClass>.java` / `.kt`.
pub const CAMEL_EXTS: &[&str] = &[".h", ".hh", ".hpp", ".c", ".cc", ".cpp", ".m", ".mm", ".swift"];

/// Names of one word that CamelCase spells as several: the project and the UI frameworks whose
/// acronym would otherwise split off (`UIKit` → `UI` `Kit`, `NativeView` → `Native` `View`).
const COMPOUNDS: &[&str] = &["nativeview", "uikit", "appkit", "swiftui", "winui", "webkit"];

/// Platform directory names a public header namespace keeps (`include/nv/<module>/<platform>/`).
pub const PLATFORMS: &[&str] = &["apple", "android", "linux", "windows", "web", "gtk", "qt"];

/// One word of a stem: its byte span in the stem (to rebuild the stem with its own separators and
/// casing) and its canonical form.
#[derive(Clone, Debug)]
pub struct Token {
    pub start: usize,
    pub end: usize,
    pub canon: String,
}

/// Words of a stem split on `_` / `-` and, with `camel`, on CamelCase boundaries ([`camel_spans`]).
/// `None` for stems this rule does not judge: an uppercase letter without `camel` (type-named
/// Java / Kotlin files, `README`, `CMakeLists`) or an empty word (`__init__`, `_partial`, `a--b`:
/// names with tool-defined underscores).
pub fn stem_tokens(stem: &str, camel: bool) -> Option<Vec<Token>> {
    if stem.is_empty() || (!camel && stem.bytes().any(|c| c.is_ascii_uppercase())) {
        return None;
    }
    let mut tokens = Vec::new();
    let mut start = 0;
    for (i, c) in stem.char_indices().chain([(stem.len(), '_')]) {
        if c == '_' || c == '-' {
            if i == start {
                return None;
            }
            let part = &stem[start..i];
            tokens.extend(camel_spans(part).into_iter().map(|(s, e)| Token {
                start: start + s,
                end: start + e,
                canon: canon(&part[s..e]),
            }));
            start = i + 1;
        }
    }
    Some(tokens)
}

/// Canonical words of a path component or package name, split on `_`, `-`, `.`, ` `, and
/// CamelCase boundaries like a stem (`NativeViewCameraAppleCore` → nv, camera, apple, core;
/// `CNvHostTestABI` → c, nv, host, test, abi).
pub fn component_words(component: &str, out: &mut BTreeSet<String>) {
    for part in component.split(['_', '-', '.', ' ']).filter(|p| !p.is_empty()) {
        out.extend(camel_spans(part).into_iter().map(|(s, e)| canon(&part[s..e])));
    }
}

/// Byte spans of the words of a separator-free `part`. A word starts at an uppercase letter after
/// a lowercase one (`cameraHost`), after a digit that follows a lowercase one (`Key64Tests`), or
/// after an acronym when a lowercase letter follows (`ABIReader` → `ABI` `Reader`), so acronyms
/// stay whole (`JNI`, `D2D`, `A11y`). Adjacent words spelling one of [`COMPOUNDS`] merge.
fn camel_spans(part: &str) -> Vec<(usize, usize)> {
    let b = part.as_bytes();
    let mut spans = Vec::new();
    let mut start = 0;
    for i in 1..b.len() {
        let digits_from = b[..i].iter().rposition(|c| !c.is_ascii_digit()).map_or(0, |p| p + 1);
        let before_digits = digits_from.checked_sub(1).map(|p| b[p]);
        let boundary = b[i].is_ascii_uppercase()
            && (b[i - 1].is_ascii_lowercase()
                || (b[i - 1].is_ascii_digit() && before_digits.is_some_and(|c| c.is_ascii_lowercase()))
                || (b[i - 1].is_ascii_uppercase() && b.get(i + 1).is_some_and(u8::is_ascii_lowercase)));
        if boundary {
            spans.push((start, i));
            start = i;
        }
    }
    if !part.is_empty() {
        spans.push((start, part.len()));
    }
    let mut merged: Vec<(usize, usize)> = Vec::with_capacity(spans.len());
    let mut i = 0;
    while i < spans.len() {
        let last = (i + 1..spans.len())
            .rev()
            .find(|&j| COMPOUNDS.iter().any(|c| c.eq_ignore_ascii_case(&part[spans[i].0..spans[j].1])))
            .unwrap_or(i);
        merged.push((spans[i].0, spans[last].1));
        i = last + 1;
    }
    merged
}

/// The one spelling every synonym of a word compares as:
/// - `nativeview` → `nv` (project prefix);
/// - `win` → `windows` (the platform, never stemmed: `windows/window_host.cpp` is no stutter);
/// - `cpp` → `cxx` (both name C++: `cxx/` directories, `.cpp` files);
/// - plurals → singular (`tests` → `test`, `charts` → `chart`, `policies` → `policy`, `benches`
///   → `bench`), so a collection directory stutters with its element name
///   (`charts/chart_axis.hpp`). Words of `<= 3` letters and `-ss` endings (`class`, `process`)
///   stay as they are.
pub fn canon(word: &str) -> String {
    let mut lower: String = word.chars().map(|c| c.to_ascii_lowercase()).collect();
    match lower.as_str() {
        "nativeview" => return PROJECT.to_owned(),
        "win" | "windows" => return "windows".to_owned(),
        "cpp" | "cxx" => return "cxx".to_owned(),
        _ => {}
    }
    if lower.len() >= 5 && lower.ends_with("ies") {
        lower.truncate(lower.len() - 3);
        lower.push('y');
        return lower;
    }
    if let Some(stem) = lower.strip_suffix("es")
        && ["ch", "sh", "ss", "x"].iter().any(|end| stem.ends_with(end))
    {
        lower.truncate(lower.len() - 2);
        return lower;
    }
    if lower.len() >= 4 && !lower.ends_with("ss") && lower.ends_with('s') {
        lower.pop();
    }
    lower
}

/// File names a tool dictates, so the rule never judges them. Each entry names its tool.
const TOOL_NAMES: &[&str] = &[
    // Dart analyzer configuration.
    "analysis_options.yaml",
    // Dart test runner configuration.
    "dart_test.yaml",
    // Android Gradle plugin: consumer / app ProGuard rules.
    "consumer-rules.pro",
    "proguard-rules.pro",
    // Gradle wrapper (`gradle/wrapper/gradle-wrapper.{jar,properties}`).
    "gradle-wrapper.jar",
    "gradle-wrapper.properties",
    // rustup toolchain pin.
    "rust-toolchain.toml",
    // Nitro UI SDK project config, read by its CLI under this fixed name.
    "nitro-ui.json",
    // npm / pnpm lockfiles and workspace file.
    "package-lock.json",
    "pnpm-lock.yaml",
    "pnpm-workspace.yaml",
];

/// Directories whose file names share one namespace with other artifacts, so they carry a prefix
/// on purpose: Android `res/` (library resources merge into the app's flat `R` namespace; the
/// `nv_` prefix is Gradle's `resourcePrefix` against clashes) and `META-INF/` (merged across
/// every jar on the classpath; names must be unique per artifact).
const SHARED_NAMESPACE_DIRS: &[&str] = &["res", "META-INF"];

/// Directories whose file names a tool writes: ast-grep's `__snapshots__/<rule-id>-snapshot.yml`.
const TOOL_DIRS: &[&str] = &["__snapshots__"];

/// Whether the file `file` in directory components `dirs` is exempt: dotfiles, generated outputs
/// (`*.generated.*`, regenerated by `cargo xtask codegen abi`), clang module maps
/// (`module.modulemap`, name fixed by clang / SwiftPM), CocoaPods specs (`<pod>.podspec`, named
/// after the pod), [`TOOL_NAMES`], [`SHARED_NAMESPACE_DIRS`], and [`TOOL_DIRS`]. Uppercase names (`README*`,
/// `Cargo.toml`, `CMakeLists.txt`, `Package.swift`) and one-word names (`build.rs`, `mod.rs`,
/// `pubspec.yaml`) never stutter by construction.
pub fn is_exempt_file(dirs: &[&str], file: &str) -> bool {
    file.starts_with('.')
        || file.contains(".generated.")
        || file.ends_with(".modulemap")
        || file.ends_with(".podspec")
        || TOOL_NAMES.contains(&file)
        || dirs.iter().any(|d| SHARED_NAMESPACE_DIRS.contains(d) || TOOL_DIRS.contains(d))
}
