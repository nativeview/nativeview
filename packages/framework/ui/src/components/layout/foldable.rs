//! Foldable display hinge/crease geometry ([`DisplayFeature`], [`compute_safe_panes`]), reactive
//! trait hook ([`use_display_feature`]), lexical provider ([`FoldableProvider`]), and zero-remount
//! adaptive layout container ([`TwoPaneFoldable`]).
//!
//! [`DisplayFeature`] implements [`nativeview_interop::traits::TraitKey`], so platform hosts can
//! push Jetpack WindowManager / CSS Viewport Segments posture updates straight into
//! `ReactiveTraitStore` and views can subscribe via [`use_display_feature`] or override lexically
//! via [`FoldableProvider`].

use nativeview_abi::{ColorRgba, FlexDirection};
use nativeview_interop::traits::{use_trait, ContainerSize, TraitKey};
use nativeview_reactive::Memo;
use nativeview_style::TypedStyle;
use nativeview_tables::tables::Display;
use nativeview_view::{
    component, AnyView, AriaProps, ModifierList, Node, OptProp, OptTextProp, Prop,
    TraitValueScope, View,
};

use crate::surface::{SurfaceStyleExt, TypedSurfaceStyle};
use crate::theme::use_theme;

/// Default minimum width/height (in logical dp) required for each pane before [`compute_safe_panes`]
/// splits across a separating fold or hinge.
pub const DEFAULT_MIN_FOLDABLE_PANE_DP: f32 = 120.0;

#[inline]
fn finite_or_zero(v: f32) -> f32 {
    if v.is_finite() { v } else { 0.0 }
}

#[inline]
fn non_negative_or_zero(v: f32) -> f32 {
    if v.is_finite() && v >= 0.0 { v } else { 0.0 }
}

/// Physical fold posture of a foldable or dual-screen device (matching Android Jetpack
/// WindowManager `FoldingFeature.State` and W3C Device Posture API).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum FoldPosture {
    /// Device is completely unfolded / flat (180°).
    #[default]
    Flat,
    /// Device is partially folded (book mode or tabletop/laptop mode, e.g. 90°–150°).
    HalfOpened,
}

/// Hardware kind of a foldable [`DisplayFeature`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum FoldKind {
    /// Continuous flexible OLED crease (separates panes when [`FoldPosture::HalfOpened`]).
    #[default]
    Fold,
    /// Physical bezel / hardware hinge gap between two panels (always separates panes).
    Hinge,
}

/// Primary axis of a separating fold or hinge.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum FoldOrientation {
    /// Vertical fold/hinge splitting the viewport into left (`primary`) and right (`secondary`)
    /// panes (book mode).
    Vertical,
    /// Horizontal fold/hinge splitting the viewport into top (`primary`) and bottom (`secondary`)
    /// panes (tabletop / laptop mode).
    Horizontal,
}

/// Behavior of [`TwoPaneFoldable`] when [`compute_safe_panes`] resolves to [`FoldablePanes::Single`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum SinglePaneMode {
    /// Show only `primary` filling the viewport (hides `secondary` without unmounting it).
    #[default]
    PrimaryOnly,
    /// Stack `primary` and `secondary` vertically in a single column.
    StackVertical,
}

/// Viewport-relative bounds and posture of a foldable crease or hardware hinge.
///
/// Implements [`TraitKey`] so hosts can push updates into `ReactiveTraitStore` and subtrees can
/// read it reactively via [`use_display_feature`] or override it via [`FoldableProvider`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DisplayFeature {
    /// Left edge of the fold/hinge in logical viewport dp.
    pub bounds_x: f32,
    /// Top edge of the fold/hinge in logical viewport dp.
    pub bounds_y: f32,
    /// Width of the fold/hinge in logical viewport dp (`0.0` for a zero-width flexible crease).
    pub bounds_w: f32,
    /// Height of the fold/hinge in logical viewport dp (`0.0` for a zero-height flexible crease).
    pub bounds_h: f32,
    /// Whether the feature is a flexible crease or a physical occluding hinge.
    pub kind: FoldKind,
    /// Current device fold posture.
    pub posture: FoldPosture,
    /// Whether the feature physically obscures pixels beneath its bounds.
    pub occluding: bool,
    /// Optional explicit hinge orientation (preserved by [`Self::vertical_hinge`] /
    /// [`Self::horizontal_hinge`] even in short multi-window strips where aspect ratio alone
    /// would flip). When `None`, derived from bounding-box aspect ratio.
    pub orientation: Option<FoldOrientation>,
}

impl Default for DisplayFeature {
    #[inline]
    fn default() -> Self {
        Self::NONE
    }
}

