//! The one incoming deep-link contract every Linking leaf implements (C++/ObjC++/JNI, Swift,
//! Dart, Rust), plus the conformance vectors `nv codegen abi` renders into each leaf's tests.
//!
//! - **Validation** ([`validate_linking_url`]): trim ASCII whitespace (`SP HT LF FF CR`), then
//!   require `1..=`[`MAX_URL_BYTES`] UTF-8 bytes, no byte `<= 0x20` or `== 0x7F` (no interior
//!   whitespace or controls), an RFC 3986 scheme (`ALPHA *( ALPHA / DIGIT / "+" / "-" / "." )`)
//!   and a non-empty target after `:`.
//! - **Queue** ([`PendingUrlQueue`]): FIFO of at most [`MAX_PENDING_URLS`] entries; a full queue
//!   evicts its oldest entry. Each entry targets one surface id, or `0` = broadcast.
//!   `take(surface)` pops the oldest entry targeted at `surface` or broadcast, so a broadcast
//!   entry is claimed exactly once, by whichever surface drains first. `enqueue_launch` (launch
//!   intent replay after a host recreates its runtime) is a no-op while an identical entry is
//!   still pending. `discard_surface` drops a destroyed surface's targeted entries.
//! - **Delivery**: hosts enqueue *before* emitting the payload-free `url_received` wake-up, which
//!   is broadcast: routing lives in the queue, and a surface without matching entries drains nothing.

use std::collections::VecDeque;

use nativeview_abi::policy::{PolicyConsumer, PolicyHome, PolicyLang};
use nativeview_abi::NvModStatus;
use nativeview_host_services::ServiceError;

use crate::spec::{AppClipOverlayPosition, LinkingContract};

nativeview_abi::nv_policy! {
    /// Incoming deep-link queue and validation caps (`nativeview_linking::contract`).
    pub policy DEEP_LINK_POLICY = "deep-link" in PolicyHome::Module("linking"), consumers [
        PolicyConsumer { lang: PolicyLang::C, path: "packages/modules/linking/cxx/include/" },
        PolicyConsumer { lang: PolicyLang::Swift, path: "packages/modules/linking/apple/Sources/" },
        PolicyConsumer { lang: PolicyLang::Dart, path: "packages/modules/linking/dart/lib/" },
        PolicyConsumer {
            lang: PolicyLang::Java,
            path: "packages/modules/linking/android/src/main/java/io/github/nativeview/linking/",
        },
    ];
    /// Maximum number of queued deep links; a full queue evicts its oldest entry.
    pub const MAX_PENDING_URLS: usize = 16;
    /// Maximum accepted URL length in UTF-8 bytes (after trimming).
    pub const MAX_URL_BYTES: usize = 8 * 1024;
}
/// Target surface id addressing every surface.
pub const BROADCAST_SURFACE: u32 = 0;

#[inline]
const fn is_trim_byte(b: u8) -> bool {
    matches!(b, b' ' | b'\t' | b'\n' | 0x0C | b'\r')
}

/// Validates an incoming or outgoing deep link per the contract, returning the trimmed slice.
pub fn validate_linking_url(raw: &str) -> Result<&str, ServiceError> {
    let invalid = |why: &str| Err(ServiceError::InvalidArg(why.to_owned()));
    let bytes = raw.as_bytes();
    let start = bytes.iter().position(|&b| !is_trim_byte(b)).unwrap_or(bytes.len());
    let end = bytes.iter().rposition(|&b| !is_trim_byte(b)).map_or(start, |i| i + 1);
    let url = &raw[start..end];
    if url.is_empty() {
        return invalid("URL must not be empty");
    }
    if url.len() > MAX_URL_BYTES {
        return invalid("URL exceeds 8 KiB");
    }
    if url.bytes().any(|b| b <= 0x20 || b == 0x7F) {
        return invalid("URL must not contain whitespace or ASCII control characters");
    }
    let Some(colon) = url.find(':') else {
        return invalid("URL must include a scheme");
    };
    let (scheme, target) = (&url.as_bytes()[..colon], &url[colon + 1..]);
    let scheme_ok = scheme.first().is_some_and(u8::is_ascii_alphabetic)
        && scheme[1..]
            .iter()
            .all(|&b| b.is_ascii_alphanumeric() || matches!(b, b'+' | b'-' | b'.'));
    if !scheme_ok {
        return invalid("URL scheme must match ALPHA *( ALPHA / DIGIT / \"+\" / \"-\" / \".\" )");
    }
    if target.is_empty() {
        return invalid("URL must include a target after the scheme");
    }
    Ok(url)
}

