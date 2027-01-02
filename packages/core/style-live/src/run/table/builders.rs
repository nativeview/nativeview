//! The builders of styles and of the patches of rules (`hover:`, `md:`, ..).

use nativeview_style::__macro_support::{
    BoxShadow, ColorRgba, FilterList, GradientStop, GridSingleTrack, GridTrack, LinearStop,
    StylePatchExt,
};
use nativeview_style::{PendingStylePatch, TypedStyle};
use nativeview_tables::tables::ColorSchemeHint;

use super::{functions, Function};

/// Builders that take something no program can make. A change of one of them needs a build.
#[cfg(test)]
pub(super) const NEEDS_BUILD: &[&str] = &[
    "background_fill", "background_wide", "border_dash", "border_shape", "box_borders",
    "calc_expr", "callout", "clip_path", "corners", "cutout", "edge_notch", "font_features",
    "font_variations", "hit_outset_edges", "mask_cutout", "mask_cutout_clipped",
    "mask_cutout_one", "transform",
];

macro_rules! both {
    ($($builders:tt)*) => {
        pub(super) const OF_BOTH: &[&[Function]] =
            functions! { TypedStyle { $($builders)* } PendingStylePatch { $($builders)* } };
    };
}

both! {
    (_):
        all_small_caps animate_bounce animate_none animate_ping animate_pulse animate_spin
        backface_hidden backface_visible border_flat_clip border_follow_curve
        capture_on_primary_down clip_path_none container_inline_size
        container_size corner_square decoration_current decoration_dashed decoration_dotted decoration_double
        decoration_solid decoration_wavy diagonal_fractions display_grid ease_in ease_in_out
        ease_linear ease_out flat_3d flex_1 flex_col flex_col_reverse flex_row flex_row_reverse
        grid_cols_subgrid grid_rows_subgrid group height_auto italic lining_nums ltr mask_none
        normal_nums oldstyle_nums ordinal overflow_clip pointer_events_none position_absolute
        position_fixed position_relative position_static position_sticky preserve_3d
        proportional_nums ring_none rounded_concentric rtl scroll_snap_both scroll_snap_mandatory scroll_snap_none
        scroll_snap_proximity scroll_snap_x scroll_snap_y scrollbar_always scrollbar_auto
        scrollbar_none slashed_zero small_caps
        snap_align_none snap_always snap_center snap_end snap_normal snap_start spring_bouncy
        spring_gentle spring_snappy squircle stacked_fractions stripe_none tabular_nums transition_all
        transition_colors transition_filter transition_layout transition_none transition_opacity
        transition_shape transition_transform width_auto z_index_auto;
    (_, ColorSchemeHint): color_scheme;
    (_, FilterList): backdrop_filter filter;
    (_, String): font_family list_marker mask_url text_overflow_token;
    (_, Vec<BoxShadow>): box_shadows;
    (_, Vec<GridSingleTrack>): grid_auto_cols grid_auto_rows;
    (_, Vec<GridTrack>): grid_cols grid_rows;
    (_, Vec<LinearStop>): ease_linear_stops;
    (_, _):
        align align_items align_self animate_preset aspect_ratio backdrop_blur
        backdrop_brightness backdrop_contrast backdrop_grayscale backdrop_hue_rotate
        backdrop_invert backdrop_material backdrop_opacity backdrop_saturate backdrop_sepia
        backface_visibility background bg blur border_bottom_width border_color border_corner_join
        border_curve border_end_width border_left_width border_radius border_right_width
        border_start_width border_style border_top_width border_width box_shadows_arc brightness
        capture_mode color
        column_gap column_gap_calc container_type contrast corner_curve corner_radius_mode corner_shape
        corner_shape_kind cursor delay_ms direction display duration_ms fading_edge_length
        filter_opacity flex flex_basis flex_basis_calc flex_basis_pct flex_basis_px
        flex_direction flex_grow flex_shrink flex_wrap font_size font_style font_weight gap
        gap_calc grayscale grid_auto_flow grid_column grid_column_end grid_column_span
        grid_column_start grid_row grid_row_end grid_row_span grid_row_start height height_calc
        height_pct height_px hit_outset hit_outset_x hit_outset_y hue_rotate inset_bottom
        inset_bottom_calc inset_bottom_px inset_left inset_left_calc inset_left_px inset_right
        inset_right_calc inset_right_px inset_top inset_top_calc inset_top_px invert isolation
        justify justify_content letter_spacing line_height line_height_px line_height_ratio
        list_style_position list_style_type margin margin_bottom margin_bottom_calc
        margin_inline_end margin_inline_start margin_insets margin_left margin_left_calc
        margin_right margin_right_calc margin_top margin_top_calc margin_x margin_y marker_color
        mask_image max_height max_height_calc max_height_pct max_height_px max_lines max_width
        max_width_calc max_width_pct max_width_px min_height min_height_calc min_height_pct
        min_height_px min_width min_width_calc min_width_pct min_width_px mix_blend_mode numeric
        opacity order outline_color outline_offset outline_style outline_width overflow
        overflow_anchor overflow_wrap overflow_x overflow_y overscroll_behavior
        overscroll_behavior_x overscroll_behavior_y padding padding_bottom padding_bottom_calc
        padding_inline_end padding_inline_start padding_insets padding_left padding_left_calc
        padding_right padding_right_calc padding_top padding_top_calc padding_x padding_y
        perspective pointer_events position radius reduced_motion_instant ring_color ring_inset
        ring_offset ring_offset_color ring_width rotate rotate_x rotate_y rounded_bottom
        rounded_concentric_min rounded_ee rounded_end rounded_es rounded_left rounded_right rounded_se rounded_ss
        rounded_start rounded_top row_gap row_gap_calc saturate scale scale_x scale_y
        scroll_padding scroll_padding_bottom scroll_padding_left scroll_padding_right
        scroll_padding_top scroll_padding_x scroll_padding_y scroll_snap_align scroll_snap_axis
        scroll_snap_stop scroll_snap_strictness scrollbars sepia skew_x skew_y stripe_color
        stripe_color_semantic stylistic_set text_align
        text_color text_decoration text_decoration_color text_decoration_style
        text_decoration_thickness text_overflow text_transform text_underline_offset text_wrap
        touch_action transform_style translate_x translate_y translate_z user_select
        vertical_align visibility white_space width width_calc width_pct width_px z_index;
    (_, _, Vec<GradientStop>): linear_gradient mask_linear;
    (_, _, _):
        backdrop_material_intensity bind_bg_semantic bind_border_color_semantic
        bind_color_semantic bind_outline_color_semantic bind_ring_color_semantic
        bind_ring_offset_color_semantic bind_stripe_color_semantic border character_variant
        corner_kind corner_radius font_feature font_variation margin_xy outline padding_xy
        perspective_origin ring scale_xy skew stripe_bottom stripe_bottom_semantic stripe_end
        stripe_end_semantic stripe_left stripe_left_semantic stripe_right stripe_right_semantic
        stripe_side_width stripe_start stripe_start_semantic stripe_top stripe_top_semantic
        transform_origin translate;
    (_, _, _, _): accent_edge accent_edge_semantic border_side_color border_side_style border_side_width;
    (_, _, _, _, ColorRgba): drop_shadow;
    (_, _, _, _, Vec<GradientStop>): bg_conic conic_gradient mask_conic radial_gradient;
    (_, _, _, _, _): background_display_p3 ease_cubic_bezier;
    (_, _, _, _, _, Vec<GradientStop>): mask_radial;
    (_, _, _, _, _, _): border_side_color_semantic;
}

