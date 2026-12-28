//! Spreadsheet-safe RFC 4180 CSV / TSV exporter & parser with UTF-8 BOM support, locale delimiter
//! presets (`,` / `;` / `\t`), and OWASP CSV formula-injection neutralization (`=`, `+`, `-`, `@`,
//! `\t`, `\r`, and leading whitespace/control bypasses).

use std::borrow::Cow;

/// Delimiter presets for spreadsheet export and clipboard codecs.
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum CsvDelimiter {
    /// Standard RFC 4180 comma delimiter (`','`).
    #[default]
    Comma = 0,
    /// European Excel locale semicolon delimiter (`';'`, e.g. `de`, `fr`, `es`, `it`, `nl`).
    Semicolon = 1,
    /// Tab-separated values (`'\t'`, TSV).
    Tab = 2,
}

impl CsvDelimiter {
    /// Character representation of this delimiter.
    #[inline]
    pub const fn as_char(self) -> char {
        match self {
            Self::Comma => ',',
            Self::Semicolon => ';',
            Self::Tab => '\t',
        }
    }

    /// ASCII byte representation of this delimiter.
    #[inline]
    pub const fn as_byte(self) -> u8 {
        self.as_char() as u8
    }

    /// Selects the spreadsheet delimiter convention for a BCP-47 locale tag (e.g. `"de-DE"` ->
    /// [`Self::Semicolon`], `"en-US"` -> [`Self::Comma`]).
    pub fn for_locale(locale: &str) -> Self {
        let primary = locale.split(['-', '_']).next().unwrap_or("").trim();
        let semicolon_lang = matches!(
            primary,
            "de" | "DE"
                | "fr"
                | "FR"
                | "es"
                | "ES"
                | "it"
                | "IT"
                | "nl"
                | "NL"
                | "pt"
                | "PT"
                | "pl"
                | "PL"
                | "sv"
                | "SV"
                | "da"
                | "DA"
                | "nb"
                | "NB"
                | "nn"
                | "NN"
                | "no"
                | "NO"
                | "fi"
                | "FI"
                | "ru"
                | "RU"
                | "cs"
                | "CS"
                | "sk"
                | "SK"
                | "hu"
                | "HU"
                | "ro"
                | "RO"
                | "tr"
                | "TR"
                | "uk"
                | "UK"
                | "el"
                | "EL"
        );
        if semicolon_lang {
            Self::Semicolon
        } else {
            Self::Comma
        }
    }
}

/// Line ending convention for exported CSV files.
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum CsvLineEnding {
    /// RFC 4180 / Excel standard `"\r\n"`.
    #[default]
    Crlf = 0,
    /// Unix `"\n"`.
    Lf = 1,
}

impl CsvLineEnding {
    /// String slice for this line ending.
    #[inline]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Crlf => "\r\n",
            Self::Lf => "\n",
        }
    }
}

/// OWASP CSV formula-injection protection mode.
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum FormulaGuard {
    /// Strict OWASP protection (default): neutralizes every cell beginning with (or preceded by
    /// ASCII whitespace/control characters followed by) `=`, `+`, `-`, `@`, `\t`, or `\r` by
    /// prefixing a single quote `'` so Excel / Calc / Google Sheets never execute formulas.
    #[default]
    Neutralize = 0,
    /// Same as [`Self::Neutralize`] except pure finite signed decimal literals (such as `-42.5` or
    /// `+100`) containing only an optional sign, ASCII digits, and at most one decimal point are
    /// preserved as numeric cells while any expression (`-2+3`, `-1e+1`, `=1+1`, etc.) is still
    /// neutralized.
    NeutralizePreserveNumbers = 1,
    /// No formula neutralization (raw RFC 4180, e.g. for trusted internal round-trips).
    None = 2,
}

/// Configuration for [`export_csv`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CsvExportOptions {
    /// Field delimiter (default [`CsvDelimiter::Comma`]).
    pub delimiter: CsvDelimiter,
    /// Prepend UTF-8 BOM (`\u{FEFF}`) so Excel opens UTF-8 files without encoding corruption.
    pub utf8_bom: bool,
    /// OWASP formula-injection neutralization mode (default [`FormulaGuard::Neutralize`]).
    pub formula_guard: FormulaGuard,
    /// Row terminator (default [`CsvLineEnding::Crlf`] per RFC 4180).
    pub line_ending: CsvLineEnding,
    /// Whether to emit the header row when headers are provided (default `true`).
    pub include_header: bool,
}

