//! What of a node stands in the source as a value that can be typed over.

use nativeview_engine::devtools::{NodeDetailInfo, SourceChange, SourceEdit, SourcePlace};

/// A value of the node, and how to change it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Value {
    /// Where it stands.
    pub(crate) place: SourcePlace,
    /// The input of the component that it is, and where that component is defined.
    input: Option<(String, Option<SourcePlace>)>,
    /// What it is called: `class`, `text`, the name of a builder, or of an input.
    pub(crate) name: String,
    /// The value without its quotes.
    pub(crate) text: String,
    /// Active `recipe!` variant arm name (e.g. `"Compact"`), or `None` for base / non-variant values.
    pub(crate) variant: Option<String>,
}

impl Value {
    fn at(place: &SourcePlace, input: Option<(&str, Option<&SourcePlace>)>) -> Option<Self> {
        let value = place.value.as_ref()?;
        Some(Self {
            place: place.clone(),
            input: input.map(|(name, component)| (name.to_owned(), component.cloned())),
            name: value.name.clone(),
            text: value.text.clone(),
            variant: value.variant.clone(),
        })
    }

    /// What it is in the source, whatever it is now.
    pub(crate) fn key(&self) -> (String, u32, u32, String) {
        (self.place.file.clone(), self.place.line, self.place.col, self.name.clone())
    }

    /// Whether it is given to the component by whoever uses it. Everything else is the same in all
    /// uses.
    pub(crate) fn is_input(&self) -> bool {
        self.input.is_some()
    }

    pub(crate) fn is_at(&self, other: &Self) -> bool {
        self.key() == other.key()
    }

    /// The change that writes `text` there.
    pub(crate) fn with(&self, text: &str) -> SourceEdit {
        let (input, component) = self.input.clone().unzip();
        let change = SourceChange::Type { input, text: text.to_owned() };
        SourceEdit { place: self.place.clone(), change, component: component.flatten() }
    }
}

/// The values of the node: what its component was given, its text, and its styles, in this order. A
/// value that is calculated is not one of them, nor is one in the source of a library.
pub(crate) fn source_values(detail: &NodeDetailInfo) -> Vec<Value> {
    let mut values: Vec<Value> = Vec::new();
    if let Some(component) = detail.components.last() {
        let defined = component.defined.as_ref();
        values.extend(component.inputs.iter().filter_map(|(name, place)| Value::at(place, Some((name, defined)))));
    }
    let mut own: Vec<Value> = Vec::new();
    for place in detail.tables.iter().flat_map(|t| &t.fields).flat_map(|f| &f.places) {
        let value = Value::at(place, None);
        own.extend(value.filter(|v| !own.iter().any(|known| known.is_at(v))));
    }
    // In the order of the file, and the text before the styles.
    own.sort_by(|a, b| {
        let key = |v: &Value| (v.name != "text", v.place.file.clone(), v.place.line, v.place.col);
        key(a).cmp(&key(b))
    });
    values.extend(own);
    values
}
