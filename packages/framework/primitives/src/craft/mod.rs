//! High-craft, domain-neutral headless UI/UX primitives (`nativeview_primitives::craft`).

pub mod blur_morph;
pub mod collapse_card;
pub mod error_message;
pub mod form;
pub mod hex_color;
pub mod inline_edit;
pub mod marquee;
pub mod natural_date;
pub mod optical;
pub mod paste_intent;
pub mod policy;
pub mod pull_to_refresh;
pub mod scroll_landmark;
pub mod smart_text;
pub mod truncate;

pub use blur_morph::{
    BlurEdgeSide, BlurSwapConfig, BlurSwapSample, BlurSwapState, ButtonToInputConfig,
    ButtonToInputState, MAX_PROGRESSIVE_BLUR_BANDS, MorphFrame, MorphPhase, ProgressiveBlurBand,
    ProgressiveBlurConfig, ProgressiveBlurLayout, compute_progressive_blur_bands,
    progressive_blur_velocity_scale,
};
pub use collapse_card::{
    CollapseCardHandle, CollapseCardPhase, CollapseCardState, use_collapse_card,
};
pub use error_message::{
    ErrorLivePoliteness, ErrorPlacement, StructuredError, write_error_announcement,
};
pub use form::{
    MaxLengthGuard, MaxLengthOutcome, SubmitShakeConfig, SubmitShakeState, is_secret_field_key,
};
pub use hex_color::{
    HexSegmentIter, HexTextSegment, HexTokenIter, HexTokenSpan, ParsedHexColor,
    contrast_safe_swatch_border, contrast_safe_swatch_border_with_tokens, parse_hex_color,
    scan_hex_color_tokens, split_hex_color_segments,
};
pub use inline_edit::{
    InlineEditAction, InlineEditBlurBehavior, InlineEditHandle, InlineEditState, use_inline_edit,
};
pub use marquee::{DEFAULT_MARQUEE_SPEED_PX_PER_SEC, MarqueeController, use_marquee};
pub use natural_date::{
    CivilDate, CivilWeekday, DateLocale, NaturalDateKind, NaturalDateMatch, civil_from_days,
    days_from_civil, days_in_month, end_of_week_for, is_leap_year, parse_natural_date,
    parse_natural_date_with_week_start, start_of_week_for,
};
pub use optical::{
    BadgeAnchorOffset, BadgeCorner, BadgePlacementConfig, IconShapeKind, LogoDimensions,
    LogoOpticalConfig, OpticalOffset, ResolvedLogoBox, compute_badge_anchor,
    compute_logo_optical_size, icon_button_padding_asymmetry, icon_optical_offset,
};
pub use paste_intent::{
    PasteEntry, PasteIntentController, PasteIntentKind, PasteInterceptOutcome,
    PasteWithIntentHandle, UrlIntentSlice, detect_pasted_url, use_paste_with_intent,
};
pub use policy::{
    ControlCursorRole, CursorPolicy, FontCapMetrics, SubmitAttempt, SubmitFlightGuard,
    SubmitFlightHandle, SubmitTicket, TextBoxTrimAdjustment, TextBoxTrimMode,
    compute_text_box_trim, provide_cursor_policy, text_box_trim_style, use_cursor_policy,
    use_submit_flight_guard,
};
pub use pull_to_refresh::{
    PullDecision, PullPhase, PullToRefreshConfig, PullToRefreshHandle, PullToRefreshState,
    RefreshId, RefreshSnapshot, RefreshUndoStore, should_allow_pull, use_pull_to_refresh,
};
pub use scroll_landmark::{
    ScrollLandmarkAction, ScrollLandmarkConfig, ScrollLandmarkHandle, ScrollLandmarkMode,
    ScrollLandmarkState, use_scroll_landmark,
};
pub use smart_text::{
    ComposerEnterAction, ComposerEnterMode, PlaceholderFieldKind, SmartReplaceResult,
    SmartTransformConfig, apply_smart_transforms, derive_name_placeholder, detect_smart_transform,
    is_composing_event, is_composing_flags, is_composing_key, is_inside_fenced_code_block,
    is_inside_inline_code, normalize_cut, normalize_paste, resolve_composer_enter,
    should_handle_enter,
};
pub use truncate::{
    FSI, GraphemeIter, LRI, MiddleTruncateConfig, MiddleTruncateParts, PDI,
    format_middle_truncated, grapheme_count, middle_truncate_parts, middle_truncate_to_width,
    next_grapheme_end, write_middle_truncated_into,
};
