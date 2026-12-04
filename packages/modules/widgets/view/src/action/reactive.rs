//! Reactive `nv.widget.action` modifiers (`widget_action_effect`), zero-allocation inline/static
//! action values ([`StaticWidgetAction`], [`InlineWidgetAction`]), and [`WidgetActionCallExt`].

use nativeview_codec::{CodecError, SliceWriter};
use nativeview_store::{NodeId, Transaction};
use nativeview_view::{table_effect, Modifier};
use nativeview_widgets::{
    IntoRpcIntent, WidgetAction, WidgetActionBinding, WidgetActionCall, WidgetActionRow,
    WidgetActionSpec, WidgetRpcCall, WidgetToggleActionCall, WidgetToggleRpcCall,
};

use super::{
    spec_and_payload_to_row, widget_press_action, widget_rpc_press_action,
    widget_rpc_toggle_action, widget_toggle_action, write_action_parts, WidgetActionModifier,
};

/// Zero-allocation static widget action descriptor for reactive multi-entry timelines.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StaticWidgetAction {
    pub spec: WidgetActionSpec,
    pub payload: &'static [u8],
}

impl StaticWidgetAction {
    #[inline]
    pub const fn new(spec: WidgetActionSpec, payload: &'static [u8]) -> Self {
        Self { spec, payload }
    }
}

/// Fixed-capacity stack-allocated widget action payload for zero-allocation reactive updates across
/// [`crate::ViewWidgetBatchSession`] timeline entries.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct InlineWidgetAction<const N: usize = 64> {
    spec: WidgetActionSpec,
    buf: [u8; N],
    len: usize,
}

impl<const N: usize> InlineWidgetAction<N> {
    /// Copies `payload` into an inline stack buffer (`None` if `payload.len() > N`).
    #[inline]
    pub fn from_slice(spec: WidgetActionSpec, payload: &[u8]) -> Option<Self> {
        if payload.len() > N {
            return None;
        }
        let mut buf = [0u8; N];
        buf[..payload.len()].copy_from_slice(payload);
        Some(Self {
            spec,
            buf,
            len: payload.len(),
        })
    }

    /// Encodes a payload directly into the inline stack buffer via [`SliceWriter`] with zero heap
    /// allocations.
    #[inline]
    pub fn encode_with(
        spec: WidgetActionSpec,
        f: impl FnOnce(&mut SliceWriter<'_>) -> Result<(), CodecError>,
    ) -> Result<Self, CodecError> {
        let mut buf = [0u8; N];
        let len = {
            let mut writer = SliceWriter::new(&mut buf);
            f(&mut writer)?;
            writer.pos()
        };
        Ok(Self { spec, buf, len })
    }

    #[inline]
    pub const fn spec(&self) -> WidgetActionSpec {
        self.spec
    }

    #[inline]
    pub fn payload_bytes(&self) -> &[u8] {
        &self.buf[..self.len]
    }
}

/// Trait implemented by widget action values written reactively by [`widget_action_effect`].
pub trait WriteWidgetAction: Clone + 'static {
    /// Writes this action's `nv.widget.action` row and payload resource onto `node` inside `tx`.
    fn write_action(&self, tx: &mut Transaction<'_>, node: NodeId) -> bool;
}

impl WriteWidgetAction for WidgetActionRow {
    #[inline]
    fn write_action(&self, tx: &mut Transaction<'_>, node: NodeId) -> bool {
        WidgetActionRow::write(tx, node, self)
    }
}

impl WriteWidgetAction for StaticWidgetAction {
    #[inline]
    fn write_action(&self, tx: &mut Transaction<'_>, node: NodeId) -> bool {
        write_action_parts(tx, node, self.spec, self.payload)
    }
}

impl<const N: usize> WriteWidgetAction for InlineWidgetAction<N> {
    #[inline]
    fn write_action(&self, tx: &mut Transaction<'_>, node: NodeId) -> bool {
        write_action_parts(tx, node, self.spec, self.payload_bytes())
    }
}

impl<Op: 'static> WriteWidgetAction for WidgetActionCall<Op> {
    #[inline]
    fn write_action(&self, tx: &mut Transaction<'_>, node: NodeId) -> bool {
        WidgetActionBinding::write_to(self, tx, node)
    }
}

impl<Op: 'static> WriteWidgetAction for WidgetToggleActionCall<Op> {
    #[inline]
    fn write_action(&self, tx: &mut Transaction<'_>, node: NodeId) -> bool {
        WidgetActionBinding::write_to(self, tx, node)
    }
}

