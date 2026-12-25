//! Generic, module-free C-ABI intrinsic leaf-measurement hook (`NvLeafMeasureInput`,
//! `NvRuntimeMeasureLeafFn`, `NvRuntimeMeasureLeafTextFn`) for
//! [`super::NvRuntimeApi::set_leaf_measurer`].

use core::ffi::c_void;
use core::mem::{align_of, offset_of, size_of};

use nativeview_abi_macros::{abi_callbacks, abi_consts, NvAbi};

use crate::id::NodeId;
use crate::value::NvStrSlice;

abi_consts! {
    pub(super) const LEAF_MEASURE_CONSTS;

    /// `NvLeafMeasureInput::{avail_width_kind, avail_height_kind}`: definite constraint in points.
    pub const NV_AVAIL_SPACE_DEFINITE: u8 = 0;
    /// `NvLeafMeasureInput::{avail_width_kind, avail_height_kind}`: min-content probe.
    pub const NV_AVAIL_SPACE_MIN_CONTENT: u8 = 1;
    /// `NvLeafMeasureInput::{avail_width_kind, avail_height_kind}`: max-content (unconstrained) probe.
    pub const NV_AVAIL_SPACE_MAX_CONTENT: u8 = 2;

    /// `NvLeafMeasureInput::flags`: node owns at least one visual (non-`Display::None`) child.
    pub const NV_LEAF_MEASURE_HAS_VISUAL_CHILDREN: u32 = 1 << 0;
    /// `NvLeafMeasureInput::flags`: node explicitly authored `Typography::font_size`.
    pub const NV_LEAF_MEASURE_FONT_SIZE_EXPLICIT: u32 = 1 << 1;
    /// `NvLeafMeasureInput::flags`: node explicitly authored `Typography::font_weight`.
    pub const NV_LEAF_MEASURE_FONT_WEIGHT_EXPLICIT: u32 = 1 << 2;
}

abi_callbacks! {
    pub(super) const LEAF_MEASURE_CALLBACKS;

    /// Measures UTF-8 `text` using the surface's active `TextMeasurer` with the leaf's resolved
    /// typography overridden by `font_size` (`> 0`) and `font_weight` (`100..=900`), constrained
    /// to `max_width` (`INFINITY` when unconstrained). Zero heap allocations; valid only during
    /// the enclosing [`NvRuntimeMeasureLeafFn`] call.
    pub type NvRuntimeMeasureLeafTextFn = unsafe extern "C" fn(
        text_ctx: *mut c_void,
        text: NvStrSlice,
        font_size: f32,
        font_weight: u16,
        max_width: f32,
        out_width: *mut f32,
        out_height: *mut f32,
    );

    /// Host-provided intrinsic leaf-measurement callback registered per `table_key` via
    /// [`super::NvRuntimeApi::set_leaf_measurer`]; invoked on the owner thread during layout.
    ///
    /// Returns non-zero and writes content-box `(out_width, out_height)` in logical points when
    /// this hook measures the leaf; returns `0` to defer to the next hook or default sizing.
    pub type NvRuntimeMeasureLeafFn = unsafe extern "C" fn(
        ctx: *mut c_void,
        input: *const NvLeafMeasureInput,
        out_width: *mut f32,
        out_height: *mut f32,
    ) -> u32;
}

