//! Which column a cell of a table is in.

/// A table being read. A cell that reaches over several columns or rows leaves its places empty, so
/// what stands below each other stays so.
#[derive(Debug, Default)]
pub(super) struct Table {
    /// For every column, how many of the next rows a cell from above reaches into.
    taken: Vec<usize>,
    /// The next free column, and the tabs the row has so far.
    column: usize,
    tabs: usize,
    /// Where the text of the cell at hand begins.
    pub(super) start: usize,
}

/// A page can claim any number; a real table has fewer.
const MAX_COLUMNS: usize = 256;

impl Table {
    /// Begins a row.
    pub(super) fn row(&mut self) {
        // Cells from above behind the last one of the row before.
        self.pass_taken(self.taken.len());
        (self.column, self.tabs) = (0, 0);
    }

    /// Begins a cell and returns how many tabs stand in front of it.
    pub(super) fn cell(&mut self, columns: usize, rows: usize) -> usize {
        let free = (self.column..self.taken.len()).find(|&at| self.taken[at] == 0);
        let at = free.unwrap_or(self.taken.len().max(self.column));
        self.pass_taken(at);
        let end = at
            .saturating_add(columns.max(1))
            .min(MAX_COLUMNS.max(at + 1));
        if self.taken.len() < end {
            self.taken.resize(end, 0);
        }
        self.taken[at..end].fill(rows.max(1) - 1);
        self.column = end;
        let tabs = at - self.tabs;
        self.tabs = at;
        tabs
    }

    fn pass_taken(&mut self, end: usize) {
        for rows in &mut self.taken[self.column.min(end)..end] {
            *rows = rows.saturating_sub(1);
        }
        self.column = self.column.max(end);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cells_stand_in_their_column() {
        let mut table = Table::default();
        table.row();
        assert_eq!(
            [table.cell(1, 3), table.cell(2, 1), table.cell(1, 2)],
            [0, 1, 2]
        );
        table.row();
        // The first and the last column belong to cells from above.
        assert_eq!([table.cell(1, 1), table.cell(1, 1)], [1, 1]);
        table.row();
        assert_eq!(
            [table.cell(1, 1), table.cell(1, 1), table.cell(1, 1)],
            [1, 1, 1]
        );
        table.row();
        assert_eq!([table.cell(1, 1), table.cell(1, 1)], [0, 1]);
    }

    #[test]
    fn a_page_cannot_ask_for_endless_columns() {
        let mut table = Table::default();
        table.row();
        table.cell(usize::MAX / 2, usize::MAX);
        assert!(table.cell(9, 0) < 2 * MAX_COLUMNS);
        for _ in 0..1000 {
            table.cell(1000, 1);
        }
        assert!(table.taken.len() <= MAX_COLUMNS + 1002);
    }
}
