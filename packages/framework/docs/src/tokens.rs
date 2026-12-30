//! Docs shell design tokens: layout metrics, surface layering, typography roles, motion, and the
//! shared row / control / indicator builders every shell component composes. Colors always come
//! from the active [`Theme`], so light, dark, and high-contrast polarities stay in step.

use nativeview_abi::{ColorRgba, FlexAlign, FlexJustify};
use nativeview_motion::{NodeMotionExt, SharedElementConfig, SharedLayer, SpringSpec};
use nativeview_style::TypedStyle;
use nativeview_tables::tables::{CursorKind, WhiteSpace};
use nativeview_tables::StylePatchExt;
use nativeview_ui::{composite, use_theme, Icon, IconSize, IconSource, Theme};
use nativeview_view::{Node, Text, View};

/// Navbar height before Dynamic Type scaling.
pub const NAVBAR_HEIGHT: f32 = 44.0;
/// Desktop sidebar width.
pub const SIDEBAR_WIDTH: f32 = 272.0;
/// Mobile drawer width.
pub const DRAWER_WIDTH: f32 = 300.0;
/// Right "On this page" rail width.
pub const TOC_WIDTH: f32 = 232.0;
/// Single content width for prose, headings, code blocks, tables, and demos.
pub const ARTICLE_MAX_WIDTH: f32 = 740.0;
/// Alias for [`ARTICLE_MAX_WIDTH`] so every block shares one clean right edge.
pub const WIDE_BLOCK_MAX_WIDTH: f32 = ARTICLE_MAX_WIDTH;
/// Viewport width from which the sidebar and section tabs render inline.
pub const DESKTOP_MIN_PX: u16 = 960;
/// Viewport width from which the right table of contents renders.
pub const TOC_MIN_PX: u16 = 1200;
/// Viewport width below which controls switch to their compact form.
pub const COMPACT_MAX_PX: u16 = 639;

/// Radius of navigation rows, tabs, and list items (`theme.radius.sm`; follows the
/// [`nativeview_ui::PlatformLook`]).
pub const fn row_radius(theme: &Theme) -> f32 {
    theme.radius.sm
}

/// Radius of buttons, inputs, and segmented controls (`theme.radius.md`).
pub const fn control_radius(theme: &Theme) -> f32 {
    theme.radius.md
}

/// Radius of cards and dialogs (`theme.radius.lg`).
pub const fn card_radius(theme: &Theme) -> f32 {
    theme.radius.lg
}

/// Duration of hover / press feedback transitions: the theme's fast motion (0 under Reduce
/// motion).
pub fn press_ms(theme: &Theme) -> u32 {
    u32::from(theme.motion.fast_ms)
}

/// Scale applied while a card-like control is pressed.
pub const PRESS_SCALE: f32 = 0.97;

/// Shared-element id of the sliding navbar section indicator.
pub const NAV_TAB_LAYOUT_ID: &str = "docs-nav-active-tab";
/// Shared-element id of the sliding sidebar active-row highlight.
pub const SIDEBAR_ACTIVE_LAYOUT_ID: &str = "docs-sidebar-active";
/// Shared-element id of the sliding theme-mode selection.
pub const THEME_ACTIVE_LAYOUT_ID: &str = "docs-theme-active";
/// Shared-element id of the sliding table-of-contents accent rail.
pub const TOC_ACTIVE_LAYOUT_ID: &str = "docs-toc-active";

/// Surface layers: the sidebar sits on a subtle tint, the reading area on the canvas, and cards,
/// dialogs, and selected controls on the elevated base.
pub mod surface {
    use super::{ColorRgba, Theme};

    /// Left sidebar, drawer, body backdrop, and right table-of-contents background.
    pub const fn sidebar(theme: &Theme) -> ColorRgba {
        theme.surface.subtle
    }

    /// Article reading canvas background.
    pub const fn reading(theme: &Theme) -> ColorRgba {
        theme.surface.canvas
    }

    /// Cards, prev/next links, dialogs, and the selected segment of a segmented control.
    pub const fn elevated(theme: &Theme) -> ColorRgba {
        theme.surface.base
    }

