//! CSS `filter` / `backdrop-filter` values from `Visual::filter` / `Visual::backdrop_filter`
//! lists. CSS functions are emitted as is, so the browser renders and transitions them natively;
//! a raw 4×5 [`Filter::Matrix`] becomes an SVG `feColorMatrix` filter referenced through an inline
//! `data:` URL (sRGB, like the CSS shorthand functions).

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
pub fn write_filter_value(list: &FilterList, out: &mut String) {
    let list = list.sanitized();
    if list.is_empty() {
        out.push_str("none");
        return;
    }
    for (i, f) in list.as_slice().iter().enumerate() {
        if i > 0 {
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
            Filter::DropShadow { x, y, blur, color } => {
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
            Filter::Matrix(m) => {
                out.push_str("url(\"data:image/svg+xml,%3Csvg xmlns='http://www.w3.org/2000/svg'%3E%3Cfilter id='m' color-interpolation-filters='sRGB'%3E%3CfeColorMatrix values='");
                for (k, c) in m.0.iter().enumerate() {
                    if k > 0 {
                        out.push(' ');
                    }
                    write_f32(out, *c);
                }
                out.push_str("'/%3E%3C/filter%3E%3C/svg%3E#m\")");
                continue;
            }
        };
        out.push_str(name);
        write_f32(out, v);
        out.push(')');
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

#[cfg(test)]
mod tests;
