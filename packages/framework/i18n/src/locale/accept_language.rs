//! RFC 9110 / RFC 4647 HTTP `Accept-Language` header parser and locale negotiation
//! with quality-value (`q=`) weighting, `q=0` exclusion, wildcard `*`, and BCP-47 fallback chains.

use super::LocaleId;

/// One parsed entry from an HTTP `Accept-Language` header.
#[derive(Debug, Clone, PartialEq)]
pub struct AcceptLanguageRange {
    /// Parsed BCP-47 locale tag, or `None` for the wildcard `*`.
    pub locale: Option<LocaleId>,
    /// Quality weight in `0.0..=1.0` (defaults to `1.0` when `;q=` is omitted).
    pub quality: f32,
}

impl AcceptLanguageRange {
    /// Returns `true` when this entry is the wildcard `*` range.
    #[inline]
    pub const fn is_wildcard(&self) -> bool {
        self.locale.is_none()
    }
}

/// Parses an HTTP `Accept-Language` header (e.g. `"de-DE, de;q=0.9, en-US;q=0.8, *;q=0.1"`).
///
/// Malformed entries, invalid quality weights (`NaN`, negative, `> 1.0`, non-numeric), and
/// empty comma-separated items are skipped safely without panicking. Entries are stably sorted
/// in descending order of quality weight (preserving header order on ties).
pub fn parse_accept_language(header: &str) -> Vec<AcceptLanguageRange> {
    let mut parsed: Vec<(AcceptLanguageRange, usize)> = Vec::new();
    for (order, raw_item) in header.split(',').enumerate() {
        let item = raw_item.trim();
        if item.is_empty() {
            continue;
        }
        let mut parts = item.split(';');
        let tag_str = parts.next().map(str::trim).unwrap_or("");
        if tag_str.is_empty() {
            continue;
        }

        let locale = if tag_str == "*" {
            None
        } else {
            let Ok(loc) = LocaleId::parse(tag_str) else {
                continue;
            };
            Some(loc)
        };

        let mut quality: f32 = 1.0;
        let mut valid_params = true;
        for param in parts {
            let param = param.trim();
            if param.is_empty() {
                continue;
            }
            let Some((k, v)) = param.split_once('=') else {
                valid_params = false;
                break;
            };
            if k.trim().eq_ignore_ascii_case("q") {
                match parse_qvalue(v.trim()) {
                    Some(q) => quality = q,
                    None => {
                        valid_params = false;
                        break;
                    }
                }
            }
        }
        if !valid_params {
            continue;
        }

        parsed.push((AcceptLanguageRange { locale, quality }, order));
    }

    parsed.sort_by(|(a, oa), (b, ob)| {
        b.quality
            .total_cmp(&a.quality)
            .then_with(|| oa.cmp(ob))
    });
    parsed.into_iter().map(|(entry, _)| entry).collect()
}

/// Negotiates the best matching locale from `available` for an HTTP `Accept-Language` header
/// using RFC 4647 lookup & BCP-47 fallback chains.
///
/// - Entries with `q=0` explicitly exclude matching locales (including from `*`).
/// - Exact / parent-chain matches take precedence over same-language fallback at each quality tier.
/// - Returns `None` when `available` is empty or no non-excluded candidate matches.
pub fn negotiate_accept_language<'a>(
    header: &str,
    available: &'a [LocaleId],
) -> Option<&'a LocaleId> {
    if available.is_empty() {
        return None;
    }
    let ranges = parse_accept_language(header);
    if ranges.is_empty() {
        return None;
    }

    let excluded_wildcard = ranges.iter().any(|r| r.is_wildcard() && r.quality == 0.0);
    let positive_tags: Vec<&LocaleId> = ranges
        .iter()
        .filter(|r| r.quality > 0.0)
        .filter_map(|r| r.locale.as_ref())
        .collect();
    let excluded_tags: Vec<&LocaleId> = ranges
        .iter()
        .filter(|r| r.quality == 0.0)
        .filter_map(|r| r.locale.as_ref())
        .collect();

    // A broader `q=0` (e.g. `en;q=0`) excludes locales matching it UNLESS a more specific
    // positive range explicitly requested that exact locale (e.g. `en-US, en;q=0`).
    let is_excluded = |cand: &LocaleId| -> bool {
        let explicitly_excluded = excluded_tags.contains(&cand);
        if explicitly_excluded {
            return true;
        }
        let broadly_excluded = excluded_tags
            .iter()
            .any(|ex| ex.region().is_none() && ex.script().is_none() && ex.language() == cand.language());
        if !broadly_excluded {
            return false;
        }
        !positive_tags.iter().any(|pos| {
            if *pos == cand {
                return true;
            }
            if pos.language() != cand.language() {
                return false;
            }
            let region_match = pos.region().is_some() && pos.region() == cand.region();
            let script_match = pos.script().is_some() && pos.script() == cand.script();
            if region_match {
                pos.script().is_none() || pos.script() == cand.script()
            } else {
                script_match && pos.region().is_none()
            }
        })
    };

    // Process each equal-quality tier as a group so exact/ancestry matches beat
    // same-language fallbacks across ranges with identical `q`.
    let mut i = 0usize;
    while i < ranges.len() {
        let q = ranges[i].quality;
        if q <= 0.0 {
            break;
        }
        let mut j = i + 1;
        while j < ranges.len() && ranges[j].quality == q {
            j += 1;
        }
        let tier = &ranges[i..j];

        // Pass 1: exact or ancestry chain match across this quality tier.
        for range in tier {
            if let Some(req) = &range.locale
                && let Some(hit) = req.find_in_ancestry(|cand| {
                    available
                        .iter()
                        .find(|avail| **avail == *cand && !is_excluded(avail))
                })
            {
                return Some(hit);
            }
        }
        // Pass 2: same language + script fallback across this tier.
        for range in tier {
            if let Some(req) = &range.locale
                && let Some(script) = req.script()
                && let Some(hit) = available.iter().find(|avail| {
                    avail.language() == req.language()
                        && avail.script() == Some(script)
                        && !is_excluded(avail)
                })
            {
                return Some(hit);
            }
        }
        // Pass 3: same primary language fallback across this tier.
        for range in tier {
            if let Some(req) = &range.locale
                && let Some(hit) = available
                    .iter()
                    .find(|avail| avail.language() == req.language() && !is_excluded(avail))
            {
                return Some(hit);
            }
        }
        // Pass 4: wildcard `*` within this tier.
        if !excluded_wildcard
            && tier.iter().any(AcceptLanguageRange::is_wildcard)
            && let Some(hit) = available.iter().find(|avail| !is_excluded(avail))
        {
            return Some(hit);
        }

        i = j;
    }

    None
}

/// Strictly parses an RFC 9110 `qvalue` (`0`..`1` with at most 3 decimal digits).
fn parse_qvalue(s: &str) -> Option<f32> {
    if s.is_empty() || s.len() > 5 {
        return None;
    }
    if !s.bytes().all(|b| b.is_ascii_digit() || b == b'.') {
        return None;
    }
    if let Some((int_p, frac_p)) = s.split_once('.') {
        if int_p.len() != 1 || frac_p.is_empty() || frac_p.len() > 3 || frac_p.contains('.') {
            return None;
        }
    } else if s.len() != 1 {
        return None;
    }
    let val = s.parse::<f32>().ok()?;
    if val.is_finite() && (0.0..=1.0).contains(&val) {
        Some(val)
    } else {
        None
    }
}
