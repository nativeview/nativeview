//! Raw FFI declarations for the `c_api/shim.cpp` wrapper around real React Native Yoga.

use std::ffi::c_void;

use nativeview_abi::schema::{AbiFileDescriptor, AbiRecordDescriptor, NvStructSchema};
use nativeview_abi::{abi_callbacks, NvAbi};
use nativeview_store::Length;
use nativeview_tables::tables::{
    AlignContent, AlignItems, AlignSelf, BoxSizing, Direction, Display, FlexDirection, FlexWrap,
    JustifyContent, LayoutRef, Overflow, Position, ScrollRef, VisualRef,
};

#[repr(C)]
pub struct YGConfig {
    _private: [u8; 0],
}

#[repr(C)]
pub struct YGNode {
    _private: [u8; 0],
}

pub type YGConfigRef = *mut YGConfig;
pub type YGNodeRef = *mut YGNode;

abi_callbacks! {
    pub(crate) const YOGA_ABI_CALLBACKS;

    /// C-ABI callback invoked by Yoga's `YGNodeMeasureFunc` trampoline to measure leaf nodes.
    pub type NvYogaMeasureCb = extern "C" fn(
        user_data: *mut c_void,
        width: f32,
        width_mode: u8,
        height: f32,
        height_mode: u8,
        out_width: *mut f32,
        out_height: *mut f32,
    );
}

/// Callback + user-data pair stored in a Yoga node's context pointer.
#[repr(C)]
#[derive(NvAbi)]
#[nativeview_abi(size_64 = 16)]
pub struct NvYogaMeasureHook {
    /// Leaf-measurement callback invoked by `c_api/shim.cpp`.
    #[nativeview_abi(offset = 0)]
    pub callback: NvYogaMeasureCb,
    /// Opaque Rust state pointer forwarded verbatim to `callback`.
    #[nativeview_abi(offset64 = 8)]
    pub user_data: *mut c_void,
}

/// Core layout style properties packed for `nv_yg_node_apply_layout`.
#[repr(C)]
#[derive(Debug, Clone, Copy, Default, NvAbi)]
#[nativeview_abi(size = 100)]
pub struct NvYogaLayoutProps {
    #[nativeview_abi(offset = 0)]
    pub width_tag: u8,
    #[nativeview_abi(offset = 4)]
    pub width_val: f32,
    #[nativeview_abi(offset = 8)]
    pub height_tag: u8,
    #[nativeview_abi(offset = 12)]
    pub height_val: f32,
    #[nativeview_abi(offset = 16)]
    pub min_width_tag: u8,
    #[nativeview_abi(offset = 20)]
    pub min_width_val: f32,
    #[nativeview_abi(offset = 24)]
    pub min_height_tag: u8,
    #[nativeview_abi(offset = 28)]
    pub min_height_val: f32,
    #[nativeview_abi(offset = 32)]
    pub max_width_tag: u8,
    #[nativeview_abi(offset = 36)]
    pub max_width_val: f32,
    #[nativeview_abi(offset = 40)]
    pub max_height_tag: u8,
    #[nativeview_abi(offset = 44)]
    pub max_height_val: f32,
    #[nativeview_abi(offset = 48)]
    pub flex_direction: u8,
    #[nativeview_abi(offset = 49)]
    pub justify_content: u8,
    #[nativeview_abi(offset = 50)]
    pub align_items: u8,
    #[nativeview_abi(offset = 51)]
    pub _reserved: u8,
    #[nativeview_abi(offset = 52)]
    pub flex_grow: f32,
    #[nativeview_abi(offset = 56)]
    pub flex_shrink: f32,
    #[nativeview_abi(offset = 60)]
    pub row_gap: f32,
    #[nativeview_abi(offset = 64)]
    pub column_gap: f32,
    #[nativeview_abi(offset = 68)]
    pub pad_top: f32,
    #[nativeview_abi(offset = 72)]
    pub pad_right: f32,
    #[nativeview_abi(offset = 76)]
    pub pad_bottom: f32,
    #[nativeview_abi(offset = 80)]
    pub pad_left: f32,
    #[nativeview_abi(offset = 84)]
    pub margin_top: f32,
    #[nativeview_abi(offset = 88)]
    pub margin_right: f32,
    #[nativeview_abi(offset = 92)]
    pub margin_bottom: f32,
    #[nativeview_abi(offset = 96)]
    pub margin_left: f32,
}