impl Default for CsvExportOptions {
    fn default() -> Self {
        Self {
            delimiter: CsvDelimiter::Comma,
            utf8_bom: false,
            formula_guard: FormulaGuard::Neutralize,
            line_ending: CsvLineEnding::Crlf,
            include_header: true,
        }
    }
}

impl CsvExportOptions {
    /// Creates default spreadsheet-safe CSV export options (`,`, no BOM, OWASP neutralization,
    /// CRLF, headers enabled).
    #[inline]
    pub const fn new() -> Self {
        Self {
            delimiter: CsvDelimiter::Comma,
            utf8_bom: false,
            formula_guard: FormulaGuard::Neutralize,
            line_ending: CsvLineEnding::Crlf,
            include_header: true,
        }
    }

    /// Preset for Microsoft Excel with UTF-8 BOM and locale-appropriate delimiter.
    pub fn excel_for_locale(locale: &str) -> Self {
        Self::new()
            .with_delimiter(CsvDelimiter::for_locale(locale))
            .with_utf8_bom(true)
            .with_line_ending(CsvLineEnding::Crlf)
    }

    /// Sets the field delimiter.
    #[inline]
    pub const fn with_delimiter(mut self, delimiter: CsvDelimiter) -> Self {
        self.delimiter = delimiter;
        self
    }

    /// Enables or disables prepending the UTF-8 Byte Order Mark (`\u{FEFF}`).
    #[inline]
    pub const fn with_utf8_bom(mut self, utf8_bom: bool) -> Self {
        self.utf8_bom = utf8_bom;
        self
    }

    /// Sets the formula-injection neutralization mode.
    #[inline]
    pub const fn with_formula_guard(mut self, formula_guard: FormulaGuard) -> Self {
        self.formula_guard = formula_guard;
        self
    }

    /// Sets the line ending (`CRLF` or `LF`).
    #[inline]
    pub const fn with_line_ending(mut self, line_ending: CsvLineEnding) -> Self {
        self.line_ending = line_ending;
        self
    }

    /// Configures whether the header row is emitted.
    #[inline]
    pub const fn with_include_header(mut self, include_header: bool) -> Self {
        self.include_header = include_header;
        self
    }
}

/// Returns `true` when `s` is a strictly safe finite signed decimal literal (`^[+-]?[0-9]+(\.[0-9]+)?$`).
fn is_pure_signed_decimal(s: &str) -> bool {
    let bytes = s.as_bytes();
    if bytes.is_empty() {
        return false;
    }
    let mut i = 0;
    if bytes[0] == b'+' || bytes[0] == b'-' {
        i = 1;
    }
    if i >= bytes.len() || !bytes[i].is_ascii_digit() {
        return false;
    }
    let mut saw_dot = false;
    while i < bytes.len() {
        let b = bytes[i];
        if b.is_ascii_digit() {
            i += 1;
        } else if b == b'.' && !saw_dot && i + 1 < bytes.len() && bytes[i + 1].is_ascii_digit() {
            saw_dot = true;
            i += 1;
        } else {
            return false;
        }
    }
    true
}

#[inline]
fn is_formula_trigger(ch: char) -> bool {
    matches!(ch, '=' | '+' | '-' | '@' | '\t' | '\r')
}

/// Returns `true` when `cell` could be interpreted as a spreadsheet formula or command payload
/// under OWASP CSV/Formula Injection rules.
///
/// Inspects the leading character (catching `=`, `+`, `-`, `@`, `\t`, `\r`), plus leading
/// whitespace, ASCII control characters, Unicode BOM (`\u{FEFF}`), or literal opening double
/// quotes (`"`, e.g. `"=1+1`) followed by a trigger. Cells already starting with a single-quote
/// apostrophe (`'`, such as `'=1+1`) are treated as already neutralized.
pub fn needs_formula_neutralization(cell: &str, guard: FormulaGuard) -> bool {
    if guard == FormulaGuard::None || cell.is_empty() {
        return false;
    }
    if guard == FormulaGuard::NeutralizePreserveNumbers && is_pure_signed_decimal(cell) {
        return false;
    }
    let mut chars = cell.chars();
    let Some(first) = chars.next() else {
        return false;
    };
    if is_formula_trigger(first) {
        return true;
    }
    // Skip leading whitespace, ASCII control chars, BOM, or literal opening double quotes (`"`),
    // then check whether the first meaningful character is a formula trigger.
    let mut inspect = first;
    let mut iter = chars;
    while inspect.is_whitespace() || inspect.is_control() || inspect == '\u{FEFF}' || inspect == '"'
    {
        match iter.next() {
            Some(next) => {
                if is_formula_trigger(next) {
                    return true;
                }
                inspect = next;
            }
            None => return false,
        }
    }
    false
}

