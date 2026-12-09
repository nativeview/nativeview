//! Comprehensive unit tests for `nativeview-style`:
//! - `Arc::make_mut` sharing on `state_rules`, `responsive`, `container_rules`
//! - `StyleOverrideMask` masking across `LayoutMask`, `StyleMask`, `LayoutExtMask`, color channels,
//!   `Transform`, and `ShowOn` during both `apply_to_tx_with_prev` and `clear_diff_from`
//! - `StyleExtension` apply & clear with masked color channels
//! - `Style` type alias, clamping, merging, and M0 zero-clone resource setters.

use std::any::Any;
use std::sync::{Arc, Mutex};

use nativeview_abi::num::MAX_STYLE_SCALAR;
use nativeview_abi::{ColorRgba, Dimension};
use nativeview_store::{ChangeSet, Length, NodeId, NodeStore, Rgba, Transaction};
use nativeview_tables::container::ContainerQuery;
use nativeview_tables::media::MediaQuery;
use nativeview_tables::layout_ext::GridTrack;
use nativeview_tables::paint::{BackgroundFill, GradientStop};
use nativeview_tables::tables::{
    register_core_tables, BackgroundFillRes, BoxShadow, BoxShadows, Display, FlexWrap, FontStyle,
    GridLayout, GridTracks, Interaction, Layout, Overflow, OverflowAnchor, OverflowWrap,
    OverscrollBehavior, PointerCaptureMode, PointerEvents, Responsive, Scroll, ScrollAxes,
    TextAlign, TextDecoration, Transform, Typography, UserSelect, Visual, WhiteSpace,
};
use nativeview_tables::interaction::CursorKind;
use nativeview_tables::transform::Transform2D;
use nativeview_tables::StylePatchExt;

use nativeview_style::{
    pack_media_query, Style, StyleExtension, StyleOverrideMask, TypedStyle, E_DISPLAY, E_GRID_COLS,
    E_MAR_INLINE_END, E_MAR_INLINE_START, E_PAD_INLINE_END, E_PAD_INLINE_START, L_GAP, L_MAR_LEFT,
    L_MAR_RIGHT, L_PAD_LEFT, L_PAD_RIGHT, L_WIDTH, OVERRIDE_BACKGROUND_FILL, OVERRIDE_BOX_SHADOWS,
    OVERRIDE_CAPTURE_MODE, OVERRIDE_CONTAINER_RULES, OVERRIDE_CURSOR, OVERRIDE_FLEX_WRAP,
    OVERRIDE_FONT_FAMILY, OVERRIDE_FONT_STYLE, OVERRIDE_FONT_WEIGHT, OVERRIDE_LETTER_SPACING,
    OVERRIDE_LINE_HEIGHT,
    OVERRIDE_OVERFLOW_ANCHOR, OVERRIDE_OVERFLOW_WRAP, OVERRIDE_OVERFLOW_X, OVERRIDE_OVERFLOW_Y,
    OVERRIDE_OVERSCROLL_X, OVERRIDE_OVERSCROLL_Y, OVERRIDE_POINTER_EVENTS, OVERRIDE_RESPONSIVE,
    OVERRIDE_STATE_RULES, OVERRIDE_TEXT_ALIGN, OVERRIDE_TEXT_DECORATION, OVERRIDE_USER_SELECT,
    OVERRIDE_WHITE_SPACE, STYLE_COLOR_BG, STYLE_COLOR_BORDER, STYLE_COLOR_TEXT, S_OPACITY,
};

#[derive(Debug, Clone, Default)]
struct MockExtLog {
    applied: Vec<u8>,
    cleared: Vec<u8>,
}

#[derive(Debug, Clone)]
struct MockColorExtension {
    bg_tag: u8,
    text_tag: u8,
    border_tag: u8,
    log: Arc<Mutex<MockExtLog>>,
}

impl Default for MockColorExtension {
    fn default() -> Self {
        Self {
            bg_tag: 0,
            text_tag: 0,
            border_tag: 0,
            log: Arc::new(Mutex::new(MockExtLog::default())),
        }
    }
}

