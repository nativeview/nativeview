//! Route-specific document delivery shared by buffered and streaming renderers.

use std::sync::OnceLock;

use base64::engine::general_purpose::STANDARD as BASE64_STANDARD;
use base64::Engine as _;
use bytes::Bytes;
use http::StatusCode;
use nativeview_backend_web::{
    PAGE_MOUNT_ID, ReplayScope, pre_hydration_replay_script_tag, push_async_boot_script, push_attr_escaped,
};
use nativeview_view::View;

use crate::{ReactiveSsr, SsrError, SsrPageOptions, WebHydrationMode};

/// Where the route's HTML is produced.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum RenderMode {
    /// Generate once with [`SsrPageOptions::prerender`] and reuse those bytes on requests.
    Ssg,
    /// Render the requested page, streaming suspense boundaries as they resolve.
    #[default]
    Ssr,
    /// Emit an empty application mount. Only the browser builds the route.
    Spa,
}

/// When the browser starts the parent application module.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum HydrationStrategy {
    /// Start when the boot tag loads.
    #[default]
    Load,
    /// Wait until the browser has had a chance to paint the shell.
    Paint,
    /// Start at the first user interaction, including keyboard or assistive activation.
    Intent,
}

/// CSP `script-src` SHA-256 hash authorizing the inline deferred-hydration boot script
/// (`hydrate.js`) emitted for [`HydrationStrategy::Paint`] and [`HydrationStrategy::Intent`].
///
/// When using hash-based CSP (without a per-request nonce via [`SsrPageOptions::with_style_nonce`]),
/// include **both** `HYDRATE_SCRIPT_CSP` and [`replay_page_script_csp()`] (plus
/// [`crate::THEME_SCRIPT_CSP`] if theming is enabled) in `script-src` because deferred boot also
/// emits the inline `<script data-nv-replay data-nv-early-link-taps>` listener.
pub const HYDRATE_SCRIPT_CSP: &str = "'sha256-UIKZcnCDHwj1JwmMjgJ0eZH4hA0FwuI9LsL630cGyfo='";

/// Returns the CSP `script-src` SHA-256 hash (`'sha256-...'`) authorizing the inline
/// `<script data-nv-replay data-nv-early-link-taps>` script emitted for
/// [`HydrationStrategy::Paint`], [`HydrationStrategy::Intent`], or `enable_event_replay`.
///
/// Pair this with [`HYDRATE_SCRIPT_CSP`] when using hash-based CSP without a per-request nonce.
pub fn replay_page_script_csp() -> &'static str {
    static HASH: OnceLock<String> = OnceLock::new();
    HASH.get_or_init(|| {
        let tag = pre_hydration_replay_script_tag(PAGE_MOUNT_ID, ReplayScope::Page);
        let body = tag
            .split_once('>')
            .and_then(|(_, rest)| rest.strip_suffix("</script>"))
            .unwrap_or("");
        format!("'sha256-{}'", BASE64_STANDARD.encode(sha256(body.as_bytes())))
    })
    .as_str()
}

/// Minimal FIPS 180-4 SHA-256 for computing inline CSP script hashes without extra dependencies.
fn sha256(data: &[u8]) -> [u8; 32] {
    const K: [u32; 64] = [
        0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4, 0xab1c5ed5,
        0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe, 0x9bdc06a7, 0xc19bf174,
        0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f, 0x4a7484aa, 0x5cb0a9dc, 0x76f988da,
        0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7, 0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967,
        0x27b70a85, 0x2e1b2138, 0x4d2c6dfc, 0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85,
        0xa2bfe8a1, 0xa81a664b, 0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070,
        0x19a4c116, 0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
        0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7, 0xc67178f2,
    ];
    let mut h: [u32; 8] = [
        0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a,
        0x510e527f, 0x9b05688c, 0x1f83d9ab, 0x5be0cd19,
    ];
    let bit_len = (data.len() as u64).wrapping_mul(8);
    let pad_len = (data.len() + 9).div_ceil(64) * 64;
    let mut msg = Vec::with_capacity(pad_len);
    msg.extend_from_slice(data);
    msg.push(0x80);
    msg.resize(pad_len - 8, 0);
    msg.extend_from_slice(&bit_len.to_be_bytes());
    for chunk in msg.as_chunks::<64>().0 {
        let mut w = [0u32; 64];
        for (i, b) in chunk.as_chunks::<4>().0.iter().enumerate() {
            w[i] = u32::from_be_bytes(*b);
        }
        for i in 16..64 {
            let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
            let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
            w[i] = w[i - 16].wrapping_add(s0).wrapping_add(w[i - 7]).wrapping_add(s1);
        }
        let [mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut hh] = h;
        for i in 0..64 {
            let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
            let ch = (e & f) ^ ((!e) & g);
            let t1 = hh.wrapping_add(s1).wrapping_add(ch).wrapping_add(K[i]).wrapping_add(w[i]);
            let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
            let maj = (a & b) ^ (a & c) ^ (b & c);
            let t2 = s0.wrapping_add(maj);
            hh = g; g = f; f = e; e = d.wrapping_add(t1);
            d = c; c = b; b = a; a = t1.wrapping_add(t2);
        }
        for (slot, delta) in h.iter_mut().zip([a, b, c, d, e, f, g, hh]) {
            *slot = slot.wrapping_add(delta);
        }
    }
    let mut out = [0u8; 32];
    for (i, word) in h.iter().enumerate() {
        out[i * 4..(i + 1) * 4].copy_from_slice(&word.to_be_bytes());
    }
    out
}

