//! Widget-specific `NvTable` definitions (`WidgetStyle`, `WidgetAction`) and canonical
//! `WidgetActionPayload` `FlatResource`.

use nativeview_codec::NvCodec;
use nativeview_hash::Key64;
use nativeview_store::{FlatResource, NodeId, NvTable, Res, Str, Transaction, ValidatedWords, WordEnum};

/// Maximum serialized byte length of a [`WidgetActionPayload`] (`4 KiB`, matching `MAX_OP_BYTES`).
pub const MAX_ACTION_PAYLOAD_BYTES: usize = 4_096;

/// `WidgetStyle::flags` bit: opt the node into iOS 18+ accented/tinted rendering.
pub const WIDGET_STYLE_ACCENTABLE: u8 = 1 << 0;
/// `WidgetStyle::flags` bit: redact the node when the device Lock Screen is locked.
pub const WIDGET_STYLE_PRIVACY_SENSITIVE: u8 = 1 << 1;
/// `WidgetStyle::flags` bit: match corner radius to the enclosing OS widget container shape.
pub const WIDGET_STYLE_CONTAINER_RELATIVE_SHAPE: u8 = 1 << 2;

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

/// Wire payload codec identifier carried in [`WidgetAction::codec`].
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, WordEnum, NvCodec)]
pub enum WidgetActionCodec {
    #[default]
    NvCodec = 0,
    RpcCbor = 1,
}

/// Sparse widget-only rendering hints (`nv.widget.style`, 1 word = 4 B).
///
/// Separate from core `nv.adaptive_paint` so `nativeview-ui` stays zero-dependency on `nativeview-widgets`.
#[derive(NvTable)]
#[nv_table(name = "nv.widget.style", storage = "sparse", flags = "publish")]
pub struct WidgetStyle {
    /// Bitmask of `WIDGET_STYLE_*` flags (`ACCENTABLE | PRIVACY_SENSITIVE | CONTAINER_RELATIVE_SHAPE`).
    #[effect(paint)]
    pub style_flags: u8,
    /// Image accent rendering mode in tinted/accented widget surfaces.
    #[effect(paint)]
    pub image_accent_mode: ImageAccentMode,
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
        if raw_le_bytes.len() < 4 || !raw_le_bytes.len().is_multiple_of(4) {
            return None;
        }
        let len_bytes: [u8; 4] = raw_le_bytes[0..4].try_into().ok()?;
        let byte_len = u32::from_le_bytes(len_bytes) as usize;
        if byte_len > MAX_ACTION_PAYLOAD_BYTES {
            return None;
        }
        let expected_total = 4 + byte_len.div_ceil(4) * 4;
        if raw_le_bytes.len() != expected_total {
            return None;
        }
        let pad_slice = &raw_le_bytes[4 + byte_len..];
        if pad_slice.iter().any(|&b| b != 0) {
            return None;
        }
        Some(&raw_le_bytes[4..4 + byte_len])
    }
    /// Encodes a borrowed payload slice directly into `u32` words without allocating a `Vec<u8>`.
    #[inline]
    pub fn write_slice_words(bytes: &[u8], out: &mut Vec<u32>) -> bool {
        if bytes.len() > MAX_ACTION_PAYLOAD_BYTES {
            return false;
        }
        let Ok(byte_len) = u32::try_from(bytes.len()) else {
            return false;
        };
        let word_count = bytes.len().div_ceil(4);
        out.reserve(1 + word_count);
        out.push(byte_len);
        for chunk in bytes.chunks(4) {
            let mut word = [0u8; 4];
            word[..chunk.len()].copy_from_slice(chunk);
            out.push(u32::from_le_bytes(word));
        }
        true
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
    pub action_flags: u8,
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

/// Ergonomic value builder for writing [`WidgetStyle`] rows into a `NodeStore` transaction.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct WidgetStyleRow {
    pub flags: u8,
    pub image_accent_mode: ImageAccentMode,
}

impl WidgetStyleRow {
    #[inline]
    pub const fn new() -> Self {
        Self {
            flags: 0,
            image_accent_mode: ImageAccentMode::Auto,
        }
    }

    #[inline]
    pub const fn accentable(mut self, enabled: bool) -> Self {
        if enabled {
            self.flags |= WIDGET_STYLE_ACCENTABLE;
        } else {
            self.flags &= !WIDGET_STYLE_ACCENTABLE;
        }
        self
    }

    #[inline]
    pub const fn privacy_sensitive(mut self, enabled: bool) -> Self {
        if enabled {
            self.flags |= WIDGET_STYLE_PRIVACY_SENSITIVE;
        } else {
            self.flags &= !WIDGET_STYLE_PRIVACY_SENSITIVE;
        }
        self
    }

    #[inline]
    pub const fn container_relative_shape(mut self, enabled: bool) -> Self {
        if enabled {
            self.flags |= WIDGET_STYLE_CONTAINER_RELATIVE_SHAPE;
        } else {
            self.flags &= !WIDGET_STYLE_CONTAINER_RELATIVE_SHAPE;
        }
        self
    }

    #[inline]
    pub const fn image_accent_mode(mut self, mode: ImageAccentMode) -> Self {
        self.image_accent_mode = mode;
        self
    }

    /// Writes this row onto `node` inside `tx`.
    #[inline]
    pub fn write(tx: &mut Transaction<'_>, node: NodeId, row: &Self) {
        tx.edit::<WidgetStyle>(node)
            .style_flags(row.flags)
            .image_accent_mode(row.image_accent_mode);
    }
}

/// Ergonomic value builder for writing [`WidgetAction`] rows into a `NodeStore` transaction.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WidgetActionRow {
    pub action_id: u64,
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
        action_id: u64,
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
            .action_id(action_id)
            .action_schema_hash(schema_hash)
            .action_flags(flags)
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
    assert!(<WidgetStyle as NvTable>::DESC.words() == 1);
    assert!(<WidgetAction as NvTable>::DESC.words() == 8);
    assert!(WidgetActionCodec::NvCodec as u8 == WIDGET_ACTION_CODEC_NV_CODEC);
    assert!(WidgetActionCodec::RpcCbor as u8 == WIDGET_ACTION_CODEC_RPC_CBOR);
};
