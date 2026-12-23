//! Experimental opt-in compiler from `native-view-engine` (`NvSceneView`) to Apple
//! `0xD1561A71` `.chrono-timeline` `DisplayList` Protobuf archives for SpringBoard's
//! `_ArchivedViewHost`.
//!
//! Strictly opt-in and never linked into App Store builds (`NativeViewWidgetsProviderApple`
//! and `NativeViewWidgetsHostApple` have zero dependency on this crate).

#![cfg_attr(doctest, doc = include_str!("../README.md"))]
pub mod archive;
pub mod bplist;
pub mod compiler;
pub mod display_list;
pub mod effects;
pub mod error;
#[cfg(feature = "layout")]
pub mod layout_publish;
pub mod manifest;
pub mod png;
pub mod proto;
pub mod scene_tables;
pub mod vectors;

pub use archive::{ArchiveEntry, FileArchiveReader, FileArchiveWriter, CHRONO_ARCHIVE_MAGIC};
pub use bplist::{decode_bplist, encode_bplist, PlistValue};
pub use compiler::{
    splice_archive_with, ChronoArchiveCompiler, ChronoCompileOptions, CompiledState,
};
pub use display_list::{
    encode_archived_state, encode_display_list, encode_platform_font_chunk, ColorHdr, DlContent,
    DlEffect, DlEffectAnimation, DlFilter, DlFilterMask, DlImage, DlItem, DlItemValue, DlPaint,
    DlPath, DlPathSet, DlPathSetElement, DlSdfGroupLayer, DlSdfGroupType, DlSdfShape, DlSdfStyle,
    DlText, DlTextAlign, DlTiming, GradientStop, RbPathBuilder, RbStrokeStyle, Rect, ShadowStyle,
    Vec2, PROP_ARCHIVES_INTERACTIVE_CONTROLS, PROP_FOREGROUND_LAYER, PROP_IGNORES_EVENTS,
    PROP_PRIVACY_SENSITIVE,
};
pub use effects::{
    ChronoEffect, CHRONO_EFFECT_LIVE_BACKDROP, CHRONO_EFFECT_METABALL_GROUP,
    CHRONO_EFFECT_TRANSFORM_3D, CHRONO_EFFECT_VARIABLE_BLUR,
};
pub use error::ChronoError;
#[cfg(feature = "layout")]
pub use layout_publish::ChronoAppHost;
pub use manifest::{
    decode_stable_identity_map, encode_archivable_button_intent_chunk,
    encode_archivable_link_chunk, encode_archivable_toggle_intent_chunk,
    encode_content_layer_tag_chunk, encode_stable_identity_map, encode_widget_url_chunk,
    ArchiveJsonMetadata, ArchiveStateSlot, ArchiveTemplate, StableIdentityEntry, WidgetRenderMode,
    IOS27_ARCHIVE_MAJOR_VERSION, LN_ACTION_ID_SENTINEL, LN_ACTION_PAYLOAD_SENTINEL,
};
pub use png::{encode_rgba_png, generate_vertical_alpha_mask_png};
pub use proto::{ProtoField, ProtoReader, ProtoWriter, WireType};
pub use scene_tables::{EmptyResources, ResolvedTypography, ResourceLookup, SceneCursor};