    /// Hairline separating layers.
    pub const fn hairline(theme: &Theme) -> ColorRgba {
        theme.border.subtle
    }
}

/// Neutral fill of the active row / tab highlight (never an accent flood).
pub const fn active_fill(theme: &Theme) -> ColorRgba {
    theme.state.active
}

/// Text style of `size` / `weight` in `color`.
pub fn text(size: f32, weight: u16, color: ColorRgba) -> TypedStyle {
    TypedStyle::new().font_size(size).font_weight(weight).color(color)
}

/// Small semibold muted group label ("On this page", sidebar groups, drawer sections).
/// `flex_shrink(0.0)` keeps vertical-column headers at full line height beside scrollable lists.
pub fn eyebrow(theme: &Theme) -> TypedStyle {
    text(13.0 * theme.text_scale, 600, theme.text.secondary).flex_shrink(0.0)
}

/// A quiet interactive row: transparent at rest, hover tint, focus ring, pointer cursor.
pub fn quiet_row(theme: &Theme) -> TypedStyle {
    let hover = theme.state.hover;
    let pressed = theme.state.active;
    let focus = theme.border.focus;
    TypedStyle::new()
        .position_relative()
        .flex_row()
        .align_items(FlexAlign::Center)
        .radius(row_radius(theme))
        .cursor(CursorKind::Pointer)
        .transition_colors()
        .duration_ms(press_ms(theme))
        .ease_out()
        .on_hover_with(|p| p.bg(hover))
        .on_active_with(|p| p.bg(pressed))
        .on_focus_visible_with(|p| p.outline(2.0, focus).outline_offset(-2.0))
}

/// Composites a translucent state overlay (`state.hover` / `state.active`) onto `bg`.
///
/// Transparent (`a == 0`) controls keep the overlay translucent rather than compositing onto
/// RGB(0, 0, 0) (which turns light-mode hover dark). Translucent fills (`0 < a < 255`, such as
/// an active pill over an elevated bar) flatten onto [`surface::elevated`] before compositing.
pub const fn layer_state(theme: &Theme, overlay: ColorRgba, bg: ColorRgba) -> ColorRgba {
    if bg.a == 0 {
        overlay
    } else if bg.a < 255 {
        composite(overlay, composite(bg, surface::elevated(theme)))
    } else {
        composite(overlay, bg)
    }
}

/// A bordered control (search trigger, icon button) on `bg` with hover border and press feedback.
pub fn control(theme: &Theme, bg: ColorRgba) -> TypedStyle {
    let hover = layer_state(theme, theme.state.hover, bg);
    let active = layer_state(theme, theme.state.active, bg);
    let border_hover = theme.border.strong;
    let focus = theme.border.focus;
    let is_solid_accent = bg.a == 255 && bg == theme.status.accent.solid;
    let hover_text = theme.text.primary;
    TypedStyle::new()
        .flex_row()
        .align_items(FlexAlign::Center)
        .justify_content(FlexJustify::Center)
        .radius(control_radius(theme))
        .bg(bg)
        .border(1.0, theme.border.default)
        .cursor(CursorKind::Pointer)
        .transition_colors()
        .duration_ms(press_ms(theme))
        .ease_out()
        .on_hover_with(|p| {
            let p = p.bg(hover).border_color(border_hover);
            if is_solid_accent { p } else { p.color(hover_text) }
        })
        .on_active_with(|p| {
            let p = p.bg(active);
            if is_solid_accent { p } else { p.color(hover_text) }
        })
        .on_focus_visible_with(|p| p.outline(2.0, focus).outline_offset(2.0))
}

/// A flat card: elevated surface, 1px hairline border, [`card_radius`], and no drop shadow.
/// Static content; see [`card_link`] for the interactive form.
pub fn card(theme: &Theme) -> TypedStyle {
    TypedStyle::new()
        .flex_col()
        .radius(card_radius(theme))
        .bg(surface::elevated(theme))
        .border(1.0, theme.border.default)
}

