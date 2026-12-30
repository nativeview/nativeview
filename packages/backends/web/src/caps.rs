//! Browser feature detection ([`WebCaps`]): one bitset of [`WebCap`] answers, probed once per
//! document and shared by the DOM renderer, the window-environment sources and module leaves.
//!
//! Every probe is declared once in [`WebCap::probe`]. CSS probes double as the `@supports`
//! condition the stylesheet emits for the same feature, so the live DOM and the static CSS never
//! disagree. On `wasm32`, [`web_caps`] probes on first use, caches the result for the thread, and
//! publishes the supported names on `document.__nvHost.caps` (an array of [`WebCap::name`]
//! strings) for devtools and for other NV modules in the same document, which then skip probing.

/// One detectable browser feature.
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum WebCap {
    /// CSS anchor positioning (`anchor-name` + `position-area`), with names that stay in their surface (`anchor-scope`).
    AnchorPositioning,
    /// `container-type: anchored` fallback-tactic container queries.
    AnchoredContainerQueries,
    /// `corner-shape` with the superellipse keywords (`scoop`).
    CornerShape,
    /// `corner-shape: squircle`.
    CornerShapeSquircle,
    /// `border-shape: polygon(...)`.
    BorderShape,
    /// `border-shape: polygon(round ...)`.
    BorderShapeRound,
    /// `border-shape: shape(...)`.
    BorderShapePath,
    /// `clip-path: shape(...)`.
    ClipPathShape,
    /// `object-view-box`.
    ObjectViewBox,
    /// `text-overflow: "<string>"`.
    TextOverflowString,
    /// `scroll-behavior: smooth` (and `scrollIntoView` options).
    SmoothScroll,
    /// The `scrollsnapchange` event.
    ScrollSnapEvents,
    /// The `scrollend` event.
    ScrollEnd,
    /// State-preserving `ParentNode.moveBefore()`.
    MoveBefore,
    /// The popover API (`HTMLElement.showPopover`).
    Popover,
    /// `popover="hint"`.
    PopoverHint,
    /// `HTMLDialogElement.closedBy` (`closedby="any"` light dismiss).
    DialogClosedBy,
    /// `CloseWatcher`.
    CloseWatcher,
    /// `navigator.virtualKeyboard` (VirtualKeyboard API).
    VirtualKeyboard,
    /// `navigator.vibrate`.
    Vibrate,
    /// `<input type=checkbox switch>` (`HTMLInputElement.switch`).
    InputSwitch,
    /// A touch screen (`navigator.maxTouchPoints > 0`).
    Touch,
    /// `-webkit-touch-callout` (iOS WebKit only). Those browsers zoom the page to a focused field
    /// whose text is under 16px unless the viewport sets `maximum-scale=1`, which there does not
    /// block pinch zoom.
    TouchCallout,
    /// Scroll-driven animations (`animation-timeline: scroll()`).
    ScrollTimeline,
}

/// Global object a [`WebCapProbe::Has`] probe looks a property up on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProbeTarget {
    /// `window`.
    Window,
    /// `navigator`.
    Navigator,
    /// `Element.prototype`.
    Element,
    /// `HTMLElement.prototype`.
    HtmlElement,
    /// `HTMLDialogElement.prototype`.
    HtmlDialogElement,
    /// `HTMLInputElement.prototype`.
    HtmlInputElement,
}

