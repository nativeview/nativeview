//! What a collection looks like, apart from the theme: [`CollectionLook`].

/// The lines between cells.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum GridLines {
    /// Hairlines between records.
    #[default]
    Rows,
    /// Lines between records and between fields, as in a sheet.
    All,
}

/// How high records are.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum RowSize {
    /// As many as possible.
    Compact,
    /// The usual height.
    #[default]
    Medium,
    /// Room around each record.
    Roomy,
}

impl RowSize {
    /// Height of a record in a table, before the scale of the text.
    pub(crate) const fn height(self) -> f32 {
        match self {
            Self::Compact => 28.0,
            Self::Medium => 34.0,
            Self::Roomy => 42.0,
        }
    }
}

/// How a collection looks, apart from the theme.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct CollectionLook {
    /// The lines between cells.
    pub lines: GridLines,
    /// How high records are.
    pub rows: RowSize,
    /// Leaves out the line at the end that counts and totals.
    pub is_footer_hidden: bool,
    /// Gives every stage of a board a surface of its own, and not only the cards.
    pub has_boxes: bool,
}
