//! Full-text API search over [`ApiIndex`] for the unified `⌘K` modal.

use crate::api::{ApiCrate, ApiIndex, ApiItem, ApiLanguage, ApiMember};

/// Ranked API hit returned by [`ApiIndex::search`] for unified `⌘K` search.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ApiSearchHit<'a> {
    /// Owning crate metadata.
    pub krate: &'a ApiCrate,
    /// Matching API item.
    pub item: &'a ApiItem,
    /// Optional matching member.
    pub member: Option<&'a ApiMember>,
    /// Canonical content route.
    pub route: String,
    /// Optional member anchor.
    pub anchor: Option<String>,
    /// Display title shown in the search modal.
    pub title: String,
    /// Subtitle / summary snippet.
    pub summary: &'a str,
    /// Relevance score (higher is better).
    pub score: u32,
}

impl ApiIndex {
    /// Search indexed Rust API items and methods by case-insensitive substring/prefix match.
    #[must_use]
    pub fn search(&self, query: &str, limit: usize) -> Vec<ApiSearchHit<'_>> {
        self.search_in(query, ApiLanguage::Rust, limit)
    }

    /// Search indexed API items and methods in `language` by case-insensitive substring/prefix match.
    #[must_use]
    pub fn search_in(
        &self,
        query: &str,
        language: ApiLanguage,
        limit: usize,
    ) -> Vec<ApiSearchHit<'_>> {
        let q = query.trim().trim_end_matches("()").trim_end_matches('!');
        if q.is_empty() || limit == 0 {
            return Vec::new();
        }
        let mut hits: Vec<ApiSearchHit<'_>> = Vec::new();
        let qualified_q = q.split_once("::").or_else(|| q.split_once('.'));

        for item in self.items.iter().filter(|it| it.language == language) {
            let krate = &self.crates[usize::from(item.crate_idx)];
            let full_exact = qualified_q.is_some_and(|(lhs, rhs)| {
                krate.lib_name.eq_ignore_ascii_case(lhs) && item.name.eq_ignore_ascii_case(rhs)
            });
            let full_contains = qualified_q.is_some_and(|(lhs, rhs)| {
                ends_with_ascii_ci(&krate.lib_name, lhs)
                    && matches!(
                        match_ascii_ci(&item.name, rhs),
                        AsciiMatch::Exact | AsciiMatch::Prefix
                    )
            }) || match_ascii_ci(&krate.lib_name, q) != AsciiMatch::None;

            let mut score = if full_exact {
                1000
            } else {
                match match_ascii_ci(&item.name, q) {
                    AsciiMatch::Exact => 1000,
                    AsciiMatch::Prefix => 700,
                    AsciiMatch::Contains => 450,
                    AsciiMatch::None if full_contains => 300,
                    AsciiMatch::None if match_ascii_ci(&item.summary, q) != AsciiMatch::None => 120,
                    AsciiMatch::None => 0,
                }
            };

            if score > 0 {
                if item.module_path.is_empty() {
                    score += 40;
                }
                hits.push(ApiSearchHit {
                    krate,
                    item,
                    member: None,
                    route: item.route(&krate.name),
                    anchor: None,
                    title: item.display_name(),
                    summary: if item.summary.is_empty() {
                        &item.signature
                    } else {
                        &item.summary
                    },
                    score,
                });
            }

            if q.len() >= 3 {
                for member in &item.members {
                    let m_score = match match_ascii_ci(&member.name, q) {
                        AsciiMatch::Exact => 650,
                        AsciiMatch::Prefix => 420,
                        AsciiMatch::Contains => 220,
                        AsciiMatch::None => 0,
                    };
                    if m_score > 0 {
                        hits.push(ApiSearchHit {
                            krate,
                            item,
                            member: Some(member),
                            route: item.route(&krate.name),
                            anchor: Some(member.anchor_id()),
                            title: format!("{}{}{}", item.name, language.path_sep(), member.name),
                            summary: if member.summary.is_empty() {
                                &member.signature
                            } else {
                                &member.summary
                            },
                            score: m_score,
                        });
                    }
                }
            }
        }

        hits.sort_by(|a, b| {
            b.score
                .cmp(&a.score)
                .then_with(|| a.title.len().cmp(&b.title.len()))
                .then_with(|| a.title.cmp(&b.title))
        });
        hits.truncate(limit);
        hits
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum AsciiMatch {
    Exact,
    Prefix,
    Contains,
    None,
}

#[inline]
fn match_ascii_ci(haystack: &str, needle: &str) -> AsciiMatch {
    let hb = haystack.as_bytes();
    let nb = needle.as_bytes();
    if nb.is_empty() || nb.len() > hb.len() {
        return AsciiMatch::None;
    }
    if hb[..nb.len()].eq_ignore_ascii_case(nb) {
        return if hb.len() == nb.len() {
            AsciiMatch::Exact
        } else {
            AsciiMatch::Prefix
        };
    }
    if hb[1..]
        .windows(nb.len())
        .any(|w| w.eq_ignore_ascii_case(nb))
    {
        AsciiMatch::Contains
    } else {
        AsciiMatch::None
    }
}

#[inline]
fn ends_with_ascii_ci(haystack: &str, suffix: &str) -> bool {
    haystack
        .len()
        .checked_sub(suffix.len())
        .and_then(|start| haystack.as_bytes().get(start..))
        .is_some_and(|tail| tail.eq_ignore_ascii_case(suffix.as_bytes()))
}