impl TraitKey for DisplayFeature {
    type Value = DisplayFeature;

    #[inline]
    fn default_value() -> Self::Value {
        DisplayFeature::NONE
    }
}

impl DisplayFeature {
    /// Absence of any fold or hinge (standard flat single-panel display).
    pub const NONE: Self = Self {
        bounds_x: 0.0,
        bounds_y: 0.0,
        bounds_w: 0.0,
        bounds_h: 0.0,
        kind: FoldKind::Fold,
        posture: FoldPosture::Flat,
        occluding: false,
        orientation: None,
    };

    /// Creates a sanitized [`DisplayFeature`].
    #[inline]
    pub fn new(
        bounds_x: f32,
        bounds_y: f32,
        bounds_w: f32,
        bounds_h: f32,
        kind: FoldKind,
        posture: FoldPosture,
        occluding: bool,
    ) -> Self {
        Self {
            bounds_x: finite_or_zero(bounds_x),
            bounds_y: finite_or_zero(bounds_y),
            bounds_w: non_negative_or_zero(bounds_w),
            bounds_h: non_negative_or_zero(bounds_h),
            kind,
            posture,
            occluding: occluding || matches!(kind, FoldKind::Hinge),
            orientation: None,
        }
    }

    /// Convenience constructor for a full-height vertical physical hinge (book mode / dual-screen).
    #[inline]
    pub fn vertical_hinge(x: f32, width: f32, viewport_height: f32, posture: FoldPosture) -> Self {
        let mut f = Self::new(x, 0.0, width, viewport_height, FoldKind::Hinge, posture, true);
        f.orientation = Some(FoldOrientation::Vertical);
        f
    }

    /// Convenience constructor for a full-width horizontal physical hinge (tabletop mode).
    #[inline]
    pub fn horizontal_hinge(
        y: f32,
        height: f32,
        viewport_width: f32,
        posture: FoldPosture,
    ) -> Self {
        let mut f = Self::new(0.0, y, viewport_width, height, FoldKind::Hinge, posture, true);
        f.orientation = Some(FoldOrientation::Horizontal);
        f
    }

    /// Convenience constructor for a non-occluding flexible OLED fold crease.
    #[inline]
    pub fn fold(x: f32, y: f32, width: f32, height: f32, posture: FoldPosture) -> Self {
        Self::new(x, y, width, height, FoldKind::Fold, posture, false)
    }

    /// Returns `true` when this feature splits the display into two logical panes (always true for
    /// a physical [`FoldKind::Hinge`] or occluding feature, and true for a [`FoldKind::Fold`] when
    /// [`FoldPosture::HalfOpened`]). Rejects empty or non-finite bounds.
    #[inline]
    pub const fn is_separating(&self) -> bool {
        let has_w = self.bounds_w.is_finite() && self.bounds_w > 0.0;
        let has_h = self.bounds_h.is_finite() && self.bounds_h > 0.0;
        if !has_w && !has_h {
            return false;
        }
        matches!(self.kind, FoldKind::Hinge)
            || self.occluding
            || matches!(self.posture, FoldPosture::HalfOpened)
    }

    /// Returns the fold's primary axis (explicit [`Self::orientation`] if set, otherwise derived
    /// from its finite bounding-box aspect ratio; `None` for empty or non-finite bounds).
    #[inline]
    pub const fn orientation(&self) -> Option<FoldOrientation> {
        let has_w = self.bounds_w.is_finite() && self.bounds_w > 0.0;
        let has_h = self.bounds_h.is_finite() && self.bounds_h > 0.0;
        if !has_w && !has_h {
            return None;
        }
        if let Some(explicit) = self.orientation {
            return Some(explicit);
        }
        let w = if has_w { self.bounds_w } else { 0.0 };
        let h = if has_h { self.bounds_h } else { 0.0 };
        if h >= w {
            Some(FoldOrientation::Vertical)
        } else {
            Some(FoldOrientation::Horizontal)
        }
    }
}

/// Axis-aligned rectangle in logical viewport dp returned by [`compute_safe_panes`].
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct FoldableRect {
    /// Left coordinate in logical dp.
    pub x: f32,
    /// Top coordinate in logical dp.
    pub y: f32,
    /// Non-negative width in logical dp.
    pub width: f32,
    /// Non-negative height in logical dp.
    pub height: f32,
}

impl FoldableRect {
    /// Empty zero-sized rectangle at `(0, 0)`.
    pub const ZERO: Self = Self {
        x: 0.0,
        y: 0.0,
        width: 0.0,
        height: 0.0,
    };

