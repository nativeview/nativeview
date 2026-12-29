//! Pure DOM decision rules of the `wasm32` controller. The DOM glue only gathers facts
//! (attributes, `:disabled`, rects, computed style) and asks these, so every rule is natively
//! testable.

/// Facts about one `[data-nv-id]` element matched by the focusable selector.
#[derive(Debug, Clone, Copy, Default)]
pub struct FocusableFacts<'a> {
    /// Uppercase DOM tag.
    pub tag: &'a str,
    pub has_href: bool,
    /// `<input type>` (empty for other tags).
    pub input_type: &'a str,
    pub tabindex: Option<&'a str>,
    pub contenteditable: Option<&'a str>,
    /// Matches `:disabled` (own `disabled`, or inside `fieldset[disabled]`).
    pub disabled: bool,
    /// Self or an ancestor matches [`UNAVAILABLE_SELECTOR`].
    pub unavailable: bool,
}

/// `[inert]`, `[hidden]`, or `aria-disabled="true"` on the element or an ancestor: never
/// navigable or activatable. One `closest()` call per candidate.
pub const UNAVAILABLE_SELECTOR: &str = "[inert],[hidden],[aria-disabled=true]";

impl FocusableFacts<'_> {
    /// Whether D-Pad navigation may land on the element (layout and `visibility` are checked
    /// separately, only for candidates that pass: [`is_laid_out`]).
    pub fn is_focusable(&self) -> bool {
        if self.disabled || self.unavailable {
            return false;
        }
        match parse_tabindex(self.tabindex) {
            Some(index) => index >= 0,
            None => self.natively_focusable() || is_editable(self.contenteditable),
        }
    }

    fn natively_focusable(&self) -> bool {
        match self.tag {
            "A" => self.has_href,
            "BUTTON" | "SELECT" | "TEXTAREA" | "SUMMARY" => true,
            "INPUT" => !self.input_type.eq_ignore_ascii_case("hidden"),
            _ => false,
        }
    }
}

/// `tabindex` as the HTML "rules for parsing integers" read it: leading ASCII whitespace, an
/// optional sign, then the longest digit run (`" -1 "` is `-1`, `"0px"` is `0`); no digits or
/// an `i32` overflow is absent.
pub fn parse_tabindex(tabindex: Option<&str>) -> Option<i32> {
    let t = tabindex?.trim_start_matches(['\t', '\n', '\x0C', '\r', ' ']);
    let sign = usize::from(t.starts_with(['-', '+']));
    let digits = t[sign..].bytes().take_while(u8::is_ascii_digit).count();
    if digits == 0 {
        return None;
    }
    t[..sign + digits].parse().ok()
}

/// `contenteditable` present with any value but `"false"`.
pub fn is_editable(contenteditable: Option<&str>) -> bool {
    contenteditable.is_some_and(|v| !v.trim().eq_ignore_ascii_case("false"))
}

/// Computed `visibility` that hides an element (it keeps its layout box).
pub fn is_hidden_visibility(visibility: &str) -> bool {
    matches!(visibility, "hidden" | "collapse")
}

/// A non-empty layout box (`display: none` / collapsed boxes are 0x0) that is not hidden by
/// computed `visibility`: the layout half of focusability, activation, and trap activity.
/// `visibility_hidden` (a computed-style read) runs only for elements with a box.
pub fn is_laid_out(width: f32, height: f32, visibility_hidden: impl FnOnce() -> bool) -> bool {
    width > 0.0 && height > 0.0 && !visibility_hidden()
}

/// Facts about a focus-trap candidate: an open `<dialog>`, an ARIA modal (`[aria-modal=true]`,
/// e.g. a `role="dialog"` bottom sheet), or a `[data-nv-focus-trap]` container.
#[derive(Debug, Clone, Copy, Default)]
pub struct TrapFacts<'a> {
    /// An open `<dialog>`.
    pub open_dialog: bool,
    /// `matches(":modal")`; `None` where the engine lacks `:modal` (Chromium < 105, i.e. most TVs).
    pub modal: Option<bool>,
    pub role: Option<&'a str>,
    pub aria_modal: Option<&'a str>,
    pub focus_trap: Option<&'a str>,
    /// Self or an ancestor has `[inert]` / `[hidden]`.
    pub inert_or_hidden: bool,
    /// [`is_laid_out`].
    pub laid_out: bool,
    /// Contains `document.activeElement`.
    pub contains_focus: bool,
}

