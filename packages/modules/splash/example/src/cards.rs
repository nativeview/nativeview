//! Shared Cove visual tokens, card definitions, and reusable card-surface ornaments.

use nativeview_abi::{ColorRgba, FlexAlign, FlexJustify};
use nativeview_splash::SplashExit;
use nativeview_style::TypedStyle;
use nativeview_tables::paint::GradientStop;
use nativeview_tables::tables::BoxShadow;
use nativeview_view::{view, View};

/// Scoped `LayoutGroup` name for the Cove splash -> home shared-element transition.
pub const LAYOUT_GROUP_NAME: &str = "cove-splash";

/// Shared-element `layout_id` for the pearl white Everyday card.
pub const CARD_ID_EVERYDAY: &str = "cove-card-everyday";
/// Shared-element `layout_id` for the coral-peach Savings card.
pub const CARD_ID_SAVINGS: &str = "cove-card-savings";
/// Shared-element `layout_id` for the golden yellow Travel card.
pub const CARD_ID_TRAVEL: &str = "cove-card-travel";

/// Splash fan rotation angle (degrees) for the back Everyday card.
pub const ANGLE_EVERYDAY: f32 = -14.0;
/// Splash fan rotation angle (degrees) for the middle Savings card.
pub const ANGLE_SAVINGS: f32 = -3.0;
/// Splash fan rotation angle (degrees) for the front Travel card.
pub const ANGLE_TRAVEL: f32 = 8.0;

/// Default logical width/height of the `assets/cove-cards.svg` splash mark (matches `nativeview.toml`).
pub const DEFAULT_MARK_SIZE: f32 = 112.0;

/// Selectable wallet card in the stacked deck.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WalletCard {
    /// Everyday checking card (`•• 4821`).
    Everyday,
    /// Japan trip savings card.
    Savings,
    /// Multi-currency EUR travel card (`•• 7710`).
    Travel,
}

impl WalletCard {
    /// Short detail line displayed when this card is active in the wallet header.
    #[must_use]
    pub const fn detail_caption(self) -> &'static str {
        match self {
            Self::Everyday => "Everyday •• 4821 · Instant Apple Pay & debit",
            Self::Savings => "Savings · Japan trip goal · 4.25% APY",
            Self::Travel => "Travel card •• 7710 · Zero FX fees in EUR",
        }
    }
}

/// Bottom navigation tabs in the floating pill bar.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SplashNavTab {
    Home,
    Cards,
    Pay,
    Profile,
}

impl SplashNavTab {
    /// All four bottom navigation tabs in display order.
    pub const ALL: [Self; 4] = [Self::Home, Self::Cards, Self::Pay, Self::Profile];

    /// Visible tab label.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Home => "Home",
            Self::Cards => "Cards",
            Self::Pay => "Pay",
            Self::Profile => "Profile",
        }
    }

    /// Stable `test_id` for interactive verification.
    #[must_use]
    pub const fn test_id(self) -> &'static str {
        match self {
            Self::Home => "cove-nav-home",
            Self::Cards => "cove-nav-cards",
            Self::Pay => "cove-nav-pay",
            Self::Profile => "cove-nav-profile",
        }
    }
}

/// Splash exit transition preset selectable in the home diagnostics strip.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HandoffMode {
    /// Immediate OS splash handoff (`SplashExit::instant()`), letting in-app cards morph.
    Instant,
    /// Smooth 240 ms opacity cross-fade (`SplashExit::fade(240)`).
    Fade,
    /// 260 ms 1.08x scale-and-fade exit (`SplashExit::scale_fade(260, 1.08)`).
    ScaleFade,
}

impl HandoffMode {
    /// Short display label for diagnostics and control pills.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Instant => "Instant",
            Self::Fade => "Fade 240ms",
            Self::ScaleFade => "ScaleFade 1.08x",
        }
    }

    /// Corresponding validated [`SplashExit`] payload.
    #[must_use]
    pub fn to_exit(self) -> SplashExit {
        match self {
            Self::Instant => SplashExit::instant(),
            Self::Fade => SplashExit::fade(240),
            Self::ScaleFade => SplashExit::scale_fade(260, 1.08),
        }
    }
}

/// Theme-aware Cove color palette matching `[app.splash]` light/dark cobalt values.
#[derive(Debug, Clone, Copy)]
pub struct CovePalette {
    pub cobalt: ColorRgba,
    pub cobalt_deep: ColorRgba,
    pub sheet_bg: ColorRgba,
    pub surface_card: ColorRgba,
    pub surface_subtle: ColorRgba,
    pub divider: ColorRgba,
    pub text_primary: ColorRgba,
    pub text_secondary: ColorRgba,
    pub accent: ColorRgba,
    pub pill_border: ColorRgba,
}

impl CovePalette {
    /// Returns light or dark Cove colors.
    #[must_use]
    pub const fn resolve(dark: bool) -> Self {
        if dark {
            Self {
                cobalt: ColorRgba::rgb(17, 40, 168),
                cobalt_deep: ColorRgba::rgb(13, 30, 130),
                sheet_bg: ColorRgba::rgb(15, 23, 42),
                surface_card: ColorRgba::rgb(30, 41, 59),
                surface_subtle: ColorRgba::rgb(51, 65, 85),
                divider: ColorRgba::rgba(148, 163, 184, 36),
                text_primary: ColorRgba::rgb(248, 250, 252),
                text_secondary: ColorRgba::rgb(148, 163, 184),
                accent: ColorRgba::rgb(96, 165, 250),
                pill_border: ColorRgba::rgba(148, 163, 184, 48),
            }
        } else {
            Self {
                cobalt: ColorRgba::rgb(29, 66, 255),
                cobalt_deep: ColorRgba::rgb(22, 54, 224),
                sheet_bg: ColorRgba::rgb(243, 245, 250),
                surface_card: ColorRgba::rgb(255, 255, 255),
                surface_subtle: ColorRgba::rgb(238, 242, 248),
                divider: ColorRgba::rgba(15, 23, 42, 18),
                text_primary: ColorRgba::rgb(15, 23, 42),
                text_secondary: ColorRgba::rgb(100, 116, 139),
                accent: ColorRgba::rgb(29, 66, 255),
                pill_border: ColorRgba::rgba(15, 23, 42, 16),
            }
        }
    }
}

