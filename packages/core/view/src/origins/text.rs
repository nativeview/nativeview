//! Texts of `view!` with expressions in them, whose words can change while the app runs.

use std::borrow::Cow;

use nativeview_store::{NodeId, Transaction};
use nativeview_style_live::{Code, Part};

use super::edits::code_now;
use crate::node::FastOp;
use crate::prop::{IntoTextProp, TextProp};

/// What `view!` makes of such a text. Like in other builds, it is written once when no expression is
/// reactive.
#[doc(hidden)]
pub struct Interpolated {
    is_reactive: bool,
    make: Box<dyn Fn() -> String>,
}

impl Interpolated {
    pub fn new(is_reactive: bool, make: impl Fn() -> String + 'static) -> Self {
        Self { is_reactive, make: Box::new(make) }
    }
}

/// Marker of [`Interpolated`].
#[doc(hidden)]
pub struct InterpolatedMarker;

impl IntoTextProp<InterpolatedMarker> for Interpolated {
    fn into_text_prop(self) -> TextProp {
        TextProp::Derived(Box::new(move || Cow::Owned((self.make)())))
    }

    fn into_text_fast_op(self, write: fn(&mut Transaction<'_>, NodeId, &str)) -> FastOp {
        if self.is_reactive {
            FastOp::from_text_prop(self.into_text_prop(), write)
        } else {
            FastOp::made_text(self.make, write)
        }
    }
}

/// A text with expressions in it: `parts` as the app was built, or as they are now. `hole` writes the
/// value of one expression.
#[doc(hidden)]
pub fn interpolated(
    parts: &[TextPart],
    hole: &dyn Fn(u32, &mut core::fmt::Formatter<'_>) -> core::fmt::Result,
) -> String {
    let hole = |n| core::fmt::from_fn(move |f| hole(n, f)).to_string();
    let Some(Code::Text(now)) = code_now() else {
        let part = |part: &TextPart| match *part {
            TextPart::Str(text) => text.to_owned(),
            TextPart::Hole(n) => hole(n),
        };
        return parts.iter().map(part).collect();
    };
    // All expressions of the build are read, also one that is not shown now. The text goes on following
    // them, and has the right value when it comes back.
    let hole = |part: &TextPart| match *part {
        TextPart::Str(_) => None,
        TextPart::Hole(n) => Some((n, hole(n))),
    };
    let holes: Vec<(u32, String)> = parts.iter().filter_map(hole).collect();
    let part = |part| match part {
        Part::Str(text) => text,
        Part::Hole(n) => holes.iter().find(|(hole, _)| *hole == n).map(|(_, text)| text.clone()).unwrap_or_default(),
    };
    now.into_iter().map(part).collect()
}

/// A part of a text in `view!`.
#[doc(hidden)]
#[derive(Clone, Copy)]
pub enum TextPart {
    /// Characters.
    Str(&'static str),
    /// The expression with this number.
    Hole(u32),
}
