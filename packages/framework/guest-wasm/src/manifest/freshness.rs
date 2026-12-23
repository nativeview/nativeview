//! Conservative HTTP freshness for cached, decoded manifests.

use std::time::{SystemTime, UNIX_EPOCH};

use nativeview_codec::NvCodec;
use nativeview_http::HttpResponse;

#[derive(Debug, Clone, Copy, PartialEq, Eq, NvCodec)]
pub(super) struct ManifestFreshness {
    received_at_ms: u64,
    expires_at_ms: u64,
    accepts_compression: bool,
}

impl ManifestFreshness {
    pub(super) fn may_store(response: &HttpResponse) -> bool {
        !response.headers.iter().any(|header| {
            header.name.eq_ignore_ascii_case("cache-control")
                && header.value.split(',').any(|directive| directive.trim().eq_ignore_ascii_case("no-store"))
        })
    }

    pub(super) fn is_fresh(self, accepts_compression: bool) -> bool {
        self.accepts_compression == accepts_compression
            && unix_ms(SystemTime::now())
                .is_some_and(|now| now >= self.received_at_ms && now < self.expires_at_ms)
    }

    pub(super) fn from_response(
        response: &HttpResponse,
        requested_at: SystemTime,
        accepts_compression: bool,
    ) -> Option<Self> {
        let received = SystemTime::now();
        let now_ms = unix_ms(received)?;
        let mut max_age = None;
        for header in &response.headers {
            if header.name.eq_ignore_ascii_case("vary") {
                if header.value.split(',').any(|name| !name.trim().eq_ignore_ascii_case("accept-encoding")) {
                    return None;
                }
            } else if header.name.eq_ignore_ascii_case("cache-control") {
                for directive in header.value.split(',') {
                    let directive = directive.trim();
                    let (name, value) = directive.split_once('=').unwrap_or((directive, ""));
                    if name.trim().eq_ignore_ascii_case("no-cache")
                        || name.trim().eq_ignore_ascii_case("no-store")
                    {
                        return None;
                    }
                    if name.trim().eq_ignore_ascii_case("max-age") {
                        if max_age.is_some() {
                            return None;
                        }
                        max_age = Some(value.trim().trim_matches('"').parse::<u64>().ok()?);
                    }
                }
            }
        }

        // RFC 9111 §4.2.3: use the older of the origin Date and the response Age
        // corrected for transport time. Never manufacture freshness without max-age.
        let date = response.header("date").and_then(|date| httpdate::parse_http_date(date).ok());
        let apparent_age = date
            .and_then(|date| received.duration_since(date).ok())
            .map_or(0, |age| u64::try_from(age.as_millis()).unwrap_or(u64::MAX));
        let age_value = response.header("age").map_or(Some(0), |age| age.trim().parse::<u64>().ok())?;
        let delay = u64::try_from(received.duration_since(requested_at).ok()?.as_millis()).ok()?;
        let age_ms = apparent_age.max(age_value.saturating_mul(1000).saturating_add(delay));
        let remaining = max_age?.checked_mul(1000)?.checked_sub(age_ms)?;
        if remaining == 0 {
            return None;
        }
        Some(Self { received_at_ms: now_ms, expires_at_ms: now_ms.checked_add(remaining)?, accepts_compression })
    }
}

fn unix_ms(time: SystemTime) -> Option<u64> {
    u64::try_from(time.duration_since(UNIX_EPOCH).ok()?.as_millis()).ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use nativeview_http::HttpHeader;

    fn response(cache_control: &str, age: &str, vary: &str) -> HttpResponse {
        HttpResponse {
            status: 200,
            final_url: "https://example.test/.well-known/nativeview.json".into(),
            body: Vec::new(),
            headers: [
                ("Cache-Control", cache_control),
                ("Age", age),
                ("Vary", vary),
            ]
            .into_iter()
            .map(|(name, value)| HttpHeader { name: name.into(), value: value.into() })
            .collect(),
            protocol: nativeview_http::HttpProtocol::Http11,
            metrics: None,
        }
    }

    #[test]
    fn only_a_fresh_matching_representation_can_skip_the_network() {
        let start = SystemTime::now();
        let fresh = ManifestFreshness::from_response(
            &response("max-age=600", "5", "Accept-Encoding"), start, true,
        )
        .unwrap();
        assert!(fresh.is_fresh(true));
        assert!(!fresh.is_fresh(false));

        for (control, age, vary) in [
            ("max-age=600", "600", "Accept-Encoding"),
            ("max-age=600, no-cache", "0", "Accept-Encoding"),
            ("max-age=600, no-store", "0", "Accept-Encoding"),
            ("max-age=600, max-age=1", "0", "Accept-Encoding"),
            ("max-age=600", "0", "User-Agent"),
            ("max-age=600", "0", "*"),
            ("max-age=600", "invalid", "Accept-Encoding"),
        ] {
            assert!(ManifestFreshness::from_response(&response(control, age, vary), start, true).is_none());
        }
    }
}
