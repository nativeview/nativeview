//! `nv.transform` paint conformance: every host paints a node's `Transform2D` with the reference
//! matrix (`T(origin) * T(translate) * S(scale) * R(rotate) * T(-origin)`, clockwise degrees in
//! Y-down box coordinates), composes it through nested views, follows layout resizes of a
//! transformed box, and returns to the layout box when the row becomes identity or is detached.
//! Frames (`expect_frame`) stay layout boxes: transforms only move paint.

use nativeview_store::Length;
use nativeview_tables::tables::{Layout, Transform, Visual};

use super::{BG, BLUE, GREEN, RED, W, H, WHITE, absolute, background, sized};
use crate::builder::CaseBuilder;
use crate::model::CaseVector;

pub(super) fn cases() -> Vec<CaseVector> {
    vec![paint_transform()]
}

fn paint_transform() -> CaseVector {
    let mut c = CaseBuilder::new("paint/transform", W, H);
    let (spin, scaled, dot, moved) = c.frame(|tx| {
        // 80x40 at (40, 40), rotated 90deg about its center (80, 60): paints 60..100 x 20..100.
        let spin = sized(tx, 80.0, 40.0);
        absolute(tx, spin, 40.0, 40.0);
        tx.edit::<Visual>(spin).background(RED);
        tx.edit::<Transform>(spin).rotate_deg(90.0);
        // 40x40 at (200, 40), scale(2) about its top-left corner: paints 200..280 x 40..120.
        let scaled = sized(tx, 40.0, 40.0);
        absolute(tx, scaled, 200.0, 40.0);
        tx.edit::<Visual>(scaled).background(GREEN);
        tx.edit::<Transform>(scaled).scale_x(2.0).scale_y(2.0).origin_x(0.0).origin_y(0.0);
        // 10x10 child at (20, 20) inside `scaled`: the parent's scale carries it to 240..260 x 80..100.
        let dot = sized(tx, 10.0, 10.0);
        absolute(tx, dot, 20.0, 20.0);
        tx.edit::<Visual>(dot).background(WHITE);
        tx.set_children(scaled, &[dot]);
        // 40x40 at (40, 150), translate(100, 10) scaleY(0.5) about its bottom edge: paints
        // 140..180 x 180..200.
        let moved = sized(tx, 40.0, 40.0);
        absolute(tx, moved, 40.0, 150.0);
        tx.edit::<Visual>(moved).background(BLUE);
        tx.edit::<Transform>(moved).translate_x(100.0).translate_y(10.0).scale_y(0.5).origin_y(1.0);
        background(tx, &[spin, scaled, moved]);
        (spin, scaled, dot, moved)
    });
    c.expect_frames(&[spin, scaled, dot, moved])
        .expect_pixel(80.0, 30.0, RED)
        .expect_pixel(80.0, 90.0, RED)
        .expect_pixel(50.0, 60.0, BG)
        .expect_pixel(110.0, 60.0, BG)
        .expect_pixel(270.0, 110.0, GREEN)
        .expect_pixel(210.0, 50.0, GREEN)
        .expect_pixel(250.0, 90.0, WHITE)
        .expect_pixel(225.0, 65.0, GREEN)
        .expect_pixel(160.0, 190.0, BLUE)
        .expect_pixel(160.0, 175.0, BG)
        .expect_pixel(60.0, 170.0, BG);
    // Delta: `spin` returns to identity (row kept), `moved` detaches its row, `scaled` resizes
    // while transformed (20 wide: paints 200..240 x 40..120).
    c.frame(|tx| {
        tx.edit::<Transform>(spin).rotate_deg(0.0);
        tx.detach::<Transform>(moved);
        tx.edit::<Layout>(scaled).width(Length::points(20.0));
    });
    c.expect_frames(&[spin, scaled, moved])
        .expect_pixel(50.0, 60.0, RED)
        .expect_pixel(80.0, 30.0, BG)
        .expect_pixel(230.0, 110.0, GREEN)
        .expect_pixel(270.0, 110.0, BG)
        .expect_pixel(60.0, 170.0, BLUE)
        .expect_pixel(160.0, 190.0, BG);
    c.finish()
}