/// Computed layout rectangle returned by `nv_yg_node_get_layout_rect` / `nv_yg_node_measure_layout`.
#[repr(C)]
#[derive(Debug, Clone, Copy, Default, NvAbi)]
#[nativeview_abi(size = 16)]
pub struct NvYogaRect {
    #[nativeview_abi(offset = 0)]
    pub x: f32,
    #[nativeview_abi(offset = 4)]
    pub y: f32,
    #[nativeview_abi(offset = 8)]
    pub width: f32,
    #[nativeview_abi(offset = 12)]
    pub height: f32,
}

/// Extended layout style properties packed for `nv_yg_node_apply_layout_ext`.
#[repr(C)]
#[derive(Debug, Clone, Copy, Default, NvAbi)]
#[nativeview_abi(size = 92)]
pub struct NvYogaLayoutExt {
    /// `0=flex`, `1=none`, `2=contents`.
    #[nativeview_abi(offset = 0)]
    pub display: u8,
    /// `0=auto`, `1=px`, `2=pct`.
    #[nativeview_abi(offset = 1)]
    pub flex_basis_tag: u8,
    #[nativeview_abi(offset = 4)]
    pub flex_basis_val: f32,
    #[nativeview_abi(offset = 8)]
    pub has_aspect_ratio: u8,
    #[nativeview_abi(offset = 12)]
    pub aspect_ratio: f32,
    /// `0=static`, `1=absolute`, `2=sticky(normal flow, forms CB)`, `3=relative`, `4=static(forms CB)`.
    #[nativeview_abi(offset = 16)]
    pub position_mode: u8,
    #[nativeview_abi(offset = 17)]
    pub top_tag: u8,
    #[nativeview_abi(offset = 20)]
    pub top_val: f32,
    #[nativeview_abi(offset = 24)]
    pub right_tag: u8,
    #[nativeview_abi(offset = 28)]
    pub right_val: f32,
    #[nativeview_abi(offset = 32)]
    pub bottom_tag: u8,
    #[nativeview_abi(offset = 36)]
    pub bottom_val: f32,
    #[nativeview_abi(offset = 40)]
    pub left_tag: u8,
    #[nativeview_abi(offset = 44)]
    pub left_val: f32,
    /// `0=inherit`, `1=ltr`, `2=rtl`.
    #[nativeview_abi(offset = 48)]
    pub direction: u8,
    #[nativeview_abi(offset = 49)]
    pub has_pad_start: u8,
    #[nativeview_abi(offset = 52)]
    pub pad_start: f32,
    #[nativeview_abi(offset = 56)]
    pub has_pad_end: u8,
    #[nativeview_abi(offset = 60)]
    pub pad_end: f32,
    #[nativeview_abi(offset = 64)]
    pub has_mar_start: u8,
    #[nativeview_abi(offset = 68)]
    pub mar_start: f32,
    #[nativeview_abi(offset = 72)]
    pub has_mar_end: u8,
    #[nativeview_abi(offset = 76)]
    pub mar_end: f32,
    /// `0=nowrap`, `1=wrap`, `2=wrap-reverse`.
    #[nativeview_abi(offset = 80)]
    pub flex_wrap: u8,
    /// `0=stretch`, `1=flex-start`, `2=center`, `3=flex-end`, `4=space-between`, `5=space-around`, `6=space-evenly`.
    #[nativeview_abi(offset = 81)]
    pub align_content: u8,
    /// `0=auto`, `1=stretch`, `2=flex-start`, `3=center`, `4=flex-end`, `5=baseline`.
    #[nativeview_abi(offset = 82)]
    pub align_self: u8,
    /// `0=border-box`, `1=content-box`.
    #[nativeview_abi(offset = 83)]
    pub box_sizing: u8,
    /// `0=visible`, `1=hidden`, `2=scroll`.
    #[nativeview_abi(offset = 84)]
    pub overflow: u8,
    #[nativeview_abi(offset = 88)]
    pub border_width: f32,
}

