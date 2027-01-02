//! Visual, typography, interaction, and transform `const fn` setters on [`ConstStyleBuilder`].

use nativeview_store::{Length, Rgba, SemanticColorSlot};
use nativeview_tables::interaction::CursorKind;
use nativeview_tables::tables::{
    BackfaceVisibility, BorderCornerJoin, BorderStyle, ColorSchemeHint, CornerCurve,
    CornerRadiusMode, CornerShapeKind, FontStyle,
    HitOutset, Interaction, Isolation, ListStylePosition, ListStyleType, Overflow, OverflowWrap,
    PointerCaptureMode, PointerEvents, TextAlign, TextDecoration, TextDecorationStyle,
    TextOverflow, TextTransform, TouchAction, Transform, TransformStyle, Typography, UserSelect,
    VerticalAlign, Visibility, Visual, WhiteSpace,
};

use crate::mask::overrides::{
    OVERRIDE_BOX_SHADOWS, OVERRIDE_CAPTURE_MODE, OVERRIDE_CURSOR, OVERRIDE_FONT_STYLE,
    OVERRIDE_FONT_WEIGHT, OVERRIDE_HIT_OUTSET, OVERRIDE_IS_GROUP, OVERRIDE_IS_PEER,
    OVERRIDE_LETTER_SPACING, OVERRIDE_LINE_HEIGHT, OVERRIDE_OVERFLOW_WRAP, OVERRIDE_OVERFLOW_X,
    OVERRIDE_OVERFLOW_Y, OVERRIDE_POINTER_EVENTS, OVERRIDE_TEXT_ALIGN, OVERRIDE_TEXT_DECORATION,
    OVERRIDE_TEXT_TRANSFORM, OVERRIDE_TOUCH_ACTION, OVERRIDE_TRANSFORM, OVERRIDE_USER_SELECT,
    OVERRIDE_WHITE_SPACE,
};
use crate::mask::{
    S_BG, S_BORDER_COLOR, S_BORDER_CORNER_JOIN, S_BORDER_RADIUS, S_BORDER_STYLE, S_BORDER_WIDTH,
    S_COLOR_SCHEME, S_CORNER_CURVE, S_CORNER_RADIUS_MODE, S_CORNER_SHAPE, S_FONT_SIZE, S_OPACITY,
    S_OUTLINE_COLOR, S_OUTLINE_OFFSET, S_OUTLINE_STYLE, S_OUTLINE_WIDTH, S_TEXT_COLOR, S_Z_INDEX,
};

use super::{
    sanitize_f32, sanitize_non_neg, set_prop, set_sem, set_wide_opt, ConstStyleBuilder,
};

impl ConstStyleBuilder {
    // ---- Visual ----

    /// Sets concrete `Visual::BACKGROUND`.
    pub const fn bg(mut self, color: Rgba) -> Self {
        self.buf = set_prop(self.buf, Visual::BACKGROUND, color.0);
        self.style_mask = self.style_mask.or_bits(S_BG);
        self
    }

    /// Sets live semantic `Visual::BACKGROUND`.
    pub const fn bg_semantic(mut self, slot: SemanticColorSlot) -> Self {
        self.buf = set_sem(self.buf, Visual::BACKGROUND, slot);
        self.style_mask = self.style_mask.or_bits(S_BG);
        self
    }

    /// Sets concrete `Visual::BORDER_COLOR`.
    pub const fn border_color(mut self, color: Rgba) -> Self {
        self.buf = set_prop(self.buf, Visual::BORDER_COLOR, color.0);
        self.style_mask = self.style_mask.or_bits(S_BORDER_COLOR);
        self
    }

    /// Sets live semantic `Visual::BORDER_COLOR`.
    pub const fn border_color_semantic(mut self, slot: SemanticColorSlot) -> Self {
        self.buf = set_sem(self.buf, Visual::BORDER_COLOR, slot);
        self.style_mask = self.style_mask.or_bits(S_BORDER_COLOR);
        self
    }

