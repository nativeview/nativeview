//! Reading direction of a primitive: its own `direction` prop, or the locale around it.

use nativeview_interop::traits::{Locale, try_use_trait};
use nativeview_tables::LayoutDirection;

/// `true` when horizontal arrows and edges mirror: `explicit` decides, and without it the ambient
/// [`Locale`] (left-to-right when there is none).
pub(crate) fn is_rtl(explicit: Option<LayoutDirection>) -> bool {
    match explicit {
        Some(LayoutDirection::Rtl) => true,
        Some(LayoutDirection::Ltr) => false,
        None => try_use_trait::<Locale>().is_some_and(|l| l.is_rtl()),
    }
}