/// Single-source `#[derive(NvAbi)]` descriptor rendered by `cargo xtask codegen abi` into
/// `packages/modules/layout-yoga/cxx/include/nv/layout_yoga/nv_shim_abi.generated.h`.
pub const YOGA_ABI_DESC: AbiFileDescriptor = AbiFileDescriptor {
    namespace: Some("NvLayoutYogaAbi"),
    consts: &[],
    aliases: &[],
    callbacks: YOGA_ABI_CALLBACKS,
    enums: &[],
    records: &[
        AbiRecordDescriptor::Struct(<NvYogaMeasureHook as NvStructSchema>::SCHEMA),
        AbiRecordDescriptor::Struct(<NvYogaLayoutProps as NvStructSchema>::SCHEMA),
        AbiRecordDescriptor::Struct(<NvYogaRect as NvStructSchema>::SCHEMA),
        AbiRecordDescriptor::Struct(<NvYogaLayoutExt as NvStructSchema>::SCHEMA),
    ],
    vtables: &[],
};

/// Yoga has one overflow for both axes: the one that does more wins.
#[inline]
pub(crate) fn encode_overflow(x: Overflow, y: Overflow) -> u8 {
    let encode = |overflow| match overflow {
        Overflow::Visible => 0,
        Overflow::Hidden | Overflow::Clip => 1,
        Overflow::Scroll | Overflow::Auto => 2,
    };
    encode(x).max(encode(y))
}

#[inline]
pub(crate) const fn encode_display(d: Display) -> u8 {
    match d {
        Display::None => 1,
        Display::Contents => 2,
        _ => 0,
    }
}

#[inline]
fn encode_len(l: Length) -> (u8, f32) {
    if l.is_points() {
        (1, l.value())
    } else if l.is_percent() {
        (2, l.value())
    } else {
        (0, 0.0)
    }
}

#[inline]
fn len_px(l: Length) -> f32 {
    if l.is_points() { l.value() } else { 0.0 }
}

impl NvYogaLayoutProps {
    pub fn from_store_layout(l: &LayoutRef<'_>) -> Self {
        let (width_tag, width_val) = encode_len(l.width());
        let (height_tag, height_val) = encode_len(l.height());
        let (min_width_tag, min_width_val) = encode_len(l.min_width());
        let (min_height_tag, min_height_val) = encode_len(l.min_height());
        let (max_width_tag, max_width_val) = encode_len(l.max_width());
        let (max_height_tag, max_height_val) = encode_len(l.max_height());
        let pad_inline = l.padding_inline_logical();
        let mar_inline = l.margin_inline_logical();
        Self {
            width_tag,
            width_val,
            height_tag,
            height_val,
            min_width_tag,
            min_width_val,
            min_height_tag,
            min_height_val,
            max_width_tag,
            max_width_val,
            max_height_tag,
            max_height_val,
            flex_direction: match l.flex_direction() {
                FlexDirection::Column => 0,
                FlexDirection::Row => 1,
                FlexDirection::ColumnReverse => 2,
                FlexDirection::RowReverse => 3,
            },
            justify_content: match l.justify_content() {
                JustifyContent::FlexStart => 0,
                JustifyContent::Center => 1,
                JustifyContent::FlexEnd => 2,
                JustifyContent::SpaceBetween => 3,
                JustifyContent::SpaceAround => 4,
                JustifyContent::SpaceEvenly => 5,
            },
            align_items: match l.align_items() {
                AlignItems::Stretch => 0,
                AlignItems::FlexStart => 1,
                AlignItems::Center => 2,
                AlignItems::FlexEnd => 3,
                AlignItems::Baseline => 4,
            },
            _reserved: 0,
            flex_grow: l.flex_grow(),
            flex_shrink: l.flex_shrink(),
            row_gap: len_px(l.row_gap()),
            column_gap: len_px(l.column_gap()),
            pad_top: len_px(l.padding_top()),
            pad_right: if pad_inline { 0.0 } else { len_px(l.padding_right()) },
            pad_bottom: len_px(l.padding_bottom()),
            pad_left: if pad_inline { 0.0 } else { len_px(l.padding_left()) },
            margin_top: len_px(l.margin_top()),
            margin_right: if mar_inline { 0.0 } else { len_px(l.margin_right()) },
            margin_bottom: len_px(l.margin_bottom()),
            margin_left: if mar_inline { 0.0 } else { len_px(l.margin_left()) },
        }
    }

