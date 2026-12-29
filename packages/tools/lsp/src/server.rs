use crate::preview;
use crate::{Analysis, Diagnostic, analyze};
use nativeview_style_syntax::{KNOWN_UTILITIES, KNOWN_VARIANTS};
use serde_json::{Value, json};
use std::{collections::HashMap, ops::Range};

struct Document {
    text: String,
    lines: Vec<usize>,
    analysis: Analysis,
    errors: Vec<Diagnostic>,
}
impl Document {
    fn new(text: String) -> Self {
        let analysis = analyze(&text, |_, _| {});
        let errors = analysis
            .classes
            .iter()
            .filter_map(|c| c.diagnostic(&text))
            .collect();
        Self {
            lines: std::iter::once(0)
                .chain(text.match_indices('\n').map(|(i, _)| i + 1))
                .collect(),
            text,
            analysis,
            errors,
        }
    }
    fn offset(&self, pos: &Value) -> Option<usize> {
        let row = usize::try_from(pos["line"].as_u64()?).ok()?;
        let mut units = usize::try_from(pos["character"].as_u64()?).ok()?;
        let start = *self.lines.get(row)?;
        let end = self.lines.get(row + 1).copied().unwrap_or(self.text.len());
        let line = self.text[start..end].trim_end_matches(['\n', '\r']);
        for (byte, c) in line.char_indices() {
            if units == 0 {
                return Some(start + byte);
            }
            units = units.checked_sub(c.len_utf16())?;
        }
        Some(start + line.len())
    }
    fn position(&self, byte: usize) -> Value {
        let clamped = byte.min(self.text.len());
        let line = self
            .lines
            .partition_point(|start| *start <= clamped)
            .saturating_sub(1);
        let col_start = self.lines.get(line).copied().unwrap_or(0);
        let character = self
            .text
            .get(col_start..clamped)
            .map_or(0, |slice| slice.encode_utf16().count());
        json!({"line": line, "character": character})
    }
    fn range(&self, span: &Range<usize>) -> Value {
        json!({"start":self.position(span.start),"end":self.position(span.end)})
    }
    fn diagnostics(&self) -> Vec<Value> {
        self.errors.iter().map(|d|json!({"range":self.range(&d.range),"severity":1,"source":"nativeview","code":"invalid-class","message":d.message})).collect()
    }
    fn actions(&self, uri: &str, r: &Value) -> Value {
        let (Some(a), Some(b)) = (self.offset(&r["start"]), self.offset(&r["end"])) else {
            return json!([]);
        };
        let mut actions = vec![];
        for d in &self.errors {
            if let Some(candidate) = &d.replacement
                && (if a == b {
                    d.range.start <= a && a <= d.range.end
                } else {
                    a < d.range.end && b > d.range.start
                })
            {
                actions.push(json!({"title":format!("Replace with {candidate}"),"kind":"quickfix",
                    "edit":{"changes":{(uri):[{"range":self.range(&d.range),"newText":candidate}]}}}));
            }
        }
        json!(actions)
    }
    fn complete(&self, pos: &Value) -> Value {
        let Some(at) = self.offset(pos) else {
            return json!([]);
        };
        if !self
            .analysis
            .literals
            .iter()
            .any(|r| r.start <= at && at <= r.end)
        {
            return json!([]);
        }
        let token = self
            .analysis
            .classes
            .iter()
            .find(|c| c.range.start <= at && at <= c.range.end);
        let (prefix, end) =
            token.map_or(("", at), |c| (&self.text[c.range.start..at], c.range.end));
        let segment = prefix.rsplit(':').next().unwrap_or("");
        let start = at.saturating_sub(segment.len());
        let next_colon = self.text.get(at..end).and_then(|s| s.find(':')).map(|i| at + i);
        let range = self.range(&(start..next_colon.map_or(end, |colon| colon + 1)));
        let mut items = Vec::new();
        for label in KNOWN_UTILITIES
            .iter()
            .map(|s| s.to_string())
            .chain(KNOWN_VARIANTS.iter().map(|s| format!("{s}:")))
            .filter(|s| s.starts_with(segment) && (next_colon.is_none() || s.ends_with(':')))
        {
            items.push(json!({"label":label,"kind":12,"textEdit":{"range":range,"newText":label}}));
        }
        json!(items)
    }
    fn hover(&self, pos: &Value) -> Option<Value> {
        let byte = self.offset(pos)?;
        let class = self
            .analysis
            .classes
            .iter()
            .find(|c| c.range.contains(&byte))?;
        let parsed = class.parsed.as_ref().ok()?;
        let label = &self.text[class.range.clone()];
        let body = if class.decoded.is_some() {
            format!("{:?}", parsed.utility)
        } else {
            preview::describe(&self.text, parsed)
        };
        Some(
            json!({"contents":{"kind":"plaintext","value":format!("{label}\n{body}")},"range":self.range(&class.range)}),
        )
    }
    fn colors(&self) -> Value {
        let entries=self.analysis.classes.iter().filter_map(|class|{
            if class.decoded.is_some(){return None}
            let p=class.parsed.as_ref().ok()?;
            let (_,c)=preview::color(&self.text,p)?;
            let unit=|v:u8|f64::from(v)/255.0;
            Some(json!({"range":self.range(&(p.utility_span.start..p.utility_span.end)),"color":{"red":unit(c.r),"green":unit(c.g),"blue":unit(c.b),"alpha":unit(c.a)}}))
        }).collect::<Vec<_>>();
        json!(entries)
    }
}

