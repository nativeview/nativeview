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

/// Formats `path` as an RFC 8089 `file://` URI (`file:///...`), encoding unsafe path bytes
/// while keeping `/` separators and literal `+` intact.
///
/// Handles POSIX paths (`/tmp/a b`), Windows drive paths (`C:\Temp\a+b.txt` ->
/// `file:///C:/Temp/a+b.txt`), extended-length paths (`\\?\C:\...`, `\\?\UNC\...`), and UNC
/// paths (`\\server\share\a b.txt` -> `file://server/share/a%20b.txt`).
///
/// # Panics
/// When `path` is not valid UTF-8.
#[must_use]
pub fn file_uri(path: impl AsRef<Path>) -> String {
    file_uri_with_authority("file", "", path)
}

/// Formats `path` as `<scheme>://<authority><encoded-path>` (RFC 8089).
///
/// When `authority` is empty and `path` is a Windows UNC path (`\\server\share\...` or
/// `\\?\UNC\server\share\...`), the UNC host becomes the URI authority.
///
/// # Panics
/// When `path` is not valid UTF-8.
#[must_use]
pub fn file_uri_with_authority(
    scheme: &str,
    authority: &str,
    path: impl AsRef<Path>,
) -> String {
    let raw = path.as_ref().to_str().expect("a path in UTF-8");
    let normalized = raw
        .strip_prefix(r"\\?\UNC\")
        .map(|rest| format!(r"\\{rest}"))
        .or_else(|| raw.strip_prefix(r"\\?\").map(str::to_owned))
        .unwrap_or_else(|| raw.to_owned());
    let (host, rest) = if authority.is_empty() {
        if let Some(unc) = normalized.strip_prefix(r"\\").or_else(|| normalized.strip_prefix("//")) {
            match unc.find(['\\', '/']) {
                Some(idx) => (&unc[..idx], &unc[idx..]),
                None => (unc, "/"),
            }
        } else {
            ("", normalized.as_str())
        }
    } else {
        (authority, normalized.as_str())
    };
    let mut out = String::with_capacity(scheme.len() + 3 + host.len() + rest.len() + 8);
    out.push_str(scheme);
    out.push_str("://");
    out.push_str(host);
    if !rest.starts_with('/') && !rest.starts_with('\\') {
        out.push('/');
    }
    const HEX: &[u8; 16] = b"0123456789ABCDEF";
    for &b in rest.as_bytes() {
        if b == b'\\' {
            out.push('/');
        } else if is_file_uri_path_byte(b) {
            out.push(char::from(b));
        } else {
            out.push('%');
            out.push(char::from(HEX[usize::from(b >> 4)]));
            out.push(char::from(HEX[usize::from(b & 0x0f)]));
        }
    }
    out
}

const fn is_file_uri_path_byte(b: u8) -> bool {
    // RFC 3986 pchar + '/' (preserving ':' for Windows drive letters and '+' literally, while
    // percent-encoding spaces, '#', '?', '%', non-ASCII UTF-8 bytes, and controls).
    b.is_ascii_alphanumeric()
        || matches!(
            b,
            b'/' | b'-' | b'.' | b'_' | b'~' | b'!' | b'$' | b'&' | b'\'' | b'(' | b')' | b'*'
                | b'+' | b',' | b';' | b'=' | b':' | b'@'
        )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_path_is_read_back_from_toml() {
        for path in [
            "/opt/nv/app",
            r"D:\a\nativeview\packages/core\abi",
            r"\\?\C:\work\RUNNER~1\app",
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

    #[test]
    fn file_uris_encode_posix_windows_drive_and_unc_paths() {
        assert_eq!(
            file_uri("/tmp/My Cards/\u{dc}bersicht #1/a+b%20.json"),
            "file:///tmp/My%20Cards/%C3%9Cbersicht%20%231/a+b%2520.json"
        );
        assert_eq!(
            file_uri(r"C:\Temp\a+b.txt"),
            "file:///C:/Temp/a+b.txt"
        );
        assert_eq!(
            file_uri(r"\\?\C:\work\My Cards\card.json"),
            "file:///C:/work/My%20Cards/card.json"
        );
        assert_eq!(
            file_uri_with_authority("FILE", "LOCALHOST", r"C:\Temp\hello world.txt"),
            "FILE://LOCALHOST/C:/Temp/hello%20world.txt"
        );
        assert_eq!(
            file_uri(r"\\fileserver\My Share\card #1.json"),
            "file://fileserver/My%20Share/card%20%231.json"
        );
        assert_eq!(
            file_uri(r"\\?\UNC\fileserver\share\card.json"),
            "file://fileserver/share/card.json"
        );
    }
}
