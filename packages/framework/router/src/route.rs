//! Type-safe [`Routable`] trait and pattern matching/formatting runtime for [`crate::define_routes!`].

use std::borrow::Cow;
use std::fmt::Debug;

use nativeview_physics::SpringSpec;
use nativeview_view::KeepAlive;

use crate::query::{percent_decode, percent_encode_into, split_uri, QueryParams};

/// Route-level `<head>` metadata tag synchronized during browser SPA navigation.
///
/// Mirrors `nativeview-backend-web`'s `DocumentHead` metadata semantics:
/// `<meta name="..." content="...">`, `<meta property="..." content="...">`, and
/// `<link rel="canonical" href="...">`.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum RouteMeta {
    /// `<meta name="{name}" content="{content}">` (e.g. `description`, `robots`, `twitter:card`).
    Name {
        /// The `name` attribute value.
        name: Cow<'static, str>,
        /// The `content` attribute value.
        content: Cow<'static, str>,
    },
    /// `<meta property="{property}" content="{content}">` (e.g. `og:title`, `og:description`).
    Property {
        /// The `property` attribute value.
        property: Cow<'static, str>,
        /// The `content` attribute value.
        content: Cow<'static, str>,
    },
    /// `<link rel="canonical" href="{href}">`.
    Canonical {
        /// Canonical URL (relative path or `http://` / `https://` URL).
        href: Cow<'static, str>,
    },
}

impl RouteMeta {
    /// Constructs a `<meta name="..." content="...">` tag.
    #[inline]
    pub fn name(
        name: impl Into<Cow<'static, str>>,
        content: impl Into<Cow<'static, str>>,
    ) -> Self {
        Self::Name {
            name: name.into(),
            content: content.into(),
        }
    }

    /// Constructs a `<meta property="..." content="...">` tag.
    #[inline]
    pub fn property(
        property: impl Into<Cow<'static, str>>,
        content: impl Into<Cow<'static, str>>,
    ) -> Self {
        Self::Property {
            property: property.into(),
            content: content.into(),
        }
    }

    /// Constructs a `<link rel="canonical" href="...">` tag.
    #[inline]
    pub fn canonical(href: impl Into<Cow<'static, str>>) -> Self {
        Self::Canonical { href: href.into() }
    }

    /// Constructs a `<meta name="description" content="...">` tag.
    #[inline]
    pub fn description(content: impl Into<Cow<'static, str>>) -> Self {
        Self::name("description", content)
    }

    /// Constructs a `<meta name="robots" content="...">` tag.
    #[inline]
    pub fn robots(content: impl Into<Cow<'static, str>>) -> Self {
        Self::name("robots", content)
    }

    /// Constructs an OpenGraph `<meta property="og:{key}" content="...">` tag.
    #[inline]
    pub fn open_graph(key: &str, content: impl Into<Cow<'static, str>>) -> Self {
        Self::property(format!("og:{key}"), content)
    }

    /// Constructs a Twitter card `<meta name="twitter:{key}" content="...">` tag.
    #[inline]
    pub fn twitter(key: &str, content: impl Into<Cow<'static, str>>) -> Self {
        Self::name(format!("twitter:{key}"), content)
    }

    /// Returns `true` when this tag has non-empty, control-free attributes and (for canonical links)
    /// a safe relative (non-protocol-relative) or validated `http(s)://` URL.
    pub(crate) fn is_valid(&self) -> bool {
        let no_ctrl = |s: &str| !s.chars().any(char::is_control);
        match self {
            Self::Name { name, content } => {
                !name.trim().is_empty() && no_ctrl(name) && no_ctrl(content)
            }
            Self::Property { property, content } => {
                !property.trim().is_empty() && no_ctrl(property) && no_ctrl(content)
            }
            Self::Canonical { href } => {
                if href.is_empty()
                    || href.starts_with("//")
                    || href
                        .chars()
                        .any(|c| c.is_control() || c.is_whitespace() || c == '\\')
                {
                    return false;
                }
                if href.split(['/', '?', '#']).next().unwrap_or("").contains(':') {
                    crate::web::is_safe_external_url(href)
                } else {
                    true
                }
            }
        }
    }
}