impl TrapFacts<'_> {
    /// A laid-out, non-inert explicit trap (`data-nv-focus-trap` other than `"false"`), a modal
    /// dialog (`:modal`, else `aria-modal="true"`, which NV writes for modal dialogs), or an ARIA
    /// modal `role="dialog"` / `"alertdialog"` with `aria-modal="true"`.
    pub fn is_active(&self) -> bool {
        if self.inert_or_hidden || !self.laid_out {
            return false;
        }
        if self
            .focus_trap
            .is_some_and(|v| !v.trim().eq_ignore_ascii_case("false"))
        {
            return true;
        }
        let aria_modal = self.aria_modal == Some("true");
        if self.open_dialog {
            return self.modal == Some(true) || aria_modal;
        }
        aria_modal && matches!(self.role.map(str::trim), Some("dialog" | "alertdialog"))
    }

    /// Stacking preference among active traps (higher wins; ties go to the later one in
    /// document order, i.e. the innermost or last-opened): the trap holding focus, then a
    /// top-layer `:modal` dialog, then the rest.
    pub fn rank(&self) -> u8 {
        if self.contains_focus {
            2
        } else {
            u8::from(self.modal == Some(true))
        }
    }
}

/// Facts about the element a Select would activate, resolved inside the active focus scope.
/// Mirrors [`FocusableFacts`]: Select never reaches what navigation could not.
#[derive(Debug, Clone, Copy, Default)]
pub struct ActivationFacts<'a> {
    pub tag: &'a str,
    pub tabindex: Option<&'a str>,
    /// `disabled` / `:disabled`.
    pub disabled: bool,
    /// Self or an ancestor matches [`UNAVAILABLE_SELECTOR`].
    pub unavailable: bool,
    /// [`is_laid_out`].
    pub laid_out: bool,
}

impl ActivationFacts<'_> {
    /// Never synthesize clicks on disabled / inert / hidden / `aria-disabled` or unrendered
    /// elements, programmatic-only focus targets (`tabindex < 0`), or a `<dialog>` itself (a
    /// click at `0,0` reads as a backdrop click).
    pub fn is_activatable(&self) -> bool {
        !self.disabled
            && !self.unavailable
            && self.laid_out
            && !self.tag.eq_ignore_ascii_case("DIALOG")
            && parse_tabindex(self.tabindex).is_none_or(|i| i >= 0)
    }
}

/// Gamepad repeater slots tracked per pad index (`Gamepad.index`).
pub const MAX_GAMEPADS: usize = 64;

/// Repeater slots `0..len` whose pad was absent this frame (`present` has bit `i` for pad `i`):
/// they must forget held buttons, or a reconnecting pad fires an instant repeat.
pub fn absent_pad_slots(present: u64, len: usize) -> impl Iterator<Item = usize> {
    (0..len.min(MAX_GAMEPADS)).filter(move |&slot| present & (1u64 << slot) == 0)
}

/// Re-exported from `nativeview-backend-web` so keyboard and gamepad text-input classification share a
/// single source of truth.
pub use nativeview_backend_web::is_text_like_input_type;

/// Outcome of checking open top-layer overlays (`[popover]:popover-open`, `<dialog open>`) on
/// `RemoteAction::Back` before handing Back to the application's action handler.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BackOverlayOutcome {
    /// No open overlay claims Back: route Back to the application handler.
    NoOverlay,
    /// A non-Escape TV remote Back / gamepad B synthetically dismissed the topmost overlay.
    Dismissed,
    /// Keyboard `Escape` hit a dismissible overlay: let the browser's native CloseWatcher dismiss
    /// it (`PassThrough`) without running the application's Back handler.
    DeferNativeEscape,
    /// A non-dismissible modal `<dialog closedby="none">` is open: block Back from reaching
    /// background routes (`ConsumedPreventDefault` for TV/gamepad Back, `PassThrough` for
    /// `Escape`).
    BlockedByModal,
}

