//! `[INV:host-policy-single-source]`, part (c): every listed consumer of an `nv_policy!` family
//! mentions every symbol `nv codegen abi` generates for it.
//!
//! A [`nativeview_abi::policy::PolicyConsumer`] names a language and a path prefix. Its production files
//! of that language (comments and strings blanked by the shared [`crate::source_lexer`], generated
//! files excluded) must mention each symbol of [`nativeview_codegen::policy_read_symbols`] (`NV_NAME`
//! for C, `Nv<Family>Policy.member` elsewhere) at least once. A consumer that keeps its own value
//! instead, or applies no such policy at all, fails immediately at zero tolerance. The check is
//! lexical: a qualified mention in code counts, whether or not the value reaches the logic. In Java, so does a bare
//! use in a file that has an `import static` of the member or of all members, and no constant of its own by that name;
//! a method of that name or a member of something else is no such use.

use nativeview_abi::policy::{Policy, PolicyLang};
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

/// Whether the Java file `text` uses `member` of `container` through an `import static`.
fn reads_through_static_import(text: &str, container: &str, member: &str) -> bool {
    let (container, member) = (regex::escape(container), regex::escape(member));
    let is_match = |pattern: String| Regex::new(&pattern).is_ok_and(|re| re.is_match(text));
    let import = format!(r"import\s+static\s+[\w.]*\b{container}\s*\.\s*(\*|{member})\s*;");
    let uses = text.lines().filter(|line| !line.trim_start().starts_with("import ")).collect::<Vec<_>>().join("\n");
    let has = |pattern: String| Regex::new(&pattern).is_ok_and(|re| re.is_match(&uses));
    is_match(import) && has(format!(r"(?m)(^|[^.\w$])\s*{member}\s*([^(=\w$\s]|==|$)")) && !has(format!(r"\b(int|long|float|double|String|final)\s+{member}\s*="))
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
                let read = files.iter().any(|(_, text)| {
                    re.is_match(text)
                        || consumer.lang == PolicyLang::Java
                            && symbol.container.as_deref().is_some_and(|c| reads_through_static_import(text, c, &symbol.member))
                });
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

#[cfg(test)]
mod tests {
    use super::reads_through_static_import as reads;

    #[test]
    fn a_static_import_counts_with_a_use_and_without_a_value_of_its_own() {
        let all = "import static a.b.NvMenuPolicy.*;\n";
        let one = "import static a.b.NvMenuPolicy.MENU_MAX_PX;\n";
        for import in [all, one] {
            assert!(reads(&format!("{import}int w = MENU_MAX_PX;"), "NvMenuPolicy", "MENU_MAX_PX"));
            assert!(!reads(import, "NvMenuPolicy", "MENU_MAX_PX"), "an import is no use");
            assert!(!reads(&format!("{import}static final int MENU_MAX_PX = 320;\nint w = MENU_MAX_PX;"), "NvMenuPolicy", "MENU_MAX_PX"));
            assert!(reads(&format!("{import}return MENU_MAX_PX == w ? f(MENU_MAX_PX) : 0;"), "NvMenuPolicy", "MENU_MAX_PX"));
            for other in ["int w = Other.MENU_MAX_PX;", "int w = MENU_MAX_PX(2);", "MENU_MAX_PX = 2;"] {
                assert!(!reads(&format!("{import}{other}"), "NvMenuPolicy", "MENU_MAX_PX"), "{other}");
            }
            assert!(!reads(&format!("{import}int w = MENU_MAX_PX_2;"), "NvMenuPolicy", "MENU_MAX_PX"));
        }
        assert!(!reads(&format!("{one}int w = MENU_MIN_PX;"), "NvMenuPolicy", "MENU_MIN_PX"), "another member");
        assert!(!reads("import static a.b.NvOtherPolicy.*;\nint w = MENU_MAX_PX;", "NvMenuPolicy", "MENU_MAX_PX"));
        assert!(!reads("int w = MENU_MAX_PX;", "NvMenuPolicy", "MENU_MAX_PX"));
    }
}