pub(super) const OF_ONE: &[&[Function]] = functions! {
    TypedStyle {
        (): new;
        (_):
            anchor_fill_both anchor_fill_height anchor_fill_width anchor_scope_all focus_mark_none peer
            subscript superscript text_balance text_nowrap text_pretty;
        (_, PendingStylePatch):
            drag_over not_print on_active on_checked on_compact on_disabled on_drag_over on_expanded
            on_focus on_focus_visible on_focus_within on_group_active on_group_disabled
            on_group_focus on_group_focus_visible on_group_focus_within on_group_hover
            on_group_open on_hover on_indeterminate on_invalid on_medium on_open on_read_only
            on_selected print;
        (_, String): anchor_name anchor_target container_name data_flag group_named peer_named;
        (_, _):
            add_padding_insets anchor_fill anchor_flip anchor_offset anchor_placement
            anchor_scope anchor_shift bg_semantic border_bottom_color border_color_semantic
            border_end_color border_left_color border_right_color border_start_color
            border_top_color border_x_color border_x_width border_y_color border_y_width
            color_semantic is_group is_peer outline_color_semantic overflow_mode
            ring_color_semantic ring_offset_color_semantic show_on starting_opacity
            starting_scale starting_translate_x starting_translate_y;
        (_, String, String): data_attr;
        (_, _, PendingStylePatch): at at_container on_anchor_fallback on_state when;
        (_, _, _):
            bg_semantic_alpha border_color_semantic_alpha color_semantic_alpha
            outline_color_semantic_alpha ring_color_semantic_alpha;
        (_, String, _, PendingStylePatch): at_named_container;
    }
    PendingStylePatch {
        (): new;
        (_): clear_box_shadows;
        (_, _): box_shadow corners_logical;
    }
};

fn parse_clip_path_svg(args: &mut super::Args) -> Result<nativeview_tables::BoxShape, super::RunError> {
    let d: String = args.next()?;
    let shape = nativeview_tables::BoxShape::from_svg_path(&d);
    if shape.is_none() {
        return Err(super::RunError(format!("invalid SVG path `{d}`")));
    }
    Ok(shape)
}

fn clip_path_svg_style(_: &super::Around<'_>, args: &mut super::Args) -> Result<super::Value, super::RunError> {
    let style: TypedStyle = args.next()?;
    Ok(style.clip_path(parse_clip_path_svg(args)?).into())
}

fn clip_path_svg_patch(_: &super::Around<'_>, args: &mut super::Args) -> Result<super::Value, super::RunError> {
    let patch: PendingStylePatch = args.next()?;
    Ok(patch.clip_path(parse_clip_path_svg(args)?).into())
}

fn ease_linear_stops_static_style(
    _: &super::Around<'_>,
    args: &mut super::Args,
) -> Result<super::Value, super::RunError> {
    let style: TypedStyle = args.next()?;
    let stops: Vec<LinearStop> = args.next()?;
    Ok(style.ease_linear_stops(stops).into())
}

fn ease_linear_stops_static_patch(
    _: &super::Around<'_>,
    args: &mut super::Args,
) -> Result<super::Value, super::RunError> {
    let patch: PendingStylePatch = args.next()?;
    let stops: Vec<LinearStop> = args.next()?;
    Ok(patch.ease_linear_stops(stops).into())
}

pub(super) const VALIDATED: &[&[Function]] = &[&[
    Function { of: "TypedStyle", name: "clip_path_svg", run: clip_path_svg_style },
    Function { of: "PendingStylePatch", name: "clip_path_svg", run: clip_path_svg_patch },
    Function { of: "TypedStyle", name: "ease_linear_stops_static", run: ease_linear_stops_static_style },
    Function { of: "PendingStylePatch", name: "ease_linear_stops_static", run: ease_linear_stops_static_patch },
]];