    /// Sets `Visual::BORDER_WIDTH`.
    pub const fn border_width(mut self, px: f32) -> Self {
        self.buf = set_prop(self.buf, Visual::BORDER_WIDTH, sanitize_non_neg(px).to_bits());
        self.style_mask = self.style_mask.or_bits(S_BORDER_WIDTH);
        self
    }

    /// Sets `Visual::BORDER_RADIUS` and resets `Visual::CORNER_RADIUS_MODE` to `Explicit`.
    pub const fn border_radius(mut self, px: f32) -> Self {
        self.buf = set_prop(self.buf, Visual::BORDER_RADIUS, sanitize_non_neg(px).to_bits());
        self.buf = set_prop(
            self.buf,
            Visual::CORNER_RADIUS_MODE,
            CornerRadiusMode::Explicit as u32,
        );
        self.style_mask = self.style_mask.or_bits(S_BORDER_RADIUS | S_CORNER_RADIUS_MODE);
        self
    }

    /// Sets `Visual::CORNER_RADIUS_MODE`.
    pub const fn corner_radius_mode(mut self, v: CornerRadiusMode) -> Self {
        self.buf = set_prop(self.buf, Visual::CORNER_RADIUS_MODE, v as u32);
        self.style_mask = self.style_mask.or_bits(S_CORNER_RADIUS_MODE);
        self
    }

    /// Sets concentric corner radius mode with a `0.0` minimum floor (`rounded-concentric`).
    pub const fn rounded_concentric(mut self) -> Self {
        self.buf = set_prop(self.buf, Visual::BORDER_RADIUS, 0.0f32.to_bits());
        self.buf = set_prop(
            self.buf,
            Visual::CORNER_RADIUS_MODE,
            CornerRadiusMode::Concentric as u32,
        );
        self.style_mask = self.style_mask.or_bits(S_BORDER_RADIUS | S_CORNER_RADIUS_MODE);
        self
    }

    /// Sets concentric corner radius mode with minimum per-corner floor `min_radius`.
    pub const fn rounded_concentric_min(mut self, min_radius: f32) -> Self {
        self.buf = set_prop(
            self.buf,
            Visual::BORDER_RADIUS,
            sanitize_non_neg(min_radius).to_bits(),
        );
        self.buf = set_prop(
            self.buf,
            Visual::CORNER_RADIUS_MODE,
            CornerRadiusMode::Concentric as u32,
        );
        self.style_mask = self.style_mask.or_bits(S_BORDER_RADIUS | S_CORNER_RADIUS_MODE);
        self
    }

    /// Sets `Visual::CORNER_CURVE` (and resets `Visual::CORNER_SHAPE` to `Round`).
    pub const fn corner_curve(mut self, v: CornerCurve) -> Self {
        self.buf = set_prop(self.buf, Visual::CORNER_CURVE, v as u32);
        self.buf = set_prop(self.buf, Visual::CORNER_SHAPE, CornerShapeKind::Round as u32);
        self.style_mask = self.style_mask.or_bits(S_CORNER_CURVE | S_CORNER_SHAPE);
        self
    }

    /// Sets `Visual::CORNER_SHAPE` (and resets `Visual::CORNER_CURVE` for a round one).
    pub const fn corner_shape(mut self, v: CornerShapeKind) -> Self {
        self.buf = set_prop(self.buf, Visual::CORNER_SHAPE, v as u32);
        self.style_mask = self.style_mask.or_bits(S_CORNER_SHAPE);
        if matches!(v, CornerShapeKind::Round) {
            self.buf = set_prop(self.buf, Visual::CORNER_CURVE, CornerCurve::Circular as u32);
            self.style_mask = self.style_mask.or_bits(S_CORNER_CURVE);
        }
        self
    }

    /// Sets `Visual::BORDER_STYLE`.
    pub const fn border_style(mut self, v: BorderStyle) -> Self {
        self.buf = set_prop(self.buf, Visual::BORDER_STYLE, v as u32);
        self.style_mask = self.style_mask.or_bits(S_BORDER_STYLE);
        self
    }

    /// Sets `Visual::BORDER_CORNER_JOIN` (`FlatClip` vs `FollowCurve`).
    pub const fn border_corner_join(mut self, v: BorderCornerJoin) -> Self {
        self.buf = set_prop(self.buf, Visual::BORDER_CORNER_JOIN, v as u32);
        self.style_mask = self.style_mask.or_bits(S_BORDER_CORNER_JOIN);
        self
    }