/// How a [`WebCap`] is detected.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WebCapProbe {
    /// `CSS.supports(<condition>)`; the condition is also the stylesheet's `@supports` guard.
    Css(&'static str),
    /// `<property> in <target>`.
    Has(ProbeTarget, &'static str),
    /// Assigning `popover = "hint"` to a detached element reads back `"hint"`.
    PopoverHint,
    /// `navigator.maxTouchPoints > 0`.
    TouchPoints,
}

impl WebCap {
    /// Every capability, in bit order.
    pub const ALL: [Self; 24] = [
        Self::AnchorPositioning,
        Self::AnchoredContainerQueries,
        Self::CornerShape,
        Self::CornerShapeSquircle,
        Self::BorderShape,
        Self::BorderShapeRound,
        Self::BorderShapePath,
        Self::ClipPathShape,
        Self::ObjectViewBox,
        Self::TextOverflowString,
        Self::SmoothScroll,
        Self::ScrollSnapEvents,
        Self::ScrollEnd,
        Self::MoveBefore,
        Self::Popover,
        Self::PopoverHint,
        Self::DialogClosedBy,
        Self::CloseWatcher,
        Self::VirtualKeyboard,
        Self::Vibrate,
        Self::InputSwitch,
        Self::Touch,
        Self::TouchCallout,
        Self::ScrollTimeline,
    ];

    /// The single probe definition of `self`.
    pub const fn probe(self) -> WebCapProbe {
        use ProbeTarget as T;
        use WebCapProbe::{Css, Has};
        match self {
            Self::AnchorPositioning => Css("(anchor-name:--a) and (position-area:bottom center) and (anchor-scope:all)"),
            Self::AnchoredContainerQueries => Css("(container-type:anchored)"),
            Self::CornerShape => Css("(corner-shape:scoop)"),
            Self::CornerShapeSquircle => Css("(corner-shape:squircle)"),
            Self::BorderShape => Css("(border-shape:polygon(0 0))"),
            Self::BorderShapeRound => Css("(border-shape:polygon(round 1px, 0 0, 100% 0, 0 100%))"),
            Self::BorderShapePath => Css("(border-shape:shape(from 0px 0px, line to 1px 1px, close))"),
            Self::ClipPathShape => Css("(clip-path:shape(from 0px 0px, line to 1px 1px, close))"),
            Self::ObjectViewBox => Css("(object-view-box:inset(0))"),
            Self::TextOverflowString => Css("(text-overflow:\"x\")"),
            Self::SmoothScroll => Css("(scroll-behavior:smooth)"),
            Self::ScrollSnapEvents => Has(T::Window, "onscrollsnapchange"),
            Self::ScrollEnd => Has(T::Window, "onscrollend"),
            Self::MoveBefore => Has(T::Element, "moveBefore"),
            Self::Popover => Has(T::HtmlElement, "showPopover"),
            Self::PopoverHint => WebCapProbe::PopoverHint,
            Self::DialogClosedBy => Has(T::HtmlDialogElement, "closedBy"),
            Self::CloseWatcher => Has(T::Window, "CloseWatcher"),
            Self::VirtualKeyboard => Has(T::Navigator, "virtualKeyboard"),
            Self::Vibrate => Has(T::Navigator, "vibrate"),
            Self::InputSwitch => Has(T::HtmlInputElement, "switch"),
            Self::Touch => WebCapProbe::TouchPoints,
            Self::TouchCallout => Css("(-webkit-touch-callout:none)"),
            Self::ScrollTimeline => Css("(animation-timeline:scroll())"),
        }
    }

    /// The `@supports` condition of a CSS-probed capability.
    pub const fn css_condition(self) -> Option<&'static str> {
        match self.probe() {
            WebCapProbe::Css(cond) => Some(cond),
            _ => None,
        }
    }

    /// Stable kebab-case name (`document.__nvHost.caps` entries).
    pub const fn name(self) -> &'static str {
        match self {
            Self::AnchorPositioning => "anchor-positioning",
            Self::AnchoredContainerQueries => "anchored-container-queries",
            Self::CornerShape => "corner-shape",
            Self::CornerShapeSquircle => "corner-shape-squircle",
            Self::BorderShape => "border-shape",
            Self::BorderShapeRound => "border-shape-round",
            Self::BorderShapePath => "border-shape-path",
            Self::ClipPathShape => "clip-path-shape",
            Self::ObjectViewBox => "object-view-box",
            Self::TextOverflowString => "text-overflow-string",
            Self::SmoothScroll => "smooth-scroll",
            Self::ScrollSnapEvents => "scroll-snap-events",
            Self::ScrollEnd => "scroll-end",
            Self::MoveBefore => "move-before",
            Self::Popover => "popover",
            Self::PopoverHint => "popover-hint",
            Self::DialogClosedBy => "dialog-closed-by",
            Self::CloseWatcher => "close-watcher",
            Self::VirtualKeyboard => "virtual-keyboard",
            Self::Vibrate => "vibrate",
            Self::InputSwitch => "input-switch",
            Self::Touch => "touch",
            Self::TouchCallout => "touch-callout",
            Self::ScrollTimeline => "scroll-timeline",
        }
    }

    /// The capability named `name` ([`Self::name`]).
    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|c| c.name() == name)
    }

    #[inline]
    const fn bit(self) -> u32 {
        1 << self as u8
    }
}

