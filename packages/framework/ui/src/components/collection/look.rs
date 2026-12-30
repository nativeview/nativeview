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

/// How much room records take: their height in a table, and the width of their cards in a gallery.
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

    /// Width of a card in a gallery at least, before the scale of the text.
    pub(crate) const fn card_width(self) -> f32 {
        match self {
            // Two of them fit on a phone.
            Self::Compact => 150.0,
            Self::Medium => 220.0,
            Self::Roomy => 300.0,
        }
    }
}

/// How a collection looks, apart from the theme.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct CollectionLook {
    /// The lines between cells.
    pub lines: GridLines,
    /// How much room records take.
    pub rows: RowSize,
    /// Leaves out the line at the end that counts and totals.
    pub is_footer_hidden: bool,
    /// Gives every stage of a board a surface of its own, and not only the cards.
    pub has_boxes: bool,
    /// Makes a list as high as its records, for a few of them in a page that scrolls. All of them are there at once, so
    /// this is not for thousands.
    pub is_in_page: bool,
}
