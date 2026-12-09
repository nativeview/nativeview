//! `[INV:host-policy-single-source]`, part (c): every listed consumer of an `nv_policy!` family
//! mentions every symbol `nv codegen abi` generates for it.
//!
//! A [`nativeview_abi::policy::PolicyConsumer`] names a language and a path prefix. Its production files
//! of that language (comments and strings blanked by the shared [`crate::source_lexer`], generated
//! files excluded) must mention each symbol of [`nativeview_codegen::policy_read_symbols`] (`NV_NAME`
//! for C, `Nv<Family>Policy.member` elsewhere) at least once. A consumer that keeps its own value
//! instead, or applies no such policy at all, fails immediately at zero tolerance. The check is
//! lexical: a qualified mention in code counts, whether or not the value reaches the logic, and a
//! Java `import static` of the member plus a bare use does not (consumers qualify the read).

use nativeview_abi::policy::Policy;
use regex::Regex;

use super::host_policy::scan_stripped_sources;
use crate::{RepoIndex, Violation};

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

/// Zero-tolerance check: every registered consumer must read every generated symbol.
pub fn check_policy_reads(policies: &[&Policy], sources: &[(String, String)]) -> Vec<Violation> {
    let mut v = Vec::new();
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
                if !read {
                    let spelled = symbol.container.as_ref().map_or_else(|| symbol.member.clone(), |c| format!("{c}.{}", symbol.member));
                    v.push(Violation::new(
                        consumer.path,
                        0,
                        symbol.constant,
                        format!("`{}` consumer never mentions the generated `{spelled}` (qualified) in code: read it instead of a local value (or apply the policy)", policy.family),
                    ));
                }
            }
        }
    }
    v
}