    /// Creates a [`FoldableRect`] with sanitized coordinates and non-negative size.
    #[inline]
    pub fn new(x: f32, y: f32, width: f32, height: f32) -> Self {
        Self {
            x: finite_or_zero(x),
            y: finite_or_zero(y),
            width: non_negative_or_zero(width),
            height: non_negative_or_zero(height),
        }
    }

    /// Right edge (`x + width`).
    #[inline]
    pub const fn right(&self) -> f32 {
        self.x + self.width
    }

    /// Bottom edge (`y + height`).
    #[inline]
    pub const fn bottom(&self) -> f32 {
        self.y + self.height
    }

    /// Returns `true` when `self` and `other` have strictly positive overlapping area.
    #[inline]
    pub fn intersects(&self, other: &Self) -> bool {
        self.width > 0.0
            && self.height > 0.0
            && other.width > 0.0
            && other.height > 0.0
            && self.x < other.right()
            && other.x < self.right()
            && self.y < other.bottom()
            && other.y < self.bottom()
    }
}

/// Safe non-overlapping pane rectangles computed by [`compute_safe_panes`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum FoldablePanes {
    /// Continuous single-pane viewport (flat non-occluding screen or hinge too close to edge).
    Single(FoldableRect),
    /// Two non-overlapping safe panes separated by the clamped physical `hinge` exclusion zone.
    Dual {
        /// Whether panes sit left/right ([`FoldOrientation::Vertical`]) or top/bottom
        /// ([`FoldOrientation::Horizontal`]).
        orientation: FoldOrientation,
        /// Primary safe pane (left in book mode, top in tabletop mode).
        primary: FoldableRect,
        /// Secondary safe pane (right in book mode, bottom in tabletop mode).
        secondary: FoldableRect,
        /// Viewport-clamped hinge/crease exclusion rectangle between `primary` and `secondary`.
        hinge: FoldableRect,
    },
}

impl FoldablePanes {
    /// Returns `true` when the layout is split into two hinge-avoiding panes.
    #[inline]
    pub const fn is_dual(&self) -> bool {
        matches!(self, Self::Dual { .. })
    }

    /// Returns the active split orientation if [`FoldablePanes::Dual`].
    #[inline]
    pub const fn orientation(&self) -> Option<FoldOrientation> {
        match self {
            Self::Single(_) => None,
            Self::Dual { orientation, .. } => Some(*orientation),
        }
    }
}

/// Computes hinge-avoiding safe pane rectangles for a viewport of `(viewport_w, viewport_h)` dp.
///
/// Guarantees zero heap allocations, never produces overlapping `primary`/`hinge`/`secondary`
/// regions, clamps hinges partially overlapping the viewport edge, and falls back cleanly to
/// [`FoldablePanes::Single`] if the feature is non-separating, outside the viewport, or leaves
/// either pane smaller than `min_pane_size` dp.
#[inline]
pub fn compute_safe_panes(
    viewport_w: f32,
    viewport_h: f32,
    feature: DisplayFeature,
    min_pane_size: f32,
) -> FoldablePanes {
    let vw = non_negative_or_zero(viewport_w);
    let vh = non_negative_or_zero(viewport_h);
    if vw <= 0.0 || vh <= 0.0 {
        return FoldablePanes::Single(FoldableRect::ZERO);
    }
    let full = FoldableRect::new(0.0, 0.0, vw, vh);
    if !feature.is_separating() {
        return FoldablePanes::Single(full);
    }
    let Some(orientation) = feature.orientation() else {
        return FoldablePanes::Single(full);
    };
    let min_pane = if min_pane_size.is_finite() && min_pane_size >= 0.0 {
        min_pane_size
    } else {
        DEFAULT_MIN_FOLDABLE_PANE_DP
    };
    let fx = finite_or_zero(feature.bounds_x);
    let fy = finite_or_zero(feature.bounds_y);
    let fw = non_negative_or_zero(feature.bounds_w);
    let fh = non_negative_or_zero(feature.bounds_h);

    match orientation {
        FoldOrientation::Vertical => {
            if fy >= vh || fy + fh <= 0.0 || fx >= vw || fx + fw <= 0.0 {
                return FoldablePanes::Single(full);
            }
            let h_left = fx.clamp(0.0, vw);
            let h_right = (fx + fw).clamp(h_left, vw);
            let primary_w = h_left;
            let secondary_w = (vw - h_right).max(0.0);
            if primary_w <= 0.0 || secondary_w <= 0.0 || primary_w < min_pane || secondary_w < min_pane {
                return FoldablePanes::Single(full);
            }
            FoldablePanes::Dual {
                orientation,
                primary: FoldableRect::new(0.0, 0.0, primary_w, vh),
                hinge: FoldableRect::new(h_left, 0.0, (h_right - h_left).max(0.0), vh),
                secondary: FoldableRect::new(h_right, 0.0, secondary_w, vh),
            }
        }
        FoldOrientation::Horizontal => {
            if fx >= vw || fx + fw <= 0.0 || fy >= vh || fy + fh <= 0.0 {
                return FoldablePanes::Single(full);
            }
            let h_top = fy.clamp(0.0, vh);
            let h_bottom = (fy + fh).clamp(h_top, vh);
            let primary_h = h_top;
            let secondary_h = (vh - h_bottom).max(0.0);
            if primary_h <= 0.0 || secondary_h <= 0.0 || primary_h < min_pane || secondary_h < min_pane {
                return FoldablePanes::Single(full);
            }
            FoldablePanes::Dual {
                orientation,
                primary: FoldableRect::new(0.0, 0.0, vw, primary_h),
                hinge: FoldableRect::new(0.0, h_top, vw, (h_bottom - h_top).max(0.0)),
                secondary: FoldableRect::new(0.0, h_bottom, vw, secondary_h),
            }
        }
    }
}

