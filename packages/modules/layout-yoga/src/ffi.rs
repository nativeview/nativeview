//! Raw FFI declarations for the `c_api/shim.cpp` wrapper around real React Native Yoga.

use std::ffi::c_void;

use nativeview_tables::tables::{
    AlignContent, AlignItems, AlignSelf, BoxSizing, Direction, Display, FlexDirection, FlexWrap,
    JustifyContent, LayoutRef, Overflow, Position, ScrollRef, VisualRef,
};
use nativeview_store::Length;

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

pub type NvYogaMeasureCb = extern "C" fn(
    user_data: *mut c_void,
    width: f32,
    width_mode: u8,
    height: f32,
    height_mode: u8,
    out_width: *mut f32,
    out_height: *mut f32,
);

#[repr(C)]
pub struct NvYogaMeasureHook {
    pub callback: NvYogaMeasureCb,
    pub user_data: *mut c_void,
}

#[repr(C)]
#[derive(Debug, Clone, Copy, Default)]
pub struct NvYogaLayoutProps {
    pub width_tag: u8,
    pub width_val: f32,
    pub height_tag: u8,
    pub height_val: f32,
    pub min_width_tag: u8,
    pub min_width_val: f32,
    pub min_height_tag: u8,
    pub min_height_val: f32,
    pub max_width_tag: u8,
    pub max_width_val: f32,
    pub max_height_tag: u8,
    pub max_height_val: f32,
    pub flex_direction: u8,
    pub justify_content: u8,
    pub align_items: u8,
    pub _reserved: u8,
    pub flex_grow: f32,
    pub flex_shrink: f32,
    pub row_gap: f32,
    pub column_gap: f32,
    pub pad_top: f32,
    pub pad_right: f32,
    pub pad_bottom: f32,
    pub pad_left: f32,
    pub margin_top: f32,
    pub margin_right: f32,
    pub margin_bottom: f32,
    pub margin_left: f32,
}

