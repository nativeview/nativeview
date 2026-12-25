//! The `Code` tab of a playground, cut out of the file that compiles it.

/// The text between `// region: <name>` and `// endregion: <name>` in `file`, or an empty string
/// when `file` has no such region.
pub(crate) fn region(file: &'static str, name: &str) -> &'static str {
    let start = format!("// region: {name}\n");
    let end = format!("// endregion: {name}");
    file.split_once(start.as_str())
        .and_then(|(_, rest)| rest.split_once(end.as_str()))
        .map_or("", |(region, _)| region.trim())
}

#[cfg(test)]
mod tests {
    use super::region;

    const FILE: &str = "use a;\n// region: one\nfn one() {}\n// endregion: one\n// region: two\n\nfn two() {}\n\n// endregion: two\n";

    #[test]
    fn cuts_the_named_region_without_its_markers() {
        assert_eq!(region(FILE, "one"), "fn one() {}");
        assert_eq!(region(FILE, "two"), "fn two() {}");
    }

    #[test]
    fn a_missing_or_unclosed_region_is_empty() {
        assert_eq!(region(FILE, "three"), "");
        assert_eq!(region(FILE, "on"), "");
        assert_eq!(region("// region: open\nfn open() {}\n", "open"), "");
    }
}
