//! `[INV:host-policy-single-source]`, part (c): every listed consumer of an `nv_policy!` family
//! mentions every symbol `nv codegen abi` generates for it.
//!
//! A [`nativeview_abi::policy::PolicyConsumer`] names a language and a path prefix. Its production files
//! of that language (comments and strings blanked by the shared [`crate::source_lexer`], generated
//! files excluded) must mention each symbol of [`nativeview_codegen::policy_read_symbols`] (`NV_NAME`
//! for C, `Nv<Family>Policy.member` elsewhere) at least once. A consumer that keeps its own value
//! instead, or applies no such policy at all, fails: either way the hosts diverge. The check is
//! lexical: a qualified mention in code counts, whether or not the value reaches the logic, and a
//! Java `import static` of the member plus a bare use does not (consumers qualify the read). Known
//! gaps are central [`POLICY_READ_GAPS`] rows with the slice that closes them; a row whose symbol
//! is mentioned (or whose consumer / constant no longer exists) is stale.

use std::collections::BTreeSet;

use nativeview_abi::policy::Policy;
use regex::Regex;

use super::host_policy::scan_stripped_sources;
use super::{why_violations, Slice};
use crate::{RepoIndex, Violation};

/// A consumer that does not read one constant yet.
#[derive(Clone, Copy, Debug)]
pub struct PolicyReadGap {
    /// The consumer's path prefix.
    pub consumer: &'static str,
    /// The Rust constant it does not read.
    pub name: &'static str,
    pub retired_by: Slice,
    pub why: &'static str,
}


const fn gap(consumer: &'static str, name: &'static str, retired_by: Slice, why: &'static str) -> PolicyReadGap {
    PolicyReadGap { consumer, name, retired_by, why }
}

/// Today's gaps. May only shrink.
pub const POLICY_READ_GAPS: &[PolicyReadGap] = &[
    gap("packages/modules/linking/cxx/include/", "MAX_PENDING_URLS", Slice::S8, "PendingUrlQueue now delegates to Rust nv_linking_queue_*; C++ header only reads NV_MAX_URL_BYTES"),
    gap("packages/backends/swiftui/Sources/", "LONG_PRESS_MS", Slice::P5b, "the SwiftUI canvas recognizes no long press until it sends raw samples to the core arena"),
    gap("packages/backends/swiftui/Sources/", "DOUBLE_TAP_MS", Slice::P5b, "the SwiftUI canvas recognizes no double tap until it sends raw samples to the core arena"),
    gap("packages/backends/swiftui/Sources/", "MIN_FLING_DP_S", Slice::P5b, "the SwiftUI canvas scroll drag has no fling until the core ScrollDrag recognizer drives it"),
    gap("packages/backends/swiftui/Sources/", "MAX_ACTIVE_POINTERS", Slice::P5b, "the SwiftUI canvas tracks one press until it sends raw multi-pointer samples"),
];

/// Stripped production sources under every consumer path of `policies`.
pub fn scan_policy_consumer_sources(idx: &RepoIndex, policies: &[&Policy]) -> Vec<(String, String)> {
    let roots: Vec<&str> = policies.iter().flat_map(|p| p.consumers.iter().map(|c| c.path)).collect();
    scan_stripped_sources(idx, &roots, |_| true)
}

fn symbol_regex(container: Option<&str>, member: &str) -> Regex {
    let pattern = match container {
        Some(c) => format!(r"\b{}\s*\.\s*{}\b", regex::escape(c), regex::escape(member)),
        None => format!(r"\b{}\b", regex::escape(member)),
    };
    Regex::new(&pattern).unwrap_or_else(|e| {
        #[expect(clippy::panic, reason = "escaped identifiers always form a valid pattern")]
        {
            panic!("policy symbol `{pattern}`: {e}")
        }
    })
}

/// Every unread symbol without a gap row fails; every gap row must still be a gap.
pub fn check_policy_reads(policies: &[&Policy], gaps: &[PolicyReadGap], sources: &[(String, String)]) -> Vec<Violation> {
    let mut v = Vec::new();
    let mut live_gaps = BTreeSet::new();
    for policy in policies {
        for consumer in policy.consumers {
            let files: Vec<&(String, String)> = sources
                .iter()
                .filter(|(rel, _)| rel.starts_with(consumer.path))
                .filter(|(rel, _)| rel.rsplit_once('.').is_some_and(|(_, ext)| consumer.lang.source_exts().contains(&ext)))
                .collect();
            if files.is_empty() {
                v.push(Violation::new(consumer.path, 0, policy.family, format!("`{}` consumer has no {:?} production source under its path", policy.family, consumer.lang)));
                continue;
            }
            for symbol in nativeview_codegen::policy_read_symbols(policy, consumer.lang) {
                let re = symbol_regex(symbol.container.as_deref(), &symbol.member);
                let read = files.iter().any(|(_, text)| re.is_match(text));
                let gap = gaps.iter().position(|g| g.consumer == consumer.path && g.name == symbol.constant);
                let spelled = symbol.container.as_ref().map_or_else(|| symbol.member.clone(), |c| format!("{c}.{}", symbol.member));
                match (read, gap) {
                    (true, Some(_)) => v.push(Violation::new(consumer.path, 0, symbol.constant, format!("`{spelled}` is mentioned now: delete the stale POLICY_READ_GAPS row"))),
                    (true, None) => {}
                    (false, Some(i)) => {
                        live_gaps.insert(i);
                    }
                    (false, None) => v.push(Violation::new(
                        consumer.path,
                        0,
                        symbol.constant,
                        format!("`{}` consumer never mentions the generated `{spelled}` (qualified) in code: read it instead of a local value (or apply the policy)", policy.family),
                    )),
                }
            }
        }
    }
    for (i, g) in gaps.iter().enumerate() {
        v.extend(why_violations(g.consumer, g.name, g.why, None));
        let known = policies.iter().any(|p| p.consumers.iter().any(|c| c.path == g.consumer) && p.constants.iter().any(|c| c.name == g.name));
        if !known {
            v.push(Violation::new(g.consumer, 0, g.name, "POLICY_READ_GAPS row names no registered consumer / constant: delete it"));
        } else if !live_gaps.contains(&i) && !v.iter().any(|x| x.path == g.consumer && x.snippet == g.name) {
            v.push(Violation::new(g.consumer, 0, g.name, "stale POLICY_READ_GAPS row: delete it"));
        }
    }
    v
}