/// Validates that `raw` is a safe external hyperlink URL (`http://`, `https://`, `mailto:`, or
/// `tel:`) that automatic link-press handlers may open with the system handler.
///
/// Enforces [`validate_linking_url`] and restricts the scheme to `http`/`https` (with a non-empty
/// `//authority`), `mailto:`, or `tel:`. Rejects `javascript:`, `file:`, `data:`, `vbscript:`,
/// custom schemes, relative paths, and protocol-relative URLs.
pub fn validate_external_link_url(raw: &str) -> Result<&str, ServiceError> {
    let url = validate_linking_url(raw)?;
    let Some((scheme, rest)) = url.split_once(':') else {
        return Err(ServiceError::InvalidArg("URL must include a scheme".to_owned()));
    };
    let ok = if scheme.eq_ignore_ascii_case("http") || scheme.eq_ignore_ascii_case("https") {
        let bytes = rest.as_bytes();
        bytes.len() > 2 && bytes[0] == b'/' && bytes[1] == b'/' && !matches!(bytes[2], b'/' | b'\\')
    } else {
        (scheme.eq_ignore_ascii_case("mailto") || scheme.eq_ignore_ascii_case("tel"))
            && !rest.is_empty()
    };
    if ok {
        Ok(url)
    } else {
        Err(ServiceError::InvalidArg(
            "URL scheme is not an allowed external hyperlink (http, https, mailto, tel)".to_owned(),
        ))
    }
}

/// Returns `true` when `raw` passes [`validate_external_link_url`] (zero heap allocation on the
/// fast accept path).
#[inline]
pub fn is_safe_external_link_url(raw: &str) -> bool {
    validate_external_link_url(raw).is_ok()
}

/// Linking's spec contract (`contract = "crate::LinkingRules"`): every `open_url` / `can_open_url`
/// trims and validates its URL once in Rust, and `take_pending_url` skips malformed entries and
/// returns trimmed URLs, across every platform leaf and every in-process caller.
#[derive(Debug, Clone, Copy, Default)]
pub struct LinkingRules;

impl LinkingContract for LinkingRules {
    #[inline]
    fn open_url(url: &str, mut next: impl FnMut(&str) -> Result<(), NvModStatus>) -> Result<(), NvModStatus> {
        next(validate_linking_url(url)?)
    }

    #[inline]
    fn can_open_url(url: &str, mut next: impl FnMut(&str) -> Result<bool, NvModStatus>) -> Result<bool, NvModStatus> {
        next(validate_linking_url(url)?)
    }

    #[inline]
    fn take_pending_url(mut next: impl FnMut() -> Result<Option<String>, NvModStatus>) -> Result<Option<String>, NvModStatus> {
        loop {
            let Some(raw) = next()? else {
                return Ok(None);
            };
            if let Ok(url) = validate_linking_url(&raw) {
                return Ok(Some(if url.len() == raw.len() { raw } else { url.to_owned() }));
            }
        }
    }

    #[inline]
    fn is_app_clip(mut next: impl FnMut() -> Result<bool, NvModStatus>) -> Result<bool, NvModStatus> {
        next()
    }

    #[inline]
    fn present_app_clip_overlay(
        position: AppClipOverlayPosition,
        mut next: impl FnMut(AppClipOverlayPosition) -> Result<(), NvModStatus>,
    ) -> Result<(), NvModStatus> {
        next(position)
    }