/// Whether an unhandled `Back` action should synthetically dismiss the topmost open overlay
/// (`<dialog>` / `[popover]`). Native keyboard `Escape` is left to the browser's built-in
/// CloseWatcher (`PassThrough`), whereas TV remote Back keys (`10009` / `461` / `GoBack`) and
/// gamepad `B` (`key == ""`) have no browser-native dialog dismissal.
#[inline]
pub fn should_synthetically_dismiss_back(key: &str) -> bool {
    key != "Escape"
}

/// Returns `true` when Back may light-dismiss an open `[popover]` element. Excludes
/// `popover="manual"` (and inert/hidden or unknown modes); accepts `""` (`popover`), `"auto"`,
/// and `"hint"`.
#[inline]
pub fn can_dismiss_popover(popover_attr: Option<&str>, inert_or_hidden: bool) -> bool {
    if inert_or_hidden {
        return false;
    }
    let Some(mode) = popover_attr.map(str::trim) else {
        return false;
    };
    mode.is_empty() || mode.eq_ignore_ascii_case("auto") || mode.eq_ignore_ascii_case("hint")
}

/// Facts about an open `<dialog>` candidate for Back dismissal.
#[derive(Debug, Clone, Copy, Default)]
pub struct BackDialogDismissFacts<'a> {
    pub open: bool,
    /// `true` for a modal `<dialog>` (`:modal` / `aria-modal="true"`), `false` for non-modal.
    pub modal: bool,
    pub closed_by: Option<&'a str>,
    pub inert_or_hidden: bool,
    pub rendered: bool,
}

impl BackDialogDismissFacts<'_> {
    /// Returns `true` when Back (`Escape`, TV remote Back, or gamepad B) may dismiss this dialog
    /// per the HTML `closedby` model:
    /// - Modal `<dialog>` defaults to `closerequest` (dismissible unless `closedby="none"`).
    /// - Non-modal `<dialog>` defaults to `none` (dismissible only when `closedby` is `"any"` or
    ///   `"closerequest"`).
    #[inline]
    pub fn can_dismiss(&self) -> bool {
        if !self.open || self.inert_or_hidden || !self.rendered {
            return false;
        }
        let closed_by = self.closed_by.map(str::trim);
        if self.modal {
            !closed_by.is_some_and(|v| v.eq_ignore_ascii_case("none"))
        } else {
            closed_by.is_some_and(|v| {
                v.eq_ignore_ascii_case("any") || v.eq_ignore_ascii_case("closerequest")
            })
        }
    }
}

/// Facts about an open plain `Overlay` element (`[data-nv-overlay="open"]`) or plain ARIA modal
/// (`[role="dialog"|"alertdialog"][aria-modal="true"]`) — neither `<dialog>` nor native
/// `HtmlSemantics` `[popover]` — for Back dismissal.
#[derive(Debug, Clone, Copy, Default)]
pub struct BackPlainOverlayFacts<'a> {
    /// `data-nv-overlay` attribute value (`"open"` / `"closed"` / absent).
    pub overlay_state: Option<&'a str>,
    /// `data-nv-overlay-close` (or `closedby`) attribute value (`"closerequest"`, `"any"`, `"none"`, or absent).
    pub close_policy: Option<&'a str>,
    /// `true` when the plain overlay is modal (`aria-modal="true"` or active focus trap).
    pub modal: bool,
    /// `true` when the element is a plain ARIA modal dialog (`role="dialog"|"alertdialog"` with
    /// `aria-modal="true"`) without an explicit `data-nv-overlay="open"` attribute.
    pub aria_modal_dialog: bool,
    /// `true` when the element carries a native `HtmlSemantics` `popover="manual"` (not promoted
    /// from a plain `Overlay` via `data-nv-plain-popover`), such as a toast viewport.
    pub native_manual_popover: bool,
    /// Self or an ancestor has `[inert]` / `[hidden]`.
    pub inert_or_hidden: bool,
    /// Element has a non-empty layout box (`width > 0 || height > 0`).
    pub rendered: bool,
}

