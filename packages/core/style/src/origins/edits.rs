//! What was edited since the app was built.

use std::sync::Arc;

use nativeview_store::origins::Edits;

use crate::{StyleEnv, ThemeValues, TypedStyle};

/// Code of one write: a builder with its arguments, or a class literal.
pub type StyleCode = Arc<dyn Fn(TypedStyle, &ThemeValues, &StyleEnv) -> TypedStyle + Send + Sync>;

/// The styles that were edited since the app was built.
///
/// Styles that are made or applied after a change of it follow. Whoever changes it has to have those
/// applied again that are on screen, as `ReactiveSurface::set_source_edits` does.
pub static STYLE_EDITS: Edits<StyleCode> = Edits::new();
