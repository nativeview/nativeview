//! The conformance cases, grouped by family (`< 650` lines per file, `[INV:max-file-lines]`).
//! Every asserted node is explicitly sized: hosts measure text with OS fonts, so intrinsic text
//! sizes are never asserted.

mod a11y_components;
mod hit_input;
mod layout;
mod paint_style;
mod top_layer;
mod transform;

use nativeview_abi::InteractionEvent::Press;
use nativeview_store::{Length, NodeId, Rgba, Transaction};
use nativeview_tables::tables::{AlignItems, Interaction, Layout, Position, Visual};

use crate::model::CaseVector;

pub(super) const W: f32 = 320.0;
pub(super) const H: f32 = 240.0;
pub(super) const BG: Rgba = Rgba::rgb(240, 240, 240);
pub(super) const RED: Rgba = Rgba::rgb(220, 38, 38);
pub(super) const GREEN: Rgba = Rgba::rgb(22, 163, 74);
pub(super) const BLUE: Rgba = Rgba::rgb(37, 99, 235);
pub(super) const WHITE: Rgba = Rgba::rgb(255, 255, 255);
pub(super) const TRACK: Rgba = Rgba::rgb(64, 64, 64);

/// Every case, in run order.
#[must_use]
pub fn cases() -> Vec<CaseVector> {
    let mut out = Vec::new();
    out.extend(layout::cases());
    out.extend(hit_input::cases());
    out.extend(a11y_components::cases());
    out.extend(paint_style::cases());
    out.extend(top_layer::cases());
    out.extend(transform::cases());
    out
}

pub(super) fn sized(tx: &mut Transaction<'_>, w: f32, h: f32) -> NodeId {
    let id = tx.create();
    tx.edit::<Layout>(id).width(Length::points(w)).height(Length::points(h)).flex_shrink(0.0);
    id
}

/// A full-viewport background container under `ROOT`, holding `kids`.
pub(super) fn background(tx: &mut Transaction<'_>, kids: &[NodeId]) -> NodeId {
    let bg = tx.create();
    tx.edit::<Layout>(bg).width(Length::percent(100.0)).height(Length::percent(100.0)).align_items(AlignItems::FlexStart);
    tx.edit::<Visual>(bg).background(BG);
    tx.set_children(bg, kids);
    tx.set_children(NodeId::ROOT, &[bg]);
    bg
}

pub(super) fn absolute(tx: &mut Transaction<'_>, id: NodeId, x: f32, y: f32) {
    tx.edit::<Layout>(id).position(Position::Absolute).inset_left(Length::points(x)).inset_top(Length::points(y));
}

pub(super) fn pad(tx: &mut Transaction<'_>, id: NodeId, p: f32) {
    let p = Length::points(p);
    tx.edit::<Layout>(id).padding_top(p).padding_right(p).padding_bottom(p).padding_left(p);
}

pub(super) fn pressable(tx: &mut Transaction<'_>, w: f32, h: f32) -> NodeId {
    let id = sized(tx, w, h);
    tx.edit::<Interaction>(id).listen(Press);
    tx.edit::<Visual>(id).background(BLUE);
    id
}
