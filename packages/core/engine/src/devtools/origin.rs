//! Where a node and its values were written, as DevTools shows it.

use core::fmt;
use core::panic::Location;

use nativeview_codec::NvCodec;
use serde::{Deserialize, Serialize};

/// A place in the source of the app.
///
/// Line and column are those of the source the app was built from. They stay the name of the place
/// while the text around it changes.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, NvCodec)]
pub struct SourcePlace {
    /// Path as the compiler saw it: relative to the workspace for crates of the workspace.
    pub file: String,
    /// 1-based line.
    pub line: u32,
    /// 1-based column.
    pub col: u32,
    /// Source text that stands at the place now, added by `nv dev`.
    pub code: Option<String>,
    /// Line and column where the place is now, when it moved since the build. Added by `nv dev`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub now: Option<(u32, u32)>,
    /// The value at the place that somebody can type over ([`SourceChange::Type`]). Added by
    /// `nv dev` for the source of the app: that of a library is only shown.
    ///
    /// [`SourceChange::Type`]: super::SourceChange::Type
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub value: Option<SourceValue>,
}

/// A value that stands in the source.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, NvCodec)]
pub struct SourceValue {
    /// What it is: `class`, `text`, or the name of the input or the builder that gets it.
    pub name: String,
    /// The value. A string has no quotes here.
    pub text: String,
    /// When this value lives inside a `recipe!` variant arm, the name of that variant
    /// (e.g. `"Default"` or `"Compact"`). `None` for component base or non-variant values.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub variant: Option<String>,
}

impl From<&Location<'_>> for SourcePlace {
    fn from(at: &Location<'_>) -> Self {
        Self {
            file: at.file().to_owned(),
            line: at.line(),
            col: at.column(),
            ..Self::default()
        }
    }
}

impl fmt::Display for SourcePlace {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let (line, col) = self.now.unwrap_or((self.line, self.col));
        write!(f, "{}:{line}:{col}", self.file)
    }
}

/// One component around a node.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ComponentUse {
    /// Name of the `#[component]`.
    pub name: String,
    /// The function under `#[component]`.
    pub defined: Option<SourcePlace>,
    /// Where the parent uses the component.
    pub used: Option<SourcePlace>,
    /// Name of each input that was given, and where. An input that is missing has its default.
    pub inputs: Vec<(String, SourcePlace)>,
}

/// The places that set one field.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FieldPlaces {
    /// Table of the field.
    pub table: u64,
    /// Name of the field.
    pub field: String,
    /// The first place set the value on screen. The others set the same field and are covered by
    /// it, or, for a value that is put together from parts, are the other parts.
    pub places: Vec<SourcePlace>,
}

/// Where a node comes from. The app answers this for DevTools; places are only known in builds with
/// the `origins` feature.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct NodeOrigin {
    /// The element that created the node.
    pub place: Option<SourcePlace>,
    /// Components around the node, outermost first.
    pub components: Vec<ComponentUse>,
    /// Places of the fields that were set, when they were asked for.
    pub fields: Vec<FieldPlaces>,
}

impl NodeOrigin {
    /// Name of the component whose body holds the element.
    pub fn component(&self) -> Option<&str> {
        self.components.last().map(|c| c.name.as_str())
    }

    /// Takes the places of `field` out of the list.
    pub(crate) fn take_places(&mut self, table: u64, field: &str) -> Vec<SourcePlace> {
        self.fields
            .iter_mut()
            .find(|f| f.table == table && f.field == field)
            .map(|f| core::mem::take(&mut f.places))
            .unwrap_or_default()
    }
}
