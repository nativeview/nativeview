//! File intake for local artwork. Runtime markup always keeps its own smaller byte limit.

use std::fs::File;
use std::io::Read;
use std::ops::Range;
use std::path::Path;

/// Bound the original file before allocating an XML tree or making color probes.
pub(crate) const MAX_FILE_BYTES: usize = 8 * 1024 * 1024;

pub(crate) fn read_svg(path: &Path) -> Result<String, String> {
    let mut bytes = Vec::new();
    File::open(path)
        .and_then(|file| file.take(MAX_FILE_BYTES as u64 + 1).read_to_end(&mut bytes))
        .map_err(|e| e.to_string())?;
    if bytes.len() > MAX_FILE_BYTES {
        return Err(format!(
            "SVG file exceeds the build limit of {MAX_FILE_BYTES} bytes"
        ));
    }
    let mut markup = String::from_utf8(bytes).map_err(|e| e.to_string())?;
    if let Some(declaration) = svg11_doctype(&markup) {
        markup.replace_range(declaration, "");
    }
    Ok(markup)
}

/// Recognize just the W3C SVG 1.1 public declaration in the XML prolog. Both parsers
/// still run with DTDs disabled, including for any internal subset or second declaration.
fn svg11_doctype(xml: &str) -> Option<Range<usize>> {
    fn spaced(s: &str) -> Option<&str> {
        let next = s.trim_start_matches([' ', '\t', '\r', '\n']);
        (next.len() < s.len()).then_some(next)
    }
    fn quoted<'a>(s: &'a str, value: &str) -> Option<&'a str> {
        let quote = s.chars().next().filter(|c| matches!(c, '\'' | '"'))?;
        s.strip_prefix(quote)?
            .strip_prefix(value)?
            .strip_prefix(quote)
    }

    let mut rest = xml.strip_prefix('\u{feff}').unwrap_or(xml);
    loop {
        rest = spaced(rest).unwrap_or(rest);
        if rest.starts_with("<?") {
            rest = rest.split_once("?>")?.1;
        } else if rest.starts_with("<!--") {
            rest = rest.split_once("-->")?.1;
        } else {
            break;
        }
    }
    let start = xml.len() - rest.len();
    let rest = spaced(rest.strip_prefix("<!DOCTYPE")?)?.strip_prefix("svg")?;
    let rest = spaced(rest)?.strip_prefix("PUBLIC")?;
    let rest = quoted(spaced(rest)?, "-//W3C//DTD SVG 1.1//EN")?;
    let rest = quoted(
        spaced(rest)?,
        "http://www.w3.org/Graphics/SVG/1.1/DTD/svg11.dtd",
    )?;
    let rest = spaced(rest).unwrap_or(rest).strip_prefix('>')?;
    Some(start..xml.len() - rest.len())
}