    #[inline]
    fn dismiss_app_clip_overlay(
        mut next: impl FnMut() -> Result<(), NvModStatus>,
    ) -> Result<(), NvModStatus> {
        next()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct PendingUrl {
    target: u32,
    url: String,
}

/// Bounded FIFO of validated deep links, each addressed to one surface or broadcast.
#[derive(Debug, Default)]
pub struct PendingUrlQueue {
    entries: VecDeque<PendingUrl>,
}

impl PendingUrlQueue {
    /// Validates `raw` and appends it for `target` (`0` = broadcast), evicting the oldest entry
    /// when full.
    pub fn enqueue(&mut self, target: u32, raw: &str) -> Result<(), ServiceError> {
        let url = validate_linking_url(raw)?;
        self.push(target, url);
        Ok(())
    }

    fn push(&mut self, target: u32, url: &str) {
        if self.entries.len() >= MAX_PENDING_URLS {
            self.entries.pop_front();
        }
        self.entries.push_back(PendingUrl { target, url: url.to_owned() });
    }

    /// Like [`Self::enqueue`], but a no-op while the identical `(target, url)` is still pending:
    /// replaying a launch URL after a runtime restart never duplicates an undrained entry.
    pub fn enqueue_launch(&mut self, target: u32, raw: &str) -> Result<(), ServiceError> {
        let url = validate_linking_url(raw)?;
        if !self.entries.iter().any(|e| e.target == target && e.url == url) {
            self.push(target, url);
        }
        Ok(())
    }

    /// Pops the oldest entry targeted at `surface` or broadcast.
    pub fn take(&mut self, surface: u32) -> Option<String> {
        let idx = self
            .entries
            .iter()
            .position(|e| e.target == BROADCAST_SURFACE || e.target == surface)?;
        self.entries.remove(idx).map(|e| e.url)
    }

    /// Drops every entry targeted at the destroyed `surface` (broadcast entries stay).
    pub fn discard_surface(&mut self, surface: u32) {
        if surface != BROADCAST_SURFACE {
            self.entries.retain(|e| e.target != surface);
        }
    }

    /// Returns the number of queued deep links currently pending.
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// Returns `true` when no deep links are queued.
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }
}

/// One validation conformance vector: `input` must validate to `expected` (`None` = rejected).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ValidationVector {
    /// Raw input URL string passed to the validator.
    pub input: String,
    /// Expected trimmed canonical URL, or `None` if validation must reject `input`.
    pub expected: Option<String>,
}

/// One step of the queue conformance script, applied in order to a fresh queue.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum QueueStep {
    /// `enqueue(target, url)` must succeed iff `accepted`.
    Enqueue {
        /// Destination surface id (`0` = broadcast).
        target: u32,
        /// Raw URL string to enqueue.
        url: String,
        /// Whether validation is expected to accept `url`.
        accepted: bool,
    },
    /// `enqueue_launch(target, url)` must succeed iff `accepted`.
    EnqueueLaunch {
        /// Destination surface id (`0` = broadcast).
        target: u32,
        /// Raw launch URL string to replay.
        url: String,
        /// Whether validation is expected to accept `url`.
        accepted: bool,
    },
    /// `take(surface)` must return `expected`.
    Take {
        /// Surface id draining the queue.
        surface: u32,
        /// Expected popped URL, or `None` if no matching entry is pending.
        expected: Option<String>,
    },
    /// `discard_surface(surface)`.
    Discard {
        /// Destroyed surface id whose targeted entries should be removed.
        surface: u32,
    },
}

/// The validation conformance vectors every leaf's validator must reproduce.
pub fn validation_vectors() -> Vec<ValidationVector> {
    let at_cap = format!("nv://{}", "a".repeat(MAX_URL_BYTES - "nv://".len()));
    let over_cap = format!("{at_cap}a");
    let ok = |i: &str, e: &str| ValidationVector { input: i.to_owned(), expected: Some(e.to_owned()) };
    let bad = |i: &str| ValidationVector { input: i.to_owned(), expected: None };
    vec![
        ok("nv://doc/1", "nv://doc/1"),
        ok(" \t\n\x0C\rnv://trim\r\n ", "nv://trim"),
        ok("HTTPS://Example.com/a?b=c#d", "HTTPS://Example.com/a?b=c#d"),
        ok("x-y.z+1:rest", "x-y.z+1:rest"),
        ok("mailto:team@example.com", "mailto:team@example.com"),
        ok("nv://caf\u{e9}/\u{1F680}", "nv://caf\u{e9}/\u{1F680}"),
        ok(&format!("  {at_cap}  "), &at_cap),
        bad(""),
        bad(" \t\r\n"),
        bad(&over_cap),
        bad("nv://has space"),
        bad("nv://tab\there"),
        bad("nv://ctl\u{1}"),
        bad("nv://del\u{7F}"),
        bad("no-scheme"),
        bad(":nothing"),
        bad("1bad://x"),
        bad("bad_scheme://x"),
        bad("https:"),
        bad("\u{B}nv://vertical-tab-is-not-trimmed"),
    ]
}