    /// Sets `Visual::BORDER_CORNER_JOIN = BorderCornerJoin::FollowCurve` (`border-follow-curve`).
    pub const fn border_follow_curve(self) -> Self {
        self.border_corner_join(BorderCornerJoin::FollowCurve)
    }

    /// Sets `Visual::BORDER_CORNER_JOIN = BorderCornerJoin::FlatClip` (`border-flat-clip`).
    pub const fn border_flat_clip(self) -> Self {
        self.border_corner_join(BorderCornerJoin::FlatClip)
    }

    /// Sets `Visual::OUTLINE_STYLE`.
    pub const fn outline_style(mut self, v: BorderStyle) -> Self {
        self.buf = set_prop(self.buf, Visual::OUTLINE_STYLE, v as u32);
        self.style_mask = self.style_mask.or_bits(S_OUTLINE_STYLE);
        self
    }

    /// Sets `Visual::COLOR_SCHEME`.
    pub const fn color_scheme(mut self, v: ColorSchemeHint) -> Self {
        self.buf = set_prop(self.buf, Visual::COLOR_SCHEME, v as u32);
        self.style_mask = self.style_mask.or_bits(S_COLOR_SCHEME);
        self
    }

    /// Sets concrete `Visual::OUTLINE_COLOR`.
    pub const fn outline_color(mut self, color: Rgba) -> Self {
        self.buf = set_prop(self.buf, Visual::OUTLINE_COLOR, color.0);
        self.style_mask = self.style_mask.or_bits(S_OUTLINE_COLOR);
        self
    }

    /// Sets live semantic `Visual::OUTLINE_COLOR`.
    pub const fn outline_color_semantic(mut self, slot: SemanticColorSlot) -> Self {
        self.buf = set_sem(self.buf, Visual::OUTLINE_COLOR, slot);
        self.style_mask = self.style_mask.or_bits(S_OUTLINE_COLOR);
        self
    }

    /// Sets `Visual::OUTLINE_WIDTH`.
    pub const fn outline_width(mut self, px: f32) -> Self {
        self.buf = set_prop(self.buf, Visual::OUTLINE_WIDTH, sanitize_non_neg(px).to_bits());
        self.style_mask = self.style_mask.or_bits(S_OUTLINE_WIDTH);
        self
    }

    /// Sets `Visual::OUTLINE_OFFSET`.
    pub const fn outline_offset(mut self, px: f32) -> Self {
        self.buf = set_prop(self.buf, Visual::OUTLINE_OFFSET, sanitize_f32(px).to_bits());
        self.style_mask = self.style_mask.or_bits(S_OUTLINE_OFFSET);
        self
    }

    /// Sets `Visual::OPACITY` (clamped to `0.0..=1.0`).
    pub const fn opacity(mut self, v: f32) -> Self {
        let clamped = if !v.is_finite() || v < 0.0 {
            0.0
        } else if v > 1.0 {
            1.0
        } else {
            v
        };
        self.buf = set_prop(self.buf, Visual::OPACITY, clamped.to_bits());
        self.style_mask = self.style_mask.or_bits(S_OPACITY);
        self
    }

    /// Sets `Visual::Z_INDEX`.
    pub const fn z_index(mut self, z: Option<i32>) -> Self {
        let (present, bits) = match z {
            Some(v) => (true, v as u32),
            None => (false, 0),
        };
        self.buf = set_wide_opt(self.buf, Visual::Z_INDEX, present, bits);
        self.style_mask = self.style_mask.or_bits(S_Z_INDEX);
        self
    }

    /// Sets `Visual::OVERFLOW_X`.
    pub const fn overflow_x(mut self, v: Overflow) -> Self {
        self.buf = set_prop(self.buf, Visual::OVERFLOW_X, v as u32);
        self.extra_mask = self.extra_mask.or_bits(OVERRIDE_OVERFLOW_X);
        self
    }

