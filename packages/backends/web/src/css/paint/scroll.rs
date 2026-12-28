//! Scroll container and scroll fading-edge CSS emission (base and patch) extracted from
//! [`super`] to keep paint modules focused and well under the file-size ceiling.

use nativeview_abi::num::write_u64;
use nativeview_store::{prop_written, Word};
use nativeview_tables::tables::{
    OverflowAnchor, OverscrollBehavior, Scroll, ScrollAxes, ScrollRef, ScrollSnapAxis,
    ScrollSnapStrictness, Scrollbars,
};

pub(super) fn write_scroll_fading_edge_css(
    axes: ScrollAxes,
    len_dp: f32,
    clear_scrollbars: bool,
    out: &mut String,
) {
    if !len_dp.is_finite() || len_dp <= 0.0 || axes == ScrollAxes::None {
        return;
    }
    out.push_str("--nv-fe:");
    crate::css::write_px(len_dp, out);
    out.push(';');
    let write_grad = |dir: &str, s: &str, e: &str, buf: &mut String| {
        buf.push_str("linear-gradient(to ");
        buf.push_str(dir);
        buf.push_str(",rgb(0 0 0 / var(");
        buf.push_str(s);
        buf.push_str(",1)) 0,#000 min(var(--nv-fe,0px),50%),#000 calc(100% - min(var(--nv-fe,0px),50%)),rgb(0 0 0 / var(");
        buf.push_str(e);
        buf.push_str(",1)) 100%)");
    };
    const SOLID: &str = "linear-gradient(#000 0 0)";
    for prop in ["mask-image:", "-webkit-mask-image:"] {
        out.push_str(prop);
        match (axes, clear_scrollbars) {
            (ScrollAxes::Vertical, false) => write_grad("bottom", "--nv-ft", "--nv-fb", out),
            (ScrollAxes::Horizontal, false) => write_grad("right", "--nv-fl", "--nv-fr", out),
            (ScrollAxes::Both, false) => {
                write_grad("bottom", "--nv-ft", "--nv-fb", out);
                out.push(',');
                write_grad("right", "--nv-fl", "--nv-fr", out);
            }
            (ScrollAxes::Vertical, true) => {
                write_grad("bottom", "--nv-ft", "--nv-fb", out);
                for _ in 0..3 {
                    out.push(',');
                    out.push_str(SOLID);
                }
            }
            (ScrollAxes::Horizontal, true) => {
                write_grad("right", "--nv-fl", "--nv-fr", out);
                for _ in 0..3 {
                    out.push(',');
                    out.push_str(SOLID);
                }
            }
            (ScrollAxes::Both, true) => {
                for _ in 0..4 {
                    out.push_str(SOLID);
                    out.push(',');
                }
                write_grad("bottom", "--nv-ft", "--nv-fb", out);
                out.push(',');
                write_grad("right", "--nv-fl", "--nv-fr", out);
            }
            (ScrollAxes::None, _) => {}
        }
        out.push(';');
    }
    // Exempt classic scrollbar gutters (`border-box \ padding-box`) plus standardized thin overlay
    // strips (`--nv-sb-inline` / `--nv-sb-block`, `0px` on classic hosts and sibling `ScrollArea`).
    let extra = match (axes, clear_scrollbars) {
        (ScrollAxes::Both, false) => "mask-composite:intersect;-webkit-mask-composite:source-in;",
        (ScrollAxes::Vertical, true) => "mask-clip:padding-box,padding-box,border-box,padding-box;-webkit-mask-clip:padding-box,padding-box,border-box,padding-box;mask-position:0 0,calc((1 - var(--nv-rtl,0)) * 100%) 0,0 0,0 0;-webkit-mask-position:0 0,calc((1 - var(--nv-rtl,0)) * 100%) 0,0 0,0 0;mask-size:100% 100%,var(--nv-sb-inline,0px) 100%,100% 100%,100% 100%;-webkit-mask-size:100% 100%,var(--nv-sb-inline,0px) 100%,100% 100%,100% 100%;mask-repeat:no-repeat;-webkit-mask-repeat:no-repeat;mask-composite:add,add,subtract;-webkit-mask-composite:source-over,source-over,source-out;",
        (ScrollAxes::Horizontal, true) => "mask-clip:padding-box,padding-box,border-box,padding-box;-webkit-mask-clip:padding-box,padding-box,border-box,padding-box;mask-position:0 0,0 100%,0 0,0 0;-webkit-mask-position:0 0,0 100%,0 0,0 0;mask-size:100% 100%,100% var(--nv-sb-block,0px),100% 100%,100% 100%;-webkit-mask-size:100% 100%,100% var(--nv-sb-block,0px),100% 100%,100% 100%;mask-repeat:no-repeat;-webkit-mask-repeat:no-repeat;mask-composite:add,add,subtract;-webkit-mask-composite:source-over,source-over,source-out;",
        (ScrollAxes::Both, true) => "mask-clip:padding-box,padding-box,border-box,padding-box,padding-box,padding-box;-webkit-mask-clip:padding-box,padding-box,border-box,padding-box,padding-box,padding-box;mask-position:calc((1 - var(--nv-rtl,0)) * 100%) 0,0 100%,0 0,0 0,0 0,0 0;-webkit-mask-position:calc((1 - var(--nv-rtl,0)) * 100%) 0,0 100%,0 0,0 0,0 0,0 0;mask-size:var(--nv-sb-inline,0px) 100%,100% var(--nv-sb-block,0px),100% 100%,100% 100%,100% 100%,100% 100%;-webkit-mask-size:var(--nv-sb-inline,0px) 100%,100% var(--nv-sb-block,0px),100% 100%,100% 100%,100% 100%,100% 100%;mask-repeat:no-repeat;-webkit-mask-repeat:no-repeat;mask-composite:add,add,subtract,subtract,intersect;-webkit-mask-composite:source-over,source-over,source-out,source-out,source-in;",
        _ => "",
    };
    out.push_str(extra);
}

