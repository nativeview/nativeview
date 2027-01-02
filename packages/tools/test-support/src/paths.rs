//! Paths in the text that tests write and compare. Windows separates folders with `\`.

use std::path::Path;

/// `path` as a quoted TOML string, for a manifest that a test writes.
///
/// # Panics
/// When `path` is not UTF-8, which a TOML file cannot hold.
#[must_use]
pub fn toml_string(path: impl AsRef<Path>) -> String {
    let path = path.as_ref().to_str().expect("a path in UTF-8");
    toml::Value::from(path).to_string()
}

/// `text` with `/` between the folders of all paths in it.
#[must_use]
pub fn slashes(text: impl AsRef<str>) -> String {
    text.as_ref().replace('\\', "/")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_path_is_read_back_from_toml() {
        for path in [
            "/home/user/app",
            r"D:\a\nativeview\packages/core\abi",
            r"\\?\C:\Users\RUNNER~1\app",
            "/it's/a \"quoted\" folder",
            "/with\ttab/und\u{fc}mlaut",
        ] {
            let written = format!("app = {{ path = {} }}", toml_string(path));
            let read: toml::Table = written.parse().unwrap_or_else(|err| panic!("{written}: {err}"));
            assert_eq!(read["app"]["path"].as_str(), Some(path), "{written}");
        }
    }

    #[test]
    fn paths_of_windows_compare_with_slashes() {
        assert_eq!(slashes(r"C:\target\debug/app.dll"), "C:/target/debug/app.dll");
        assert_eq!(slashes("/target/debug"), "/target/debug");
    }
}