    /// Sets `Visual::OVERFLOW_Y`.
    pub const fn overflow_y(mut self, v: Overflow) -> Self {
        self.buf = set_prop(self.buf, Visual::OVERFLOW_Y, v as u32);
        self.extra_mask = self.extra_mask.or_bits(OVERRIDE_OVERFLOW_Y);
        self
    }

    /// Sets `Visual::VISIBILITY`.
    pub const fn visibility(mut self, v: Visibility) -> Self {
        self.buf = set_prop(self.buf, Visual::VISIBILITY, v as u32);
        self
    }

    /// Sets `Visual::ISOLATION`.
    pub const fn isolation(mut self, v: Isolation) -> Self {
        self.buf = set_prop(self.buf, Visual::ISOLATION, v as u32);
        self
    }

    /// Explicitly clears `Visual::BOX_SHADOWS` to `ResourceId::NONE` (`shadow-none`).
    pub const fn clear_box_shadows(mut self) -> Self {
        self.buf = self.buf.set_resource_none_raw(
            <Visual as nativeview_store::NvTable>::DESC.key,
            Visual::BOX_SHADOWS.word(),
            u8::MAX,
        );
        self.extra_mask = self.extra_mask.or_bits(OVERRIDE_BOX_SHADOWS);
        self
    }

    /// Sets `Visual::MIX_BLEND_MODE`.
    pub const fn mix_blend_mode(mut self, v: nativeview_tables::tables::BlendMode) -> Self {
        self.buf = set_prop(self.buf, Visual::MIX_BLEND_MODE, v as u32);
        self.extra_mask = self.extra_mask.or_bits(crate::mask::OVERRIDE_MIX_BLEND_MODE);
        self
    }

    // ---- Typography ----

    /// Sets concrete `Typography::COLOR`.
    pub const fn color(mut self, color: Rgba) -> Self {
        self.buf = set_prop(self.buf, Typography::COLOR, color.0);
        self.style_mask = self.style_mask.or_bits(S_TEXT_COLOR);
        self
    }

    /// Sets live semantic `Typography::COLOR`.
    pub const fn color_semantic(mut self, slot: SemanticColorSlot) -> Self {
        self.buf = set_sem(self.buf, Typography::COLOR, slot);
        self.style_mask = self.style_mask.or_bits(S_TEXT_COLOR);
        self
    }

    /// Sets `Typography::FONT_SIZE`.
    pub const fn font_size(mut self, px: f32) -> Self {
        self.buf = set_prop(self.buf, Typography::FONT_SIZE, sanitize_non_neg(px).to_bits());
        self.style_mask = self.style_mask.or_bits(S_FONT_SIZE);
        self
    }

    /// Sets `Typography::LINE_HEIGHT`.
    pub const fn line_height(mut self, v: Length) -> Self {
        self.buf = set_prop(self.buf, Typography::LINE_HEIGHT, v.0);
        self.extra_mask = self.extra_mask.or_bits(OVERRIDE_LINE_HEIGHT);
        self
    }

    /// Sets `Typography::LETTER_SPACING`.
    pub const fn letter_spacing(mut self, px: f32) -> Self {
        self.buf = set_prop(self.buf, Typography::LETTER_SPACING, sanitize_f32(px).to_bits());
        self.extra_mask = self.extra_mask.or_bits(OVERRIDE_LETTER_SPACING);
        self
    }

    /// Sets `Typography::FONT_WEIGHT`.
    pub const fn font_weight(mut self, w: u16) -> Self {
        let clamped = if w < 1 { 1 } else if w > 1000 { 1000 } else { w };
        self.buf = set_prop(self.buf, Typography::FONT_WEIGHT, clamped as u32);
        self.extra_mask = self.extra_mask.or_bits(OVERRIDE_FONT_WEIGHT);
        self
    }

    /// Sets `Typography::FONT_STYLE`.
    pub const fn font_style(mut self, v: FontStyle) -> Self {
        self.buf = set_prop(self.buf, Typography::FONT_STYLE, v as u32);
        self.extra_mask = self.extra_mask.or_bits(OVERRIDE_FONT_STYLE);
        self
    }

