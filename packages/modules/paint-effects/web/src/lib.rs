//! Web stylesheet rendering for the paint effect tables.

use std::marker::PhantomData;

use nativeview_abi::num::write_f32;
use nativeview_abi::{ColorRgba, table::MAX_TABLE_WORDS};
use nativeview_backend_web::css::{WriteCss, write_px};
use nativeview_backend_web::{WebTableCaps, WebTableRegistry, WebTableSystem};
use nativeview_paint_effects::{
    BackdropFilter, BackgroundPattern, BackgroundPatternRef, DropShadow, PatternKind,
};
use nativeview_store::{NodeId, NodeStore, NvTable, Rgba, RowPatchView, TableSlot};

/// Installs paint effects into the renderer's base and conditional stylesheets.
pub fn register_paint_effects_web(registry: &mut WebTableRegistry) {
    registry
        .register(PaintEffectSystem::<DropShadow>(PhantomData))
        .register(PaintEffectSystem::<BackgroundPattern>(PhantomData))
        .register(PaintEffectSystem::<BackdropFilter>(PhantomData));
}

trait PaintCss: NvTable {
    const PATCHABLE: bool = true;

    fn write_css(row: Self::Ref<'_>, reset: bool, out: &mut String);
}

struct PaintEffectSystem<T>(PhantomData<fn() -> T>);

impl<T: PaintCss> WebTableSystem for PaintEffectSystem<T> {
    fn slot(&self) -> TableSlot {
        T::slot()
    }

    fn capabilities(&self) -> WebTableCaps {
        if T::PATCHABLE {
            WebTableCaps::STRUCTURAL_CSS | WebTableCaps::PATCH_CSS
        } else {
            WebTableCaps::STRUCTURAL_CSS
        }
    }

    fn write_structural_css(
        &self,
        store: &NodeStore,
        node: NodeId,
        _: Option<&str>,
        out: &mut String,
    ) {
        if let Some(row) = store.try_row::<T>(node) {
            T::write_css(row, false, out);
        }
    }

    fn write_patch_css(&self, store: &NodeStore, patch: RowPatchView<'_>, out: &mut String) {
        if !patch.has_table::<T>() {
            return;
        }
        let mut words = [0; MAX_TABLE_WORDS];
        let words = &mut words[..T::DESC.words()];
        words.copy_from_slice(T::DESC.defaults);
        patch.apply_table::<T>(words);
        T::write_css(store.row_from_words::<T>(words), true, out);
    }
}

impl PaintCss for DropShadow {
    fn write_css(row: Self::Ref<'_>, reset: bool, out: &mut String) {
        write_drop_shadow_css(
            row.offset_x(),
            row.offset_y(),
            row.blur_radius(),
            row.color(),
            reset,
            out,
        );
    }
}

impl PaintCss for BackdropFilter {
    fn write_css(row: Self::Ref<'_>, reset: bool, out: &mut String) {
        write_backdrop_filter_css(row.blur_radius(), row.saturate(), reset, out);
    }
}

impl PaintCss for BackgroundPattern {
    const PATCHABLE: bool = false;

