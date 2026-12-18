//! crates.io README rule: every rendered image uses an absolute `https://` URL.

use crate::Violation;

pub(super) fn check_readme_image_urls(readme_path: &str, text: &str, violations: &mut Vec<Violation>) {
    let mut fence: Option<&str> = None;
    for (idx, line) in text.lines().enumerate() {
        let trimmed = line.trim_start();
        // Code blocks and code spans show Markdown source; they never render an image.
        if let Some(open) = fence {
            if trimmed.starts_with(open) {
                fence = None;
            }
            continue;
        }
        if let Some(marker) = ["```", "~~~"].into_iter().find(|m| trimmed.starts_with(m)) {
            fence = Some(marker);
            continue;
        }
        let prose = strip_code_spans(line);
        let mut rest = prose.as_str();
        while let Some(pos) = rest.find("![") {
            let after = &rest[pos + 2..];
            let Some(mid) = after.find("](") else { break };
            let url_part = &after[mid + 2..];
            let Some(end) = url_part.find(')') else { break };
            let url = url_part[..end].trim();
            if !url.is_empty() && !url.starts_with("https://") {
                violations.push(Violation::new(
                    readme_path,
                    idx + 1,
                    line,
                    format!("Publishable crate README image `{url}` must use an absolute `https://` URL for crates.io"),
                ));
            }
            rest = &url_part[end + 1..];
        }
    }
}

/// Removes CommonMark inline code spans (a backtick run closed by a run of the same length);
/// an unclosed run stays literal text.
fn strip_code_spans(line: &str) -> String {
    let mut out = String::with_capacity(line.len());
    let mut rest = line;
    while let Some(start) = rest.find('`') {
        out.push_str(&rest[..start]);
        let run = rest[start..].bytes().take_while(|&b| b == b'`').count();
        let body = &rest[start + run..];
        let mut search = 0;
        let close = loop {
            let Some(off) = body[search..].find('`') else { break None };
            let at = search + off;
            let len = body[at..].bytes().take_while(|&b| b == b'`').count();
            if len == run {
                break Some(at);
            }
            search = at + len;
        };
        match close {
            Some(at) => rest = &body[at + run..],
            None => {
                out.push_str(&rest[start..start + run]);
                rest = body;
            }
        }
    }
    out.push_str(rest);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_relative_readme_images_and_allows_https() {
        let mut v = Vec::new();
        check_readme_image_urls(
            "packages/demo/README.md",
            "![ok](https://nativeview.org/assets/docs/hero.svg)\n![bad](./local.png)",
            &mut v,
        );
        assert_eq!(v.len(), 1);
        assert_eq!(v[0].line, 2);
    }

    #[test]
    fn readme_images_inside_code_spans_and_fences_are_not_images() {
        let mut v = Vec::new();
        check_readme_image_urls(
            "packages/demo/README.md",
            "images (`![alt](url)`) are not links; ``x ` ![a](b.png) `` too\n\
             ```markdown\n![inside](fence.png)\n```\n\
             ~~~\n![tilde](fence.png)\n~~~\n\
             `unclosed ![real](bad.png)\n\
             `code` then ![real](also-bad.png)",
            &mut v,
        );
        let lines: Vec<usize> = v.iter().map(|x| x.line).collect();
        assert_eq!(lines, [8, 9], "{v:?}");
        assert_eq!(strip_code_spans("a `b` c ``d`e`` f"), "a  c  f");
        assert_eq!(strip_code_spans("a ``b` c"), "a ``b` c");
    }
}
