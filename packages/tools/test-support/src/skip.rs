//! Canonical test-skip reporting and strictness enforcement (`[INV:no-silent-test-skips]`).
//!
//! Tests that depend on an external toolchain, SDK, hardware device, or optional fixture call
//! [`skip`] (or [`skip_required_in_ci`] when every CI image guarantees the tool) instead of
//! printing a raw `eprintln!("SKIP: ...")` that `cargo nextest` hides on passing tests:
//!
//! - Fails the test immediately when `NV_REQUIRE_<TOOL>` (or `NV_REQUIRE_ALL`, or `CI` for
//!   [`skip_required_in_ci`]) is enabled.
//! - Otherwise prints a structured diagnostic to `stderr` and appends a tab-separated record to
//!   the file named by [`SKIP_REPORT_ENV`] (`NV_SKIP_REPORT`), which `scripts/check-all.sh` and
//!   `scripts/test-affected.sh` summarize at the end of every run.

use std::ffi::OsStr;
use std::fs::OpenOptions;
use std::io::Write;
use std::panic::Location;
use std::path::Path;

/// Environment variable naming the newline-delimited TSV file where [`skip`] appends records
/// (`<test_name>\t<env_var>\t<file:line>\t<reason>`). Gate scripts set and print it.
pub const SKIP_REPORT_ENV: &str = "NV_SKIP_REPORT";

/// Normalizes a tool or capability identifier (e.g. `"clang++"`, `"swiftc"`, `"wasm32"`, or an
/// already-prefixed `"NV_REQUIRE_VULKAN_PARITY"`) into its canonical `NV_REQUIRE_<TOOL>`
/// environment variable name.
pub fn require_env_var(tool_env: &str) -> String {
    let trimmed = tool_env.trim();
    let mut normalized = String::with_capacity(trimmed.len() + 16);
    let mut last_was_sep = false;
    for ch in trimmed.chars() {
        if ch.is_ascii_alphanumeric() {
            normalized.push(ch.to_ascii_uppercase());
            last_was_sep = false;
        } else if ch == '+' {
            normalized.push('X');
            last_was_sep = false;
        } else if !last_was_sep && !normalized.is_empty() {
            normalized.push('_');
            last_was_sep = true;
        }
    }
    while normalized.ends_with('_') {
        normalized.pop();
    }
    if normalized.starts_with("NV_REQUIRE_") {
        normalized
    } else if normalized.is_empty() {
        "NV_REQUIRE_TOOL".to_owned()
    } else {
        format!("NV_REQUIRE_{normalized}")
    }
}

/// Records an intentional test skip for an optional tool/environment dependency, or fails the test
/// if `NV_REQUIRE_<TOOL>` (or `NV_REQUIRE_ALL`) is enabled.
///
/// Use [`skip_required_in_ci`] when the dependency is guaranteed on all CI runners (`clang`,
/// `clang++`, `tsc`, cross-compilation targets).
#[track_caller]
pub fn skip(tool_env: &str, reason: &str) {
    skip_impl(tool_env, reason, false, Location::caller());
}

/// Like [`skip`], and additionally fails the test whenever `CI` is enabled.
#[track_caller]
pub fn skip_required_in_ci(tool_env: &str, reason: &str) {
    skip_impl(tool_env, reason, true, Location::caller());
}

fn skip_impl(tool_env: &str, reason: &str, require_in_ci: bool, caller: &Location<'_>) {
    let var = require_env_var(tool_env);
    let failure = evaluate_requirement(tool_env, &var, require_in_ci, |k| std::env::var_os(k));
    assert!(
        failure.is_none(),
        "test skip forbidden ({}) at {}:{}: {reason} (tool=`{tool_env}`, env=`{var}`)",
        failure.as_deref().unwrap_or(""),
        caller.file(),
        caller.line()
    );

    let thread = std::thread::current();
    let test_name = thread.name().unwrap_or("<unnamed>");
    let location = format!("{}:{}", caller.file(), caller.line());
    let clean_reason = sanitize_tsv_field(reason);
    eprintln!("NV_TEST_SKIP [{test_name}] ({var}) {location}: {clean_reason}");

    if let Some(report_path) = std::env::var_os(SKIP_REPORT_ENV)
        && !report_path.is_empty()
    {
        let path = Path::new(&report_path);
        let res = append_skip_record(path, test_name, &var, &location, &clean_reason);
        assert!(
            res.is_ok(),
            "failed writing {SKIP_REPORT_ENV} record to {}: {:?}",
            path.display(),
            res.err()
        );
    }
}