/// Web rendering mode declared by a [`Routable`] variant.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub enum RenderMode {
    /// Static Site Generation: pre-rendered ahead of time and served as cached HTML.
    Ssg,
    /// Server-Side Rendering: rendered per request (streaming suspense boundaries as they settle).
    #[default]
    Ssr,
    /// Single-Page Application: emits an empty mount shell built entirely in the browser.
    Spa,
}

/// Web hydration timing declared by a [`Routable`] variant.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub enum HydrationMode {
    /// Hydrate immediately when the boot module finishes loading.
    #[default]
    Load,
    /// Defer hydration until after the browser has painted the SSR shell.
    Paint,
    /// Defer hydration until the first user intent (pointer, touch, keyboard, focus, or click),
    /// queuing early link taps for replay once the router mounts.
    Intent,
}

/// Controls when a [`crate::Link`] prefetches split chunks and route data.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub enum PrefetchStrategy {
    /// Never prefetch automatically.
    None,
    /// Prefetch on hover (`PointerEnter`), press (`PointerDown`), or keyboard focus (`Focus`).
    #[default]
    Intent,
    /// Prefetch on hover (`PointerEnter`) or keyboard focus (`Focus`).
    Hover,
    /// Prefetch only when the pointer presses down (`PointerDown`) for lowest bandwidth usage.
    PointerDown,
    /// Prefetch (and warm offscreen routes) immediately on primary press-down (`PointerDown`).
    OnPress,
    /// Prefetch once the link lays out visibly in the viewport (`width > 0 && height > 0`).
    Viewport,
}

/// Controls when a [`crate::Link`] activates navigation.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub enum LinkActivation {
    /// Standard activation on primary press/click (`InteractionEvent::Press`).
    #[default]
    OnClick,
    /// Perceived-speed activation: starts prefetch/preload immediately on primary unmodified
    /// `PointerDown` (activating immediately on mouse/pen press-down, and confirming on
    /// `PointerUp` for touch while cancelling cleanly on drag-off, `PointerCancel`, secondary
    /// buttons, or modifier clicks `Cmd`/`Ctrl`/`Shift`/`Alt`).
    OnPointerDown,
}

/// Per-route transition preset customizing animated screen transitions inside [`crate::Outlet`].
///
/// Under `prefers-reduced-motion`, spatial displacement and 3D flip presets collapse cleanly
/// (zero translation/rotation) while preserving accurate transition lifecycle hooks.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub enum RouteTransition {
    /// Use the navigator or presentation default (horizontal push/pop, sheet, or drawer).
    #[default]
    Default,
    /// Direction-aware horizontal slide from inline-end (`+100%` LTR / `-100%` RTL) with parallax.
    SlideHorizontal,
    /// Vertical slide from the bottom edge over a dimmed underlay.
    SlideFromBottom,
    /// Opacity cross-fade with zero spatial displacement.
    Fade,
    /// 3D perspective card flip around the Y axis (`backface-visibility: hidden`), mirrored in RTL.
    Flip,
    /// Instant cut with zero transition animation.
    None,
    /// Direction-aware horizontal slide driven by a custom physical [`SpringSpec`].
    Spring(SpringSpec),
}