impl BackPlainOverlayFacts<'_> {
    /// Returns `true` when this plain overlay (or ARIA modal dialog) is open, rendered, and not
    /// inert/hidden.
    #[inline]
    pub fn is_open_active(&self) -> bool {
        let state_open = match self.overlay_state.map(str::trim) {
            Some(v) => v.eq_ignore_ascii_case("open"),
            None => self.aria_modal_dialog,
        };
        state_open && !self.inert_or_hidden && self.rendered && !self.native_manual_popover
    }

    /// Returns `true` when Back (`Escape`, TV remote Back, or gamepad B) may dismiss this plain
    /// overlay: requires an explicit `data-nv-overlay-close` (or `closedby`) of `"closerequest"`
    /// or `"any"`. Absent close policy (`None`) means passive / `MANUAL` / `Toast` and never
    /// swallows Back (matching non-modal `<dialog>` defaulting to `none`).
    #[inline]
    pub fn can_dismiss(&self) -> bool {
        if !self.is_open_active() {
            return false;
        }
        self.close_policy.map(str::trim).is_some_and(|v| {
            v.eq_ignore_ascii_case("closerequest") || v.eq_ignore_ascii_case("any")
        })
    }

    /// Returns `true` when this plain overlay is a non-dismissible modal that blocks Back from
    /// reaching background routes or lower overlays.
    #[inline]
    pub fn blocks_back(&self) -> bool {
        self.is_open_active() && (self.modal || self.aria_modal_dialog) && !self.can_dismiss()
    }
}

/// CSS selector for non-dialog open overlays (plain `[data-nv-overlay=open]`, ARIA modals
/// `[role=dialog|alertdialog][aria-modal=true]`, and `[popover]:popover-open` when supported),
/// gating `:popover-open` on [`WebCap::Popover`] so Chromium < 114 Smart TV engines never throw
/// `SyntaxError` from `querySelectorAll`.
#[inline]
pub const fn non_dialog_overlay_selector(supports_popover: bool) -> &'static str {
    if supports_popover {
        "[popover]:popover-open,[data-nv-overlay=open],[role=dialog][aria-modal=true],[role=alertdialog][aria-modal=true]"
    } else {
        "[data-nv-overlay=open],[role=dialog][aria-modal=true],[role=alertdialog][aria-modal=true]"
    }
}

/// Unified CSS selector querying `<dialog open>` together with all non-dialog overlays in one
/// pass so every candidate receives its true unified DOM document-order index (`dom_index`).
#[inline]
pub const fn back_overlay_selector(supports_popover: bool) -> &'static str {
    if supports_popover {
        "dialog[open],[popover]:popover-open,[data-nv-overlay=open],[role=dialog][aria-modal=true],[role=alertdialog][aria-modal=true]"
    } else {
        "dialog[open],[data-nv-overlay=open],[role=dialog][aria-modal=true],[role=alertdialog][aria-modal=true]"
    }
}

/// Returns `true` when keyboard `Escape` on a plain/ARIA overlay should defer (`DeferNativeEscape`)
/// to `nativeview-web-html-web`'s CloseWatcher/Escape runtime rather than dispatching
/// `nvcloserequest` directly from `tv-web`. Standalone ARIA modals / unmanaged plain overlays
/// carry neither `data-nv-overlay-order` nor `data-nv-plain-popover` and must receive
/// `nvcloserequest` directly so `Escape` is never silently dropped.
#[inline]
pub const fn should_defer_plain_escape_to_web_html(
    has_overlay_order: bool,
    has_plain_popover: bool,
) -> bool {
    has_overlay_order || has_plain_popover
}

/// Parses monotonic `data-nv-overlay-order` attribute values stamped by `nativeview-web-html-web`.
#[inline]
pub fn parse_overlay_order(attr: Option<&str>) -> Option<u64> {
    attr?.trim().parse::<u64>().ok().filter(|&v| v > 0)
}

