//! CSS `filter` / `backdrop-filter` values from `Visual::filter` / `Visual::backdrop_filter`
//! lists. CSS functions are emitted as is, so the browser renders and transitions them natively;
//! functions CSS has no shorthand for (a raw 4×5 [`Filter::Matrix`], dilate / erode, directional
//! blur, drop shadows with a spread) become SVG filter primitives in an inline `data:` URL
//! (`svg.rs`, sRGB like the CSS shorthand functions).

use nativeview_abi::num::write_f32;
use nativeview_abi::ColorRgba;
use nativeview_store::{NodeStore, ResourceId};
use nativeview_tables::filter::{Filter, FilterList, FilterListRes};

use super::{write_px, WriteCss};

/// The two filter properties.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FilterProperty {
    /// `filter`.
    Filter,
    /// `backdrop-filter` (also written with the `-webkit-` prefix for Safari before 18).
    Backdrop,
}

impl FilterProperty {
    const fn names(self) -> &'static [&'static str] {
        match self {
            Self::Filter => &["filter:"],
            Self::Backdrop => &["backdrop-filter:", "-webkit-backdrop-filter:"],
        }
    }
}

/// Writes the space-separated CSS functions of `list` (sanitized), or `none` when empty.
///
/// SVG-backed functions at their identity are left out: browsers cannot interpolate a `url()`,
/// so one in either end of a transition makes the whole list change discretely. Leaving the
/// identity out keeps the CSS functions animating while such a function is off.
pub fn write_filter_value(list: &FilterList, out: &mut String) {
    let list = list.sanitized();
    let start = out.len();
    for f in list.as_slice() {
        let svg = svg::needs_svg(f);
        if svg && f.is_identity() {
            continue;
        }
        if out.len() > start {
            out.push(' ');
        }
        let (name, v) = match *f {
            Filter::Blur(v) => {
                out.push_str("blur(");
                write_px(v, out);
                out.push(')');
                continue;
            }
            Filter::Brightness(v) => ("brightness(", v),
            Filter::Contrast(v) => ("contrast(", v),
            Filter::Grayscale(v) => ("grayscale(", v),
            Filter::Invert(v) => ("invert(", v),
            Filter::Opacity(v) => ("opacity(", v),
            Filter::Saturate(v) => ("saturate(", v),
            Filter::Sepia(v) => ("sepia(", v),
            Filter::HueRotate(v) => {
                out.push_str("hue-rotate(");
                write_f32(out, v);
                out.push_str("deg)");
                continue;
            }
            _ if svg => {
                svg::write_svg_function(f, out);
                continue;
            }
            Filter::DropShadow { x, y, blur, color, .. } => {
                out.push_str("drop-shadow(");
                write_px(x, out);
                out.push(' ');
                write_px(y, out);
                out.push(' ');
                write_px(blur, out);
                out.push(' ');
                ColorRgba::from(color).write_css(out);
                out.push(')');
                continue;
            }
            Filter::Matrix(_) | Filter::Dilate { .. } | Filter::Erode { .. } | Filter::DirectionalBlur { .. } => unreachable!(),
        };
        out.push_str(name);
        write_f32(out, v);
        out.push(')');
    }
    if out.len() == start {
        out.push_str("none");
    }
}

/// Writes `prop: <list>;` (both spellings for `backdrop-filter`). An empty list writes `none`
/// only when `reset` (a rule clearing a base value); otherwise nothing.
pub fn write_filter_decl(prop: FilterProperty, list: &FilterList, reset: bool, out: &mut String) {
    if list.is_empty() && !reset {
        return;
    }
    for name in prop.names() {
        out.push_str(name);
        write_filter_value(list, out);
        out.push(';');
    }
}

/// Writes the declaration of the list behind resource `id` (`ResourceId::NONE` = `none`).
pub fn write_filter_res_decl(store: &NodeStore, prop: FilterProperty, id: ResourceId, reset: bool, out: &mut String) {
    let list = if id.is_none() {
        FilterList::NONE
    } else {
        match store.resource::<FilterListRes>(id) {
            Some(v) => v.functions(),
            None => return,
        }
    };
    write_filter_decl(prop, &list, reset, out);
}

mod svg;

#[cfg(test)]
mod tests;
