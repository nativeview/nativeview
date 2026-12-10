//! The sparse `nv.gesture` node table ([`GestureTable`]): a summary bitmask
//! ([`GestureNodeFlags`]) and the compiled recognizer graph ([`GestureGraphRes`]). Nodes without
//! gestures pay nothing; gesture nodes pay two words.

use nativeview_abi::NV_TABLE_GESTURE;
use nativeview_store::{NvTable, Res, word_flags};
use nativeview_tables::tables::TouchAction;

use crate::graph::{GestureGraphRes, GestureGraphView};

word_flags! {
    /// What a node's gesture graph claims from touch input (recognizer bits come from leaves
    /// that accept touch only), from which the node's CSS `touch-action` follows
    /// ([`derived_touch_action`]).
    pub struct GestureNodeFlags(u16) {
        /// A single tap.
        const HAS_TAP = 1 << 0;
        /// A double or multi tap.
        const HAS_MULTI_TAP = 1 << 1;
        /// A long press.
        const HAS_LONG_PRESS = 1 << 2;
        /// A pan that can activate horizontally.
        const HAS_PAN_X = 1 << 3;
        /// A pan that can activate vertically.
        const HAS_PAN_Y = 1 << 4;
        /// A swipe left or right.
        const HAS_SWIPE_X = 1 << 5;
        /// A swipe up or down.
        const HAS_SWIPE_Y = 1 << 6;
        /// A pinch.
        const HAS_PINCH = 1 << 7;
        /// A rotation.
        const HAS_ROTATE = 1 << 8;
        /// A manual or custom recognizer (it may claim any touch movement).
        const HAS_MANUAL = 1 << 9;
        /// A gesture attached with `high_priority_gesture` (it pre-empts descendants).
        const HIGH_PRIORITY = 1 << 10;
        /// A gesture attached with `simultaneous_gesture` (it coexists with other nodes).
        const SIMULTANEOUS_TREE = 1 << 11;
        /// The node's `touch-action` follows its gestures ([`derived_touch_action`]).
        const AUTO_TOUCH_ACTION = 1 << 12;
    }
}

impl GestureNodeFlags {
    /// Every recognizer bit (no priority / policy bits).
    pub const RECOGNIZERS: Self = Self::from_bits_retain(0x03FF);
}

/// The gestures recognized on one node (`nv.gesture`, sparse: 0 bytes on nodes without
/// gestures, 2 words on gesture nodes). Compile a row with [`NodeGestures`](crate::NodeGestures)
/// and write it with [`GestureTableValue::write`]; `Transaction::detach` removes it.
#[derive(NvTable)]
#[nv_table(name = "nv.gesture", storage = "sparse", flags = "publish")]
pub struct GestureTable {
    /// Summary of the graph (O(1) skip and `touch-action` derivation).
    #[effect(events)]
    pub flags: GestureNodeFlags,
    /// The compiled recognizer, composition and relation graph.
    #[effect(events)]
    pub graph: Res<GestureGraphRes>,
}

const _: () = assert!(GestureTable::DESC.defaults.len() == 2);
const _: () = assert!(GestureTable::DESC.key.0 == NV_TABLE_GESTURE.0);

impl GestureTableValue {
    /// The compiled graph.
    pub fn view(&self) -> Option<GestureGraphView<'_>> {
        self.graph.as_ref().map(GestureGraphRes::view)
    }
}

/// The minimal CSS `touch-action` that still lets the browser / OS scroll what the node's
/// gestures do not claim (design §6.1); `AUTO` without [`GestureNodeFlags::AUTO_TOUCH_ACTION`]
/// or without recognizers:
///
/// - free pans (both axes), pinch, rotation, manual / custom recognizers → `NONE`;
/// - horizontal pans / swipes only → `PAN_Y` (vertical scrolling stays native);
/// - vertical pans / swipes only → `PAN_X` (horizontal scrolling stays native);
/// - taps and long presses only → `MANIPULATION` (no double-tap zoom, scrolling stays native).
pub const fn derived_touch_action(flags: GestureNodeFlags) -> TouchAction {
    type F = GestureNodeFlags;
    if !flags.contains(F::AUTO_TOUCH_ACTION) || !flags.intersects(F::RECOGNIZERS) {
        return TouchAction::AUTO;
    }
    let x = flags.intersects(F::HAS_PAN_X.union(F::HAS_SWIPE_X));
    let y = flags.intersects(F::HAS_PAN_Y.union(F::HAS_SWIPE_Y));
    if (x && y) || flags.intersects(F::HAS_PINCH.union(F::HAS_ROTATE).union(F::HAS_MANUAL)) {
        TouchAction::NONE
    } else if x {
        TouchAction::PAN_Y
    } else if y {
        TouchAction::PAN_X
    } else {
        TouchAction::MANIPULATION
    }
}