/// Applies OWASP formula-injection neutralization to `cell`, borrowing without allocating whenever
/// the cell is already safe.
pub fn sanitize_csv_cell(cell: &str, guard: FormulaGuard) -> Cow<'_, str> {
    if !needs_formula_neutralization(cell, guard) {
        return Cow::Borrowed(cell);
    }
    let mut out = String::with_capacity(cell.len() + 1);
    out.push('\'');
    out.push_str(cell);
    Cow::Owned(out)
}

fn push_rfc4180_field(
    out: &mut String,
    raw: &str,
    delimiter: char,
    guard: FormulaGuard,
    quote_lone_empty: bool,
) {
    let safe = sanitize_csv_cell(raw, guard);
    let text = safe.as_ref();
    let needs_quote = (quote_lone_empty && text.is_empty())
        || text.contains(delimiter)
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
        out.push_str(text);
    }
}

/// Exports a table (`headers`, `row_count × col_count` body cells) into a spreadsheet-safe
/// RFC 4180 CSV/TSV string according to `opts`.
pub fn export_csv<S: AsRef<str>>(
    headers: &[S],
    row_count: usize,
    col_count: usize,
    mut cell_text: impl FnMut(usize, usize) -> String,
    opts: &CsvExportOptions,
) -> String {
    let delim = opts.delimiter.as_char();
    let eol = opts.line_ending.as_str();
    let est = row_count
        .saturating_add(1)
        .saturating_mul(col_count.max(1))
        .saturating_mul(10)
        .min(131_072);
    let mut out = String::with_capacity(est);

    if opts.utf8_bom {
        out.push('\u{FEFF}');
    }

    let mut wrote_any_row = false;
    if opts.include_header && !headers.is_empty() {
        let hcols = headers.len();
        for (c, h) in headers.iter().enumerate() {
            if c > 0 {
                out.push(delim);
            }
            push_rfc4180_field(&mut out, h.as_ref(), delim, opts.formula_guard, hcols == 1);
        }
        wrote_any_row = true;
    }

    for r in 0..row_count {
        if wrote_any_row {
            out.push_str(eol);
        }
        for c in 0..col_count {
            if c > 0 {
                out.push(delim);
            }
            let val = cell_text(r, c);
            push_rfc4180_field(&mut out, &val, delim, opts.formula_guard, col_count == 1);
        }
        wrote_any_row = true;
    }

    out
}

/// Encodes a rectangular grid (`rows × cols`) delimited by `delimiter` using RFC 4180 quoting and
/// `'\n'` row terminators (shared clipboard encoder for `DataGrid` and `DataTable`).
pub fn encode_delimited_cells(
    rows: usize,
    cols: usize,
    delimiter: char,
    guard: FormulaGuard,
    mut cell_text: impl FnMut(usize, usize) -> String,
) -> String {
    if rows == 0 || cols == 0 {
        return String::new();
    }
    let mut out = String::with_capacity(rows.saturating_mul(cols).saturating_mul(8).min(65_536));
    for r in 0..rows {
        if r > 0 {
            out.push('\n');
        }
        for c in 0..cols {
            if c > 0 {
                out.push(delimiter);
            }
            let text = cell_text(r, c);
            push_rfc4180_field(&mut out, &text, delimiter, guard, cols == 1);
        }
    }
    out
}

/// Parses RFC 4180 delimited text (`delimiter` in ASCII, excluding `'"'`, `'\r'`, `'\n'`) into a
/// 2D row-major grid, stripping a leading UTF-8 BOM (`\u{FEFF}`) when present, preserving quoted
/// multiline cells and escaped `""` quotes, and ignoring a single trailing newline (`\n`/`\r\n`).
pub fn parse_delimited_cells(input: &str, delimiter: u8) -> Vec<Vec<String>> {
    let input = input.strip_prefix('\u{FEFF}').unwrap_or(input);
    if input.is_empty() || !delimiter.is_ascii() || matches!(delimiter, b'"' | b'\r' | b'\n') {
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
            if seg_start < i && i <= len {
                cell.push_str(&input[seg_start..i]);
            }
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