    /// Sets `Typography::TEXT_ALIGN`.
    pub const fn text_align(mut self, v: TextAlign) -> Self {
        self.buf = set_prop(self.buf, Typography::TEXT_ALIGN, v as u32);
        self.extra_mask = self.extra_mask.or_bits(OVERRIDE_TEXT_ALIGN);
        self
    }

    /// Sets `Typography::WHITE_SPACE`.
    pub const fn white_space(mut self, v: WhiteSpace) -> Self {
        self.buf = set_prop(self.buf, Typography::WHITE_SPACE, v as u32);
        self.extra_mask = self.extra_mask.or_bits(OVERRIDE_WHITE_SPACE);
        self
    }

    /// Sets `Typography::OVERFLOW_WRAP`.
    pub const fn overflow_wrap(mut self, v: OverflowWrap) -> Self {
        self.buf = set_prop(self.buf, Typography::OVERFLOW_WRAP, v as u32);
        self.extra_mask = self.extra_mask.or_bits(OVERRIDE_OVERFLOW_WRAP);
        self
    }

    /// Sets `Typography::TEXT_DECORATION`.
    pub const fn text_decoration(mut self, v: TextDecoration) -> Self {
        self.buf = set_prop(self.buf, Typography::TEXT_DECORATION, v.bits() as u32);
        self.extra_mask = self.extra_mask.or_bits(OVERRIDE_TEXT_DECORATION);
        self
    }

    /// Sets `Typography::TEXT_DECORATION_STYLE`.
    pub const fn text_decoration_style(mut self, v: TextDecorationStyle) -> Self {
        self.buf = set_prop(self.buf, Typography::TEXT_DECORATION_STYLE, v as u32);
        self
    }

    /// Sets `Typography::TEXT_DECORATION_COLOR`.
    pub const fn text_decoration_color(mut self, c: Rgba) -> Self {
        self.buf = set_wide_opt(self.buf, Typography::TEXT_DECORATION_COLOR, true, c.0);
        self
    }

    /// Resets `Typography::TEXT_DECORATION_COLOR` to the color of the text.
    pub const fn decoration_current(mut self) -> Self {
        self.buf = set_wide_opt(self.buf, Typography::TEXT_DECORATION_COLOR, false, 0);
        self
    }

    /// Sets `Typography::TEXT_DECORATION_THICKNESS`.
    pub const fn text_decoration_thickness(mut self, v: Length) -> Self {
        self.buf = set_prop(self.buf, Typography::TEXT_DECORATION_THICKNESS, v.0);
        self
    }

    /// Sets `Typography::TEXT_UNDERLINE_OFFSET`.
    pub const fn text_underline_offset(mut self, v: Length) -> Self {
        self.buf = set_prop(self.buf, Typography::TEXT_UNDERLINE_OFFSET, v.0);
        self
    }

    /// Sets `Typography::TEXT_WRAP`.
    pub const fn text_wrap(mut self, v: nativeview_tables::tables::TextWrap) -> Self {
        self.buf = set_prop(self.buf, Typography::TEXT_WRAP, v as u32);
        self
    }

    /// Sets `Typography::TEXT_TRANSFORM`.
    pub const fn text_transform(mut self, v: TextTransform) -> Self {
        self.buf = set_prop(self.buf, Typography::TEXT_TRANSFORM, v as u32);
        self.extra_mask = self.extra_mask.or_bits(OVERRIDE_TEXT_TRANSFORM);
        self
    }

    /// Sets `Typography::USER_SELECT`.
    pub const fn user_select(mut self, v: UserSelect) -> Self {
        self.buf = set_prop(self.buf, Typography::USER_SELECT, v as u32);
        self.extra_mask = self.extra_mask.or_bits(OVERRIDE_USER_SELECT);
        self
    }

    /// Sets `Typography::LIST_STYLE_TYPE`.
    pub const fn list_style_type(mut self, v: ListStyleType) -> Self {
        self.buf = set_prop(self.buf, Typography::LIST_STYLE_TYPE, v as u32);
        self
    }

    /// Sets `Typography::LIST_STYLE_POSITION`.
    pub const fn list_style_position(mut self, v: ListStylePosition) -> Self {
        self.buf = set_prop(self.buf, Typography::LIST_STYLE_POSITION, v as u32);
        self
    }

