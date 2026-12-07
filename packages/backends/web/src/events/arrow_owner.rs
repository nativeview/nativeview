//! Arrow-key ownership: which arrow axes the widgets around a focused element consume themselves
//! (WAI-ARIA keyboard models), so spatial navigation (TV D-Pad) must let them through and widget
//! key rules may `preventDefault()` them. Pure and natively testable; the `wasm32` keydown
//! listener only gathers [`ArrowOwnerFacts`].
//!
//! Ownership is conditional: a widget owns an axis only while it needs it to move *inside*
//! itself. A collapsed drop-down `<select>` / `combobox` and a `spinbutton` own nothing (Select /
//! Enter opens a picker), so a single-column form never dead-ends the D-Pad.

use std::ops::{BitOr, BitOrAssign};

/// Arrow-key axes a focused composite widget consumes itself.
#[repr(transparent)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct ArrowAxes(u8);

impl ArrowAxes {
    pub const NONE: Self = Self(0);
    /// Left / Right.
    pub const HORIZONTAL: Self = Self(1);
    /// Up / Down.
    pub const VERTICAL: Self = Self(2);
    pub const BOTH: Self = Self(3);

    #[inline]
    pub const fn owns_horizontal(self) -> bool {
        self.0 & Self::HORIZONTAL.0 != 0
    }

    #[inline]
    pub const fn owns_vertical(self) -> bool {
        self.0 & Self::VERTICAL.0 != 0
    }

    #[inline]
    pub const fn without(self, other: Self) -> Self {
        Self(self.0 & !other.0)
    }

    /// The axis `aria-orientation` names, else `default`.
    fn oriented(orientation: Option<&str>, default: Self) -> Self {
        match orientation.map(str::trim) {
            Some("horizontal") => Self::HORIZONTAL,
            Some("vertical") => Self::VERTICAL,
            _ => default,
        }
    }

    /// Axes one element matched by [`ARROW_OWNER_SELECTOR`] owns for TV navigation (ignoring its
    /// `data-nv-spatial-nav`, see [`ArrowOwner::of`] and [`ArrowOwnership::of_ancestors`]). An
    /// explicit `role` wins over the tag:
    /// - `slider`, `tablist`, `menubar`, `toolbar`: horizontal; `listbox`, `menu`: vertical;
    ///   `radiogroup`, `radio`: both. `aria-orientation` overrides their axis.
    /// - `separator` (a focusable splitter): the axis *across* its orientation (default
    ///   `horizontal`, so Up / Down move it).
    /// - `grid`, `treegrid`, `tree`: both (orientation ignored).
    /// - `combobox`: vertical only while `aria-expanded="true"` (its popup is open).
    /// - `spinbutton`: none. A TV remote has no other way out of a value field.
    /// - Native `<select>`: vertical only as an in-page list box (`multiple` / `size > 1`);
    ///   a drop-down owns none. `<input type=range>`: horizontal; `<input type=radio>`: both
    ///   (`aria-orientation` overrides both).
    pub fn of_widget(widget: &ArrowOwnerFacts<'_>) -> Self {
        match Self::classify_element(widget) {
            ElementArrowOwner::Widget(axes) | ElementArrowOwner::NativeControl(axes) => axes,
            ElementArrowOwner::None => Self::NONE,
        }
    }

    fn classify_element(widget: &ArrowOwnerFacts<'_>) -> ElementArrowOwner {
        let orientation = widget.orientation;
        match widget.role.map(str::trim).unwrap_or_default() {
            "slider" | "tablist" | "menubar" | "toolbar" => {
                return ElementArrowOwner::Widget(Self::oriented(orientation, Self::HORIZONTAL));
            }
            "listbox" | "menu" => {
                return ElementArrowOwner::Widget(Self::oriented(orientation, Self::VERTICAL));
            }
            "radiogroup" | "radio" => {
                return ElementArrowOwner::Widget(Self::oriented(orientation, Self::BOTH));
            }
            "separator" => {
                let axes = match orientation.map(str::trim) {
                    Some("vertical") => Self::HORIZONTAL,
                    _ => Self::VERTICAL,
                };
                return ElementArrowOwner::Widget(axes);
            }
            "grid" | "treegrid" | "tree" => return ElementArrowOwner::Widget(Self::BOTH),
            "combobox" if widget.expanded.map(str::trim) == Some("true") => {
                return ElementArrowOwner::Widget(Self::VERTICAL);
            }
            "combobox" | "spinbutton" => return ElementArrowOwner::None,
            _ => {}
        }
        if widget.tag.eq_ignore_ascii_case("SELECT") {
            return if widget.list_box {
                ElementArrowOwner::NativeControl(Self::VERTICAL)
            } else {
                ElementArrowOwner::None
            };
        }
        if widget.tag.eq_ignore_ascii_case("INPUT") {
            if widget.input_type.eq_ignore_ascii_case("range") {
                return ElementArrowOwner::NativeControl(Self::oriented(
                    orientation,
                    Self::HORIZONTAL,
                ));
            }
            if widget.input_type.eq_ignore_ascii_case("radio") {
                return ElementArrowOwner::NativeControl(Self::oriented(orientation, Self::BOTH));
            }
        }
        ElementArrowOwner::None
    }