/// Adaptive presentation style for a route inside [`crate::Outlet`].
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub enum RoutePresentation {
    /// Standard horizontal push/pop stack transition (LTR trailing edge, RTL leading edge).
    #[default]
    Push,
    /// Bottom-up sheet sliding vertically from the bottom edge over a dimmed underlay.
    Sheet,
    /// Split-pane presentation keeping primary and detail views side-by-side on wide viewports
    /// and falling back to standard [`Self::Push`] transitions on compact widths.
    ///
    /// The primary view is the closest entry below that is no detail itself: a list stays there while
    /// people go from one detail to the next.
    Split,
    /// Leading-edge drawer (trailing-edge in RTL) sliding in over a dimmed underlay.
    Drawer,
    /// Stacked card presentation keeping the immediate previous route mounted and visible at rest
    /// with a peeking top edge (`peek_px` dp) and rounded top corners (`radius_px` dp), preserving
    /// its scroll state while evicting deeper hidden cards LRU under memory pressure.
    CardStack {
        /// Visible top-edge height (dp) of the underlying card at rest (e.g. `10`).
        peek_px: u16,
        /// Top corner radius (dp) of stacked cards (e.g. `14`).
        radius_px: u16,
    },
}

impl RoutePresentation {
    /// Default stacked-card geometry (`10 dp` peeking edge, `14 dp` top corner radius).
    pub const CARD_STACK_DEFAULT: Self = Self::CardStack {
        peek_px: 10,
        radius_px: 14,
    };

    /// Constructs a [`Self::CardStack`] presentation with explicit `peek_px` and `radius_px`.
    #[inline]
    pub const fn card_stack(peek_px: u16, radius_px: u16) -> Self {
        Self::CardStack { peek_px, radius_px }
    }

    /// Returns `true` when this presentation is [`Self::CardStack`].
    #[inline]
    pub const fn is_card_stack(self) -> bool {
        matches!(self, Self::CardStack { .. })
    }

    /// How a route is shown. A detail that has all of the width covers what is below it, as any other page does.
    pub(crate) fn of<R: Routable>(route: &R) -> Self {
        match route.presentation() {
            Self::Split if route.detail_width().is_some_and(|share| share >= 1.0) => Self::Push,
            presentation => presentation,
        }
    }
}

