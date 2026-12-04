//! Lightweight zero-dependency TOML parser extracting strictly Cargo `[workspace]` presence,
//! `workspace.members`, `workspace.exclude`, and `package.workspace` while ignoring comments,
//! single/multi-line strings, and unrelated tables.

#[derive(Debug, Default, PartialEq, Eq)]
pub(super) struct CargoManifestInfo {
    pub(super) has_workspace: bool,
    pub(super) members: Vec<String>,
    pub(super) exclude: Vec<String>,
    pub(super) package_workspace: Option<String>,
}

pub(super) fn parse_cargo_manifest_info(src: &str) -> CargoManifestInfo {
    let mut info = CargoManifestInfo::default();
    let mut p = TomlCursor::new(src);
    let mut section: Vec<String> = Vec::new();

    loop {
        p.skip_ws_and_comments();
        if p.eof() {
            break;
        }
        if p.peek() == Some(b'[') {
            let is_array_table = p.peek_at(1) == Some(b'[');
            p.pos += if is_array_table { 2 } else { 1 };
            let keys = p.parse_key_path();
            p.skip_inline_ws();
            if p.peek() == Some(b']') {
                p.pos += 1;
            }
            if is_array_table && p.peek() == Some(b']') {
                p.pos += 1;
            }
            if !is_array_table && keys.first().map(String::as_str) == Some("workspace") {
                info.has_workspace = true;
            }
            section = keys;
            p.skip_to_eol();
            continue;
        }

        let key_path = p.parse_key_path();
        if key_path.is_empty() {
            p.skip_to_eol();
            continue;
        }
        p.skip_inline_ws();
        if p.peek() != Some(b'=') {
            p.skip_to_eol();
            continue;
        }
        p.pos += 1;
        p.skip_inline_ws();

        let mut full_key = section.clone();
        full_key.extend(key_path);

        if full_key.first().map(String::as_str) == Some("workspace") && full_key.len() >= 2 {
            info.has_workspace = true;
        }

        match full_key.iter().map(String::as_str).collect::<Vec<_>>().as_slice() {
            ["workspace", "members"] => {
                if let Some(arr) = p.parse_string_array() {
                    info.members = arr;
                } else {
                    p.skip_value();
                }
            }
            ["workspace", "exclude"] => {
                if let Some(arr) = p.parse_string_array() {
                    info.exclude = arr;
                } else {
                    p.skip_value();
                }
            }
            ["package", "workspace"] => {
                if let Some(s) = p.parse_string() {
                    info.package_workspace = Some(s);
                } else {
                    p.skip_value();
                }
            }
            _ => {
                p.skip_value();
            }
        }
    }

    info
}

struct TomlCursor<'a> {
    src: &'a str,
    bytes: &'a [u8],
    pos: usize,
}

impl<'a> TomlCursor<'a> {
    fn new(src: &'a str) -> Self {
        let bytes = src.as_bytes();
        let pos = if bytes.starts_with(&[0xEF, 0xBB, 0xBF]) {
            3
        } else {
            0
        };
        Self { src, bytes, pos }
    }

    #[inline]
    fn eof(&self) -> bool {
        self.pos >= self.bytes.len()
    }

    #[inline]
    fn peek(&self) -> Option<u8> {
        self.bytes.get(self.pos).copied()
    }

    #[inline]
    fn peek_at(&self, delta: usize) -> Option<u8> {
        self.bytes.get(self.pos + delta).copied()
    }

    fn skip_inline_ws(&mut self) {
        while matches!(self.peek(), Some(b' ' | b'\t')) {
            self.pos += 1;
        }
    }

    fn skip_ws_and_comments(&mut self) {
        while let Some(b) = self.peek() {
            match b {
                b' ' | b'\t' | b'\r' | b'\n' => self.pos += 1,
                b'#' => self.skip_to_eol(),
                _ => break,
            }
        }
    }

    fn skip_to_eol(&mut self) {
        while let Some(b) = self.peek() {
            self.pos += 1;
            if b == b'\n' {
                break;
            }
        }
    }