    /// Union of every TV-owned axis from the focused element up to the nearest
    /// `data-nv-spatial-nav` boundary (`owners` in ancestor order, as repeated
    /// `closest(ARROW_OWNER_SELECTOR)` yields them). Shorthand for
    /// [`ArrowOwnership::of_ancestors`]`(owners).tv`.
    pub fn of_ancestors(owners: impl IntoIterator<Item = ArrowOwner>) -> Self {
        ArrowOwnership::of_ancestors(owners).tv
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ElementArrowOwner {
    None,
    Widget(ArrowAxes),
    NativeControl(ArrowAxes),
}

/// Single-sourced arrow-key ownership computed in one ancestor walk, separating:
/// - [`Self::widget`]: custom ARIA widget axes that [`crate::key_events::should_prevent_default_widget_key`]
///   may `preventDefault()` to stop unwanted page scrolling when an app attaches a `keydown` listener.
/// - [`Self::tv`]: every axis TV spatial navigation must leave to the focused control (`widget`,
///   plus native HTML controls `<input type=radio>`, `<input type=range>`, `<select multiple|size>1>`,
///   and `data-nv-spatial-nav="off"` subtrees) WITHOUT causing `should_prevent_default_widget_key` to
///   cancel native browser arrow behavior.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct ArrowOwnership {
    /// Custom ARIA widget axes eligible for `should_prevent_default_widget_key`.
    pub widget: ArrowAxes,
    /// All axes TV spatial navigation must pass through (`widget` | native controls | opt-out).
    pub tv: ArrowAxes,
}

impl ArrowOwnership {
    /// Single-pass ancestor union from the focused element up to the nearest `data-nv-spatial-nav`
    /// boundary. Native HTML controls (`NativeControl`) add their axes to `tv` only and shield
    /// those axes from enclosing ARIA containers (e.g. `<div role="radiogroup"><input type="radio">`)
    /// so browser-native radio / range / select arrows are never `preventDefault()`ed.
    pub fn of_ancestors(owners: impl IntoIterator<Item = ArrowOwner>) -> Self {
        let mut widget = ArrowAxes::NONE;
        let mut tv = ArrowAxes::NONE;
        let mut native_owned = ArrowAxes::NONE;
        for owner in owners {
            match owner {
                ArrowOwner::SpatialNavOff => {
                    tv = ArrowAxes::BOTH;
                    break;
                }
                ArrowOwner::SpatialNavOn => break,
                ArrowOwner::NativeControl(axes) => {
                    tv |= axes;
                    native_owned |= axes;
                }
                ArrowOwner::Widget(axes) => {
                    tv |= axes;
                    widget |= axes.without(native_owned);
                }
            }
            if tv == ArrowAxes::BOTH && (widget | native_owned) == ArrowAxes::BOTH {
                break;
            }
        }
        Self { widget, tv }
    }
}

impl BitOr for ArrowAxes {
    type Output = Self;

    #[inline]
    fn bitor(self, rhs: Self) -> Self {
        Self(self.0 | rhs.0)
    }
}

impl BitOrAssign for ArrowAxes {
    #[inline]
    fn bitor_assign(&mut self, rhs: Self) {
        self.0 |= rhs.0;
    }
}

/// One element matched by [`ARROW_OWNER_SELECTOR`], classified.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ArrowOwner {
    /// `data-nv-spatial-nav="off"`: the subtree handles both axes itself (TV-only; never triggers
    /// widget `preventDefault()`).
    SpatialNavOff,
    /// Any other `data-nv-spatial-nav` value: the subtree navigates spatially again.
    SpatialNavOn,
    /// A custom ARIA widget owning these axes (TV pass-through AND widget `preventDefault()`).
    Widget(ArrowAxes),
    /// A native HTML control (`<input type=radio>`, `<input type=range>`, `<select multiple|size>1>`)
    /// whose arrows are handled natively by the browser (TV pass-through ONLY; never widget
    /// `preventDefault()`).
    NativeControl(ArrowAxes),
}

impl ArrowOwner {
    pub fn of(facts: &ArrowOwnerFacts<'_>) -> Self {
        match facts.spatial_nav {
            Some(mode) if mode.trim().eq_ignore_ascii_case("off") => Self::SpatialNavOff,
            Some(_) => Self::SpatialNavOn,
            None => match ArrowAxes::classify_element(facts) {
                ElementArrowOwner::Widget(axes) => Self::Widget(axes),
                ElementArrowOwner::NativeControl(axes) => Self::NativeControl(axes),
                ElementArrowOwner::None => Self::Widget(ArrowAxes::NONE),
            },
        }
    }
}

/// Attributes of one element matched by [`ARROW_OWNER_SELECTOR`]; absent attributes are `None`.
#[derive(Debug, Clone, Copy, Default)]
pub struct ArrowOwnerFacts<'a> {
    /// Uppercase DOM tag.
    pub tag: &'a str,
    /// `<input type>` (empty for other tags).
    pub input_type: &'a str,
    pub role: Option<&'a str>,
    /// `aria-orientation`.
    pub orientation: Option<&'a str>,
    /// `aria-expanded`.
    pub expanded: Option<&'a str>,
    /// `<select multiple>` or `size > 1`: rendered as an in-page list box.
    pub list_box: bool,
    /// `data-nv-spatial-nav`.
    pub spatial_nav: Option<&'a str>,
}

/// `Element.closest` selector of the elements [`ArrowOwner::of`] classifies. A comma list (no
/// `:is()`) for the Chromium 56-79 engines of Tizen / webOS TVs; `type` attribute values match
/// case-insensitively in HTML documents.
pub const ARROW_OWNER_SELECTOR: &str = "[data-nv-spatial-nav],select,input[type=range],\
    input[type=radio],[role=slider],[role=tablist],[role=menubar],[role=toolbar],[role=listbox],\
    [role=menu],[role=separator],[role=radiogroup],[role=radio],[role=combobox],[role=grid],\
    [role=treegrid],[role=tree]";