/// Implemented by route enums to bidirectionally convert between typed Rust variants and URI paths.
pub trait Routable: Clone + PartialEq + Eq + Debug + 'static {
    /// Names of the query parameters each variant uses. [`crate::define_routes!`] refuses a frame
    /// and a page inside of it that use the same one: an address can only hold it once.
    #[doc(hidden)]
    const QUERY: __private::QueryNames = __private::QueryNames(&[]);

    /// Whether this route omits a valid default-valued query field from its URL.
    #[doc(hidden)]
    fn is_query_default(&self, _name: &str, _value: &str) -> bool { false }

    /// Parses a normalized path (without `?query`/`#fragment`) and its [`QueryParams`] into a route.
    fn parse_path(path: &str, query: &QueryParams) -> Option<Self>;

    /// Serializes this route back into its canonical path (including query/fragment if any).
    fn to_path(&self) -> String;

    /// Optional static human-readable title for accessibility and native navigation bars.
    fn title(&self) -> Option<&'static str> {
        None
    }

    /// Optional human-readable document title synced to `document.title` on browser SPA
    /// navigation (supporting both static and dynamic titles). Defaults to [`Self::title`].
    fn document_title(&self) -> Option<Cow<'static, str>> {
        self.title().map(Cow::Borrowed)
    }

    /// Optional route-level `<meta>` and `<link rel="canonical">` tags synced to `<head>` on
    /// browser SPA navigation. Zero-allocation default (`&[]`).
    fn document_meta(&self) -> Cow<'static, [RouteMeta]> {
        Cow::Borrowed(&[])
    }

    /// Optional static route pattern (e.g. `"/issues/:id"`) for route parameter inspection.
    fn route_pattern(&self) -> Option<&'static str> {
        None
    }

    /// How the outlet retains this route when navigating away (defaults to
    /// [`KeepAlive::Inherit`]: the outlet's [`crate::RetentionPolicy`] decides).
    fn keep_alive(&self) -> KeepAlive {
        KeepAlive::Inherit
    }

    /// Optional WASM split chunk ID declared for this route variant via
    /// `#[route("...", split = "<chunk_id>")]` in [`crate::define_routes!`].
    ///
    /// Returns `None` for routes that stay in the Primary bundle.
    fn split_chunk_id(&self) -> Option<&'static str> {
        None
    }

    /// Preferred web rendering mode (`Ssg`, `Ssr`, or `Spa`). Zero-cost default: [`RenderMode::Ssr`].
    #[inline]
    fn render_mode(&self) -> RenderMode {
        RenderMode::Ssr
    }

    /// Preferred web hydration timing (`Load`, `Paint`, or `Intent`). Zero-cost default:
    /// [`HydrationMode::Load`].
    #[inline]
    fn hydration_mode(&self) -> HydrationMode {
        HydrationMode::Load
    }

    /// Default [`PrefetchStrategy`] used by [`crate::Link`] when no per-link strategy override is
    /// set. Zero-cost default: [`PrefetchStrategy::Intent`].
    #[inline]
    fn prefetch_strategy(&self) -> PrefetchStrategy {
        PrefetchStrategy::Intent
    }

    /// Adaptive presentation style (`Push`, `Sheet`, `Split`, or `Drawer`) used inside
    /// [`crate::Outlet`]. Zero-cost default: [`RoutePresentation::Push`].
    #[inline]
    fn presentation(&self) -> RoutePresentation {
        RoutePresentation::Push
    }

    /// The share of the width that a [`RoutePresentation::Split`] screen gets beside its primary view, from 0.2 to 0.8, if
    /// that is another one than the outlet gives to all. With 1.0 it has all of the width. It is still a detail then: the
    /// primary view comes back beside the next one that has less.
    #[inline]
    fn detail_width(&self) -> Option<f32> {
        None
    }

    /// Per-route transition preset used inside [`crate::Outlet`]. Zero-cost default:
    /// [`RouteTransition::Default`].
    #[inline]
    fn transition(&self) -> RouteTransition {
        RouteTransition::Default
    }

    /// Optional per-instance identity key (`get_id` semantics) distinguishing separate stack
    /// entries and retention slots even when they share the same path pattern.
    #[inline]
    fn route_instance_id(&self) -> Option<Cow<'_, str>> {
        None
    }

    /// Paths of the views this route shows, outermost first: its own path, preceded by the path of
    /// every frame around a `#[nest]` field.
    ///
    /// The path identifies a view; query parameters and the fragment are its state. A view stays
    /// mounted while its path stays, so `/projects/7/a?sel=1` and `/projects/7/a?sel=2` show the
    /// same views and only readers of `sel` update.
    fn view_paths(&self) -> Vec<String> {
        __private::own_view_path(self)
    }

    /// Convenience helper parsing a full relative URI (`"/issues/42?tab=comments#top"`).
    fn parse_uri(uri: &str) -> Option<Self> {
        let (path, query) = QueryParams::from_uri(uri).ok()?;
        Self::parse_path(path, &query)
    }
}

/// Normalizes a URI path: requires leading `'/'`, collapses a single trailing `'/'` (except `"/"`),
/// and rejects empty strings or empty interior segments (`"//"`).
///
/// # Examples
///
/// ```rust
/// use nativeview_router::normalize_path;
///
/// assert_eq!(normalize_path("/docs/guide/").as_deref(), Some("/docs/guide"));
/// assert_eq!(normalize_path("/docs//guide/"), None);
/// ```
pub fn normalize_path(path: &str) -> Option<String> {
    let trimmed = strip_normalized_bounds(path)?;
    if trimmed.is_empty() {
        return Some("/".to_owned());
    }
    if trimmed.split('/').any(str::is_empty) {
        return None;
    }
    let mut out = String::with_capacity(trimmed.len() + 1);
    out.push('/');
    out.push_str(trimmed);
    Some(out)
}

#[inline]
pub(crate) fn strip_normalized_bounds(path: &str) -> Option<&str> {
    let rest = path.strip_prefix('/')?;
    if rest.is_empty() {
        return Some("");
    }
    let trimmed = rest.strip_suffix('/').unwrap_or(rest);
    if trimmed.is_empty() {
        return None;
    }
    Some(trimmed)
}