    /// Sets `Typography::MAX_LINES` (`0` = unlimited / `None`).
    pub const fn max_lines(mut self, lines: u16) -> Self {
        self.buf = set_prop(self.buf, Typography::MAX_LINES, lines as u32);
        self
    }

    /// Sets `Typography::TEXT_OVERFLOW`.
    pub const fn text_overflow(mut self, v: TextOverflow) -> Self {
        self.buf = set_prop(self.buf, Typography::TEXT_OVERFLOW, v as u32);
        self
    }

    /// Sets `Typography::VERTICAL_ALIGN`.
    pub const fn vertical_align(mut self, v: VerticalAlign) -> Self {
        self.buf = set_prop(self.buf, Typography::VERTICAL_ALIGN, v as u32);
        self
    }

    // ---- Interaction ----

    /// Sets `Interaction::CURSOR`.
    pub const fn cursor(mut self, v: CursorKind) -> Self {
        self.buf = set_prop(self.buf, Interaction::CURSOR, v as u32);
        self.extra_mask = self.extra_mask.or_bits(OVERRIDE_CURSOR);
        self
    }

    /// Sets `Interaction::POINTER_EVENTS` (`PlusOne` encoding: `discriminant + 1`).
    pub const fn pointer_events(mut self, v: PointerEvents) -> Self {
        self.buf = set_prop(self.buf, Interaction::POINTER_EVENTS, (v as u32) + 1);
        self.extra_mask = self.extra_mask.or_bits(OVERRIDE_POINTER_EVENTS);
        self
    }

    /// Sets `Interaction::CAPTURE_MODE`.
    pub const fn capture_mode(mut self, v: PointerCaptureMode) -> Self {
        self.buf = set_prop(self.buf, Interaction::CAPTURE_MODE, v as u32);
        self.extra_mask = self.extra_mask.or_bits(OVERRIDE_CAPTURE_MODE);
        self
    }

    /// Sets `Interaction::TOUCH_ACTION`.
    pub const fn touch_action(mut self, v: TouchAction) -> Self {
        self.buf = set_prop(self.buf, Interaction::TOUCH_ACTION, v.bits() as u32);
        self.extra_mask = self.extra_mask.or_bits(OVERRIDE_TOUCH_ACTION);
        self
    }

    /// Sets all four `Interaction::HIT_OUTSET_*` sides.
    pub const fn hit_outset(mut self, top: f32, right: f32, bottom: f32, left: f32) -> Self {
        self.buf = set_prop(self.buf, Interaction::HIT_OUTSET_TOP, HitOutset::clamp_px(top) as u32);
        self.buf = set_prop(self.buf, Interaction::HIT_OUTSET_RIGHT, HitOutset::clamp_px(right) as u32);
        self.buf = set_prop(self.buf, Interaction::HIT_OUTSET_BOTTOM, HitOutset::clamp_px(bottom) as u32);
        self.buf = set_prop(self.buf, Interaction::HIT_OUTSET_LEFT, HitOutset::clamp_px(left) as u32);
        self.extra_mask = self.extra_mask.or_bits(OVERRIDE_HIT_OUTSET);
        self
    }

    /// Sets horizontal `Interaction::HIT_OUTSET_{LEFT,RIGHT}` sides (`hit-outset-x-*`).
    pub const fn hit_outset_x(mut self, px: f32) -> Self {
        let bits = HitOutset::clamp_px(px) as u32;
        self.buf = set_prop(self.buf, Interaction::HIT_OUTSET_LEFT, bits);
        self.buf = set_prop(self.buf, Interaction::HIT_OUTSET_RIGHT, bits);
        self.extra_mask = self.extra_mask.or_bits(OVERRIDE_HIT_OUTSET);
        self
    }