/// Subscribes strictly to the active [`DisplayFeature`] trait from the nearest [`FoldableProvider`]
/// or root `ReactiveTraitStore` (falls back to [`DisplayFeature::NONE`]).
#[inline]
pub fn use_display_feature() -> DisplayFeature {
    use_trait::<DisplayFeature>()
}

/// Provides a static or reactive [`DisplayFeature`] to its descendant subtree without mutating
/// parent or sibling scopes.
#[component]
pub fn FoldableProvider(
    #[prop(default)] feature: Prop<DisplayFeature>,
    children: AnyView,
) -> impl View {
    TraitValueScope::<DisplayFeature, _>::new(feature, children)
}

/// Zero-remount hinge-avoiding two-pane layout container.
///
/// Automatically reads [`use_display_feature`] (unless overridden by `feature`) and active
/// `ContainerSize` (unless overridden by `viewport_width`/`viewport_height`) and positions
/// `primary`, an inert `aria-hidden` hinge exclusion zone, and `secondary` so interactive content
/// never straddles a physical fold or hinge. Switching postures updates styles in place without
/// unmounting `primary` or `secondary`.
#[component]
#[allow(clippy::too_many_arguments)]
pub fn TwoPaneFoldable(
    #[prop(default)] viewport_width: OptProp<f32>,
    #[prop(default)] viewport_height: OptProp<f32>,
    #[prop(default)] feature: OptProp<DisplayFeature>,
    #[prop(default = DEFAULT_MIN_FOLDABLE_PANE_DP)] min_pane_size: Prop<f32>,
    #[prop(default)] single_pane_mode: Prop<SinglePaneMode>,
    #[prop(default = false)] show_hinge_divider: Prop<bool>,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
    #[prop(default)] with: ModifierList,
    #[prop(default)] test_id: OptTextProp,
    primary: AnyView,
    secondary: AnyView,
) -> impl View {
    let viewport_width = viewport_width.into_copy();
    let viewport_height = viewport_height.into_copy();
    let feature = feature.into_copy();
    let min_pane_size = min_pane_size.into_copy();
    let single_pane_mode = single_pane_mode.into_copy();
    let show_hinge_divider = show_hinge_divider.into_copy();
    let nv_style = nv_style.into_copy();

    // Memoize safe-pane resolution once per posture/viewport/divider update so all 4 layout
    // style closures read one cached result and zero-width creases with `show_hinge_divider`
    // reserve the 1 dp hairline symmetrically from both panes without overflowing the container.
    let panes = Memo::new(move || {
        let feat = feature.get().unwrap_or_else(use_display_feature);
        let (vw, vh) = match (viewport_width.get(), viewport_height.get()) {
            (Some(w), Some(h)) => (w, h),
            (w_opt, h_opt) => {
                let cs = use_trait::<ContainerSize>();
                (w_opt.unwrap_or(cs.width), h_opt.unwrap_or(cs.height))
            }
        };
        let resolved = compute_safe_panes(vw, vh, feat, min_pane_size.get());
        if !show_hinge_divider.get() {
            return resolved;
        }
        match resolved {
            FoldablePanes::Dual {
                orientation: FoldOrientation::Vertical,
                mut primary,
                mut secondary,
                mut hinge,
            } if hinge.width < 1.0 => {
                let extra = 1.0 - hinge.width;
                let half = extra * 0.5;
                primary.width = (primary.width - half).max(0.0);
                secondary.width = (secondary.width - half).max(0.0);
                hinge.width = 1.0;
                FoldablePanes::Dual {
                    orientation: FoldOrientation::Vertical,
                    primary,
                    secondary,
                    hinge,
                }
            }
            FoldablePanes::Dual {
                orientation: FoldOrientation::Horizontal,
                mut primary,
                mut secondary,
                mut hinge,
            } if hinge.height < 1.0 => {
                let extra = 1.0 - hinge.height;
                let half = extra * 0.5;
                primary.height = (primary.height - half).max(0.0);
                secondary.height = (secondary.height - half).max(0.0);
                hinge.height = 1.0;
                FoldablePanes::Dual {
                    orientation: FoldOrientation::Horizontal,
                    primary,
                    secondary,
                    hinge,
                }
            }
            other => other,
        }
    });

    let primary_node = Node::new()
        .style(move || match panes.get() {
            FoldablePanes::Single(_) => TypedStyle::new()
                .flex_grow(1.0)
                .min_width_px(0.0)
                .min_height_px(0.0)
                .width_pct(100.0),
            FoldablePanes::Dual {
                orientation: FoldOrientation::Vertical,
                primary,
                ..
            } => TypedStyle::new()
                .width_px(primary.width)
                .height_pct(100.0)
                .flex_shrink(0.0)
                .min_width_px(0.0),
            FoldablePanes::Dual {
                orientation: FoldOrientation::Horizontal,
                primary,
                ..
            } => TypedStyle::new()
                .width_pct(100.0)
                .height_px(primary.height)
                .flex_shrink(0.0)
                .min_height_px(0.0),
        })
        .child(primary);

    let hinge_node = Node::new()
        .aria(AriaProps::new().hidden(true))
        .style(move || {
            let resolved = panes.get();
            let base = TypedStyle::new().pointer_events_none().flex_shrink(0.0);
            let surface_bg = if show_hinge_divider.get() {
                use_theme().border.subtle
            } else {
                ColorRgba::TRANSPARENT
            };
            match resolved {
                FoldablePanes::Single(_) => base.display(Display::None),
                FoldablePanes::Dual {
                    orientation: FoldOrientation::Vertical,
                    hinge,
                    ..
                } => base.width_px(hinge.width).height_pct(100.0).surface(TypedSurfaceStyle {
                    background: surface_bg,
                    border_width: 0.0,
                    border_color: ColorRgba::TRANSPARENT,
                    border_radius: 0.0,
                    opacity: 1.0,
                    box_shadow: None,
                }),
                FoldablePanes::Dual {
                    orientation: FoldOrientation::Horizontal,
                    hinge,
                    ..
                } => base.width_pct(100.0).height_px(hinge.height).surface(TypedSurfaceStyle {
                    background: surface_bg,
                    border_width: 0.0,
                    border_color: ColorRgba::TRANSPARENT,
                    border_radius: 0.0,
                    opacity: 1.0,
                    box_shadow: None,
                }),
            }
        });

    let secondary_node = Node::new()
        .style(move || match panes.get() {
            FoldablePanes::Single(_) => match single_pane_mode.get() {
                SinglePaneMode::PrimaryOnly => TypedStyle::new().display(Display::None),
                SinglePaneMode::StackVertical => TypedStyle::new()
                    .flex_grow(1.0)
                    .min_width_px(0.0)
                    .min_height_px(0.0)
                    .width_pct(100.0),
            },
            FoldablePanes::Dual {
                orientation: FoldOrientation::Vertical,
                secondary,
                ..
            } => TypedStyle::new()
                .width_px(secondary.width)
                .height_pct(100.0)
                .flex_shrink(0.0)
                .min_width_px(0.0),
            FoldablePanes::Dual {
                orientation: FoldOrientation::Horizontal,
                secondary,
                ..
            } => TypedStyle::new()
                .width_pct(100.0)
                .height_px(secondary.height)
                .flex_shrink(0.0)
                .min_height_px(0.0),
        })
        .child(secondary);

    Node::new()
        .test_id(test_id)
        .with(with)
        .style(move || {
            let dir = match panes.get() {
                FoldablePanes::Dual {
                    orientation: FoldOrientation::Vertical,
                    ..
                } => FlexDirection::Row,
                _ => FlexDirection::Column,
            };
            TypedStyle::new()
                .flex_direction(dir)
                .width_pct(100.0)
                .height_pct(100.0)
                .min_width_px(0.0)
                .min_height_px(0.0)
                .merge_opt(nv_style.get().as_ref())
        })
        .child(primary_node)
        .child(hinge_node)
        .child(secondary_node)
}