    fn parse_key_path(&mut self) -> Vec<String> {
        let mut keys = Vec::new();
        loop {
            self.skip_inline_ws();
            let key = match self.peek() {
                Some(b'"' | b'\'') => self.parse_string(),
                Some(b) if b.is_ascii_alphanumeric() || b == b'_' || b == b'-' => {
                    let start = self.pos;
                    while let Some(c) = self.peek() {
                        if c.is_ascii_alphanumeric() || c == b'_' || c == b'-' {
                            self.pos += 1;
                        } else {
                            break;
                        }
                    }
                    Some(self.src[start..self.pos].to_owned())
                }
                _ => None,
            };
            let Some(k) = key else {
                break;
            };
            keys.push(k);
            self.skip_inline_ws();
            if self.peek() == Some(b'.') {
                self.pos += 1;
            } else {
                break;
            }
        }
        keys
    }

    fn parse_string(&mut self) -> Option<String> {
        match self.peek()? {
            b'"' => {
                if self.peek_at(1) == Some(b'"') && self.peek_at(2) == Some(b'"') {
                    self.pos += 3;
                    if self.peek() == Some(b'\r') && self.peek_at(1) == Some(b'\n') {
                        self.pos += 2;
                    } else if self.peek() == Some(b'\n') {
                        self.pos += 1;
                    }
                    Some(self.read_basic_string(true))
                } else {
                    self.pos += 1;
                    Some(self.read_basic_string(false))
                }
            }
            b'\'' => {
                if self.peek_at(1) == Some(b'\'') && self.peek_at(2) == Some(b'\'') {
                    self.pos += 3;
                    if self.peek() == Some(b'\r') && self.peek_at(1) == Some(b'\n') {
                        self.pos += 2;
                    } else if self.peek() == Some(b'\n') {
                        self.pos += 1;
                    }
                    let start = self.pos;
                    while !self.eof() {
                        if self.peek() == Some(b'\'')
                            && self.peek_at(1) == Some(b'\'')
                            && self.peek_at(2) == Some(b'\'')
                        {
                            let s = self.src[start..self.pos].to_owned();
                            self.pos += 3;
                            return Some(s);
                        }
                        self.pos += 1;
                    }
                    Some(self.src[start..self.pos].to_owned())
                } else {
                    self.pos += 1;
                    let start = self.pos;
                    while let Some(b) = self.peek() {
                        if b == b'\'' || b == b'\n' {
                            let s = self.src[start..self.pos].to_owned();
                            if b == b'\'' {
                                self.pos += 1;
                            }
                            return Some(s);
                        }
                        self.pos += 1;
                    }
                    Some(self.src[start..self.pos].to_owned())
                }
            }
            _ => None,
        }
    }

    fn read_basic_string(&mut self, multiline: bool) -> String {
        let mut out = String::new();
        while !self.eof() {
            let b = self.bytes[self.pos];
            if b == b'"' {
                if multiline {
                    if self.peek_at(1) == Some(b'"') && self.peek_at(2) == Some(b'"') {
                        self.pos += 3;
                        break;
                    }
                    out.push('"');
                    self.pos += 1;
                    continue;
                } else {
                    self.pos += 1;
                    break;
                }
            }
            if !multiline && b == b'\n' {
                break;
            }
            if b == b'\\' {
                self.pos += 1;
                match self.peek() {
                    Some(b'"') => {
                        out.push('"');
                        self.pos += 1;
                    }
                    Some(b'\\') => {
                        out.push('\\');
                        self.pos += 1;
                    }
                    Some(b'n') => {
                        out.push('\n');
                        self.pos += 1;
                    }
                    Some(b'r') => {
                        out.push('\r');
                        self.pos += 1;
                    }
                    Some(b't') => {
                        out.push('\t');
                        self.pos += 1;
                    }
                    Some(b' ' | b'\t' | b'\r' | b'\n') if multiline => {
                        while matches!(self.peek(), Some(b' ' | b'\t' | b'\r' | b'\n')) {
                            self.pos += 1;
                        }
                    }
                    Some(_) => {
                        let ch = self.src[self.pos..].chars().next().unwrap_or(' ');
                        out.push(ch);
                        self.pos += ch.len_utf8();
                    }
                    None => break,
                }
                continue;
            }
            let ch = self.src[self.pos..].chars().next().unwrap_or(' ');
            out.push(ch);
            self.pos += ch.len_utf8();
        }
        out
    }

