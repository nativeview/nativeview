//! High-craft UI/UX components composing over `nativeview_primitives::craft` with strictly public
//! imports (`[INV:ui-components-public-imports]`).

pub mod blur_morph;
pub mod collapse_card;
pub mod error_message;
pub mod hex_color;
pub mod inline_edit;
pub mod marquee;
#[cfg(feature = "image")]
pub mod media_header;
pub mod natural_date;
pub mod optical;
pub mod paste_intent;
pub mod policy;
pub mod pull_to_refresh;
pub mod scroll_landmark;
pub mod smart_text;
pub mod truncate;

pub use blur_morph::{
    BlurSwap, ButtonToInputMorph, ProgressiveBlurEdge, blur_swap_keyed, use_morph_input_focus,
    use_morph_input_inert,
};
pub use collapse_card::CollapseCard;
pub use error_message::ErrorMessage;
pub use hex_color::{HexColorChip, HexColorInlineText};
#[cfg(feature = "text-input")]
pub use inline_edit::InlineEdit;
pub use inline_edit::{
    InlineEditAction, InlineEditBlurBehavior, InlineEditHandle, InlineEditState, use_inline_edit,
};
pub use marquee::Marquee;
#[cfg(feature = "image")]
pub use media_header::{
    CoverWashPalette, DEFAULT_NEUTRAL_DOMINANT, MediaHeader, MediaHeaderWashColors,
    MediaWashSource, PixelFormat, PolarityWash, cover_wash_from_color,
    extract_cover_wash_from_image, extract_cover_wash_palette,
    resolve_media_header_gradient_angle, resolve_media_header_wash,
};
pub use nativeview_primitives::craft::{
    BadgeAnchorOffset, BadgeCorner, BadgePlacementConfig, BlurEdgeSide, BlurSwapConfig,
    BlurSwapSample, BlurSwapState, ButtonToInputConfig, ButtonToInputState, CivilDate,
    CivilWeekday, CollapseCardHandle, CollapseCardPhase, CollapseCardState, ComposerEnterAction,
    ComposerEnterMode, ControlCursorRole, CursorPolicy, DEFAULT_MARQUEE_SPEED_PX_PER_SEC,
    DateLocale, ErrorLivePoliteness, ErrorPlacement, FSI, FontCapMetrics, GraphemeIter,
    HexSegmentIter, HexTextSegment, HexTokenIter, HexTokenSpan, IconShapeKind, LRI,
    LogoDimensions, LogoOpticalConfig, MAX_PROGRESSIVE_BLUR_BANDS, MarqueeController,
    MaxLengthGuard, MaxLengthOutcome, MiddleTruncateConfig,
    MiddleTruncateParts, MorphFrame, MorphPhase, NaturalDateKind, NaturalDateMatch, OpticalOffset,
    PDI, ParsedHexColor, PasteEntry, PasteIntentController, PasteIntentKind, PasteInterceptOutcome,
    PasteWithIntentHandle, PlaceholderFieldKind, ProgressiveBlurBand, ProgressiveBlurConfig,
    ProgressiveBlurLayout, PullDecision, PullPhase, PullToRefreshConfig, PullToRefreshHandle,
    PullToRefreshState, RefreshId, RefreshSnapshot, RefreshUndoStore, ResolvedLogoBox,
    ScrollLandmarkAction, ScrollLandmarkConfig, ScrollLandmarkHandle, ScrollLandmarkMode,
    ScrollLandmarkState, SmartReplaceResult, SmartTransformConfig, StructuredError, SubmitAttempt,
    SubmitFlightGuard, SubmitFlightHandle, SubmitShakeConfig, SubmitShakeState, SubmitTicket,
    TextBoxTrimAdjustment, TextBoxTrimMode, UrlIntentSlice, apply_smart_transforms,
    civil_from_days as craft_civil_from_days, compute_badge_anchor, compute_logo_optical_size,
    compute_progressive_blur_bands, compute_text_box_trim, contrast_safe_swatch_border,
    contrast_safe_swatch_border_with_tokens, days_from_civil as craft_days_from_civil,
    days_in_month as craft_days_in_month, derive_name_placeholder, detect_pasted_url,
    detect_smart_transform, end_of_week_for, format_middle_truncated, grapheme_count,
    icon_button_padding_asymmetry, icon_optical_offset, is_composing_event, is_composing_flags,
    is_composing_key, is_inside_fenced_code_block, is_inside_inline_code, is_leap_year,
    is_secret_field_key, middle_truncate_parts, middle_truncate_to_width, next_grapheme_end,
    normalize_cut, normalize_paste, parse_hex_color, parse_natural_date,
    parse_natural_date_with_week_start, progressive_blur_velocity_scale, provide_cursor_policy,
    resolve_composer_enter, scan_hex_color_tokens, should_allow_pull, should_handle_enter,
    split_hex_color_segments, start_of_week_for, text_box_trim_style, use_collapse_card,
    use_cursor_policy, use_marquee, use_paste_with_intent, use_pull_to_refresh,
    use_scroll_landmark,
    use_submit_flight_guard, write_error_announcement, write_middle_truncated_into,
};
pub use natural_date::{
    NaturalDatePreviewChip, from_calendar_date, parse_natural_calendar_date, to_calendar_date,
};
pub use optical::{BadgePlacement, LogoOpticalItem, LogoOpticalRow, OpticalIconFrame};
pub use paste_intent::PasteUrlPreviewCard;
pub use policy::{
    CapTrimText, CursorPolicyProvider, cap_metrics_for_font_stack, text_box_trim_for_type_style,
};
pub use pull_to_refresh::PullToRefresh;
pub use scroll_landmark::ScrollLandmark;
pub use smart_text::ComposerEnterHint;
pub use truncate::{MiddleTruncate, TextWidthMeasurerFn, provide_text_width_measurer};