fn write_scroll_snap_type_css(
    axis: ScrollSnapAxis,
    strictness: ScrollSnapStrictness,
    out: &mut String,
) {
    let prefix = match axis {
        ScrollSnapAxis::None => {
            out.push_str("scroll-snap-type:none;");
            return;
        }
        ScrollSnapAxis::X => "scroll-snap-type:x ",
        ScrollSnapAxis::Y => "scroll-snap-type:y ",
        ScrollSnapAxis::Both => "scroll-snap-type:both ",
    };
    out.push_str(prefix);
    out.push_str(match strictness {
        ScrollSnapStrictness::Proximity => "proximity;",
        ScrollSnapStrictness::Mandatory => "mandatory;",
    });
}

fn write_scroll_padding_css(top: u16, right: u16, bottom: u16, left: u16, out: &mut String) {
    if top == 0 && right == 0 && bottom == 0 && left == 0 {
        return;
    }
    if top == right && right == bottom && bottom == left {
        out.push_str("scroll-padding:");
        write_u64(out, u64::from(top));
        out.push_str("px;");
        return;
    }
    for (prop, val) in [
        ("scroll-padding-top:", top),
        ("scroll-padding-right:", right),
        ("scroll-padding-bottom:", bottom),
        ("scroll-padding-left:", left),
    ] {
        if val > 0 {
            out.push_str(prop);
            write_u64(out, u64::from(val));
            out.push_str("px;");
        }
    }
}

pub(super) fn write_scroll_node_css(sc: ScrollRef<'_>, out: &mut String) {
    let always_bars = sc.scrollbars() == Scrollbars::Always;
    match (sc.axes(), always_bars) {
        (ScrollAxes::Vertical, false) => out.push_str("overflow-y:auto;overflow-x:clip;"),
        (ScrollAxes::Vertical, true) => out.push_str("overflow-y:scroll;overflow-x:clip;"),
        (ScrollAxes::Horizontal, false) => out.push_str("overflow-x:auto;overflow-y:clip;"),
        (ScrollAxes::Horizontal, true) => out.push_str("overflow-x:scroll;overflow-y:clip;"),
        (ScrollAxes::Both, false) => out.push_str("overflow:auto;"),
        (ScrollAxes::Both, true) => out.push_str("overflow:scroll;"),
        (ScrollAxes::None, _) => out.push_str("overflow:hidden;"),
    }
    if sc.scroll_snap_axis() != ScrollSnapAxis::None {
        write_scroll_snap_type_css(sc.scroll_snap_axis(), sc.scroll_snap_strictness(), out);
    } else if sc.paging() {
        match sc.axes() {
            ScrollAxes::Horizontal => out.push_str("scroll-snap-type:x mandatory;"),
            ScrollAxes::Vertical => out.push_str("scroll-snap-type:y mandatory;"),
            ScrollAxes::Both => out.push_str("scroll-snap-type:both mandatory;"),
            ScrollAxes::None => {}
        }
    }
    write_scroll_padding_css(
        sc.scroll_padding_top(),
        sc.scroll_padding_right(),
        sc.scroll_padding_bottom(),
        sc.scroll_padding_left(),
        out,
    );
    if sc.scrollbars() == Scrollbars::Never {
        out.push_str("scrollbar-width:none;");
    }
    match sc.overscroll_behavior_x() {
        OverscrollBehavior::Auto => {}
        OverscrollBehavior::Contain => out.push_str("overscroll-behavior-x:contain;"),
        OverscrollBehavior::None => out.push_str("overscroll-behavior-x:none;"),
    }
    match sc.overscroll_behavior_y() {
        OverscrollBehavior::Auto => {}
        OverscrollBehavior::Contain => out.push_str("overscroll-behavior-y:contain;"),
        OverscrollBehavior::None => out.push_str("overscroll-behavior-y:none;"),
    }
    if sc.maintain_visible_content_position() {
        out.push_str("overflow-anchor:auto;");
    } else if sc.overflow_anchor() == OverflowAnchor::None {
        out.push_str("overflow-anchor:none;");
    }
    write_scroll_fading_edge_css(
        sc.axes(),
        sc.fading_edge_length(),
        sc.scrollbars() != Scrollbars::Never,
        out,
    );
}

