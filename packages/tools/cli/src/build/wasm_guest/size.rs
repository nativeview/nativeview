//! Size of a release guest against what a Companion accepts, with the crates its code comes from.

use std::fmt::Write as _;

use nativeview_abi::MAX_GUEST_WASM_BYTES;
use nativeview_web_pack::wasm_size::WasmSizes;

/// From this share of the limit on, a build warns.
const WARN_PERCENT: u64 = 90;
/// What to do about a guest that is too large or soon will be.
const ADVICE: &str = "Compare the crates above with the last build. A crate that is new or grew: \
    leave it out of the guest with a feature that `wasm-guest` does not enable, or let the host do \
    the work. Data that grew: compress it, or load it when it is needed";
/// Crates a report names one by one.
const LISTED_CRATES: usize = 15;

/// What a build says about the size of a guest.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct SizeReport {
    /// The size, its share of the limit, and the largest crates.
    pub text: String,
    /// Set when the guest is close to the limit or above it.
    pub verdict: Option<Verdict>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Verdict {
    /// The guest still runs, and little is left.
    Close(String),
    /// A Companion refuses the guest.
    TooLarge(String),
}

/// Reports on a guest of `size` bytes whose code and names are in `linked`, the linker's output.
pub(crate) fn report(size: u64, linked: &[u8]) -> Result<SizeReport, String> {
    let limit = MAX_GUEST_WASM_BYTES as u64;
    let mut text = format!(
        "Guest size: {size} of {limit} bytes ({:.1} %)\n",
        size as f64 * 100.0 / limit as f64
    );
    text.push_str(&breakdown(&WasmSizes::of(linked)?));
    let verdict = if size > limit {
        Some(Verdict::TooLarge(format!(
            "the guest has {size} bytes, {} more than a Companion accepts ({limit}). {ADVICE}",
            size - limit
        )))
    } else if size * 100 >= limit * WARN_PERCENT {
        Some(Verdict::Close(format!(
            "the guest has {size} bytes, {} are left until a Companion refuses it ({limit}). {ADVICE}",
            limit - size
        )))
    } else {
        None
    };
    Ok(SizeReport { text, verdict })
}

fn breakdown(sizes: &WasmSizes) -> String {
    let mut text = format!("  before wasm-opt: {} code, {} data\n", sizes.code, sizes.data);
    let (listed, rest) = sizes.crates.split_at(sizes.crates.len().min(LISTED_CRATES));
    for size in listed {
        let name = size.name.as_deref().unwrap_or("(no Rust name)");
        // Writing to a `String` cannot fail.
        let _ = writeln!(text, "  {:>9}  {name} ({} functions)", size.bytes, size.functions);
    }
    if !rest.is_empty() {
        let bytes: u64 = rest.iter().map(|size| size.bytes).sum();
        let _ = writeln!(text, "  {bytes:>9}  {} other crates", rest.len());
    }
    text
}

#[cfg(test)]
mod tests {
    use nativeview_web_pack::wasm_size::CrateSize;

    use super::*;

    const EMPTY: &[u8] = b"\0asm\x01\0\0\0";
    const LIMIT: u64 = MAX_GUEST_WASM_BYTES as u64;

    fn verdict(size: u64) -> Option<Verdict> {
        report(size, EMPTY).expect("a valid module").verdict
    }

    #[test]
    fn a_guest_warns_before_the_limit_and_fails_above_it() {
        let close = (LIMIT * WARN_PERCENT).div_ceil(100);
        assert_eq!(verdict(0), None);
        assert_eq!(verdict(close - 1), None);
        assert!(matches!(verdict(close), Some(Verdict::Close(_))));
        assert!(matches!(verdict(LIMIT), Some(Verdict::Close(text)) if text.contains(" 0 are left")));
        assert!(matches!(verdict(LIMIT + 1), Some(Verdict::TooLarge(text)) if text.contains(", 1 more")));
        for size in [close, LIMIT + 1] {
            let (Some(Verdict::Close(text)) | Some(Verdict::TooLarge(text))) = verdict(size) else {
                panic!("{size} bytes need a verdict");
            };
            assert!(text.ends_with(ADVICE), "says what to do: {text}");
        }
    }

    #[test]
    fn a_report_names_the_largest_crates_and_sums_up_the_rest() {
        let crates: Vec<CrateSize> = (0..20u64)
            .map(|at| CrateSize {
                name: (at != 3).then(|| format!("crate_{at}")),
                bytes: 100 - at,
                functions: 2,
            })
            .collect();
        let sizes = WasmSizes { code: 1810, data: 7, crates };
        let text = breakdown(&sizes);
        assert!(text.starts_with("  before wasm-opt: 1810 code, 7 data\n        100  crate_0 (2 functions)\n"));
        assert!(text.contains("97  (no Rust name) (2 functions)"));
        assert!(!text.contains("crate_15 "));
        assert!(text.ends_with("        415  5 other crates\n"), "{text}");
        assert!(!breakdown(&WasmSizes::default()).contains("other crates"));
    }

    #[test]
    fn a_damaged_module_is_an_error() {
        assert!(report(1, b"not wasm").is_err());
    }
}