#[derive(Default)]
pub struct Server {
    docs: HashMap<String, Document>,
    pub shutdown: bool,
}
impl Server {
    pub fn receive(&mut self, m: Value) -> Option<Value> {
        let Some(method) = m["method"].as_str() else {
            return Some(
                json!({"id":m.get("id")?,"error":{"code":-32600,"message":"Missing method"}}),
            );
        };
        let p = &m["params"];
        let file = &p["textDocument"];
        let uri = file["uri"].as_str().unwrap_or_default();
        let id = m.get("id");
        if self.shutdown {
            return Some(json!({"id":id?,"error":{"code":-32600,"message":"Server shut down"}}));
        }
        let doc = self.docs.get(uri);
        let result = match method {
            "initialize" => {
                json!({
                    "serverInfo": {
                        "name": "nativeview-lsp",
                        "version": env!("CARGO_PKG_VERSION"),
                    },
                    "capabilities": {
                        "positionEncoding": "utf-16",
                        "textDocumentSync": 1,
                        "hoverProvider": true,
                        "completionProvider": {"triggerCharacters": ["\"", " ", ":", "-"]},
                        "colorProvider": true,
                        "codeActionProvider": true,
                    },
                })
            }
            "shutdown" => {
                self.shutdown = true;
                Value::Null
            }
            "initialized" | "$/cancelRequest" | "$/setTrace" => return None,
            "textDocument/didOpen" | "textDocument/didChange" | "textDocument/didClose" => {
                let diagnostics = if method.ends_with("didClose") {
                    self.docs.remove(uri);
                    vec![]
                } else {
                    let text = if method.ends_with("didOpen") {
                        file["text"].as_str()?
                    } else {
                        p["contentChanges"].as_array()?.last()?["text"].as_str()?
                    };
                    let doc = Document::new(text.to_owned());
                    let errors = doc.diagnostics();
                    self.docs.insert(uri.to_owned(), doc);
                    errors
                };
                return Some(
                    json!({"method":"textDocument/publishDiagnostics","params":{"uri":uri,"diagnostics":diagnostics}}),
                );
            }
            "textDocument/hover" => doc
                .and_then(|d| d.hover(&p["position"]))
                .unwrap_or_default(),
            "textDocument/completion" => doc.map_or(json!([]), |d| d.complete(&p["position"])),
            "textDocument/documentColor" => doc.map_or(json!([]), Document::colors),
            "textDocument/colorPresentation" => json!([]),
            "textDocument/codeAction" => doc.map_or(json!([]), |d| d.actions(uri, &p["range"])),
            _ => {
                return Some(
                    json!({"id":id?,"error":{"code":-32601,"message":"Method not found"}}),
                );
            }
        };
        Some(json!({"id":id?,"result":result}))
    }
}
