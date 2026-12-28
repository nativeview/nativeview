//! Single-pass O(N) streaming XML byte pre-scanner bounding nesting depth, attributes per
//! element, and total XML token/node count BEFORE `roxmltree` parses the document.
//!
//! Prevents `roxmltree` recursive parser stack overflow on deeply nested tags (e.g. 65,000 nested
//! `<g>`) and quadratic duplicate-attribute scans on elements with thousands of attributes.

use super::SvgMarkupError;

/// Maximum attributes permitted on a single XML start element.
pub(super) const MAX_ATTRS_PER_ELEMENT: usize = 256;
const MAX_DECL_BRACKET_DEPTH: usize = 16;

/// Unified node-visit and attribute-byte work budget shared across all SVG markup traversals
/// (`<use>`, `<clipPath>`, `<filter>`, `<linearGradient>`/`<radialGradient>`, and non-element children).
pub(super) struct WorkBudget {
    visits: u32,
    work_bytes: usize,
    max_work_bytes: usize,
}

impl WorkBudget {
    #[inline]
    pub(super) const fn new(max_work_bytes: usize) -> Self {
        Self {
            visits: 0,
            work_bytes: 0,
            max_work_bytes,
        }
    }

    #[inline]
    pub(super) fn charge_visit(&mut self) -> Result<(), SvgMarkupError> {
        self.visits = self.visits.saturating_add(1);
        if self.visits > super::MAX_XML_NODES {
            return Err(SvgMarkupError::TooLarge);
        }
        Ok(())
    }

    #[inline]
    pub(super) fn charge_bytes(&mut self, bytes: usize) -> Result<(), SvgMarkupError> {
        self.work_bytes = self.work_bytes.saturating_add(bytes);
        if self.work_bytes > self.max_work_bytes {
            return Err(SvgMarkupError::TooLarge);
        }
        Ok(())
    }

    #[inline]
    pub(super) fn charge_attr_bytes(&mut self, node: roxmltree::Node<'_, '_>) -> Result<(), SvgMarkupError> {
        let mut total = 0usize;
        for attr in node.attributes() {
            total = total.saturating_add(attr.name().len()).saturating_add(attr.value().len());
        }
        self.charge_bytes(total)
    }

    #[inline]
    pub(super) fn charge_element(&mut self, node: roxmltree::Node<'_, '_>) -> Result<(), SvgMarkupError> {
        self.charge_visit()?;
        self.charge_attr_bytes(node)
    }
}

#[inline]
fn bump_nodes(nodes: &mut u32, max_nodes: u32) -> Result<(), SvgMarkupError> {
    *nodes = nodes.saturating_add(1);
    if *nodes > max_nodes {
        return Err(SvgMarkupError::TooLarge);
    }
    Ok(())
}