fn is_env_val_enabled(val: &OsStr) -> bool {
    let Some(s) = val.to_str() else {
        return true;
    };
    let t = s.trim();
    !(t.is_empty()
        || t.eq_ignore_ascii_case("0")
        || t.eq_ignore_ascii_case("false")
        || t.eq_ignore_ascii_case("no")
        || t.eq_ignore_ascii_case("off"))
}

fn evaluate_requirement<F>(
    tool_env: &str,
    canonical_var: &str,
    require_in_ci: bool,
    lookup: F,
) -> Option<String>
where
    F: Fn(&str) -> Option<std::ffi::OsString>,
{
    let enabled = |k: &str| lookup(k).is_some_and(|v| is_env_val_enabled(&v));
    if enabled(canonical_var) {
        return Some(canonical_var.to_owned());
    }
    if enabled("NV_REQUIRE_ALL") {
        return Some("NV_REQUIRE_ALL".to_owned());
    }
    // `clang++` -> `NV_REQUIRE_CLANGXX` also honors `NV_REQUIRE_CLANG`.
    if canonical_var == "NV_REQUIRE_CLANGXX" && enabled("NV_REQUIRE_CLANG") {
        return Some("NV_REQUIRE_CLANG".to_owned());
    }
    // `swiftc` -> `NV_REQUIRE_SWIFTC` also honors `NV_REQUIRE_SWIFT` (and vice versa).
    if canonical_var == "NV_REQUIRE_SWIFTC" && enabled("NV_REQUIRE_SWIFT") {
        return Some("NV_REQUIRE_SWIFT".to_owned());
    }
    if canonical_var == "NV_REQUIRE_SWIFT" && enabled("NV_REQUIRE_SWIFTC") {
        return Some("NV_REQUIRE_SWIFTC".to_owned());
    }
    if require_in_ci && enabled("CI") {
        return Some(format!("CI (requires `{tool_env}` / `{canonical_var}`)"));
    }
    None
}

fn sanitize_tsv_field(s: &str) -> String {
    s.chars()
        .map(|c| match c {
            '\t' | '\r' | '\n' => ' ',
            other => other,
        })
        .collect()
}

fn append_skip_record(
    path: &Path,
    test_name: &str,
    var: &str,
    location: &str,
    reason: &str,
) -> std::io::Result<()> {
    if let Some(parent) = path.parent()
        && !parent.as_os_str().is_empty()
    {
        std::fs::create_dir_all(parent)?;
    }
    let line = format!(
        "{}\t{}\t{}\t{}\n",
        sanitize_tsv_field(test_name),
        sanitize_tsv_field(var),
        sanitize_tsv_field(location),
        sanitize_tsv_field(reason),
    );
    let mut file = OpenOptions::new().create(true).append(true).open(path)?;
    file.write_all(line.as_bytes())
}

#[cfg(test)]
mod tests {
    use std::ffi::OsString;

    use super::*;

    #[test]
    fn normalizes_tool_env_names() {
        assert_eq!(require_env_var("clang"), "NV_REQUIRE_CLANG");
        assert_eq!(require_env_var("clang++"), "NV_REQUIRE_CLANGXX");
        assert_eq!(require_env_var("swiftc"), "NV_REQUIRE_SWIFTC");
        assert_eq!(require_env_var("android-sdk"), "NV_REQUIRE_ANDROID_SDK");
        assert_eq!(require_env_var("NV_REQUIRE_VULKAN_PARITY"), "NV_REQUIRE_VULKAN_PARITY");
        assert_eq!(require_env_var("  "), "NV_REQUIRE_TOOL");
    }