/// An interactive [`card`] (prev/next, zoom tiles) with hover tint + border lift,
/// `scale(0.97)` press, and focus ring.
pub fn card_link(theme: &Theme) -> TypedStyle {
    let hover = layer_state(theme, theme.state.hover, surface::elevated(theme));
    let strong = theme.border.strong;
    let focus = theme.border.focus;
    card(theme)
        .cursor(CursorKind::Pointer)
        .transition_all()
        .duration_ms(press_ms(theme))
        .ease_out()
        .on_hover_with(|p| p.bg(hover).border_color(strong))
        .on_active_with(|p| p.scale(PRESS_SCALE))
        .on_focus_visible_with(|p| p.outline(2.0, focus).outline_offset(2.0))
}

/// An absolutely positioned indicator inside a `position_relative` parent that springs between
/// parents sharing `layout_id` (the old parent's copy unmounts, the new one flies in). `style`
/// places and paints it. Under the docs' Reduce motion setting it has no shared `layout_id` and
/// appears in place.
pub fn sliding_indicator(layout_id: &str, style: impl Fn(&Theme) -> TypedStyle + 'static) -> Node {
    let node = Node::new().style(move || style(&use_theme()).position_absolute().z_index(0));
    if crate::hooks::try_use_docs_state().is_some_and(|s| s.with_untracked(|s| s.reduced_motion)) {
        return node;
    }
    // In place: the flight keeps its stacking order, so it stays under the labels.
    node.layout_id_with(layout_id, SharedElementConfig::new().layer(SharedLayer::InPlace))
        .layout_spring(SpringSpec::snappy())
}

/// A [`sliding_indicator`] filling its parent behind the content. Children of the parent that
/// should paint above it use [`above_indicator`].
pub fn sliding_fill(layout_id: &str, style: impl Fn(&Theme) -> TypedStyle + 'static) -> Node {
    sliding_indicator(layout_id, move |theme| {
        style(theme)
            .inset_top_px(0.0)
            .inset_right_px(0.0)
            .inset_bottom_px(0.0)
            .inset_left_px(0.0)
    })
}

/// Lifts row content above a [`sliding_fill`] sibling.
pub fn above_indicator(style: TypedStyle) -> TypedStyle {
    style.position_relative().z_index(1)
}

/// Decorative vector icon painted in a theme-derived color.
pub use nativeview_ui::themed_icon as icon;

/// Decorative vector icon painted in `color` at rest and `hover_color` when its `.group()`
/// ancestor is hovered.
pub fn icon_group_hover(
    picture: nativeview_svg::SvgPicture,
    px: f32,
    color: impl Fn(&Theme) -> ColorRgba + 'static,
    hover_color: impl Fn(&Theme) -> ColorRgba + 'static,
) -> impl View {
    Icon::new(IconSource::Picture {
        picture,
        mirror_rtl: false,
    })
    .size(IconSize::Px(px))
    .nv_style(move || {
        let theme = use_theme();
        let hover = hover_color(&theme);
        Some(
            TypedStyle::new()
                .color(color(&theme))
                .flex_shrink(0.0)
                .on_group_hover_with(|p| p.color(hover)),
        )
    })
}

/// Quiet pill badge (sidebar counts, section badges).
pub fn count_badge(label: impl Into<String>) -> impl View {
    let label = label.into();
    Text(label).style(move || {
        let theme = use_theme();
        text(theme.typography.caption.size, 500, theme.text.secondary)
            .flex_shrink(0.0)
            .white_space(WhiteSpace::NoWrap)
            .padding_xy(6.0, 0.0)
            .radius(999.0)
            .bg(theme.state.hover)
    })
}

/// Keyboard key cap (`⌘K`, `↵`, `esc`).
pub fn kbd(label: impl Into<String>) -> impl View {
    let label = label.into();
    Text(label).style(move || {
        let theme = use_theme();
        text(theme.typography.caption.size, 500, theme.text.secondary)
            .flex_shrink(0.0)
            .padding_xy(5.0, 1.0)
            .radius(4.0)
            .bg(surface::elevated(&theme))
            .border(1.0, theme.border.default)
    })
}

#[cfg(test)]
mod tests {
    use nativeview_abi::ColorRgba;
    use nativeview_style::StylePayload;
    use nativeview_tables::interaction::InteractionState;
    use nativeview_tables::tables::{Layout, Typography, Visual};
    use nativeview_ui::{Polarity, Skin, TenantBrand, Theme};