/// Scans `markup` in one linear pass with zero heap allocations, rejecting documents whose
/// element nesting depth exceeds `max_depth`, attributes on any element exceed
/// `max_attrs_per_elem`, or total XML elements/comments/PIs/CDATA/declarations exceed `max_nodes`.
///
/// Malformed/truncated XML constructs return `Ok(())` so `roxmltree` reports the exact
/// [`SvgMarkupError::Xml`] diagnostic.
pub(super) fn prescan_xml(
    markup: &str,
    max_depth: usize,
    max_attrs_per_elem: usize,
    max_nodes: u32,
) -> Result<(), SvgMarkupError> {
    let bytes = markup.as_bytes();
    let len = bytes.len();
    let mut i = 0usize;
    let mut depth = 0usize;
    let mut nodes = 0u32;

    while i < len {
        while i < len && bytes[i] != b'<' {
            i += 1;
        }
        if i >= len {
            break;
        }
        i += 1; // skip '<'
        if i >= len {
            break;
        }

        // Comment: <!-- ... -->
        if bytes[i..].starts_with(b"!--") {
            bump_nodes(&mut nodes, max_nodes)?;
            i += 3;
            let mut closed = false;
            while i + 2 < len {
                if bytes[i] == b'-' && bytes[i + 1] == b'-' && bytes[i + 2] == b'>' {
                    i += 3;
                    closed = true;
                    break;
                }
                i += 1;
            }
            if !closed {
                break;
            }
            continue;
        }

        // CDATA: <![CDATA[ ... ]]>
        if bytes[i..].starts_with(b"![CDATA[") {
            bump_nodes(&mut nodes, max_nodes)?;
            i += 8;
            let mut closed = false;
            while i + 2 < len {
                if bytes[i] == b']' && bytes[i + 1] == b']' && bytes[i + 2] == b'>' {
                    i += 3;
                    closed = true;
                    break;
                }
                i += 1;
            }
            if !closed {
                break;
            }
            continue;
        }

        // Processing instruction: <? ... ?>
        if bytes[i] == b'?' {
            bump_nodes(&mut nodes, max_nodes)?;
            i += 1;
            let mut closed = false;
            while i + 1 < len {
                if bytes[i] == b'?' && bytes[i + 1] == b'>' {
                    i += 2;
                    closed = true;
                    break;
                }
                i += 1;
            }
            if !closed {
                break;
            }
            continue;
        }

        // Declaration / DOCTYPE: <! ... > (respecting quotes and internal subset brackets)
        if bytes[i] == b'!' {
            bump_nodes(&mut nodes, max_nodes)?;
            i += 1;
            let mut quote: u8 = 0;
            let mut brackets = 0usize;
            while i < len {
                let b = bytes[i];
                i += 1;
                if quote != 0 {
                    if b == quote {
                        quote = 0;
                    }
                    continue;
                }
                match b {
                    b'"' | b'\'' => quote = b,
                    b'[' => {
                        brackets += 1;
                        if brackets > MAX_DECL_BRACKET_DEPTH {
                            return Err(SvgMarkupError::TooLarge);
                        }
                    }
                    b']' => brackets = brackets.saturating_sub(1),
                    b'<' => bump_nodes(&mut nodes, max_nodes)?,
                    b'>' if brackets == 0 => break,
                    _ => {}
                }
            }
            continue;
        }

        // Closing tag: </ ... >
        if bytes[i] == b'/' {
            depth = depth.saturating_sub(1);
            i += 1;
            while i < len && bytes[i] != b'>' {
                i += 1;
            }
            if i < len {
                i += 1;
            }
            continue;
        }

        // Opening or self-closing element tag: <name attr="val" ... /?>
        bump_nodes(&mut nodes, max_nodes)?;
        depth += 1;
        if depth > max_depth {
            return Err(SvgMarkupError::TooLarge);
        }

        while i < len && !matches!(bytes[i], b' ' | b'\t' | b'\r' | b'\n' | b'/' | b'>') {
            i += 1;
        }

        let mut attrs = 0usize;
        let mut self_closing = false;
        while i < len {
            while i < len && matches!(bytes[i], b' ' | b'\t' | b'\r' | b'\n') {
                i += 1;
            }
            if i >= len {
                break;
            }
            match bytes[i] {
                b'>' => {
                    i += 1;
                    break;
                }
                b'/' => {
                    i += 1;
                    while i < len && matches!(bytes[i], b' ' | b'\t' | b'\r' | b'\n') {
                        i += 1;
                    }
                    if i < len && bytes[i] == b'>' {
                        self_closing = true;
                        i += 1;
                        break;
                    }
                }
                b'"' | b'\'' => {
                    let q = bytes[i];
                    i += 1;
                    while i < len && bytes[i] != q {
                        i += 1;
                    }
                    if i < len {
                        i += 1;
                    }
                }
                _ => {
                    attrs += 1;
                    if attrs > max_attrs_per_elem {
                        return Err(SvgMarkupError::TooLarge);
                    }
                    while i < len
                        && !matches!(bytes[i], b' ' | b'\t' | b'\r' | b'\n' | b'=' | b'/' | b'>')
                    {
                        i += 1;
                    }
                    while i < len && matches!(bytes[i], b' ' | b'\t' | b'\r' | b'\n') {
                        i += 1;
                    }
                    if i < len && bytes[i] == b'=' {
                        i += 1;
                        while i < len && matches!(bytes[i], b' ' | b'\t' | b'\r' | b'\n') {
                            i += 1;
                        }
                        if i < len && (bytes[i] == b'"' || bytes[i] == b'\'') {
                            let q = bytes[i];
                            i += 1;
                            while i < len && bytes[i] != q {
                                i += 1;
                            }
                            if i < len {
                                i += 1;
                            }
                        }
                    }
                }
            }
        }
        if self_closing {
            depth = depth.saturating_sub(1);
        }
    }

    Ok(())
}