    #[test]
    fn requirement_policy_honors_tool_aliases_all_and_ci() {
        let none = |_: &str| -> Option<OsString> { None };
        let only = |target: &'static str, val: &'static str| {
            move |k: &str| (k == target).then(|| OsString::from(val))
        };

        assert_eq!(evaluate_requirement("clang", "NV_REQUIRE_CLANG", false, none), None);
        assert_eq!(
            evaluate_requirement("clang", "NV_REQUIRE_CLANG", false, only("NV_REQUIRE_CLANG", "1")),
            Some("NV_REQUIRE_CLANG".to_owned())
        );
        // Explicit empty/whitespace and falsy values disable enforcement.
        for falsy in ["", "   ", "0", "false", "FALSE", "no", "off"] {
            assert_eq!(
                evaluate_requirement("clang", "NV_REQUIRE_CLANG", false, only("NV_REQUIRE_CLANG", falsy)),
                None
            );
            assert_eq!(
                evaluate_requirement("clang", "NV_REQUIRE_CLANG", true, only("CI", falsy)),
                None
            );
        }
        // `clang++` honors `NV_REQUIRE_CLANG`; `swiftc`/`swift` alias each other.
        assert_eq!(
            evaluate_requirement("clang++", "NV_REQUIRE_CLANGXX", false, only("NV_REQUIRE_CLANG", "1")),
            Some("NV_REQUIRE_CLANG".to_owned())
        );
        assert_eq!(
            evaluate_requirement("swiftc", "NV_REQUIRE_SWIFTC", false, only("NV_REQUIRE_SWIFT", "1")),
            Some("NV_REQUIRE_SWIFT".to_owned())
        );
        assert_eq!(
            evaluate_requirement("swift", "NV_REQUIRE_SWIFT", false, only("NV_REQUIRE_SWIFTC", "1")),
            Some("NV_REQUIRE_SWIFTC".to_owned())
        );
        // `NV_REQUIRE_ALL` enforces every skip site.
        assert_eq!(
            evaluate_requirement("zstd", "NV_REQUIRE_ZSTD", false, only("NV_REQUIRE_ALL", "1")),
            Some("NV_REQUIRE_ALL".to_owned())
        );
        // `CI` only fails when `require_in_ci` is true.
        assert_eq!(evaluate_requirement("swiftc", "NV_REQUIRE_SWIFTC", false, only("CI", "true")), None);
        assert!(
            evaluate_requirement("clang", "NV_REQUIRE_CLANG", true, only("CI", "true")).is_some()
        );
    }

    #[test]
    fn appends_sanitized_tsv_records_to_report_file() {
        let path = std::env::temp_dir().join(format!(
            "nv_skip_report_unit_{}_{}.tsv",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |d| d.as_nanos())
        ));
        let _ = std::fs::remove_file(&path);
        append_skip_record(&path, "suite::my_test", "NV_REQUIRE_ZSTD", "foo.rs:42", "zstd\tnot\ninstalled")
            .expect("append skip record");
        append_skip_record(&path, "suite::other", "NV_REQUIRE_ACTOOL", "bar.rs:7", "actool missing")
            .expect("append second record");
        let content = std::fs::read_to_string(&path).expect("read skip report");
        let _ = std::fs::remove_file(&path);
        assert_eq!(
            content,
            "suite::my_test\tNV_REQUIRE_ZSTD\tfoo.rs:42\tzstd not installed\n\
             suite::other\tNV_REQUIRE_ACTOOL\tbar.rs:7\tactool missing\n"
        );
    }

    #[test]
    fn append_skip_record_reports_error_on_unwritable_path() {
        let blocker = std::env::temp_dir().join(format!(
            "nv_skip_report_blocker_{}_{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |d| d.as_nanos())
        ));
        std::fs::write(&blocker, b"not a directory").expect("write blocker file");
        let invalid_report = blocker.join("nested/report.tsv");
        let err = append_skip_record(
            &invalid_report,
            "suite::t",
            "NV_REQUIRE_ZSTD",
            "foo.rs:1",
            "missing",
        )
        .expect_err("unwritable NV_SKIP_REPORT path must return Err");
        let _ = std::fs::remove_file(&blocker);
        assert!(
            err.kind() != std::io::ErrorKind::Other || !err.to_string().is_empty(),
            "error must preserve underlying I/O failure: {err}"
        );
    }
}
