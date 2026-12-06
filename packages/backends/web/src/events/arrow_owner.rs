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

    /// The axis `aria-orientation` names, else `default`.
    fn oriented(orientation: Option<&str>, default: Self) -> Self {
        match orientation.map(str::trim) {
            Some("horizontal") => Self::HORIZONTAL,
            Some("vertical") => Self::VERTICAL,
            _ => default,
        }
    }

    /// Axes one element matched by [`ARROW_OWNER_SELECTOR`] owns as a widget (ignoring its
    /// `data-nv-spatial-nav`, see [`ArrowOwner::of`]). An explicit `role` wins over the tag:
    /// - `slider`, `tablist`, `menubar`, `toolbar`: horizontal; `listbox`, `menu`: vertical;
    ///   `radiogroup`, `radio`: both. `aria-orientation` overrides their axis.
    /// - `separator` (a focusable splitter): the axis *across* its orientation (default
    ///   `horizontal`, so Up / Down move it).
    /// - `grid`, `treegrid`, `tree`: both (orientation ignored).
    /// - `combobox`: vertical only while `aria-expanded="true"` (its popup is open).
    /// - `spinbutton`: none. A TV remote has no other way out of a value field.
    /// - Native `<select>`: vertical only as an in-page list box (`multiple` / `size > 1`);
    ///   a drop-down owns none. `<input type=range>`: horizontal (`aria-orientation`
    ///   overrides).
    pub fn of_widget(widget: &ArrowOwnerFacts<'_>) -> Self {
        let orientation = widget.orientation;
        match widget.role.map(str::trim).unwrap_or_default() {
            "slider" | "tablist" | "menubar" | "toolbar" => {
                return Self::oriented(orientation, Self::HORIZONTAL);
            }
            "listbox" | "menu" => return Self::oriented(orientation, Self::VERTICAL),
            "radiogroup" | "radio" => return Self::oriented(orientation, Self::BOTH),
            "separator" => {
                return match orientation.map(str::trim) {
                    Some("vertical") => Self::HORIZONTAL,
                    _ => Self::VERTICAL,
                };
            }
            "grid" | "treegrid" | "tree" => return Self::BOTH,
            "combobox" if widget.expanded.map(str::trim) == Some("true") => {
                return Self::VERTICAL;
            }
            "combobox" | "spinbutton" => return Self::NONE,
            _ => {}
        }
        if widget.tag.eq_ignore_ascii_case("SELECT") {
            return if widget.list_box { Self::VERTICAL } else { Self::NONE };
        }
        let range = widget.tag.eq_ignore_ascii_case("INPUT")
            && widget.input_type.eq_ignore_ascii_case("range");
        if range {
            return Self::oriented(orientation, Self::HORIZONTAL);
        }
        Self::NONE
    }

    /// Union of the axes of every arrow owner from the focused element up to the nearest
    /// `data-nv-spatial-nav` boundary (`owners` in ancestor order, as repeated
    /// `closest(ARROW_OWNER_SELECTOR)` yields them). A boundary set to `"off"` owns both axes;
    /// any other value opts its subtree back into spatial navigation (nothing above it counts).
    pub fn of_ancestors(owners: impl IntoIterator<Item = ArrowOwner>) -> Self {
        let mut axes = Self::NONE;
        for owner in owners {
            match owner {
                ArrowOwner::SpatialNavOff => return Self::BOTH,
                ArrowOwner::SpatialNavOn => return axes,
                ArrowOwner::Widget(widget) => axes |= widget,
            }
            if axes == Self::BOTH {
                break;
            }
        }
        axes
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
    /// `data-nv-spatial-nav="off"`: the subtree handles both axes itself.
    SpatialNavOff,
    /// Any other `data-nv-spatial-nav` value: the subtree navigates spatially again.
    SpatialNavOn,
    /// A widget owning these axes ([`ArrowAxes::of_widget`]).
    Widget(ArrowAxes),
}

impl ArrowOwner {
    pub fn of(facts: &ArrowOwnerFacts<'_>) -> Self {
        match facts.spatial_nav {
            Some(mode) if mode.trim().eq_ignore_ascii_case("off") => Self::SpatialNavOff,
            Some(_) => Self::SpatialNavOn,
            None => Self::Widget(ArrowAxes::of_widget(facts)),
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
    [role=slider],[role=tablist],[role=menubar],[role=toolbar],[role=listbox],[role=menu],\
    [role=separator],[role=radiogroup],[role=radio],[role=combobox],[role=grid],\
    [role=treegrid],[role=tree]";
