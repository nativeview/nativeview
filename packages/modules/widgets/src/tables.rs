//! Widget-specific `NvTable` definitions (`WidgetStyle`, `WidgetAction`) and canonical
//! `WidgetActionPayload` `FlatResource`.

use core::fmt;

use nativeview_codec::{read_flat_op_padded_bytes, write_flat_op_bytes_words, NvCodec};
use nativeview_hash::Key64;
use nativeview_store::{
    word_newtype, FlatResource, NodeId, NvTable, Res, Str, Transaction, ValidatedWords, WordEnum,
};

use crate::domain::WidgetActionId;

/// Maximum serialized byte length of a [`WidgetActionPayload`] (`4 KiB`, matching `MAX_OP_BYTES`).
pub const MAX_ACTION_PAYLOAD_BYTES: usize = 4_096;

/// Maximum animation duration in milliseconds honored by WidgetKit Live Activities (Apple 2 s cap).
pub const MAX_WIDGET_ANIM_DURATION_MS: u16 = 2_000;

/// `WidgetStyle::flags` bit: opt the node into iOS 18+ accented/tinted rendering.
pub const WIDGET_STYLE_ACCENTABLE: u8 = 1 << 0;
/// `WidgetStyle::flags` bit: redact the node when the device Lock Screen is locked.
pub const WIDGET_STYLE_PRIVACY_SENSITIVE: u8 = 1 << 1;
/// `WidgetStyle::flags` bit: match corner radius to the enclosing OS widget container shape.
pub const WIDGET_STYLE_CONTAINER_RELATIVE_SHAPE: u8 = 1 << 2;
/// `WidgetStyle::flags` bit: render digits with fixed-width tabular metrics (`.monospacedDigit()`).
pub const WIDGET_STYLE_MONOSPACED_DIGIT: u8 = 1 << 3;

/// `WidgetAction::flags` bit: action expects a runtime `bool` toggle target value from the OS host.
pub const WIDGET_ACTION_TAKES_TOGGLE_BOOL: u8 = 1 << 0;
/// `WidgetAction::flags` bit: activating the control opens the containing app at `route`.
pub const WIDGET_ACTION_OPENS_APP: u8 = 1 << 1;

/// `WidgetAction::codec` discriminant: canonical `nativeview-codec` binary arguments.
pub const WIDGET_ACTION_CODEC_NV_CODEC: u8 = 0;
/// `WidgetAction::codec` discriminant: `nativeview-rpc` CBOR procedure arguments.
pub const WIDGET_ACTION_CODEC_RPC_CBOR: u8 = 1;

/// Controls how widget images/icons respond to OS accented/tinted rendering modes (iOS 18+).
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, WordEnum, NvCodec)]
pub enum ImageAccentMode {
    #[default]
    Auto = 0,
    FullColor = 1,
    Desaturated = 2,
    Accented = 3,
    AccentedDesaturated = 4,
}

/// Controls how widget text/symbol content morphs across timeline and Live Activity updates
/// (maps to SwiftUI `.contentTransition(...)`).
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, WordEnum, NvCodec)]
pub enum WidgetContentTransition {
    #[default]
    Default = 0,
    Identity = 1,
    Interpolate = 2,
    NumericText = 3,
    NumericTextCountdown = 4,
    Opacity = 5,
}

/// Controls how a widget node animates on insertion and removal across Live Activity updates
/// (maps to SwiftUI `.transition(...)`).
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, WordEnum, NvCodec)]
pub enum WidgetPresenceTransition {
    #[default]
    Default = 0,
    Identity = 1,
    Opacity = 2,
    Scale = 3,
    MoveLeading = 4,
    MoveTrailing = 5,
    MoveTop = 6,
    MoveBottom = 7,
    PushLeading = 8,
    PushTrailing = 9,
    BlurReplace = 10,
}

/// Compact animation curve hint for widget/Live Activity state transitions when `nv.motion` is not
/// attached (`Default` inherits platform default `.smooth`).
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, WordEnum, NvCodec)]
pub enum WidgetAnimCurve {
    #[default]
    Default = 0,
    Linear = 1,
    EaseIn = 2,
    EaseOut = 3,
    EaseInOut = 4,
    SpringSnappy = 5,
    SpringGentle = 6,
    SpringBouncy = 7,
}

/// Wire payload codec identifier carried in [`WidgetAction::codec`].
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, WordEnum, NvCodec)]
pub enum WidgetActionCodec {
    #[default]
    NvCodec = 0,
    RpcCbor = 1,
}