    /// Folds additive physical `PaddingInsets` into physical `pad_left`/`pad_right` using `rtl`.
    pub fn apply_padding_insets(
        &mut self,
        ext: &mut NvYogaLayoutExt,
        pad_inline: bool,
        rtl: bool,
        extra_left: f32,
        extra_right: f32,
    ) {
        let ex_l = if extra_left.is_finite() { extra_left.max(0.0) } else { 0.0 };
        let ex_r = if extra_right.is_finite() { extra_right.max(0.0) } else { 0.0 };
        if ex_l <= 0.0 && ex_r <= 0.0 {
            return;
        }
        if pad_inline {
            let (base_l, base_r) = if rtl { (ext.pad_end, ext.pad_start) } else { (ext.pad_start, ext.pad_end) };
            self.pad_left = base_l + ex_l;
            self.pad_right = base_r + ex_r;
            ext.has_pad_start = 0;
            ext.has_pad_end = 0;
            ext.pad_start = 0.0;
            ext.pad_end = 0.0;
        } else {
            self.pad_left += ex_l;
            self.pad_right += ex_r;
        }
    }
}

impl NvYogaLayoutExt {
    pub fn from_store(
        l: Option<&LayoutRef<'_>>,
        v: Option<&VisualRef<'_>>,
        s: Option<&ScrollRef<'_>>,
    ) -> Self {
        let (ox, oy) = match s {
            Some(sc) => sc.axes().to_overflow(),
            None => v.map_or((Overflow::Visible, Overflow::Visible), |vis| {
                (vis.overflow_x(), vis.overflow_y())
            }),
        };
        let overflow = encode_overflow(ox, oy);
        let bw = v.map_or(0.0, |vis| vis.border_width());
        let border_width = if bw.is_finite() && bw > 0.0 { bw } else { 0.0 };
        let Some(l) = l else {
            return Self {
                overflow,
                border_width,
                ..Default::default()
            };
        };
        let (flex_basis_tag, flex_basis_val) = encode_len(l.flex_basis());
        let (top_tag, top_val) = encode_len(l.inset_top());
        let (right_tag, right_val) = encode_len(l.inset_right());
        let (bottom_tag, bottom_val) = encode_len(l.inset_bottom());
        let (left_tag, left_val) = encode_len(l.inset_left());
        let ar = l.aspect_ratio().filter(|&r| r.is_finite() && r > 0.0);
        let pad_inline = l.padding_inline_logical();
        let mar_inline = l.margin_inline_logical();
        Self {
            display: encode_display(l.display()),
            flex_basis_tag,
            flex_basis_val,
            has_aspect_ratio: u8::from(ar.is_some()),
            aspect_ratio: ar.unwrap_or(0.0),
            position_mode: match l.position() {
                Position::Static => 0,
                // Yoga has no `position: fixed` and this adapter does not hoist: a fixed box is
                // laid out as absolute against its containing block (which matches CSS when that
                // containing block is the layout root; known gap, see `docs/progress.json`).
                Position::Absolute | Position::Fixed => 1,
                Position::Sticky => 2,
                Position::Relative => 3,
            },
            top_tag,
            top_val,
            right_tag,
            right_val,
            bottom_tag,
            bottom_val,
            left_tag,
            left_val,
            direction: match l.direction() {
                Direction::Inherit => 0,
                Direction::Ltr => 1,
                Direction::Rtl => 2,
            },
            has_pad_start: u8::from(pad_inline),
            pad_start: if pad_inline { len_px(l.padding_left()) } else { 0.0 },
            has_pad_end: u8::from(pad_inline),
            pad_end: if pad_inline { len_px(l.padding_right()) } else { 0.0 },
            has_mar_start: u8::from(mar_inline),
            mar_start: if mar_inline { len_px(l.margin_left()) } else { 0.0 },
            has_mar_end: u8::from(mar_inline),
            mar_end: if mar_inline { len_px(l.margin_right()) } else { 0.0 },
            flex_wrap: match l.flex_wrap() {
                FlexWrap::NoWrap => 0,
                FlexWrap::Wrap => 1,
                FlexWrap::WrapReverse => 2,
            },
            align_content: match l.align_content() {
                AlignContent::Stretch => 0,
                AlignContent::FlexStart => 1,
                AlignContent::Center => 2,
                AlignContent::FlexEnd => 3,
                AlignContent::SpaceBetween => 4,
                AlignContent::SpaceAround => 5,
                AlignContent::SpaceEvenly => 6,
            },
            align_self: match l.align_self() {
                AlignSelf::Auto => 0,
                AlignSelf::Stretch => 1,
                AlignSelf::FlexStart => 2,
                AlignSelf::Center => 3,
                AlignSelf::FlexEnd => 4,
                AlignSelf::Baseline => 5,
            },
            box_sizing: match l.box_sizing() {
                BoxSizing::BorderBox => 0,
                BoxSizing::ContentBox => 1,
            },
            overflow,
            border_width,
        }
    }
}