/// The queue conformance script (capacity, FIFO, targeting, broadcast, launch replay, discard).
pub fn queue_script() -> Vec<QueueStep> {
    let enq = |target: u32, url: &str| QueueStep::Enqueue { target, url: url.to_owned(), accepted: true };
    let take = |surface: u32, expected: Option<&str>| QueueStep::Take {
        surface,
        expected: expected.map(str::to_owned),
    };
    let mut s = vec![
        take(1, None),
        // Cold start: a broadcast launch URL queued before any surface exists, delivered once.
        QueueStep::EnqueueLaunch { target: 0, url: "  nv://launch ".into(), accepted: true },
        QueueStep::EnqueueLaunch { target: 0, url: "nv://launch".into(), accepted: true },
        take(1, Some("nv://launch")),
        take(1, None),
        // Replay after the entry was drained queues it again (fresh runtime).
        QueueStep::EnqueueLaunch { target: 0, url: "nv://launch".into(), accepted: true },
        take(2, Some("nv://launch")),
        // Rejected input never enters the queue.
        QueueStep::Enqueue { target: 0, url: "not a url".into(), accepted: false },
        QueueStep::EnqueueLaunch { target: 0, url: String::new(), accepted: false },
        take(0, None),
        // FIFO with targeting: surface 1 skips surface 2's entry without reordering it.
        enq(2, "nv://for-2"),
        enq(0, "nv://any"),
        enq(1, "nv://for-1"),
        take(1, Some("nv://any")),
        take(1, Some("nv://for-1")),
        take(1, None),
        take(0, None),
        take(2, Some("nv://for-2")),
        // Duplicates are distinct deliveries (no deduplication outside `enqueue_launch`).
        enq(0, "nv://twice"),
        enq(0, "nv://twice"),
        take(3, Some("nv://twice")),
        take(4, Some("nv://twice")),
        take(3, None),
        // A destroyed surface's targeted entries are dropped; broadcast ones survive.
        enq(5, "nv://dead-1"),
        enq(0, "nv://keep"),
        enq(5, "nv://dead-2"),
        enq(6, "nv://other"),
        QueueStep::Discard { surface: 5 },
        QueueStep::Discard { surface: 0 },
        take(5, Some("nv://keep")),
        take(5, None),
        take(6, Some("nv://other")),
    ];
    // Overflow evicts the oldest entries, across targets.
    let total = MAX_PENDING_URLS + 3;
    for i in 0..total {
        s.push(enq(if i % 2 == 0 { 0 } else { 7 }, &format!("nv://burst/{i}")));
    }
    for i in total - MAX_PENDING_URLS..total {
        s.push(take(7, Some(&format!("nv://burst/{i}"))));
    }
    s.push(take(7, None));
    s
}

/// Runs [`queue_script`] against [`PendingUrlQueue`]; returns the first mismatching step index.
pub fn run_queue_script(queue: &mut PendingUrlQueue) -> Result<(), usize> {
    for (i, step) in queue_script().into_iter().enumerate() {
        let ok = match step {
            QueueStep::Enqueue { target, url, accepted } => queue.enqueue(target, &url).is_ok() == accepted,
            QueueStep::EnqueueLaunch { target, url, accepted } => {
                queue.enqueue_launch(target, &url).is_ok() == accepted
            }
            QueueStep::Take { surface, expected } => queue.take(surface) == expected,
            QueueStep::Discard { surface } => {
                queue.discard_surface(surface);
                true
            }
        };
        if !ok {
            return Err(i);
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validation_vectors_hold() {
        for v in validation_vectors() {
            assert_eq!(
                validate_linking_url(&v.input).ok().map(str::to_owned),
                v.expected,
                "vector {:?}",
                v.input.get(..40)
            );
        }
    }

    #[test]
    fn queue_script_holds() {
        let mut q = PendingUrlQueue::default();
        assert_eq!(run_queue_script(&mut q), Ok(()));
        assert!(q.is_empty());
    }

    #[test]
    fn external_link_url_policy_accepts_safe_schemes_and_rejects_dangerous_or_relative() {
        for ok in [
            "https://example.com",
            "  https://example.com/docs?q=1#top \n",
            "HTTP://localhost:8080/a",
            "mailto:hi@example.com",
            "tel:+15551234567",
        ] {
            assert!(
                is_safe_external_link_url(ok),
                "expected safe external link URL: {ok:?}"
            );
        }
        for bad in [
            "",
            "   ",
            "/docs/intro",
            "./local",
            "#anchor",
            "//evil.com",
            "https://",
            "https:///etc/passwd",
            "https://\\evil.com",
            "javascript:alert(1)",
            "java\tscript:alert(1)",
            "file:///etc/passwd",
            "data:text/html,<script>alert(1)</script>",
            "vbscript:msgbox(1)",
            "nv://internal-deep-link",
        ] {
            assert!(
                !is_safe_external_link_url(bad),
                "expected external link URL to be rejected: {bad:?}"
            );
        }
    }
}