word_newtype! {
    /// Typed bitmask of `WIDGET_STYLE_*` flags stored in [`WidgetStyle::style_flags`].
    pub struct WidgetStyleFlags(pub u8);
}

impl WidgetStyleFlags {
    /// Empty widget style flag set (`0`).
    pub const EMPTY: Self = Self(0);

    /// Returns the raw `u8` bitmask.
    #[inline]
    pub const fn raw(self) -> u8 {
        self.0
    }

    /// Returns the raw `u8` bitmask.
    #[inline]
    pub const fn get(self) -> u8 {
        self.0
    }
}

word_newtype! {
    /// Typed state transition animation duration in milliseconds stored in [`WidgetStyle::anim_duration_ms`].
    pub struct WidgetAnimDurationMs(pub u16);
}

impl WidgetAnimDurationMs {
    /// Platform default animation duration (`0`).
    pub const ZERO: Self = Self(0);

    /// Returns the duration in milliseconds.
    #[inline]
    pub const fn raw(self) -> u16 {
        self.0
    }

    /// Returns the duration in milliseconds.
    #[inline]
    pub const fn get(self) -> u16 {
        self.0
    }
}

impl fmt::Display for WidgetAnimDurationMs {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.fmt(f)
    }
}

word_newtype! {
    /// Typed bitmask of `WIDGET_ACTION_*` flags stored in [`WidgetAction::action_flags`].
    pub struct WidgetActionFlags(pub u8);
}

impl WidgetActionFlags {
    /// Empty widget action flag set (`0`).
    pub const EMPTY: Self = Self(0);

    /// Returns the raw `u8` bitmask.
    #[inline]
    pub const fn raw(self) -> u8 {
        self.0
    }

    /// Returns the raw `u8` bitmask.
    #[inline]
    pub const fn get(self) -> u8 {
        self.0
    }
}

/// Sparse widget-only rendering hints (`nv.widget.style`, 4 words = 16 B).
///
/// Separate from core `nv.adaptive_paint` so `nativeview-ui` stays zero-dependency on `nativeview-widgets`.
#[derive(NvTable)]
#[nv_table(name = "nv.widget.style", storage = "sparse", flags = "publish")]
pub struct WidgetStyle {
    /// Bitmask of `WIDGET_STYLE_*` flags (`ACCENTABLE | PRIVACY_SENSITIVE | CONTAINER_RELATIVE_SHAPE | MONOSPACED_DIGIT`).
    #[effect(paint)]
    pub style_flags: WidgetStyleFlags,
    /// Image accent rendering mode in tinted/accented widget surfaces.
    #[effect(paint)]
    pub image_accent_mode: ImageAccentMode,
    /// Content morphing transition hint for text/numeric/symbol updates.
    #[effect(paint)]
    pub content_transition: WidgetContentTransition,
    /// Presence insertion/removal transition hint for Live Activity updates.
    #[effect(paint)]
    pub presence_transition: WidgetPresenceTransition,
    /// Optional state transition duration in milliseconds (`0` = platform default; clamped `<= 2000` ms).
    #[effect(paint)]
    pub anim_duration_ms: WidgetAnimDurationMs,
    /// Optional state transition timing curve (`Default` inherits platform `.smooth`).
    #[effect(paint)]
    pub anim_curve: WidgetAnimCurve,
    /// Stable structural identity key (`0` = unset) preserved across Live Activity and timeline updates.
    #[effect(paint)]
    pub node_key: u64,
}

/// Canonical length-prefixed flat resource for [`WidgetAction::payload`].
///
/// Word layout: `[byte_len: u32, payload_bytes_le_padded_to_4...]`.
/// Every trailing padding byte in the last `u32` word MUST equal `0`, preventing `ResourceStore`'s
/// 4-byte word granularity from corrupting `NvDecode` or CBOR decoders.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct WidgetActionPayload {
    pub bytes: Vec<u8>,
}

impl WidgetActionPayload {
    /// Creates a new payload resource wrapping `bytes`.
    #[inline]
    pub fn new(bytes: Vec<u8>) -> Self {
        Self { bytes }
    }