#[cfg(nv_has_rn_yoga)]
unsafe extern "C" {
    pub fn nv_yg_config_new() -> YGConfigRef;
    pub fn nv_yg_config_free(config: YGConfigRef);
    pub fn nv_yg_config_set_point_scale_factor(config: YGConfigRef, scale: f32);
    pub fn nv_yg_node_new_with_config(config: YGConfigRef) -> YGNodeRef;
    pub fn nv_yg_node_detach_and_clear(node: YGNodeRef);
    pub fn nv_yg_node_free(node: YGNodeRef);
    pub fn nv_yg_node_set_measure_hook(node: YGNodeRef, hook: *mut NvYogaMeasureHook) -> bool;
    pub fn nv_yg_node_mark_dirty(node: YGNodeRef);
    pub fn nv_yg_node_set_children(
        parent: YGNodeRef,
        children: *const YGNodeRef,
        count: usize,
    );
    pub fn nv_yg_node_apply_layout(node: YGNodeRef, props: *const NvYogaLayoutProps);
    pub fn nv_yg_node_apply_layout_ext(node: YGNodeRef, ext: *const NvYogaLayoutExt);
    pub fn nv_yg_node_set_fixed_size(node: YGNodeRef, width: f32, height: f32);
    pub fn nv_yg_node_calculate_layout(root: YGNodeRef, avail_width: f32, avail_height: f32);
    pub fn nv_yg_node_measure_layout(
        root: YGNodeRef,
        min_w: f32,
        max_w: f32,
        min_h: f32,
        max_h: f32,
        ideal: u8,
    ) -> NvYogaRect;
    pub fn nv_yg_node_get_layout_rect(node: YGNodeRef) -> NvYogaRect;
}

#[cfg(test)]
mod tests {
    use super::*;
    use nativeview_store::{ChangeSet, NodeStore};
    use nativeview_tables::tables::{Scroll, ScrollAxes, Visual};