impl PartialEq for MockColorExtension {
    fn eq(&self, other: &Self) -> bool {
        self.bg_tag == other.bg_tag
            && self.text_tag == other.text_tag
            && self.border_tag == other.border_tag
    }
}

impl StyleExtension for MockColorExtension {
    fn clone_arc(&self) -> Arc<dyn StyleExtension> {
        Arc::new(self.clone())
    }

    #[expect(
        clippy::disallowed_methods,
        reason = "type-erased StyleExtension equality check in unit test mock"
    )]
    fn eq_ext(&self, other: &dyn StyleExtension) -> bool {
        other
            .as_any()
            .downcast_ref::<Self>()
            .is_some_and(|o| o == self)
    }

    fn as_any(&self) -> &dyn Any {
        self
    }

    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }

    #[expect(
        clippy::disallowed_methods,
        reason = "type-erased StyleExtension merge in unit test mock"
    )]
    fn merge_from(&mut self, other: Option<&dyn StyleExtension>, overridden_channels: u8) -> bool {
        let other_ext = other.and_then(|o| o.as_any().downcast_ref::<Self>());
        if overridden_channels & STYLE_COLOR_BG != 0 {
            self.bg_tag = other_ext.map_or(0, |o| o.bg_tag);
        }
        if overridden_channels & STYLE_COLOR_TEXT != 0 {
            self.text_tag = other_ext.map_or(0, |o| o.text_tag);
        }
        if overridden_channels & STYLE_COLOR_BORDER != 0 {
            self.border_tag = other_ext.map_or(0, |o| o.border_tag);
        }
        self.bg_tag != 0 || self.text_tag != 0 || self.border_tag != 0
    }

    fn clear_color_channels(&mut self, channels: u8) -> bool {
        if channels & STYLE_COLOR_BG != 0 {
            self.bg_tag = 0;
        }
        if channels & STYLE_COLOR_TEXT != 0 {
            self.text_tag = 0;
        }
        if channels & STYLE_COLOR_BORDER != 0 {
            self.border_tag = 0;
        }
        self.bg_tag != 0 || self.text_tag != 0 || self.border_tag != 0
    }

    fn apply_to_tx(
        &self,
        _prev: Option<&dyn StyleExtension>,
        tx: &mut Transaction<'_>,
        node: NodeId,
        override_color_channels: u8,
    ) {
        self.log.lock().expect("log").applied.push(override_color_channels);
        if self.bg_tag != 0 && (override_color_channels & STYLE_COLOR_BG) == 0 {
            tx.edit::<Visual>(node)
                .background(Rgba::rgb(self.bg_tag, 0, 0));
        }
        if self.text_tag != 0 && (override_color_channels & STYLE_COLOR_TEXT) == 0 {
            tx.edit::<Typography>(node)
                .color(Rgba::rgb(0, self.text_tag, 0));
        }
        if self.border_tag != 0 && (override_color_channels & STYLE_COLOR_BORDER) == 0 {
            tx.edit::<Visual>(node)
                .border_color(Rgba::rgb(0, 0, self.border_tag));
        }
    }

    fn clear_from(&self, tx: &mut Transaction<'_>, node: NodeId, override_color_channels: u8) {
        self.log.lock().expect("log").cleared.push(override_color_channels);
        if self.bg_tag != 0
            && (override_color_channels & STYLE_COLOR_BG) == 0
            && tx.store().has::<Visual>(node)
        {
            tx.edit::<Visual>(node).background(Rgba::TRANSPARENT);
        }
        if self.text_tag != 0
            && (override_color_channels & STYLE_COLOR_TEXT) == 0
            && tx.store().has::<Typography>(node)
        {
            tx.edit::<Typography>(node).clear_color();
        }
        if self.border_tag != 0
            && (override_color_channels & STYLE_COLOR_BORDER) == 0
            && tx.store().has::<Visual>(node)
        {
            tx.edit::<Visual>(node).border_color(Rgba::TRANSPARENT);
        }
    }
}


mod modifiers;
mod overrides;