const _: () = assert!(WebCap::ALL.len() <= u32::BITS as usize);
const _: () = {
    let mut i = 0;
    while i < WebCap::ALL.len() {
        assert!(WebCap::ALL[i] as usize == i, "WebCap::ALL must list variants in bit order");
        i += 1;
    }
};

/// A set of [`WebCap`]s supported by the running browser.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Hash)]
pub struct WebCaps(u32);

impl WebCaps {
    /// No capability (server rendering, or nothing detected).
    pub const NONE: Self = Self(0);

    /// `self` plus `cap`.
    #[inline]
    #[must_use]
    pub const fn with(self, cap: WebCap) -> Self {
        Self(self.0 | cap.bit())
    }

    /// Whether `cap` is supported.
    #[inline]
    pub const fn has(self, cap: WebCap) -> bool {
        self.0 & cap.bit() != 0
    }

    /// The raw bitset (bit `n` = `WebCap::ALL[n]`).
    #[inline]
    pub const fn bits(self) -> u32 {
        self.0
    }

    /// The supported capabilities, in bit order.
    pub fn iter(self) -> impl Iterator<Item = WebCap> {
        WebCap::ALL.into_iter().filter(move |&c| self.has(c))
    }

    /// Runs every [`WebCap::probe`] through `probe` once.
    pub fn detect_with(mut probe: impl FnMut(WebCapProbe) -> bool) -> Self {
        WebCap::ALL
            .into_iter()
            .fold(Self::NONE, |caps, cap| if probe(cap.probe()) { caps.with(cap) } else { caps })
    }

    /// Caps listed by name; unknown names (another module's newer capability) are skipped.
    pub fn from_names<'a>(names: impl IntoIterator<Item = &'a str>) -> Self {
        names
            .into_iter()
            .filter_map(WebCap::from_name)
            .fold(Self::NONE, Self::with)
    }
}

#[cfg(target_arch = "wasm32")]
mod live {
    use std::cell::Cell;

    use wasm_bindgen::prelude::*;

    use crate::document_host::{clear_shared_caps, publish_caps, shared_caps};

    use super::{ProbeTarget, WebCapProbe, WebCaps};

    #[wasm_bindgen(inline_js = "
export function nv_css_supports(cond) {
  return typeof CSS !== 'undefined' && typeof CSS.supports === 'function' && CSS.supports(cond);
}
export function nv_has_prop(target, prop) {
  const objects = [
    globalThis,
    globalThis.navigator,
    globalThis.Element?.prototype,
    globalThis.HTMLElement?.prototype,
    globalThis.HTMLDialogElement?.prototype,
    globalThis.HTMLInputElement?.prototype,
  ];
  const o = objects[target];
  return o != null && prop in o;
}
export function nv_popover_hint() {
  try {
    const el = document.createElement('div');
    el.popover = 'hint';
    return el.popover === 'hint';
  } catch (_) {
    return false;
  }
}
export function nv_touch_points() {
  return (globalThis.navigator?.maxTouchPoints ?? 0) > 0;
}
")]
    extern "C" {
        fn nv_css_supports(cond: &str) -> bool;
        fn nv_has_prop(target: u8, prop: &str) -> bool;
        fn nv_popover_hint() -> bool;
        fn nv_touch_points() -> bool;
    }

    const _: () = {
        // `nv_has_prop`'s object table is indexed by `ProbeTarget as u8`.
        assert!(ProbeTarget::Window as u8 == 0);
        assert!(ProbeTarget::HtmlInputElement as u8 == 5);
    };

    fn run_probe(probe: WebCapProbe) -> bool {
        match probe {
            WebCapProbe::Css(cond) => nv_css_supports(cond),
            WebCapProbe::Has(target, prop) => nv_has_prop(target as u8, prop),
            WebCapProbe::PopoverHint => nv_popover_hint(),
            WebCapProbe::TouchPoints => nv_touch_points(),
        }
    }

    thread_local! {
        static CACHE: Cell<Option<WebCaps>> = const { Cell::new(None) };
    }