pub(in crate::css) fn write_patch_scroll_css(
    scw: &[Word],
    scm: &[u32],
    has_sc: bool,
    out: &mut String,
) {
    if !has_sc || !nativeview_tables::usage::scroll_used() {
        return;
    }
    if prop_written(scm, Scroll::SCROLL_SNAP_AXIS)
        || prop_written(scm, Scroll::SCROLL_SNAP_STRICTNESS)
    {
        write_scroll_snap_type_css(
            Scroll::SCROLL_SNAP_AXIS.get(scw),
            Scroll::SCROLL_SNAP_STRICTNESS.get(scw),
            out,
        );
    }
    for (prop_name, field) in [
        ("scroll-padding-top:", Scroll::SCROLL_PADDING_TOP),
        ("scroll-padding-right:", Scroll::SCROLL_PADDING_RIGHT),
        ("scroll-padding-bottom:", Scroll::SCROLL_PADDING_BOTTOM),
        ("scroll-padding-left:", Scroll::SCROLL_PADDING_LEFT),
    ] {
        if prop_written(scm, field) {
            out.push_str(prop_name);
            let v = field.get(scw);
            write_u64(out, u64::from(v));
            if v > 0 {
                out.push_str("px");
            }
            out.push(';');
        }
    }
    if prop_written(scm, Scroll::SCROLLBARS) {
        match Scroll::SCROLLBARS.get(scw) {
            Scrollbars::Never => out.push_str("scrollbar-width:none;"),
            Scrollbars::Auto => out.push_str("scrollbar-width:auto;"),
            Scrollbars::Always => {
                let axes = if prop_written(scm, Scroll::AXES) {
                    Scroll::AXES.get(scw)
                } else {
                    ScrollAxes::Both
                };
                match axes {
                    ScrollAxes::Vertical => out.push_str("overflow-y:scroll;scrollbar-width:auto;"),
                    ScrollAxes::Horizontal => {
                        out.push_str("overflow-x:scroll;scrollbar-width:auto;")
                    }
                    ScrollAxes::Both => out.push_str("overflow:scroll;scrollbar-width:auto;"),
                    ScrollAxes::None => out.push_str("scrollbar-width:auto;"),
                }
            }
        }
    }
    if !prop_written(scm, Scroll::FADING_EDGE_LENGTH) {
        return;
    }
    let raw = Scroll::FADING_EDGE_LENGTH.get(scw);
    let len = if raw.is_finite() { raw.max(0.0) } else { 0.0 };
    if len > 0.0 {
        let axes = if prop_written(scm, Scroll::AXES) {
            Scroll::AXES.get(scw)
        } else {
            ScrollAxes::Both
        };
        let clear_scrollbars = !prop_written(scm, Scroll::SCROLLBARS)
            || Scroll::SCROLLBARS.get(scw) != Scrollbars::Never;
        write_scroll_fading_edge_css(axes, len, clear_scrollbars, out);
    } else {
        out.push_str("--nv-fe:0px;mask-image:none;-webkit-mask-image:none;");
    }
}
