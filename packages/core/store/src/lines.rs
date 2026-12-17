//! Newline-joined label lists carried in one `Str` row field.
//!
//! Row-only leaf measurers (`NvLeafMeasureInput` in C, Swift, Java and Dart) see a row's words
//! and text slab but not its flat resources. A control whose size depends on all of its option
//! labels (a select trigger, a segmented control) therefore carries them once more as one `Str`,
//! one label per line, which every host measures with the same line helper
//! (`LeafMeasureContext::measure_lines`, C++ `nv::host::leaf_measure_lines`).

/// Joins `labels` one per line. A line break inside a label becomes a space, so each label stays
/// exactly one line.
#[must_use]
pub fn join_lines<'a>(labels: impl IntoIterator<Item = &'a str>) -> String {
    let mut out = String::new();
    for (i, label) in labels.into_iter().enumerate() {
        if i > 0 {
            out.push('\n');
        }
        out.extend(label.chars().map(|c| if c == '\n' || c == '\r' { ' ' } else { c }));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::join_lines;

    #[test]
    fn one_line_per_label_and_embedded_breaks_flatten() {
        assert_eq!(join_lines([]), "");
        assert_eq!(join_lines(["Rust"]), "Rust");
        assert_eq!(join_lines(["Rust", "", "C++"]), "Rust\n\nC++");
        assert_eq!(join_lines(["two\nlines", "cr\r\n"]), "two lines\ncr  ");
    }
}