    fn parse_string_array(&mut self) -> Option<Vec<String>> {
        if self.peek() != Some(b'[') {
            return None;
        }
        self.pos += 1;
        let mut items = Vec::new();
        loop {
            self.skip_ws_and_comments();
            match self.peek() {
                None => break,
                Some(b']') => {
                    self.pos += 1;
                    break;
                }
                Some(b'"' | b'\'') => {
                    if let Some(s) = self.parse_string() {
                        items.push(s);
                    }
                    self.skip_ws_and_comments();
                    if self.peek() == Some(b',') {
                        self.pos += 1;
                    }
                }
                _ => {
                    self.skip_value();
                    self.skip_ws_and_comments();
                    if self.peek() == Some(b',') {
                        self.pos += 1;
                    }
                }
            }
        }
        Some(items)
    }

    fn skip_value(&mut self) {
        self.skip_inline_ws();
        match self.peek() {
            Some(b'"' | b'\'') => {
                let _ = self.parse_string();
            }
            Some(b'[') => {
                self.pos += 1;
                let mut depth = 1u32;
                while !self.eof() && depth > 0 {
                    self.skip_ws_and_comments();
                    match self.peek() {
                        Some(b'"' | b'\'') => {
                            let _ = self.parse_string();
                        }
                        Some(b'[') => {
                            depth += 1;
                            self.pos += 1;
                        }
                        Some(b']') => {
                            depth -= 1;
                            self.pos += 1;
                        }
                        Some(_) => self.pos += 1,
                        None => break,
                    }
                }
            }
            Some(b'{') => {
                self.pos += 1;
                let mut depth = 1u32;
                while !self.eof() && depth > 0 {
                    self.skip_ws_and_comments();
                    match self.peek() {
                        Some(b'"' | b'\'') => {
                            let _ = self.parse_string();
                        }
                        Some(b'{') => {
                            depth += 1;
                            self.pos += 1;
                        }
                        Some(b'}') => {
                            depth -= 1;
                            self.pos += 1;
                        }
                        Some(_) => self.pos += 1,
                        None => break,
                    }
                }
            }
            _ => {
                while let Some(b) = self.peek() {
                    if matches!(b, b'\n' | b'#' | b',' | b']' | b'}') {
                        break;
                    }
                    self.pos += 1;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn toml_parser_ignores_comments_and_multiline_strings_with_workspace_header() {
        let src = r#"
# [workspace]
[package]
name = "standalone"
description = """
not a real
[workspace]
members = ["*"]
"""
"#;
        let info = parse_cargo_manifest_info(src);
        assert!(!info.has_workspace);
        assert!(info.members.is_empty());
        assert!(info.exclude.is_empty());
    }

    #[test]
    fn toml_parser_extracts_members_exclude_and_package_workspace() {
        let ws = r#"
[workspace]
resolver = "3"
members = [
    "packages/core/*", # inline comment
    'examples/demo',
]
exclude = ["examples/standalone"]

[workspace.package]
edition = "2024"
"#;
        let info = parse_cargo_manifest_info(ws);
        assert!(info.has_workspace);
        assert_eq!(info.members, vec!["packages/core/*", "examples/demo"]);
        assert_eq!(info.exclude, vec!["examples/standalone"]);

        let pkg = r#"
[package]
name = "child"
workspace = "../.."
"#;
        let pinfo = parse_cargo_manifest_info(pkg);
        assert!(!pinfo.has_workspace);
        assert_eq!(pinfo.package_workspace.as_deref(), Some("../.."));
    }
}
