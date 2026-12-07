//! Zero-dependency Excel/Google Sheets TSV and RFC 4180 CSV clipboard codecs for [`super::DataGrid`].

use super::state::CellRange;

/// Encodes every cell inside `range` using `delimiter` (`'\t'` for TSV, `','` for CSV), quoting
/// any cell containing `delimiter`, `'"'`, `'\n'`, or `'\r'` with doubled `""` quotes per RFC 4180.
pub fn encode_range_delimited(
    range: CellRange,
    delimiter: char,
    mut cell_text: impl FnMut(usize, usize) -> String,
) -> String {
    let (start, end) = range.normalized();
    let rows = end.row - start.row + 1;
    let cols = end.col - start.col + 1;
    let mut out = String::with_capacity(rows.saturating_mul(cols).saturating_mul(8).min(65_536));
    for r in start.row..=end.row {
        if r > start.row {
            out.push('\n');
        }
        for c in start.col..=end.col {
            if c > start.col {
                out.push(delimiter);
            }
            let text = cell_text(r, c);
            let needs_quote = text.contains(delimiter)
                || text.contains('"')
                || text.contains('\n')
                || text.contains('\r');
            if needs_quote {
                out.push('"');
                for ch in text.chars() {
                    if ch == '"' {
                        out.push_str("\"\"");
                    } else {
                        out.push(ch);
                    }
                }
                out.push('"');
            } else {
                out.push_str(&text);
            }
        }
    }
    out
}

/// Encodes `range` as tab-separated values (TSV) compatible with Excel, Google Sheets, and Numbers.
#[inline]
pub fn encode_range_tsv(
    range: CellRange,
    cell_text: impl FnMut(usize, usize) -> String,
) -> String {
    encode_range_delimited(range, '\t', cell_text)
}

/// Encodes `range` as RFC 4180 comma-separated values (CSV).
#[inline]
pub fn encode_range_csv(
    range: CellRange,
    cell_text: impl FnMut(usize, usize) -> String,
) -> String {
    encode_range_delimited(range, ',', cell_text)
}

/// Parses RFC 4180 / spreadsheet clipboard text delimited by ASCII `delimiter` (`b'\t'` or `b','`)
/// into a 2D row-major `Vec<Vec<String>>`, preserving quoted multiline cells and escaped `""`
/// quotes while ignoring a single trailing newline (`\n` or `\r\n`).
pub fn parse_delimited_grid(input: &str, delimiter: u8) -> Vec<Vec<String>> {
    if input.is_empty() {
        return Vec::new();
    }
    let bytes = input.as_bytes();
    let len = bytes.len();
    let mut rows: Vec<Vec<String>> = Vec::new();
    let mut row: Vec<String> = Vec::new();
    let mut i = 0usize;

    while i < len {
        let mut cell = String::new();
        if bytes[i] == b'"' {
            i += 1;
            let mut seg_start = i;
            while i < len {
                if bytes[i] == b'"' {
                    cell.push_str(&input[seg_start..i]);
                    if i + 1 < len && bytes[i + 1] == b'"' {
                        cell.push('"');
                        i += 2;
                        seg_start = i;
                    } else {
                        i += 1;
                        seg_start = i;
                        break;
                    }
                } else {
                    i += 1;
                }
            }
            if seg_start < i && i <= len && bytes.get(seg_start) != Some(&b'"') {
                // Only reached on unclosed trailing quote; preserve remaining content safely.
                cell.push_str(&input[seg_start..i]);
            }
            // Skip any unexpected characters up to delimiter/newline.
            while i < len && bytes[i] != delimiter && bytes[i] != b'\n' && bytes[i] != b'\r' {
                i += 1;
            }
        } else {
            let start = i;
            while i < len && bytes[i] != delimiter && bytes[i] != b'\n' && bytes[i] != b'\r' {
                i += 1;
            }
            cell.push_str(&input[start..i]);
        }

        row.push(cell);

        if i < len && bytes[i] == delimiter {
            i += 1;
            if i == len {
                row.push(String::new());
                rows.push(row);
                return rows;
            }
        } else if i < len && (bytes[i] == b'\r' || bytes[i] == b'\n') {
            if bytes[i] == b'\r' && i + 1 < len && bytes[i + 1] == b'\n' {
                i += 2;
            } else {
                i += 1;
            }
            rows.push(std::mem::take(&mut row));
        }
    }

    if !row.is_empty() {
        rows.push(row);
    }
    rows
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