impl<I: IntoRpcIntent> WriteWidgetAction for WidgetRpcCall<I> {
    #[inline]
    fn write_action(&self, tx: &mut Transaction<'_>, node: NodeId) -> bool {
        WidgetActionBinding::write_to(self, tx, node)
    }
}

impl<I: IntoRpcIntent> WriteWidgetAction for WidgetToggleRpcCall<I> {
    #[inline]
    fn write_action(&self, tx: &mut Transaction<'_>, node: NodeId) -> bool {
        WidgetActionBinding::write_to(self, tx, node)
    }
}

/// Reactive `table_effect`-backed [`Modifier`] writing `nv.widget.action` from any closure
/// returning a [`WriteWidgetAction`] (including [`WidgetActionRow`], any `#[widget_action]` /
/// `#[widget_rpc]` handle, or zero-alloc [`StaticWidgetAction`] / [`InlineWidgetAction`]) so
/// multi-entry widget timelines update actions without remounting.
#[inline]
pub fn widget_action_effect<A: WriteWidgetAction>(
    make: impl Fn() -> A + 'static,
) -> impl Modifier {
    table_effect(make, |tx, node, a: &A| {
        if !a.write_action(tx, node) {
            tx.detach::<WidgetAction>(node);
        }
    })
}

/// Extension trait attaching any `#[widget_action]` or `#[widget_rpc]` handle onto a
/// `nativeview-view` node (`Modifier`) or directly into an open `NodeStore` `&mut Transaction`.
pub trait WidgetActionCallExt: Sized {
    /// Converts this call handle into a table-only [`WidgetActionModifier`] for `.with(...)`.
    fn into_modifier(self) -> WidgetActionModifier;

    /// Writes `nv.widget.action` and its canonical payload directly onto `node` inside `tx`.
    fn write_to(self, tx: &mut Transaction<'_>, node: NodeId) -> bool;

    /// Converts this call handle into an owned [`WidgetActionRow`].
    fn into_action_row(self) -> WidgetActionRow;
}

impl<Op: 'static> WidgetActionCallExt for WidgetActionCall<Op> {
    #[inline]
    fn into_modifier(self) -> WidgetActionModifier {
        widget_press_action(self)
    }

    #[inline]
    fn write_to(self, tx: &mut Transaction<'_>, node: NodeId) -> bool {
        let (spec, payload, _) = self.into_parts();
        write_action_parts(tx, node, spec, &payload)
    }

    #[inline]
    fn into_action_row(self) -> WidgetActionRow {
        let (spec, payload, _) = self.into_parts();
        spec_and_payload_to_row(spec, payload)
    }
}

impl<Op: 'static> WidgetActionCallExt for WidgetToggleActionCall<Op> {
    #[inline]
    fn into_modifier(self) -> WidgetActionModifier {
        widget_toggle_action(self)
    }

    #[inline]
    fn write_to(self, tx: &mut Transaction<'_>, node: NodeId) -> bool {
        let (spec, payload, _) = self.into_parts();
        write_action_parts(tx, node, spec, &payload)
    }

    #[inline]
    fn into_action_row(self) -> WidgetActionRow {
        let (spec, payload, _) = self.into_parts();
        spec_and_payload_to_row(spec, payload)
    }
}

impl<I: IntoRpcIntent> WidgetActionCallExt for WidgetRpcCall<I> {
    #[inline]
    fn into_modifier(self) -> WidgetActionModifier {
        widget_rpc_press_action(self)
    }

    #[inline]
    fn write_to(self, tx: &mut Transaction<'_>, node: NodeId) -> bool {
        let (spec, payload, _) = self.into_parts();
        write_action_parts(tx, node, spec, &payload)
    }

    #[inline]
    fn into_action_row(self) -> WidgetActionRow {
        let (spec, payload, _) = self.into_parts();
        spec_and_payload_to_row(spec, payload)
    }
}

impl<I: IntoRpcIntent> WidgetActionCallExt for WidgetToggleRpcCall<I> {
    #[inline]
    fn into_modifier(self) -> WidgetActionModifier {
        widget_rpc_toggle_action(self)
    }

    #[inline]
    fn write_to(self, tx: &mut Transaction<'_>, node: NodeId) -> bool {
        let (spec, payload, _) = self.into_parts();
        write_action_parts(tx, node, spec, &payload)
    }

    #[inline]
    fn into_action_row(self) -> WidgetActionRow {
        let (spec, payload, _) = self.into_parts();
        spec_and_payload_to_row(spec, payload)
    }
}
