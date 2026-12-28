//! Zero-dependency Excel/Google Sheets TSV and RFC 4180 CSV clipboard codecs for [`super::DataGrid`],
//! factored over [`nativeview_primitives::data_table::csv`].

use nativeview_primitives::data_table::{
    CsvExportOptions, FormulaGuard, encode_delimited_cells, export_csv, parse_delimited_cells,
};

use super::state::CellRange;

/// Encodes every cell inside `range` using `delimiter` (`'\t'` for TSV, `','` for CSV), quoting
/// any cell containing `delimiter`, `'"'`, `'\n'`, or `'\r'` with doubled `""` quotes per RFC 4180.
///
/// For single-column selections, an empty cell is emitted as `""` so single-column empty and
/// empty-tail ranges roundtrip losslessly through [`parse_delimited_grid`].
pub fn encode_range_delimited(
    range: CellRange,
    delimiter: char,
    mut cell_text: impl FnMut(usize, usize) -> String,
) -> String {
    let (start, end) = range.normalized();
    let rows = (end.row - start.row).saturating_add(1);
    let cols = (end.col - start.col).saturating_add(1);
    encode_delimited_cells(rows, cols, delimiter, FormulaGuard::None, |r, c| {
        cell_text(start.row + r, start.col + c)
    })
}

/// Encodes `range` as tab-separated values (TSV) compatible with Excel, Google Sheets, and Numbers.
#[inline]
pub fn encode_range_tsv(range: CellRange, cell_text: impl FnMut(usize, usize) -> String) -> String {
    encode_range_delimited(range, '\t', cell_text)
}

/// Encodes `range` as RFC 4180 comma-separated values (CSV).
#[inline]
pub fn encode_range_csv(range: CellRange, cell_text: impl FnMut(usize, usize) -> String) -> String {
    encode_range_delimited(range, ',', cell_text)
}

/// Exports `range` with spreadsheet-safe [`CsvExportOptions`] (UTF-8 BOM, locale delimiter preset,
/// RFC 4180 quoting, and mandatory OWASP formula-injection neutralization: if `FormulaGuard::None`
/// is passed, it is coerced to [`FormulaGuard::Neutralize`]).
pub fn export_range_csv_safe<S: AsRef<str>>(
    headers: &[S],
    range: CellRange,
    mut cell_text: impl FnMut(usize, usize) -> String,
    opts: &CsvExportOptions,
) -> String {
    let mut enforced = *opts;
    if enforced.formula_guard == FormulaGuard::None {
        enforced.formula_guard = FormulaGuard::Neutralize;
    }
    let (start, end) = range.normalized();
    let rows = (end.row - start.row).saturating_add(1);
    let cols = (end.col - start.col).saturating_add(1);
    export_csv(
        headers,
        rows,
        cols,
        |r, c| cell_text(start.row + r, start.col + c),
        &enforced,
    )
}

/// Parses RFC 4180 / spreadsheet clipboard text delimited by ASCII `delimiter` (`b'\t'` or `b','`)
/// into a 2D row-major `Vec<Vec<String>>`, preserving quoted multiline cells and escaped `""`
/// quotes while ignoring a single trailing newline (`\n` or `\r\n`).
///
/// Returns an empty `Vec` if `input` is empty or `delimiter` is non-ASCII or one of `b'"'`,
/// `b'\r'`, `b'\n'`.
#[inline]
pub fn parse_delimited_grid(input: &str, delimiter: u8) -> Vec<Vec<String>> {
    parse_delimited_cells(input, delimiter)
}

/// Parses tab-separated spreadsheet clipboard text into a 2D cell grid.
#[inline]
pub fn parse_tsv_grid(input: &str) -> Vec<Vec<String>> {
    parse_delimited_grid(input, b'\t')
}

/// Parses RFC 4180 CSV text into a 2D cell grid.
#[inline]
pub fn parse_csv_grid(input: &str) -> Vec<Vec<String>> {
    parse_delimited_grid(input, b',')
}
