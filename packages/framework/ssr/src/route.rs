//! Route-specific document delivery shared by buffered and streaming renderers.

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
