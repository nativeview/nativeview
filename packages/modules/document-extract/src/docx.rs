//! Pure-Rust DOCX (OOXML WordprocessingML) text extractor built on [`crate::zip::ZipArchive`]
//! and `roxmltree`.

use roxmltree::{Document, Node};

use crate::error::ExtractError;
use crate::text::normalize_whitespace;
use crate::zip::ZipArchive;

/// Extracts readable text from a DOCX archive, covering headers (`word/header*.xml`),
/// main body (`word/document.xml`), and footers (`word/footer*.xml`), preserving paragraphs,
/// line breaks, and table rows/cells.
pub(crate) fn extract_docx(bytes: &[u8], warnings: &mut Vec<String>) -> Result<String, ExtractError> {
    let mut archive = ZipArchive::parse(bytes)?;

    let mut headers: Vec<String> = archive
        .entry_names()
        .filter(|n| n.starts_with("word/header") && n.ends_with(".xml"))
        .map(str::to_owned)
        .collect();
    headers.sort();

    let mut footers: Vec<String> = archive
        .entry_names()
        .filter(|n| n.starts_with("word/footer") && n.ends_with(".xml"))
        .map(str::to_owned)
        .collect();
    footers.sort();

    let mut sections: Vec<String> = Vec::new();

    for path in &headers {
        if let Some(xml_bytes) = archive.read_entry(path)? {
            match extract_wordprocessing_xml(&xml_bytes) {
                Ok(text) if !text.is_empty() => sections.push(text),
                Ok(_) => {}
                Err(err) => warnings.push(format!("skipped malformed header `{path}`: {err}")),
            }
        }
    }

    let doc_bytes = archive
        .read_entry("word/document.xml")?
        .ok_or_else(|| ExtractError::MalformedDocument("DOCX archive missing word/document.xml".into()))?;
    let body_text = extract_wordprocessing_xml(&doc_bytes)?;
    if !body_text.is_empty() {
        sections.push(body_text);
    }

    for path in &footers {
        if let Some(xml_bytes) = archive.read_entry(path)? {
            match extract_wordprocessing_xml(&xml_bytes) {
                Ok(text) if !text.is_empty() => sections.push(text),
                Ok(_) => {}
                Err(err) => warnings.push(format!("skipped malformed footer `{path}`: {err}")),
            }
        }
    }

    Ok(normalize_whitespace(&sections.join("\n\n")))
}

fn extract_wordprocessing_xml(xml_bytes: &[u8]) -> Result<String, ExtractError> {
    let xml_str = std::str::from_utf8(xml_bytes).map_err(|e| {
        ExtractError::MalformedDocument(format!("DOCX XML part is not valid UTF-8: {e}"))
    })?;
    let doc = Document::parse(xml_str).map_err(|e| {
        ExtractError::MalformedDocument(format!("failed to parse DOCX XML: {e}"))
    })?;

    let mut out = String::new();
    walk_container(doc.root(), &mut out);
    Ok(normalize_whitespace(&out))
}

fn walk_container(node: Node<'_, '_>, out: &mut String) {
    for child in node.children() {
        if !child.is_element() {
            continue;
        }
        match child.tag_name().name() {
            "p" => {
                let mut para = String::new();
                collect_paragraph(child, &mut para);
                let trimmed = para.trim_end();
                if !trimmed.is_empty() {
                    if !out.is_empty() {
                        out.push('\n');
                    }
                    out.push_str(trimmed);
                }
            }
            "tbl" => {
                collect_table(child, out);
            }
            "del" | "delText" | "instrText" => {
                // Skip tracked deletions and field instruction codes.
            }
            _ => {
                walk_container(child, out);
            }
        }
    }
}

fn collect_table(tbl: Node<'_, '_>, out: &mut String) {
    for row in tbl.children().filter(|n| n.is_element() && n.tag_name().name() == "tr") {
        let mut cells: Vec<String> = Vec::new();
        for cell in row.children().filter(|n| n.is_element() && n.tag_name().name() == "tc") {
            let mut cell_text = String::new();
            walk_container(cell, &mut cell_text);
            let single_line = cell_text
                .lines()
                .map(str::trim)
                .filter(|l| !l.is_empty())
                .collect::<Vec<_>>()
                .join(" ");
            cells.push(single_line);
        }
        if cells.iter().any(|c| !c.is_empty()) {
            if !out.is_empty() {
                out.push('\n');
            }
            out.push_str(&cells.join("\t"));
        }
    }
}

fn collect_paragraph(node: Node<'_, '_>, out: &mut String) {
    for child in node.children() {
        if !child.is_element() {
            continue;
        }
        match child.tag_name().name() {
            "t" => {
                if let Some(text) = child.text() {
                    out.push_str(text);
                }
            }
            "tab" => out.push('\t'),
            "br" | "cr" => out.push('\n'),
            "noBreakHyphen" => out.push('-'),
            "del" | "delText" | "instrText" | "pPr" | "rPr" => {}
            _ => collect_paragraph(child, out),
        }
    }
}