    /// The running browser's [`WebCaps`]: probed on first use (or adopted from another module's
    /// `document.__nvHost.caps`), then cached.
    pub fn web_caps() -> WebCaps {
        if let Some(caps) = CACHE.with(Cell::get) {
            return caps;
        }
        let doc = web_sys::window().and_then(|w| w.document());
        let shared = doc.as_ref().and_then(shared_caps).map(|names| {
            WebCaps::from_names(names.iter().map(String::as_str))
        });
        let caps = shared.unwrap_or_else(|| {
            let caps = WebCaps::detect_with(run_probe);
            if let Some(doc) = doc.as_ref() {
                publish_caps(doc, caps.iter().map(super::WebCap::name));
            }
            caps
        });
        CACHE.with(|c| c.set(Some(caps)));
        caps
    }

    /// Clears the cached [`WebCaps`] (thread-local cell and `document.__nvHost.caps`) so the next
    /// [`web_caps`] call re-probes the live browser environment. Intended for browser probes that
    /// temporarily mutate DOM prototypes to emulate older browsers.
    pub fn reset_web_caps_cache() {
        CACHE.with(|c| c.set(None));
        if let Some(doc) = web_sys::window().and_then(|w| w.document()) {
            clear_shared_caps(&doc);
        }
    }
}

#[cfg(target_arch = "wasm32")]
pub use live::{reset_web_caps_cache, web_caps};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bits_follow_all_order_and_names_roundtrip_uniquely() {
        let mut seen = std::collections::HashSet::new();
        for (i, cap) in WebCap::ALL.into_iter().enumerate() {
            assert_eq!(cap.bit(), 1 << i);
            assert_eq!(WebCap::from_name(cap.name()), Some(cap));
            assert!(seen.insert(cap.name()), "duplicate name {}", cap.name());
            assert!(!cap.name().is_empty() && cap.name().bytes().all(|b| b.is_ascii_lowercase() || b == b'-'));
        }
        assert_eq!(WebCap::from_name("no-such-cap"), None);
        assert_eq!(WebCap::from_name(""), None);
    }

    #[test]
    fn detect_with_runs_each_probe_once_and_sets_only_passing_bits() {
        let mut calls = Vec::new();
        let caps = WebCaps::detect_with(|p| {
            calls.push(p);
            matches!(p, WebCapProbe::Css(c) if c.contains("corner-shape")) || p == WebCapProbe::TouchPoints
        });
        assert_eq!(calls.len(), WebCap::ALL.len());
        assert!(caps.has(WebCap::CornerShape));
        assert!(caps.has(WebCap::CornerShapeSquircle));
        assert!(caps.has(WebCap::Touch));
        assert!(!caps.has(WebCap::BorderShape));
        assert!(!caps.has(WebCap::VirtualKeyboard));
        assert_eq!(caps.iter().collect::<Vec<_>>(), [WebCap::CornerShape, WebCap::CornerShapeSquircle, WebCap::Touch]);

        assert_eq!(WebCaps::detect_with(|_| false), WebCaps::NONE);
        let all = WebCaps::detect_with(|_| true);
        assert_eq!(all.iter().count(), WebCap::ALL.len());
        assert_eq!(all.bits().count_ones() as usize, WebCap::ALL.len());
    }

    #[test]
    fn from_names_skips_unknown_and_duplicate_names() {
        let caps = WebCaps::from_names(["popover", "future-cap", "popover", "close-watcher", ""]);
        assert_eq!(caps, WebCaps::NONE.with(WebCap::Popover).with(WebCap::CloseWatcher));
        let roundtrip = WebCaps::from_names(caps.iter().map(WebCap::name));
        assert_eq!(roundtrip, caps);
        assert_eq!(WebCaps::from_names([]), WebCaps::NONE);
    }

    #[test]
    fn css_conditions_are_parenthesized_supports_conditions() {
        for cap in WebCap::ALL {
            match cap.probe() {
                WebCapProbe::Css(cond) => {
                    assert_eq!(cap.css_condition(), Some(cond));
                    assert!(cond.starts_with('(') && cond.ends_with(')'), "{cond}");
                    assert_eq!(cond.matches('(').count(), cond.matches(')').count(), "{cond}");
                }
                _ => assert_eq!(cap.css_condition(), None),
            }
        }
    }
}