/// Internal runtime helpers used by [`crate::define_routes!`]. Not part of the semver-stable API.
#[doc(hidden)]
pub mod __private {
    use super::*;

    /// Query names of a route type, by variant.
    #[derive(Debug, Clone, Copy)]
    pub struct QueryNames(pub &'static [VariantNames]);

    /// Query names of one variant, and those of the pages inside of it.
    #[derive(Debug, Clone, Copy)]
    pub struct VariantNames {
        pub own: &'static [&'static str],
        pub nested: Option<&'static QueryNames>,
    }

    impl QueryNames {
        const fn has(&self, name: &str) -> bool {
            let mut i = 0;
            while i < self.0.len() {
                let variant = &self.0[i];
                if has_name(variant.own, 0, name) || matches!(variant.nested, Some(inner) if inner.has(name)) {
                    return true;
                }
                i += 1;
            }
            false
        }

        /// Whether any address would hold two values under one name.
        pub const fn clash(&self) -> bool {
            let mut i = 0;
            while i < self.0.len() {
                let VariantNames { own, nested } = self.0[i];
                let mut n = 0;
                while n < own.len() {
                    if has_name(own, n + 1, own[n]) || matches!(nested, Some(inner) if inner.has(own[n])) {
                        return true;
                    }
                    n += 1;
                }
                i += 1;
            }
            false
        }
    }

    const fn has_name(names: &[&str], from: usize, name: &str) -> bool {
        let mut i = from;
        while i < names.len() {
            if same(names[i].as_bytes(), 0, name.as_bytes()) {
                return true;
            }
            i += 1;
        }
        false
    }

    /// Whether `text` from `at` on starts with `part` and ends there or at a `/`.
    const fn same(text: &[u8], at: usize, part: &[u8]) -> bool {
        let mut i = 0;
        while i < part.len() {
            if at + i >= text.len() || text[at + i] != part[i] {
                return false;
            }
            i += 1;
        }
        at + i == text.len() || text[at + i] == b'/'
    }

    /// Whether `pattern` has a segment `:name`.
    pub const fn is_param(pattern: &str, name: &str) -> bool {
        let pattern = pattern.as_bytes();
        let mut i = 0;
        while i < pattern.len() {
            if pattern[i] == b':' && same(pattern, i + 1, name.as_bytes()) {
                return true;
            }
            i += 1;
        }
        false
    }

    /// Captured dynamic path parameters from a matched pattern.
    #[derive(Debug, Default)]
    pub struct RouteMatch {
        params: Vec<(&'static str, String)>,
        rest: String,
    }

    impl RouteMatch {
        /// Undecoded path below the pattern's trailing `*wildcard`, for a nested route.
        #[inline]
        pub fn rest(&self) -> &str {
            &self.rest
        }

        #[inline]
        pub fn get(&self, name: &str) -> Option<&str> {
            self.params
                .iter()
                .find(|(k, _)| *k == name)
                .map(|(_, v)| v.as_str())
        }

        #[inline]
        pub fn params(&self) -> &[(&'static str, String)] {
            &self.params
        }
    }