/// Zero-copy leaf-measurement context handed to [`NvRuntimeMeasureLeafFn`] during layout.
#[repr(C)]
#[derive(Debug, Clone, Copy, NvAbi)]
#[nativeview_abi(size_64 = 96)]
pub struct NvLeafMeasureInput {
    /// Leaf node being measured.
    #[nativeview_abi(offset64 = 0)]
    pub node_id: NodeId,
    /// Bitmask of `NV_LEAF_MEASURE_*` flags (`HAS_VISUAL_CHILDREN`, explicit typography flags).
    #[nativeview_abi(offset64 = 4)]
    pub flags: u32,
    /// Definite content-box width known by layout (`NaN` when unconstrained).
    #[nativeview_abi(offset64 = 8)]
    pub known_width: f32,
    /// Definite content-box height known by layout (`NaN` when unconstrained).
    #[nativeview_abi(offset64 = 12)]
    pub known_height: f32,
    /// Available horizontal space in points when `avail_width_kind == NV_AVAIL_SPACE_DEFINITE` (`0.0` otherwise).
    #[nativeview_abi(offset64 = 16)]
    pub avail_width: f32,
    /// Available vertical space in points when `avail_height_kind == NV_AVAIL_SPACE_DEFINITE` (`0.0` otherwise).
    #[nativeview_abi(offset64 = 20)]
    pub avail_height: f32,
    /// Sum of explicit positive point `padding_left + padding_right` from `Layout`.
    #[nativeview_abi(offset64 = 24)]
    pub padding_x: f32,
    /// Sum of explicit positive point `padding_top + padding_bottom` from `Layout`.
    #[nativeview_abi(offset64 = 28)]
    pub padding_y: f32,
    /// Explicit positive `Visual::border_width` (`0.0` when unset).
    #[nativeview_abi(offset64 = 32)]
    pub border_width: f32,
    /// Explicit CSS `aspect-ratio` (`width / height`, `NaN` when unset).
    #[nativeview_abi(offset64 = 36)]
    pub aspect_ratio: f32,
    /// Node's explicit `Typography::font_size` when `NV_LEAF_MEASURE_FONT_SIZE_EXPLICIT` is set, else resolved inherited font size.
    #[nativeview_abi(offset64 = 40)]
    pub font_size: f32,
    /// Number of 32-bit words in `row_words` (matching the registered table's row stride).
    #[nativeview_abi(offset64 = 44)]
    pub row_word_count: u32,
    /// Node's explicit `Typography::font_weight` when `NV_LEAF_MEASURE_FONT_WEIGHT_EXPLICIT` is set, else resolved inherited weight.
    #[nativeview_abi(offset64 = 48)]
    pub font_weight: u16,
    /// `NV_AVAIL_SPACE_*` discriminator for `avail_width`.
    #[nativeview_abi(offset64 = 50)]
    pub avail_width_kind: u8,
    /// `NV_AVAIL_SPACE_*` discriminator for `avail_height`.
    #[nativeview_abi(offset64 = 51)]
    pub avail_height_kind: u8,
    /// Reserved alignment padding (`0`).
    #[nativeview_abi(offset64 = 52)]
    pub _reserved: u32,
    /// Borrowed zero-copy slice of the leaf's row in the registered table (`row_word_count` words).
    #[nativeview_abi(offset64 = 56)]
    pub row_words: *const u32,
    /// Borrowed UTF-8 store text slab for decoding `Str` word fields via `(offset, len)` with zero allocations.
    #[nativeview_abi(offset64 = 64)]
    pub text_slab: NvStrSlice,
    /// Opaque context pointer passed to `measure_text`.
    #[nativeview_abi(offset64 = 80)]
    pub measure_text_ctx: *mut c_void,
    /// Optional runtime text-measurement callback invoking the surface's active `TextMeasurer`.
    #[nativeview_abi(offset64 = 88)]
    pub measure_text: Option<NvRuntimeMeasureLeafTextFn>,
}

const _: () = {
    assert!(align_of::<NvLeafMeasureInput>() == align_of::<*const u8>());
    assert!(offset_of!(NvLeafMeasureInput, node_id) == 0);
    assert!(offset_of!(NvLeafMeasureInput, flags) == 4);
    assert!(offset_of!(NvLeafMeasureInput, known_width) == 8);
    assert!(offset_of!(NvLeafMeasureInput, row_word_count) == 44);
    assert!(offset_of!(NvLeafMeasureInput, font_weight) == 48);
    assert!(offset_of!(NvLeafMeasureInput, avail_width_kind) == 50);
    assert!(offset_of!(NvLeafMeasureInput, avail_height_kind) == 51);
    assert!(offset_of!(NvLeafMeasureInput, row_words) == 56);
    assert!(offset_of!(NvLeafMeasureInput, text_slab) == 56 + size_of::<*const u8>());
    assert!(
        offset_of!(NvLeafMeasureInput, measure_text_ctx)
            == 56 + size_of::<*const u8>() + size_of::<NvStrSlice>()
    );
    assert!(
        offset_of!(NvLeafMeasureInput, measure_text)
            == 56 + 2 * size_of::<*const u8>() + size_of::<NvStrSlice>()
    );
    assert!(size_of::<NvLeafMeasureInput>() == 56 + 3 * size_of::<*const u8>() + size_of::<NvStrSlice>());
};