/// Pearl white linear gradient fill for the Everyday card.
#[must_use]
pub fn everyday_card_style(radius: f32) -> TypedStyle {
    TypedStyle::col()
        .radius(radius)
        .bg(ColorRgba::rgb(248, 250, 252))
        .linear_gradient(
            135.0,
            vec![
                GradientStop::new(0.0, ColorRgba::rgb(255, 255, 255)),
                GradientStop::new(1.0, ColorRgba::rgb(238, 242, 248)),
            ],
        )
        .border(1.0, ColorRgba::rgba(255, 255, 255, 210))
        .box_shadows([BoxShadow::new(0.0, 6.0, 16.0, ColorRgba::rgba(10, 24, 96, 48).into())])
}

/// Warm coral-peach linear gradient fill for the Savings card.
#[must_use]
pub fn savings_card_style(radius: f32) -> TypedStyle {
    TypedStyle::col()
        .radius(radius)
        .bg(ColorRgba::rgb(255, 169, 138))
        .linear_gradient(
            135.0,
            vec![
                GradientStop::new(0.0, ColorRgba::rgb(255, 194, 170)),
                GradientStop::new(1.0, ColorRgba::rgb(255, 155, 121)),
            ],
        )
        .border(1.0, ColorRgba::rgba(255, 227, 214, 150))
        .box_shadows([BoxShadow::new(0.0, 8.0, 18.0, ColorRgba::rgba(10, 24, 96, 54).into())])
}

/// Golden yellow linear gradient fill for the Travel card.
#[must_use]
pub fn travel_card_style(radius: f32) -> TypedStyle {
    TypedStyle::col()
        .radius(radius)
        .overflow_clip()
        .bg(ColorRgba::rgb(255, 216, 53))
        .linear_gradient(
            135.0,
            vec![
                GradientStop::new(0.0, ColorRgba::rgb(255, 229, 89)),
                GradientStop::new(1.0, ColorRgba::rgb(255, 204, 30)),
            ],
        )
        .border(1.0, ColorRgba::rgba(255, 244, 176, 165))
        .box_shadows([BoxShadow::new(0.0, 12.0, 24.0, ColorRgba::rgba(10, 24, 96, 68).into())])
}

/// Subtle translucent globe meridian rings placed inside the Travel card (`overflow_clip`).
pub fn travel_globe_arcs(diameter: f32, right_offset: f32, top_offset: f32) -> impl View {
    let inner_w = diameter * 0.54;
    let inner_offset = (diameter - inner_w) * 0.5;
    let equator_top = diameter * 0.5;
    let ring_color = ColorRgba::rgba(255, 255, 255, 58);
    let inner_color = ColorRgba::rgba(255, 255, 255, 44);

    view! {
        Node(
            style: TypedStyle::new()
                .position_absolute()
                .inset_right_px(right_offset)
                .inset_top_px(top_offset)
                .width_px(diameter)
                .height_px(diameter)
                .radius(diameter * 0.5)
                .border(1.4, ring_color),
        ) {
            Node(
                style: TypedStyle::new()
                    .position_absolute()
                    .inset_left_px(inner_offset)
                    .inset_top_px(0.0)
                    .width_px(inner_w)
                    .height_px(diameter - 2.0)
                    .radius(inner_w * 0.5)
                    .border(1.2, inner_color),
            ) {}
            Node(
                style: TypedStyle::new()
                    .position_absolute()
                    .inset_left_px(0.0)
                    .inset_top_px(equator_top)
                    .width_px(diameter)
                    .height_px(1.2)
                    .bg(inner_color),
            ) {}
        }
    }
}

/// Dual overlapping dark circles mark in the bottom-right corner of the Travel card.
pub fn travel_dual_circles(dot_size: f32) -> impl View {
    let overlap = (dot_size * 0.36).round();
    let total_w = dot_size * 2.0 - overlap;
    view! {
        Node(
            style: TypedStyle::row()
                .position_relative()
                .align(FlexAlign::Center)
                .justify(FlexJustify::FlexStart)
                .width_px(total_w)
                .height_px(dot_size),
        ) {
            Node(
                style: TypedStyle::new()
                    .position_absolute()
                    .inset_left_px(0.0)
                    .inset_top_px(0.0)
                    .width_px(dot_size)
                    .height_px(dot_size)
                    .radius(dot_size * 0.5)
                    .bg(ColorRgba::rgba(17, 24, 39, 230)),
            ) {}
            Node(
                style: TypedStyle::new()
                    .position_absolute()
                    .inset_left_px(dot_size - overlap)
                    .inset_top_px(0.0)
                    .width_px(dot_size)
                    .height_px(dot_size)
                    .radius(dot_size * 0.5)
                    .bg(ColorRgba::rgba(31, 41, 55, 165)),
            ) {}
        }
    }
}
