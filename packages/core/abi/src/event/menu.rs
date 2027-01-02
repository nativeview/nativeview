//! A request for a context menu: how somebody asked for it, and with which pointer.

use nativeview_abi_macros::{NvAbi, ReprEnum};

use crate::id::{EventFlags, NodeId, SurfaceId, TimestampUs};

use super::{pointer_word3, EventBatchBuf, InteractionEvent, TableEventInput, NV_TABLE_INTERACTION};

/// How somebody asked for a context menu (`payload[2]` of `InteractionEvent::ContextMenu`).
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, NvAbi, ReprEnum)]
#[nativeview_abi(name = "NvMenuInput", c_prefix = "NV_MENU_INPUT_")]
#[repr_enum(fallback = Pointer)]
pub enum MenuInput {
    /// The secondary button, or `Ctrl` and a click on a Mac.
    #[default]
    Pointer = 0,
    /// A long press with a finger or a pen.
    Touch = 1,
    /// The context-menu key or `Shift+F10`.
    Keyboard = 2,
}

impl MenuInput {
    /// Lower-case name, as stylesheets match on it.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Pointer => "pointer",
            Self::Touch => "touch",
            Self::Keyboard => "keyboard",
        }
    }
}

/// What a `ContextMenu` event says about its request besides the place.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct MenuSource {
    /// How somebody asked.
    pub input: MenuInput,
    /// `NV_POINTER_TYPE_*`, mouse for a key.
    pub pointer_type: u8,
    /// Flags of the event that asked, of which the modifiers stay.
    pub input_flags: EventFlags,
}

impl EventBatchBuf {
    /// Pushes an [`InteractionEvent::ContextMenu`] event at `(x, y)`, asked for with a mouse.
    #[inline]
    pub fn push_context_menu(&mut self, surface: SurfaceId, node: NodeId, timestamp: TimestampUs, x: f32, y: f32) {
        self.push_context_menu_from(surface, node, timestamp, x, y, MenuSource::default());
    }

    /// Pushes an [`InteractionEvent::ContextMenu`] event at `(x, y)`, asked for by `source`.
    #[inline]
    pub fn push_context_menu_from(
        &mut self,
        surface: SurfaceId,
        node: NodeId,
        timestamp: TimestampUs,
        x: f32,
        y: f32,
        source: MenuSource,
    ) {
        let pointer = pointer_word3(0, source.pointer_type, false);
        self.push_event(
            TableEventInput {
                table: NV_TABLE_INTERACTION,
                surface,
                node,
                timestamp,
                flags: source.input_flags.modifiers(),
                payload: [x.to_bits(), y.to_bits(), source.input.as_u8() as u32, pointer, 0, 0],
            },
            InteractionEvent::ContextMenu,
            &[],
        );
    }
}