    /// Sets vertical `Interaction::HIT_OUTSET_{TOP,BOTTOM}` sides (`hit-outset-y-*`).
    pub const fn hit_outset_y(mut self, px: f32) -> Self {
        let bits = HitOutset::clamp_px(px) as u32;
        self.buf = set_prop(self.buf, Interaction::HIT_OUTSET_TOP, bits);
        self.buf = set_prop(self.buf, Interaction::HIT_OUTSET_BOTTOM, bits);
        self.extra_mask = self.extra_mask.or_bits(OVERRIDE_HIT_OUTSET);
        self
    }

    /// Sets `Interaction::IS_GROUP`.
    pub const fn is_group(mut self, enabled: bool) -> Self {
        self.buf = set_prop(self.buf, Interaction::IS_GROUP, enabled as u32);
        self.extra_mask = self.extra_mask.or_bits(OVERRIDE_IS_GROUP);
        self
    }

    /// Sets `Interaction::IS_PEER`.
    pub const fn is_peer(mut self, enabled: bool) -> Self {
        self.buf = set_prop(self.buf, Interaction::IS_PEER, enabled as u32);
        self.extra_mask = self.extra_mask.or_bits(OVERRIDE_IS_PEER);
        self
    }

    // ---- Transform scalars ----

    /// Sets `Transform::TRANSLATE_X`.
    pub const fn translate_x(mut self, px: f32) -> Self {
        self.buf = set_prop(self.buf, Transform::TRANSLATE_X, sanitize_f32(px).to_bits());
        self.extra_mask = self.extra_mask.or_bits(OVERRIDE_TRANSFORM);
        self
    }

    /// Sets `Transform::TRANSLATE_Y`.
    pub const fn translate_y(mut self, px: f32) -> Self {
        self.buf = set_prop(self.buf, Transform::TRANSLATE_Y, sanitize_f32(px).to_bits());
        self.extra_mask = self.extra_mask.or_bits(OVERRIDE_TRANSFORM);
        self
    }

    /// Sets `Transform::TRANSLATE_Z`.
    pub const fn translate_z(mut self, px: f32) -> Self {
        self.buf = set_prop(self.buf, Transform::TRANSLATE_Z, sanitize_f32(px).to_bits());
        self.extra_mask = self.extra_mask.or_bits(OVERRIDE_TRANSFORM);
        self
    }

    /// Sets `Transform::SCALE_X`.
    pub const fn scale_x(mut self, s: f32) -> Self {
        self.buf = set_prop(self.buf, Transform::SCALE_X, sanitize_f32(s).to_bits());
        self.extra_mask = self.extra_mask.or_bits(OVERRIDE_TRANSFORM);
        self
    }

    /// Sets `Transform::SCALE_Y`.
    pub const fn scale_y(mut self, s: f32) -> Self {
        self.buf = set_prop(self.buf, Transform::SCALE_Y, sanitize_f32(s).to_bits());
        self.extra_mask = self.extra_mask.or_bits(OVERRIDE_TRANSFORM);
        self
    }

    /// Sets `Transform::ROTATE_DEG`.
    pub const fn rotate_deg(mut self, deg: f32) -> Self {
        self.buf = set_prop(self.buf, Transform::ROTATE_DEG, sanitize_f32(deg).to_bits());
        self.extra_mask = self.extra_mask.or_bits(OVERRIDE_TRANSFORM);
        self
    }

    /// Sets `Transform::ROTATE_X`.
    pub const fn rotate_x(mut self, deg: f32) -> Self {
        self.buf = set_prop(self.buf, Transform::ROTATE_X, sanitize_f32(deg).to_bits());
        self.extra_mask = self.extra_mask.or_bits(OVERRIDE_TRANSFORM);
        self
    }

    /// Sets `Transform::ROTATE_Y`.
    pub const fn rotate_y(mut self, deg: f32) -> Self {
        self.buf = set_prop(self.buf, Transform::ROTATE_Y, sanitize_f32(deg).to_bits());
        self.extra_mask = self.extra_mask.or_bits(OVERRIDE_TRANSFORM);
        self
    }

    /// Sets `Transform::SKEW_X`.
    pub const fn skew_x(mut self, deg: f32) -> Self {
        self.buf = set_prop(self.buf, Transform::SKEW_X, sanitize_f32(deg).to_bits());
        self.extra_mask = self.extra_mask.or_bits(OVERRIDE_TRANSFORM);
        self
    }