#[repr(C)]
#[derive(Debug, Clone, Copy, Default)]
pub struct NvYogaRect {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

#[repr(C)]
#[derive(Debug, Clone, Copy, Default)]
pub struct NvYogaLayoutExt {
    pub display: u8,
    pub flex_basis_tag: u8,
    pub flex_basis_val: f32,
    pub has_aspect_ratio: u8,
    pub aspect_ratio: f32,
    pub position_mode: u8,
    pub top_tag: u8,
    pub top_val: f32,
    pub right_tag: u8,
    pub right_val: f32,
    pub bottom_tag: u8,
    pub bottom_val: f32,
    pub left_tag: u8,
    pub left_val: f32,
    pub direction: u8,
    pub has_pad_start: u8,
    pub pad_start: f32,
    pub has_pad_end: u8,
    pub pad_end: f32,
    pub has_mar_start: u8,
    pub mar_start: f32,
    pub has_mar_end: u8,
    pub mar_end: f32,
    pub flex_wrap: u8,
    pub align_content: u8,
    pub align_self: u8,
    pub box_sizing: u8,
    pub overflow: u8,
    pub border_width: f32,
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
        let map = |o: Overflow| match o {
            Overflow::Visible => 0u8,
            Overflow::Hidden | Overflow::Clip => 1u8,
            Overflow::Scroll | Overflow::Auto => 2u8,
        };
        let overflow = map(ox).max(map(oy));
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
                Position::Static | Position::Relative => 0,
                // Yoga has no `position: fixed` and this adapter does not hoist: a fixed box is
                // laid out as absolute against its parent, which matches CSS only when that
                // parent is the layout root (known gap, see `docs/progress.json`).
                Position::Absolute | Position::Fixed => 1,
                Position::Sticky => 2,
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

const _: () = {
    use core::mem::{align_of, offset_of, size_of};

    assert!(size_of::<NvYogaMeasureHook>() == 2 * size_of::<usize>());
    assert!(offset_of!(NvYogaMeasureHook, callback) == 0);
    assert!(offset_of!(NvYogaMeasureHook, user_data) == size_of::<usize>());

    assert!(size_of::<NvYogaRect>() == 16);
    assert!(align_of::<NvYogaRect>() == 4);
    assert!(offset_of!(NvYogaRect, x) == 0);
    assert!(offset_of!(NvYogaRect, y) == 4);
    assert!(offset_of!(NvYogaRect, width) == 8);
    assert!(offset_of!(NvYogaRect, height) == 12);

    assert!(size_of::<NvYogaLayoutProps>() == 100);
    assert!(align_of::<NvYogaLayoutProps>() == 4);
    assert!(offset_of!(NvYogaLayoutProps, width_tag) == 0);
    assert!(offset_of!(NvYogaLayoutProps, width_val) == 4);
    assert!(offset_of!(NvYogaLayoutProps, height_tag) == 8);
    assert!(offset_of!(NvYogaLayoutProps, height_val) == 12);
    assert!(offset_of!(NvYogaLayoutProps, min_width_tag) == 16);
    assert!(offset_of!(NvYogaLayoutProps, min_width_val) == 20);
    assert!(offset_of!(NvYogaLayoutProps, min_height_tag) == 24);
    assert!(offset_of!(NvYogaLayoutProps, min_height_val) == 28);
    assert!(offset_of!(NvYogaLayoutProps, max_width_tag) == 32);
    assert!(offset_of!(NvYogaLayoutProps, max_width_val) == 36);
    assert!(offset_of!(NvYogaLayoutProps, max_height_tag) == 40);
    assert!(offset_of!(NvYogaLayoutProps, max_height_val) == 44);
    assert!(offset_of!(NvYogaLayoutProps, flex_direction) == 48);
    assert!(offset_of!(NvYogaLayoutProps, justify_content) == 49);
    assert!(offset_of!(NvYogaLayoutProps, align_items) == 50);
    assert!(offset_of!(NvYogaLayoutProps, _reserved) == 51);
    assert!(offset_of!(NvYogaLayoutProps, flex_grow) == 52);
    assert!(offset_of!(NvYogaLayoutProps, flex_shrink) == 56);
    assert!(offset_of!(NvYogaLayoutProps, row_gap) == 60);
    assert!(offset_of!(NvYogaLayoutProps, column_gap) == 64);
    assert!(offset_of!(NvYogaLayoutProps, pad_top) == 68);
    assert!(offset_of!(NvYogaLayoutProps, pad_right) == 72);
    assert!(offset_of!(NvYogaLayoutProps, pad_bottom) == 76);
    assert!(offset_of!(NvYogaLayoutProps, pad_left) == 80);
    assert!(offset_of!(NvYogaLayoutProps, margin_top) == 84);
    assert!(offset_of!(NvYogaLayoutProps, margin_right) == 88);
    assert!(offset_of!(NvYogaLayoutProps, margin_bottom) == 92);
    assert!(offset_of!(NvYogaLayoutProps, margin_left) == 96);

    assert!(size_of::<NvYogaLayoutExt>() == 92);
    assert!(align_of::<NvYogaLayoutExt>() == 4);
    assert!(offset_of!(NvYogaLayoutExt, display) == 0);
    assert!(offset_of!(NvYogaLayoutExt, flex_basis_tag) == 1);
    assert!(offset_of!(NvYogaLayoutExt, flex_basis_val) == 4);
    assert!(offset_of!(NvYogaLayoutExt, has_aspect_ratio) == 8);
    assert!(offset_of!(NvYogaLayoutExt, aspect_ratio) == 12);
    assert!(offset_of!(NvYogaLayoutExt, position_mode) == 16);
    assert!(offset_of!(NvYogaLayoutExt, top_tag) == 17);
    assert!(offset_of!(NvYogaLayoutExt, top_val) == 20);
    assert!(offset_of!(NvYogaLayoutExt, right_tag) == 24);
    assert!(offset_of!(NvYogaLayoutExt, right_val) == 28);
    assert!(offset_of!(NvYogaLayoutExt, bottom_tag) == 32);
    assert!(offset_of!(NvYogaLayoutExt, bottom_val) == 36);
    assert!(offset_of!(NvYogaLayoutExt, left_tag) == 40);
    assert!(offset_of!(NvYogaLayoutExt, left_val) == 44);
    assert!(offset_of!(NvYogaLayoutExt, direction) == 48);
    assert!(offset_of!(NvYogaLayoutExt, has_pad_start) == 49);
    assert!(offset_of!(NvYogaLayoutExt, pad_start) == 52);
    assert!(offset_of!(NvYogaLayoutExt, has_pad_end) == 56);
    assert!(offset_of!(NvYogaLayoutExt, pad_end) == 60);
    assert!(offset_of!(NvYogaLayoutExt, has_mar_start) == 64);
    assert!(offset_of!(NvYogaLayoutExt, mar_start) == 68);
    assert!(offset_of!(NvYogaLayoutExt, has_mar_end) == 72);
    assert!(offset_of!(NvYogaLayoutExt, mar_end) == 76);
    assert!(offset_of!(NvYogaLayoutExt, flex_wrap) == 80);
    assert!(offset_of!(NvYogaLayoutExt, align_content) == 81);
    assert!(offset_of!(NvYogaLayoutExt, align_self) == 82);
    assert!(offset_of!(NvYogaLayoutExt, box_sizing) == 83);
    assert!(offset_of!(NvYogaLayoutExt, overflow) == 84);
    assert!(offset_of!(NvYogaLayoutExt, border_width) == 88);
};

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