/// Stacking priority key for one open Back-overlay candidate across dialogs, popovers, and plain
/// overlays: explicit top-layer show order (`data-nv-overlay-order`) wins when present; otherwise
/// falls back to `fallback_tier` (`3` = nested inside modal dialog, `2` = modal dialog,
/// `1` = popover/plain overlay, `0` = non-modal dialog) and document order (`dom_index`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct BackOverlayRank {
    /// `Some(order)` when stamped by the top-layer runtime (`0` when unstamped).
    pub order: u64,
    /// Fallback tier used when `order == 0`.
    pub fallback_tier: u8,
    /// Document order tie-breaker (later wins).
    pub dom_index: usize,
}

impl BackOverlayRank {
    /// Builds a rank key for a candidate with optional `order`, `fallback_tier`, and `dom_index`.
    #[inline]
    pub const fn new(order: Option<u64>, fallback_tier: u8, dom_index: usize) -> Self {
        Self {
            order: match order {
                Some(v) => v,
                None => 0,
            },
            fallback_tier,
            dom_index,
        }
    }
}

/// Picks the index of the highest-ranked Back-overlay candidate (`None` when `ranks` is empty).
#[inline]
pub fn pick_topmost_back_overlay(ranks: &[BackOverlayRank]) -> Option<usize> {
    ranks
        .iter()
        .enumerate()
        .max_by_key(|&(_, rank)| rank)
        .map(|(idx, _)| idx)
}

/// Where DOM focus is, relative to a Select's target element.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DomFocus {
    /// The target is `document.activeElement`.
    Target,
    /// Another element holds focus (e.g. a non-NV child of the target).
    Elsewhere,
    /// Nothing does (`<body>`, e.g. after Back blurred a text field): the target is only the
    /// controller's memory of the last focused node.
    Nothing,
}

/// How a Select activates the focused element.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SelectActivation {
    /// The browser activates the focused native control (`Enter` on a focused link, button,
    /// summary, or submit/button input): return `Disposition::Consumed` so
    /// the browser fires its single native `click` without also dispatching a duplicate
    /// `KeyDown("Enter")`.
    Native,
    /// Pass `Enter` all the way through (`Disposition::PassThrough`) so an expanded
    /// composite button (`<button aria-expanded="true">`, e.g. an open `DropdownMenu` trigger)
    /// receives `KeyDown("Enter")` to select its active item.
    PassThrough,
    /// Dispatch a synthetic `click()` (remote OK keys, gamepad A, non-native focusables, and
    /// elements whose focused child is not an NV node) and return
    /// `Disposition::ConsumedPreventDefault`.
    SyntheticClick,
    /// Open a native `<select>` picker (`showPicker()`).
    ShowPicker,
    /// Nothing visibly holds focus ([`DomFocus::Nothing`]): re-focus the remembered element
    /// instead of activating something the user cannot see as focused.
    Refocus,
}

impl SelectActivation {
    /// `tag_name` is the uppercase DOM tag; `input_type` the `<input type>` (else empty); only a
    /// [`DomFocus::Target`] receives the browser's own Enter activation; `aria_expanded` whether
    /// `aria-expanded="true"`.
    pub fn for_target(
        key: &str,
        tag_name: &str,
        input_type: &str,
        focus: DomFocus,
        aria_expanded: bool,
    ) -> Self {
        if focus == DomFocus::Nothing {
            return Self::Refocus;
        }
        let enter_activates = match tag_name {
            "SELECT" => return Self::ShowPicker,
            "A" | "BUTTON" | "SUMMARY" => true,
            "INPUT" => ["submit", "reset", "button", "image"]
                .iter()
                .any(|t| input_type.eq_ignore_ascii_case(t)),
            _ => false,
        };
        if key == "Enter" && enter_activates && focus == DomFocus::Target {
            if aria_expanded && tag_name == "BUTTON" {
                Self::PassThrough
            } else {
                Self::Native
            }
        } else {
            Self::SyntheticClick
        }
    }
}