    /// Validates a little-endian raw byte buffer (such as one returned by
    /// `nv_widget_batch_resource_payload`) and returns the exact unpadded canonical payload slice.
    pub fn decode_canonical_bytes(raw_le_bytes: &[u8]) -> Option<&[u8]> {
        let mut pos = 0;
        let payload =
            read_flat_op_padded_bytes(raw_le_bytes, &mut pos, MAX_ACTION_PAYLOAD_BYTES as u32).ok()?;
        (pos == raw_le_bytes.len()).then_some(payload)
    }
    /// Encodes a borrowed payload slice directly into `u32` words without allocating a `Vec<u8>`.
    #[inline]
    pub fn write_slice_words(bytes: &[u8], out: &mut Vec<u32>) -> bool {
        write_flat_op_bytes_words(out, bytes, MAX_ACTION_PAYLOAD_BYTES)
    }
}

impl FlatResource for WidgetActionPayload {
    const KIND: Key64 = Key64::of("nv.res.widget_action_payload");
    type View<'a> = &'a [u8];

    fn write_words(&self, out: &mut Vec<u32>) -> bool {
        Self::write_slice_words(&self.bytes, out)
    }

    fn validate(words: &[u32]) -> bool {
        let Some(&byte_len_word) = words.first() else {
            return false;
        };
        let byte_len = byte_len_word as usize;
        if byte_len > MAX_ACTION_PAYLOAD_BYTES {
            return false;
        }
        let expected_words = 1 + byte_len.div_ceil(4);
        if words.len() != expected_words {
            return false;
        }
        let rem = byte_len % 4;
        if rem != 0 {
            let last_word = words[words.len() - 1];
            if (last_word >> (rem * 8)) != 0 {
                return false;
            }
        }
        true
    }

    fn view<'a>(words: ValidatedWords<'a, Self>) -> Self::View<'a> {
        const { assert!(cfg!(target_endian = "little")) };
        let raw = words.as_slice();
        let byte_len = raw[0] as usize;
        let payload_words = &raw[1..];
        // SAFETY: `words` is ingress-validated (`byte_len <= payload_words.len() * 4`) and
        // `target_endian = "little"` is asserted above; `u32` alignment >= `u8` alignment.
        let bytes = unsafe {
            core::slice::from_raw_parts(
                payload_words.as_ptr().cast::<u8>(),
                core::mem::size_of_val(payload_words),
            )
        };
        &bytes[..byte_len]
    }
}

/// Sparse interactive widget action descriptor (`nv.widget.action`, 8 words = 32 B).
///
/// All fields carry `#[effect(events)]` so attaching or updating widget actions never triggers
/// layout or paint invalidation.
#[derive(NvTable)]
#[nv_table(name = "nv.widget.action", storage = "sparse", flags = "publish")]
pub struct WidgetAction {
    /// Deterministic `xxh64(NAME)` identifier matching `WidgetActionRouter`.
    #[effect(events)]
    pub action_id: u64,
    /// Compile-time argument schema fingerprint verified before payload decoding.
    #[effect(events)]
    pub action_schema_hash: u64,
    /// Bitmask of `WIDGET_ACTION_*` flags (`TAKES_TOGGLE_BOOL | OPENS_APP`).
    #[effect(events)]
    pub action_flags: WidgetActionFlags,
    /// Payload codec (`WidgetActionCodec::NvCodec` or `WidgetActionCodec::RpcCbor`).
    #[effect(events)]
    pub codec: WidgetActionCodec,
    /// Optional deep-link or RPC route string.
    #[effect(events)]
    pub route: Str,
    /// Canonical length-prefixed encoded arguments payload.
    #[effect(events)]
    pub payload: Res<WidgetActionPayload>,
}

/// Fluent `WIDGET_STYLE_*` flag builders over the generated [`WidgetStyleValue`].
impl WidgetStyleValue {
    #[inline]
    const fn with_style_flag(mut self, flag: u8, enabled: bool) -> Self {
        if enabled {
            self.style_flags.0 |= flag;
        } else {
            self.style_flags.0 &= !flag;
        }
        self
    }

    /// Sets or clears [`WIDGET_STYLE_ACCENTABLE`].
    #[inline]
    pub const fn accentable(self, enabled: bool) -> Self {
        self.with_style_flag(WIDGET_STYLE_ACCENTABLE, enabled)
    }

    /// Sets or clears [`WIDGET_STYLE_PRIVACY_SENSITIVE`].
    #[inline]
    pub const fn privacy_sensitive(self, enabled: bool) -> Self {
        self.with_style_flag(WIDGET_STYLE_PRIVACY_SENSITIVE, enabled)
    }

    /// Sets or clears [`WIDGET_STYLE_CONTAINER_RELATIVE_SHAPE`].
    #[inline]
    pub const fn container_relative_shape(self, enabled: bool) -> Self {
        self.with_style_flag(WIDGET_STYLE_CONTAINER_RELATIVE_SHAPE, enabled)
    }