    use super::{composite, control, eyebrow, layer_state, surface};

    #[test]
    fn eyebrow_sets_flex_shrink_zero_so_scroll_siblings_never_squeeze_headers() {
        let theme = Theme::preset(Polarity::Dark, Skin::Precision).with_tenant(TenantBrand::DOCS);
        let payload = StylePayload::from_typed_style(&eyebrow(&theme));
        assert_eq!(payload.patch.get_prop(Layout::FLEX_SHRINK), Some(0.0));
    }

    #[test]
    fn control_transparent_bg_never_composites_onto_black_in_light_or_dark() {
        for polarity in [Polarity::Light, Polarity::Dark, Polarity::HighContrastLight, Polarity::HighContrastDark] {
            let theme = Theme::preset(polarity, Skin::Precision).with_tenant(TenantBrand::DOCS);
            assert_eq!(
                layer_state(&theme, theme.state.hover, ColorRgba::TRANSPARENT),
                theme.state.hover,
                "{polarity:?}: transparent hover must keep translucent overlay"
            );
            assert_eq!(
                layer_state(&theme, theme.state.active, ColorRgba::TRANSPARENT),
                theme.state.active,
                "{polarity:?}: transparent active must keep translucent overlay"
            );

            let style = control(&theme, ColorRgba::TRANSPARENT);
            let hover_rule = style
                .style_rules()
                .iter()
                .find(|r| r.predicate == nativeview_tables::rules::RulePredicate::state(InteractionState::HOVER))
                .expect("control hover rule");
            let hover_bg = hover_rule.patch.patch.get_prop(Visual::BACKGROUND).expect("hover bg");
            assert_eq!(
                ColorRgba::from(hover_bg),
                theme.state.hover,
                "{polarity:?}: control(TRANSPARENT) hover bg"
            );
            let hover_fg = hover_rule.patch.patch.get_prop(Typography::COLOR).expect("hover text color");
            assert_eq!(
                ColorRgba::from(hover_fg),
                theme.text.primary,
                "{polarity:?}: control hover text must be crisp primary"
            );
        }
    }

    #[test]
    fn control_translucent_active_bg_preserves_polarity_luminance() {
        let light = Theme::preset(Polarity::Light, Skin::Precision).with_tenant(TenantBrand::DOCS);
        let light_hover = layer_state(&light, light.state.hover, light.state.active);
        assert!(
            light_hover.r > 180 && light_hover.g > 180 && light_hover.b > 180,
            "light-mode hover on translucent active fill must stay bright, got {light_hover:?}"
        );

        let dark = Theme::preset(Polarity::Dark, Skin::Precision).with_tenant(TenantBrand::DOCS);
        let dark_hover = layer_state(&dark, dark.state.hover, dark.state.active);
        assert!(
            dark_hover.r < 110 && dark_hover.g < 110 && dark_hover.b < 110,
            "dark-mode hover on translucent active fill must stay dark, got {dark_hover:?}"
        );

        // Opaque backgrounds still use direct source-over compositing.
        let opaque = surface::elevated(&light);
        assert_eq!(
            layer_state(&light, light.state.hover, opaque),
            composite(light.state.hover, opaque)
        );
    }

    #[test]
    fn control_solid_accent_preserves_caller_ink_on_hover_and_active() {
        for polarity in [Polarity::Light, Polarity::Dark, Polarity::HighContrastLight, Polarity::HighContrastDark] {
            let theme = Theme::preset(polarity, Skin::Precision).with_tenant(TenantBrand::DOCS);
            let style = control(&theme, theme.status.accent.solid);
            for state in [InteractionState::HOVER, InteractionState::ACTIVE] {
                let rule = style
                    .style_rules()
                    .iter()
                    .find(|r| r.predicate == nativeview_tables::rules::RulePredicate::state(state))
                    .expect("control state rule");
                assert!(
                    rule.patch.patch.get_prop(Typography::COLOR).is_none(),
                    "{polarity:?}: solid accent control must not overwrite caller ink on {state:?}"
                );
            }
        }
    }
}