    /// Sets `Transform::SKEW_Y`.
    pub const fn skew_y(mut self, deg: f32) -> Self {
        self.buf = set_prop(self.buf, Transform::SKEW_Y, sanitize_f32(deg).to_bits());
        self.extra_mask = self.extra_mask.or_bits(OVERRIDE_TRANSFORM);
        self
    }

    /// Sets `Transform::ORIGIN_X` and `Transform::ORIGIN_Y`.
    pub const fn transform_origin(mut self, ox: f32, oy: f32) -> Self {
        self.buf = set_prop(self.buf, Transform::ORIGIN_X, sanitize_f32(ox).to_bits());
        self.buf = set_prop(self.buf, Transform::ORIGIN_Y, sanitize_f32(oy).to_bits());
        self.extra_mask = self.extra_mask.or_bits(OVERRIDE_TRANSFORM);
        self
    }

    /// Sets `Transform::PERSPECTIVE`.
    pub const fn perspective(mut self, px: f32) -> Self {
        self.buf = set_prop(self.buf, Transform::PERSPECTIVE, sanitize_non_neg(px).to_bits());
        self.extra_mask = self.extra_mask.or_bits(OVERRIDE_TRANSFORM);
        self
    }

    /// Sets `Transform::PERSPECTIVE_ORIGIN_X` and `Transform::PERSPECTIVE_ORIGIN_Y`.
    pub const fn perspective_origin(mut self, ox: f32, oy: f32) -> Self {
        self.buf = set_prop(self.buf, Transform::PERSPECTIVE_ORIGIN_X, sanitize_f32(ox).to_bits());
        self.buf = set_prop(self.buf, Transform::PERSPECTIVE_ORIGIN_Y, sanitize_f32(oy).to_bits());
        self.extra_mask = self.extra_mask.or_bits(OVERRIDE_TRANSFORM);
        self
    }

    /// Sets `Transform::TRANSFORM_STYLE`.
    pub const fn transform_style(mut self, v: TransformStyle) -> Self {
        self.buf = set_prop(self.buf, Transform::TRANSFORM_STYLE, v as u32);
        self.extra_mask = self.extra_mask.or_bits(OVERRIDE_TRANSFORM);
        self
    }

    /// Sets `Transform::BACKFACE_VISIBILITY`.
    pub const fn backface_visibility(mut self, v: BackfaceVisibility) -> Self {
        self.buf = set_prop(self.buf, Transform::BACKFACE_VISIBILITY, v as u32);
        self.extra_mask = self.extra_mask.or_bits(OVERRIDE_TRANSFORM);
        self
    }
}

#[cfg(test)]
mod tests {
    use nativeview_store::{FlatResource, RowPatch, ValidatedWords};
    use nativeview_tables::tables::HitOutset;

    use crate::payload::decode::decode_patch_to_typed_style;
    use crate::ConstStyleBuilder;

    #[test]
    fn const_style_builder_hit_outset_matches_hit_outset_clamp_px() {
        const B1: ConstStyleBuilder = ConstStyleBuilder::new().hit_outset(
            f32::NAN,
            f32::NEG_INFINITY,
            f32::INFINITY,
            0.5_f32.next_down(),
        );
        const W1: [u32; B1.word_len()] = B1.write_into();
        let v1 = RowPatch::view(ValidatedWords::<RowPatch>::try_new(&W1).expect("valid patch 1"));
        assert_eq!(
            decode_patch_to_typed_style(v1, None).hit_outset_value(),
            Some(HitOutset { top: 0, right: 0, bottom: 0, left: 0 })
        );

        const B2: ConstStyleBuilder =
            ConstStyleBuilder::new().hit_outset(0.5, 300.0, 254.5, -12.0);
        const W2: [u32; B2.word_len()] = B2.write_into();
        let v2 = RowPatch::view(ValidatedWords::<RowPatch>::try_new(&W2).expect("valid patch 2"));
        assert_eq!(
            decode_patch_to_typed_style(v2, None).hit_outset_value(),
            Some(HitOutset { top: 1, right: 255, bottom: 255, left: 0 })
        );
    }
}