    /// Matches `pattern` (supporting static segments, `:param`, and trailing `*wildcard`) against
    /// `path`, performing strict RFC 3986 percent-decoding on every segment. A wildcard with nothing
    /// left to match has no value.
    pub fn match_route_pattern(pattern: &'static str, path: &str) -> Option<RouteMatch> {
        let pat_body = strip_normalized_bounds(pattern)?;
        let path_body = strip_normalized_bounds(path)?;

        if !path_body.is_empty() && path_body.split('/').any(str::is_empty) {
            return None;
        }

        let mut pat_iter = (!pat_body.is_empty()).then(|| pat_body.split('/'));
        let mut path_iter = (!path_body.is_empty()).then(|| path_body.split('/'));
        let mut params = Vec::new();

        loop {
            match pat_iter.as_mut().and_then(Iterator::next) {
                None => {
                    if path_iter.as_mut().and_then(Iterator::next).is_some() {
                        return None;
                    }
                    return Some(RouteMatch { params, rest: String::new() });
                }
                Some(pseg) if pseg.starts_with('*') => {
                    if pat_iter.as_mut().and_then(Iterator::next).is_some() {
                        return None;
                    }
                    let name = &pseg[1..];
                    if name.is_empty() {
                        return None;
                    }
                    let mut rest = String::from("/");
                    let mut joined = String::new();
                    for seg in path_iter.into_iter().flatten() {
                        if rest.len() > 1 {
                            rest.push('/');
                            joined.push('/');
                        }
                        rest.push_str(seg);
                        joined.push_str(&percent_decode(seg).ok()?);
                    }
                    if !joined.is_empty() {
                        params.push((name, joined));
                    }
                    return Some(RouteMatch { params, rest });
                }
                Some(pseg) if pseg.starts_with(':') => {
                    let name = &pseg[1..];
                    if name.is_empty() {
                        return None;
                    }
                    let raw = path_iter.as_mut().and_then(Iterator::next)?;
                    let decoded = percent_decode(raw).ok()?.into_owned();
                    params.push((name, decoded));
                }
                Some(static_seg) => {
                    let raw = path_iter.as_mut().and_then(Iterator::next)?;
                    let decoded = percent_decode(raw).ok()?;
                    if decoded != static_seg {
                        return None;
                    }
                }
            }
        }
    }

    /// [`Routable::view_paths`] of a route without a nested one.
    pub fn own_view_path<R: Routable>(route: &R) -> Vec<String> {
        vec![split_uri(&route.to_path()).path.to_owned()]
    }

    /// [`Routable::view_paths`] of `frame`, which shows `nested` inside of it.
    pub fn nested_view_paths<R: Routable, N: Routable>(frame: &R, nested: &N) -> Vec<String> {
        let full = frame.to_path();
        let full = split_uri(&full).path;
        let inner = nested.view_paths();
        let rest = inner.last().map_or("", |p| p.trim_end_matches('/'));
        let own = full.strip_suffix(rest).unwrap_or(full).trim_end_matches('/');
        std::iter::once(own.to_owned()).chain(inner.iter().map(|p| format!("{own}{p}"))).collect()
    }

    /// Formats a route pattern with percent-encoded `:param` / `*wildcard` values and optional
    /// query parameters + `#fragment`. `rest` is the already encoded path of a nested route.
    pub fn format_route_pattern(
        pattern: &str,
        params: &[(&str, String)],
        rest: &str,
        query: &QueryParams,
    ) -> String {
        let pat_body = strip_normalized_bounds(pattern).unwrap_or("");
        let mut path = String::with_capacity(pattern.len() + 16);
        if pat_body.is_empty() {
            path.push('/');
        } else {
            for seg in pat_body.split('/') {
                if let Some(name) = seg.strip_prefix('*') {
                    if let Some((_, val)) = params.iter().find(|(k, _)| *k == name) {
                        for part in val.split('/').filter(|p| !p.is_empty()) {
                            path.push('/');
                            percent_encode_into(part, &mut path);
                        }
                    }
                    path.push_str(rest.trim_end_matches('/'));
                } else if let Some(name) = seg.strip_prefix(':') {
                    path.push('/');
                    if let Some((_, val)) = params.iter().find(|(k, _)| *k == name) {
                        debug_assert!(crate::Segment::is_valid(val), "`{pattern}`: no `{name}` can be {val:?}");
                        percent_encode_into(val, &mut path);
                    }
                } else {
                    path.push('/');
                    path.push_str(seg);
                }
            }
            if path.is_empty() {
                path.push('/');
            }
        }
        query.append_into(&mut path);
        path
    }
}