    #[test]
    fn from_store_folds_scroll_axes_into_yoga_overflow_and_falls_back_to_visual() {
        let mut store = NodeStore::new();
        let mut changes = ChangeSet::default();
        let id = {
            let mut tx = store.tx();
            let n = tx.create();
            tx.edit::<Visual>(n).overflow_x(Overflow::Visible).overflow_y(Overflow::Hidden);
            tx.edit::<Scroll>(n).axes(ScrollAxes::Vertical);
            tx.commit_into(&mut changes);
            n
        };
        assert_eq!(
            NvYogaLayoutExt::from_store(None, store.try_row::<Visual>(id).as_ref(), store.try_row::<Scroll>(id).as_ref()).overflow,
            2,
            "ScrollAxes::Vertical must map to YGOverflowScroll (2)"
        );
        for (axes, expected) in [
            (ScrollAxes::Horizontal, 2u8),
            (ScrollAxes::Both, 2u8),
            (ScrollAxes::None, 1u8),
        ] {
            let mut tx = store.tx();
            tx.edit::<Scroll>(id).axes(axes);
            tx.commit_into(&mut changes);
            assert_eq!(
                NvYogaLayoutExt::from_store(None, store.try_row::<Visual>(id).as_ref(), store.try_row::<Scroll>(id).as_ref()).overflow,
                expected
            );
        }
        let mut tx = store.tx();
        tx.detach::<Scroll>(id);
        tx.commit_into(&mut changes);
        assert_eq!(
            NvYogaLayoutExt::from_store(None, store.try_row::<Visual>(id).as_ref(), store.try_row::<Scroll>(id).as_ref()).overflow,
            1
        );
    }

    #[test]
    fn apply_padding_insets_clears_logical_edge_presence_flags_when_folding_to_physical() {
        let mut store = NodeStore::new();
        let mut changes = ChangeSet::default();
        let id = {
            let mut tx = store.tx();
            let n = tx.create();
            tx.edit::<nativeview_tables::tables::Layout>(n)
                .padding_left(Length::points(16.0))
                .padding_right(Length::points(4.0))
                .padding_inline_logical(true)
                .padding_phys_left(59.0)
                .padding_phys_right(0.0);
            tx.commit_into(&mut changes);
            n
        };
        let l = store.try_row::<nativeview_tables::tables::Layout>(id).expect("Layout row");

        // Zero physical insets keep Yoga's native YGEdgeStart / YGEdgeEnd flags enabled.
        let mut props_zero = NvYogaLayoutProps::from_store_layout(&l);
        let mut ext_zero = NvYogaLayoutExt::from_store(Some(&l), None, None);
        props_zero.apply_padding_insets(&mut ext_zero, true, true, 0.0, 0.0);
        assert_eq!((ext_zero.has_pad_start, ext_zero.has_pad_end), (1, 1));
        assert_eq!((ext_zero.pad_start, ext_zero.pad_end), (16.0, 4.0));

        // Non-zero physical insets fold into pad_left/pad_right and clear has_pad_{start,end}
        // so Yoga sets YGEdgeStart/YGEdgeEnd = YGUndefined instead of 0.0f.
        let mut props_rtl = NvYogaLayoutProps::from_store_layout(&l);
        let mut ext_rtl = NvYogaLayoutExt::from_store(Some(&l), None, None);
        props_rtl.apply_padding_insets(&mut ext_rtl, true, true, 59.0, 0.0);
        assert_eq!((props_rtl.pad_left, props_rtl.pad_right), (63.0, 16.0));
        assert_eq!((ext_rtl.has_pad_start, ext_rtl.has_pad_end), (0, 0));
        assert_eq!((ext_rtl.pad_start, ext_rtl.pad_end), (0.0, 0.0));

        let mut props_ltr = NvYogaLayoutProps::from_store_layout(&l);
        let mut ext_ltr = NvYogaLayoutExt::from_store(Some(&l), None, None);
        props_ltr.apply_padding_insets(&mut ext_ltr, true, false, 59.0, 0.0);
        assert_eq!((props_ltr.pad_left, props_ltr.pad_right), (75.0, 4.0));
        assert_eq!((ext_ltr.has_pad_start, ext_ltr.has_pad_end), (0, 0));
    }
}