    /// Sets or clears [`WIDGET_STYLE_MONOSPACED_DIGIT`].
    #[inline]
    pub const fn monospaced_digit(self, enabled: bool) -> Self {
        self.with_style_flag(WIDGET_STYLE_MONOSPACED_DIGIT, enabled)
    }

    /// Sets the tinted/accented image rendering mode.
    #[inline]
    pub const fn image_accent_mode(mut self, mode: ImageAccentMode) -> Self {
        self.image_accent_mode = mode;
        self
    }

    /// Sets the WidgetKit content morphing transition hint.
    #[inline]
    pub const fn content_transition(mut self, transition: WidgetContentTransition) -> Self {
        self.content_transition = transition;
        self
    }

    /// Sets the WidgetKit insertion/removal presence transition hint.
    #[inline]
    pub const fn presence_transition(mut self, transition: WidgetPresenceTransition) -> Self {
        self.presence_transition = transition;
        self
    }

    /// Sets the state animation duration in milliseconds (`0` = platform default; clamped to
    /// [`MAX_WIDGET_ANIM_DURATION_MS`] = 2000 ms).
    #[inline]
    pub const fn anim_duration_ms(mut self, ms: u16) -> Self {
        self.anim_duration_ms = WidgetAnimDurationMs(if ms > MAX_WIDGET_ANIM_DURATION_MS {
            MAX_WIDGET_ANIM_DURATION_MS
        } else {
            ms
        });
        self
    }

    /// Sets the state animation timing curve hint.
    #[inline]
    pub const fn anim_curve(mut self, curve: WidgetAnimCurve) -> Self {
        self.anim_curve = curve;
        self
    }

    /// Sets the stable structural identity key (`0` clears it).
    #[inline]
    pub const fn node_key(mut self, key: u64) -> Self {
        self.node_key = key;
        self
    }

    /// Sets a deterministic `xxh64` structural identity key derived from `key`.
    #[inline]
    pub const fn node_key_str(self, key: &str) -> Self {
        self.node_key(nativeview_hash::xxh64(key.as_bytes(), 0))
    }
}

/// Ergonomic value builder for writing [`WidgetAction`] rows into a `NodeStore` transaction.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WidgetActionRow {
    pub action_id: WidgetActionId,
    pub schema_hash: u64,
    pub flags: u8,
    pub codec: WidgetActionCodec,
    pub route: String,
    pub payload: Vec<u8>,
}

impl WidgetActionRow {
    /// Writes action fields and a borrowed payload slice directly onto `node` without allocating
    /// an intermediate [`WidgetActionRow`].
    #[allow(clippy::too_many_arguments)]
    pub fn write_parts(
        tx: &mut Transaction<'_>,
        node: NodeId,
        action_id: WidgetActionId,
        schema_hash: u64,
        flags: u8,
        codec: WidgetActionCodec,
        route: &str,
        payload: &[u8],
    ) -> bool {
        if payload.len() > MAX_ACTION_PAYLOAD_BYTES {
            return false;
        }
        tx.edit::<WidgetAction>(node)
            .action_id(action_id.0)
            .action_schema_hash(schema_hash)
            .action_flags(WidgetActionFlags(flags))
            .codec(codec)
            .route(route);
        tx.set_resource_with(node, WidgetAction::PAYLOAD, |out| {
            WidgetActionPayload::write_slice_words(payload, out)
        });
        true
    }

    /// Writes this action row and its deduplicated [`WidgetActionPayload`] resource onto `node`.
    #[inline]
    pub fn write(tx: &mut Transaction<'_>, node: NodeId, row: &Self) -> bool {
        Self::write_parts(
            tx,
            node,
            row.action_id,
            row.schema_hash,
            row.flags,
            row.codec,
            &row.route,
            &row.payload,
        )
    }
}

/// Ensures both widget tables (`nv.widget.style`, `nv.widget.action`) are registered in the
/// global `nativeview-store` static table registry.
#[inline]
pub fn register_widget_tables() {
    let _ = WidgetStyle::slot();
    let _ = WidgetAction::slot();
}

const _: () = {
    assert!(<WidgetStyle as NvTable>::DESC.words() == 4);
    assert!(<WidgetAction as NvTable>::DESC.words() == 8);
    assert!(WidgetActionCodec::NvCodec as u8 == WIDGET_ACTION_CODEC_NV_CODEC);
    assert!(WidgetActionCodec::RpcCbor as u8 == WIDGET_ACTION_CODEC_RPC_CBOR);
};
