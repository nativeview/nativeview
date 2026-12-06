//! Word model of `[INV:no-stutter-names]`: how file stems and path components split into words,
//! which spellings name the same word, and which file names tools dictate.

use std::collections::BTreeSet;

/// The project prefix, canonical form of `nv` and `nativeview`.
pub const PROJECT: &str = "nv";
/// Canonical form of `test` / `tests` (`Tests` for SwiftPM).
pub const TEST: &str = "test";
/// Canonical words a stem may not end with inside a directory of the same word: `tests/x_tests.rs`,
/// `benches/x_bench.rs`.
pub const ROLE_SUFFIXES: &[&str] = &[TEST, "bench"];
/// Domain terms whose last word is a role suffix: `tests/hit_test.mm` tests hit testing, so its
/// `test` is part of the term, not a stutter of `tests/`.
const ROLE_SUFFIX_TERMS: &[[&str; 2]] = &[["hit", TEST]];

/// Whether `prev` + `last` (canonical words) form one domain term ending in a role suffix.
pub fn is_role_suffix_term(prev: &str, last: &str) -> bool {
    ROLE_SUFFIX_TERMS.iter().any(|[p, l]| *p == prev && *l == last)
}

/// Platform directory names a public header namespace keeps (`include/nv/<module>/<platform>/`).
pub const PLATFORMS: &[&str] = &["apple", "android", "linux", "windows", "web", "gtk", "qt"];

/// One word of a snake/kebab stem: its byte span in the stem (to rebuild the stem with its own
/// separators) and its canonical form.
#[derive(Clone, Debug)]
pub struct Token {
    pub start: usize,
    pub end: usize,
    pub canon: String,
}

/// Words of a `snake_case` / `kebab-case` stem. `None` for stems this rule does not judge: an
/// uppercase letter (CamelCase type-named files: Java, Kotlin, Swift, `NvLinuxCameraHost.hpp`)
/// or an empty word (`__init__`, `_partial`, `a--b`: names with tool-defined underscores).
pub fn stem_tokens(stem: &str) -> Option<Vec<Token>> {
    if stem.is_empty() || stem.chars().any(|c| c.is_ascii_uppercase()) {
        return None;
    }
    let mut tokens = Vec::new();
    let mut start = 0;
    for (i, c) in stem.char_indices().chain([(stem.len(), '_')]) {
        if c == '_' || c == '-' {
            if i == start {
                return None;
            }
            tokens.push(Token { start, end: i, canon: canon(&stem[start..i]) });
            start = i + 1;
        }
    }
    Some(tokens)
}

/// Canonical words of a path component or package name, split on `_`, `-`, `.`, and CamelCase
/// boundaries (`NativeViewCameraAppleCore` → native, view, camera, apple, core, plus `nv` for the
/// adjacent `Native` `View`; `CNvHostTestABI` → c, nv, host, test, abi).
pub fn component_words(component: &str, out: &mut BTreeSet<String>) {
    let mut words: Vec<String> = Vec::new();
    for part in component.split(['_', '-', '.', ' ']).filter(|p| !p.is_empty()) {
        let chars: Vec<char> = part.chars().collect();
        let mut word = String::new();
        for (i, &c) in chars.iter().enumerate() {
            let prev = i.checked_sub(1).map(|p| chars[p]);
            let next = chars.get(i + 1);
            let boundary = c.is_ascii_uppercase()
                && prev.is_some_and(|p| {
                    p.is_ascii_lowercase()
                        || p.is_ascii_digit()
                        || (p.is_ascii_uppercase() && next.is_some_and(char::is_ascii_lowercase))
                });
            if boundary && !word.is_empty() {
                words.push(std::mem::take(&mut word));
            }
            word.push(c.to_ascii_lowercase());
        }
        if !word.is_empty() {
            words.push(word);
        }
    }
    for pair in words.windows(2) {
        if pair[0] == "native" && pair[1] == "view" {
            out.insert(PROJECT.to_owned());
        }
    }
    out.extend(words.iter().map(|w| canon(w)));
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
    match word {
        "nativeview" => return PROJECT.to_owned(),
        "win" | "windows" => return "windows".to_owned(),
        "cpp" | "cxx" => return "cxx".to_owned(),
        _ => {}
    }
    if word.len() >= 5
        && let Some(stem) = word.strip_suffix("ies")
    {
        return format!("{stem}y");
    }
    if let Some(stem) = word.strip_suffix("es")
        && ["ch", "sh", "ss", "x"].iter().any(|end| stem.ends_with(end))
    {
        return stem.to_owned();
    }
    if word.len() >= 4 && !word.ends_with("ss")
        && let Some(stem) = word.strip_suffix('s')
    {
        return stem.to_owned();
    }
    word.to_owned()
}

/// File names a tool dictates, so the rule never judges them. Each entry names its tool.
const TOOL_NAMES: &[&str] = &[
    // Dart analyzer configuration.
    "analysis_options.yaml",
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

/// Whether the file `file` in directory components `dirs` is exempt: dotfiles, generated outputs
/// (`*.generated.*`, regenerated by `cargo xtask codegen abi`), clang module maps
/// (`module.modulemap`, name fixed by clang / SwiftPM), CocoaPods specs (`<pod>.podspec`, named
/// after the pod), [`TOOL_NAMES`], and [`SHARED_NAMESPACE_DIRS`]. Uppercase names (`README*`,
/// `Cargo.toml`, `CMakeLists.txt`, `Package.swift`) and one-word names (`build.rs`, `mod.rs`,
/// `pubspec.yaml`) never stutter by construction.
pub fn is_exempt_file(dirs: &[&str], file: &str) -> bool {
    file.starts_with('.')
        || file.contains(".generated.")
        || file.ends_with(".modulemap")
        || file.ends_with(".podspec")
        || TOOL_NAMES.contains(&file)
        || dirs.iter().any(|d| SHARED_NAMESPACE_DIRS.contains(d))
}
