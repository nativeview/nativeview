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
    /// Self or an ancestor has `aria-disabled="true"`.
    pub aria_disabled: bool,
    /// Self or an ancestor has `[inert]` / `[hidden]`.
    pub inert_or_hidden: bool,
}

impl FocusableFacts<'_> {
    /// Whether D-Pad navigation may land on the element (layout and `visibility` are checked
    /// separately, only for candidates that pass).
    pub fn is_focusable(&self) -> bool {
        if self.disabled || self.aria_disabled || self.inert_or_hidden {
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

/// `tabindex` as the HTML integer parser reads it (`" -1 "` is `-1`; garbage is absent).
pub fn parse_tabindex(tabindex: Option<&str>) -> Option<i32> {
    tabindex.and_then(|t| t.trim().parse().ok())
}

/// `contenteditable` present with any value but `"false"`.
pub fn is_editable(contenteditable: Option<&str>) -> bool {
    contenteditable.is_some_and(|v| !v.trim().eq_ignore_ascii_case("false"))
}

/// Computed `visibility` that hides an element (it keeps its layout box).
pub fn is_hidden_visibility(visibility: &str) -> bool {
    matches!(visibility, "hidden" | "collapse")
}

/// Facts about a focus-trap candidate: an open `<dialog>` anywhere in the document, or a
/// `[data-nv-focus-trap]` container inside the surface.
#[derive(Debug, Clone, Copy, Default)]
pub struct TrapFacts<'a> {
    /// An open `<dialog>`.
    pub open_dialog: bool,
    /// `matches(":modal")`; `None` where the engine lacks `:modal` (Chromium < 105, i.e. most TVs).
    pub modal: Option<bool>,
    pub aria_modal: Option<&'a str>,
    pub focus_trap: Option<&'a str>,
    /// Self or an ancestor has `[inert]` / `[hidden]`.
    pub inert_or_hidden: bool,
    /// Has a non-empty layout box.
    pub rendered: bool,
}

impl TrapFacts<'_> {
    /// A rendered, non-inert explicit trap (`data-nv-focus-trap` other than `"false"`), or a
    /// modal dialog (`:modal`, else `aria-modal="true"`, which NV writes for modal dialogs).
    pub fn is_active(&self) -> bool {
        if self.inert_or_hidden || !self.rendered {
            return false;
        }
        if self
            .focus_trap
            .is_some_and(|v| !v.trim().eq_ignore_ascii_case("false"))
        {
            return true;
        }
        self.open_dialog && (self.modal == Some(true) || self.aria_modal == Some("true"))
    }
}

/// Facts about the element a Select would activate, resolved inside the active focus scope.
#[derive(Debug, Clone, Copy, Default)]
pub struct ActivationFacts<'a> {
    pub tag: &'a str,
    pub tabindex: Option<&'a str>,
    /// `disabled` / `:disabled`.
    pub disabled: bool,
    /// Self or an ancestor has `[inert]`.
    pub inert: bool,
}

impl ActivationFacts<'_> {
    /// Never synthesize clicks on disabled / inert elements, programmatic-only focus targets
    /// (`tabindex < 0`), or a `<dialog>` itself (a click at `0,0` reads as a backdrop click).
    pub fn is_activatable(&self) -> bool {
        !self.disabled
            && !self.inert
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

/// How a Select activates the focused element.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SelectActivation {
    /// The browser activates the focused native control (`Enter` on a focused link, button,
    /// summary, or submit/button input): return `Disposition::Consumed` so
    /// the browser fires its single native `click` without also dispatching a duplicate Dioxus
    /// `KeyDown("Enter")`.
    Native,
    /// Pass `Enter` all the way through (`Disposition::PassThrough`) so an expanded
    /// composite button (`<button aria-expanded="true">`, e.g. an open `DropdownMenu` trigger)
    /// receives `KeyDown("Enter")` to select its active item.
    PassThrough,
    /// Dispatch a synthetic `click()` (remote OK keys, gamepad A, non-native focusables, and
    /// elements that do not hold DOM focus) and return
    /// `Disposition::ConsumedPreventDefault`.
    SyntheticClick,
    /// Open a native `<select>` picker (`showPicker()`).
    ShowPicker,
}

impl SelectActivation {
    /// `tag_name` is the uppercase DOM tag; `input_type` the `<input type>` (else empty);
    /// `holds_dom_focus` whether the element is `document.activeElement` (only then does the
    /// browser's own Enter activation reach it); `aria_expanded` whether `aria-expanded="true"`.
    pub fn for_target(
        key: &str,
        tag_name: &str,
        input_type: &str,
        holds_dom_focus: bool,
        aria_expanded: bool,
    ) -> Self {
        let enter_activates = match tag_name {
            "SELECT" => return Self::ShowPicker,
            "A" | "BUTTON" | "SUMMARY" => true,
            "INPUT" => ["submit", "reset", "button", "image"]
                .iter()
                .any(|t| input_type.eq_ignore_ascii_case(t)),
            _ => false,
        };
        if key == "Enter" && enter_activates && holds_dom_focus {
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
