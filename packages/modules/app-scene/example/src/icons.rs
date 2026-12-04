//! Multi-DPI monochrome template tray icon generator (`16x16 @1x` + `32x32 @2x`).

use nativeview_desktop_menu::TrayIconFrame;

/// Generates a multi-DPI (`16x16 @1x` + `32x32 @2x`) monochrome template icon (`alpha` mask).
#[must_use]
pub fn build_tray_icon_frames() -> Vec<TrayIconFrame> {
    fn render_meter(dim: u32, scale_x100: u16) -> TrayIconFrame {
        let mut rgba = vec![0u8; (dim * dim * 4) as usize];
        let bars: [(f32, f32); 3] = [(0.18, 0.45), (0.44, 0.78), (0.70, 0.60)];
        let bar_w = (dim as f32 * 0.16).max(2.0);
        for (bx_norm, bh_norm) in bars {
            let x0 = (dim as f32 * bx_norm).round() as u32;
            let x1 = ((x0 as f32 + bar_w).round() as u32).min(dim);
            let h = (dim as f32 * bh_norm).round() as u32;
            let y1 = dim.saturating_sub((dim / 8).max(1));
            let y0 = y1.saturating_sub(h);
            for y in y0..y1 {
                for x in x0..x1 {
                    let off = ((y * dim + x) * 4) as usize;
                    rgba[off] = 0;
                    rgba[off + 1] = 0;
                    rgba[off + 2] = 0;
                    rgba[off + 3] = 255;
                }
            }
        }
        TrayIconFrame {
            width: dim,
            height: dim,
            scale_x100,
            rgba,
        }
    }
    vec![render_meter(16, 100), render_meter(32, 200)]
}