    fn write_css(row: Self::Ref<'_>, _: bool, out: &mut String) {
        write_background_pattern_css(row, out);
    }
}

fn write_background_pattern_css(pat: BackgroundPatternRef<'_>, out: &mut String) {
    let kind = pat.kind();
    let c = ColorRgba::from(pat.color());
    let spacing = pat.spacing();
    let stroke = pat.stroke();
    if kind != PatternKind::None
        && c.a > 0
        && spacing.is_finite()
        && spacing > 0.0
        && stroke.is_finite()
        && stroke > 0.0
    {
        match kind {
            PatternKind::None => {}
            PatternKind::Dots => {
                out.push_str("background-image:radial-gradient(");
                c.write_css(out);
                out.push(' ');
                write_px(stroke, out);
                out.push_str(",transparent ");
                write_px(stroke, out);
                out.push_str(");background-size:");
                write_px(spacing, out);
                out.push(' ');
                write_px(spacing, out);
                out.push(';');
            }
            PatternKind::Grid => {
                out.push_str("background-image:linear-gradient(to right,");
                c.write_css(out);
                out.push(' ');
                write_px(stroke, out);
                out.push_str(",transparent ");
                write_px(stroke, out);
                out.push_str("),linear-gradient(to bottom,");
                c.write_css(out);
                out.push(' ');
                write_px(stroke, out);
                out.push_str(",transparent ");
                write_px(stroke, out);
                out.push_str(");background-size:");
                write_px(spacing, out);
                out.push(' ');
                write_px(spacing, out);
                out.push(';');
            }
            PatternKind::Stripes => {
                let angle = if pat.angle_deg().is_finite() {
                    pat.angle_deg()
                } else {
                    45.0
                };
                out.push_str("background-image:repeating-linear-gradient(");
                write_f32(out, angle);
                out.push_str("deg,");
                c.write_css(out);
                out.push_str(" 0,");
                c.write_css(out);
                out.push(' ');
                write_px(stroke, out);
                out.push_str(",transparent ");
                write_px(stroke, out);
                out.push_str(",transparent ");
                write_px(spacing, out);
                out.push_str(");");
            }
            PatternKind::Rings => {
                let cx = if pat.center_x().is_finite() {
                    pat.center_x().clamp(0.0, 1.0)
                } else {
                    0.5
                };
                let cy = if pat.center_y().is_finite() {
                    pat.center_y().clamp(0.0, 1.0)
                } else {
                    0.5
                };
                let gap = (spacing - stroke).max(0.0);
                out.push_str("background-image:repeating-radial-gradient(circle at ");
                write_f32(out, cx * 100.0);
                out.push_str("% ");
                write_f32(out, cy * 100.0);
                out.push_str("%,transparent 0,transparent ");
                write_px(gap, out);
                out.push(',');
                c.write_css(out);
                out.push(' ');
                write_px(gap, out);
                out.push(',');
                c.write_css(out);
                out.push(' ');
                write_px(spacing, out);
                out.push_str(");");
            }
        }
    }

    let ms = pat.mask_start();
    let me = pat.mask_end();
    if ms.is_finite() && me.is_finite() && me > ms {
        let angle = if pat.mask_angle_deg().is_finite() {
            pat.mask_angle_deg()
        } else {
            180.0
        };
        let s_pct = ms.clamp(0.0, 1.0) * 100.0;
        let e_pct = me.clamp(0.0, 1.0) * 100.0;
        for prop in ["mask-image:", "-webkit-mask-image:"] {
            out.push_str(prop);
            out.push_str("linear-gradient(");
            write_f32(out, angle);
            out.push_str("deg,transparent ");
            write_f32(out, s_pct);
            out.push_str("%,#000 ");
            write_f32(out, e_pct);
            out.push_str("%);");
        }
    }
}

fn write_backdrop_filter_css(blur_radius: f32, saturate: f32, reset: bool, out: &mut String) {
    let blur = if blur_radius.is_finite() {
        blur_radius.max(0.0)
    } else {
        0.0
    };
    let sat = if saturate.is_finite() {
        saturate.max(0.0)
    } else {
        1.0
    };
    let has_blur = blur > 0.0;
    let has_sat = (sat - 1.0).abs() > 1e-4;
    if !has_blur && !has_sat {
        if reset {
            out.push_str("backdrop-filter:none;-webkit-backdrop-filter:none;");
        }
        return;
    }
    for prop in ["backdrop-filter:", "-webkit-backdrop-filter:"] {
        out.push_str(prop);
        if has_blur {
            out.push_str("blur(");
            write_px(blur, out);
            out.push(')');
        }
        if has_sat {
            if has_blur {
                out.push(' ');
            }
            out.push_str("saturate(");
            write_f32(out, sat * 100.0);
            out.push_str("%)");
        }
        out.push(';');
    }
}

fn write_drop_shadow_css(
    offset_x: f32,
    offset_y: f32,
    blur_radius: f32,
    color: Rgba,
    reset: bool,
    out: &mut String,
) {
    let c = ColorRgba::from(color);
    if c.a == 0 {
        if reset {
            out.push_str("filter:none;");
        }
        return;
    }
    let ox = if offset_x.is_finite() { offset_x } else { 0.0 };
    let oy = if offset_y.is_finite() { offset_y } else { 0.0 };
    let blur = if blur_radius.is_finite() {
        blur_radius.max(0.0)
    } else {
        0.0
    };
    out.push_str("filter:drop-shadow(");
    write_px(ox, out);
    out.push(' ');
    write_px(oy, out);
    out.push(' ');
    write_px(blur, out);
    out.push(' ');
    c.write_css(out);
    out.push_str(");");
}