/// Alias for [`HydrationStrategy`] matching `nativeview_router::HydrationMode`.
pub type HydrationMode = HydrationStrategy;

/// The rendering and boot choices for one matched route.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct RouteDelivery {
    /// Where the page is built.
    pub render: RenderMode,
    /// When to load the app.
    pub hydration: HydrationStrategy,
}

impl SsrPageOptions {
    /// Select delivery with a typed route or any other request match.
    pub fn with_route<R>(mut self, route: &R, select: impl FnOnce(&R) -> RouteDelivery) -> Self {
        self.delivery = select(route);
        self.generated = None;
        self
    }

    /// Sets the [`RouteDelivery`] (`render` + `hydration`) policy for this page.
    pub fn with_delivery(mut self, delivery: RouteDelivery) -> Self {
        self.delivery = delivery;
        self.generated = None;
        self
    }

    /// Sets the per-route [`RenderMode`] (`Ssg`, `Ssr`, or `Spa`) for this page.
    pub fn with_render_mode(mut self, render: RenderMode) -> Self {
        self.delivery.render = render;
        self.generated = None;
        self
    }

    /// Sets the per-route [`HydrationStrategy`] (`Load`, `Paint`, or `Intent`) for this page.
    pub fn with_hydration_strategy(mut self, hydration: HydrationStrategy) -> Self {
        self.delivery.hydration = hydration;
        self.generated = None;
        self
    }

    /// Use the supplied error view with HTTP 403. Do not serve a cached protected page.
    pub fn forbidden(mut self) -> Self {
        self.generated = None;
        self.delivery.render = RenderMode::Ssr;
        self.with_status(StatusCode::FORBIDDEN)
    }

    /// Generate a static route once, before accepting requests. Other routes skip the factory.
    /// Use a separate page per canonical URL and only prerender public, request-independent data.
    pub fn prerender<V: View + 'static>(
        mut self,
        build: impl FnOnce() -> V + 'static,
    ) -> Result<Self, SsrError> {
        if self.delivery.render == RenderMode::Ssg {
            let mut page = self.clone();
            page.delivery.render = RenderMode::Ssr;
            self.generated = Some(Bytes::from(ReactiveSsr::render_to_string(&page, build)?));
        }
        Ok(self)
    }

    /// Static bytes ready to write to the route's output file.
    pub fn generated_html(&self) -> Option<&[u8]> {
        self.generated.as_deref()
    }

    pub(crate) fn shell(&self) -> Result<Option<Bytes>, SsrError> {
        self.validate_resources()?;
        match self.delivery.render {
            RenderMode::Ssr => Ok(None),
            RenderMode::Ssg => self
                .generated
                .clone()
                .map(Some)
                .ok_or_else(|| SsrError::Render("static route requires prerender before serving".into())),
            RenderMode::Spa => Ok(Some(Bytes::from(
                crate::reactive::stream_core::render_fast_path_html(
                    self,
                    &(self.web_backend)(),
                    &nativeview_store::NodeStore::new(),
                    None,
                    &[],
                ),
            ))),
        }
    }

    fn deferred_boot(&self) -> bool {
        self.delivery.render != RenderMode::Spa
            && self.hydration_mode == WebHydrationMode::Full
            && self.delivery.hydration != HydrationStrategy::Load
            && self
                .async_boot_src
                .as_deref()
                .is_some_and(|s| !s.trim().is_empty())
    }

    fn nonce(&self, out: &mut String) {
        if let Some(nonce) = self.style_nonce.as_deref().filter(|s| !s.is_empty()) {
            out.push_str(" nonce=\"");
            push_attr_escaped(nonce, out);
            out.push('"');
        }
    }

    pub(crate) fn replay(&self, out: &mut String) {
        if self.hydration_mode != WebHydrationMode::Full
            || (!self.enable_event_replay && !self.deferred_boot())
        {
            return;
        }
        let script = pre_hydration_replay_script_tag(PAGE_MOUNT_ID, ReplayScope::Page);
        if let Some((tag, body)) = script.split_once('>') {
            out.push_str(tag);
            if self.deferred_boot() {
                out.push_str(" data-nv-early-link-taps");
            }
            self.nonce(out);
            out.push('>');
            out.push_str(body);
            out.push('\n');
        }
    }

    pub(crate) fn boot(&self, out: &mut String) {
        if self.hydration_mode != WebHydrationMode::Full {
            return;
        }
        let Some(src) = self.async_boot_src.as_deref().map(str::trim).filter(|s| !s.is_empty()) else {
            return;
        };
        if !self.deferred_boot() {
            push_async_boot_script(Some(src), out);
            return;
        }
        let strategy = match self.delivery.hydration {
            HydrationStrategy::Paint => "paint",
            HydrationStrategy::Intent => "intent",
            HydrationStrategy::Load => return,
        };
        out.push_str("<script data-nv-boot-strategy=\"");
        out.push_str(strategy);
        out.push_str("\" data-src=\"");
        push_attr_escaped(src, out);
        out.push('"');
        self.nonce(out);
        out.push('>');
        out.push_str(include_str!("hydrate.js"));
        out.push_str("</script>\n");
    }
}
