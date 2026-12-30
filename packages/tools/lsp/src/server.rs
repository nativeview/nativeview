use crate::{
    Analysis, Diagnostic,
    index::{Index, Issue},
    text::Text,
    uri,
};
use serde_json::{Value, json};
use std::collections::BTreeMap;

pub(crate) struct Document {
    pub uri: String,
    version: Option<i32>,
    pub text: Text,
    pub analysis: Analysis,
    pub index: Index,
    linked: Vec<Issue>,
}

impl Document {
    fn new(uri: String, key: &str, version: Option<i32>, text: Text) -> Self {
        let (analysis, mut index) = Index::build(key, &text.source);
        index.issues.extend(
            analysis
                .classes
                .iter()
                .filter_map(|class| class.diagnostic(&text.source))
                .map(|error| Issue::new("invalid-class", error)),
        );
        Self {
            uri,
            version,
            text,
            analysis,
            index,
            linked: Vec::new(),
        }
    }

    fn issues(&self) -> impl Iterator<Item = &Issue> {
        self.index.issues.iter().chain(&self.linked)
    }

    fn publish(&self) -> Value {
        let diagnostics = self
            .issues()
            .map(|issue| {
                let d = &issue.error;
                json!({
                    "range": self.text.range(&d.range),
                    "severity": 1,
                    "source": "nativeview",
                    "code": issue.code,
                    "message": d.message,
                })
            })
            .collect::<Vec<_>>();
        let mut params = json!({"uri":self.uri});
        params["diagnostics"] = Value::Array(diagnostics);
        if let Some(version) = self.version {
            params["version"] = json!(version);
        }
        let mut message = json!({"method":"textDocument/publishDiagnostics"});
        message["params"] = params;
        message
    }

    fn actions(&self, params: &Value) -> Value {
        let Some(span) = self.text.offsets(&params["range"]) else {
            return json!([]);
        };
        if let Some(kinds) = params["context"]["only"].as_array()
            && !kinds
                .iter()
                .any(|k| k.as_str().is_some_and(|filter| kind_matches(filter, "quickfix")))
        {
            return json!([]);
        }
        let mut actions = Vec::new();
        for issue in self.issues() {
            let Diagnostic {
                range, replacement, ..
            } = &issue.error;
            if let Some(candidate) = replacement
                && (if span.is_empty() {
                    range.start <= span.start && span.start <= range.end
                } else {
                    span.start < range.end && range.start < span.end
                })
            {
                actions.push(json!({
                    "title":format!("Replace with {candidate}"),
                    "kind":"quickfix",
                    "edit":{"changes":{(&self.uri):[{
                        "range":self.text.range(range),
                        "newText":candidate,
                    }]}}
                }));
            }
        }
        Value::Array(actions)
    }
}

#[derive(Default)]
enum State {
    #[default]
    New,
    Running,
    Shutdown,
}

#[derive(Default)]
pub(crate) struct Server {
    pub docs: BTreeMap<String, Document>,
    state: State,
    pub exit_code: Option<i32>,
}

fn kind_matches(filter: &str, kind: &str) -> bool {
    filter.is_empty()
        || filter == kind
        || kind
            .strip_prefix(filter)
            .is_some_and(|rest| rest.starts_with('.'))
}

fn parse_color(color: &Value) -> Option<nativeview_abi::ColorRgba> {
    let channel = |key: &str| {
        let value = color[key].as_f64()?;
        (0.0..=1.0)
            .contains(&value)
            .then(|| (value * 255.0).round() as u8)
    };
    Some(nativeview_abi::ColorRgba::rgba(
        channel("red")?,
        channel("green")?,
        channel("blue")?,
        channel("alpha")?,
    ))
}

fn error(id: &Value, code: i32, message: &str) -> Vec<Value> {
    vec![json!({"id":id,"error":{"code":code,"message":message}})]
}

fn result(id: &Value, value: Value) -> Vec<Value> {
    let mut reply = json!({"id":id});
    reply["result"] = value;
    vec![reply]
}

impl Server {
    pub fn receive(&mut self, m: &Value) -> Vec<Value> {
        let id = m.get("id");
        let p = &m["params"];
        let method = m["method"].as_str();
        let valid_id = id
            .is_none_or(|i| i.is_string() || i.as_i64().is_some_and(|n| i32::try_from(n).is_ok()));
        if !valid_id || method.is_none() || m["jsonrpc"] != "2.0" {
            // Replies to server requests never require another reply.
            if method.is_none()
                && id.is_some()
                && (m.get("result").is_some() || m.get("error").is_some())
            {
                return vec![];
            }
            return error(&Value::Null, -32600, "Invalid request");
        }
        let method = method.unwrap_or_default();
        let Some(id) = id else {
            if method == "exit" && p.is_null() {
                self.exit_code = Some(i32::from(!matches!(self.state, State::Shutdown)));
            } else if matches!(self.state, State::Running) {
                // Requests run synchronously. A cancellation processed here is late or unknown,
                // and must never suppress a future request reusing the same id.
                return self.notify(method, p).unwrap_or_default();
            }
            return vec![];
        };
        match (&self.state, method) {
            (State::New, "initialize") => {
                if !p.is_null() && !p.is_object() {
                    return error(id, -32602, "Invalid initialization parameters");
                }
                self.state = State::Running;
                result(
                    id,
                    json!({
                        "serverInfo":{"name":"nativeview-lsp","version":env!("CARGO_PKG_VERSION")},
                        "capabilities":{
                            "positionEncoding":"utf-16",
                            "textDocumentSync":2,
                            "hoverProvider":true,
                            "definitionProvider":true,
                            "completionProvider":{"triggerCharacters":["\""," ",":","-","(",",","{"]},
                            "colorProvider":true,
                            "codeActionProvider":true
                        }
                    }),
                )
            }
            (State::New, _) => error(id, -32002, "Server not initialized"),
            (State::Shutdown, _)
            | (
                _,
                "initialize"
                | "exit"
                | "initialized"
                | "textDocument/didOpen"
                | "textDocument/didChange"
                | "textDocument/didClose",
            ) => error(id, -32600, "Invalid request"),
            (_, "shutdown") => {
                if !p.is_null() {
                    return error(id, -32602, "Invalid shutdown parameters");
                }
                self.state = State::Shutdown;
                self.docs.clear();
                result(id, Value::Null)
            }
            (
                _,
                "textDocument/hover"
                | "textDocument/definition"
                | "textDocument/completion"
                | "textDocument/documentColor"
                | "textDocument/colorPresentation"
                | "textDocument/codeAction",
            ) => match self.query(method, p) {
                Some(value) => result(id, value),
                None => error(id, -32602, "Invalid document parameters"),
            },
            _ => error(id, -32601, "Method not found"),
        }
    }

    fn query(&self, method: &str, p: &Value) -> Option<Value> {
        let key = uri::key(p["textDocument"]["uri"].as_str()?)?;
        let doc = self.docs.get(key.as_ref());
        let position = &p["position"];
        let valid = |pos: &Value| pos["line"].is_u64() && pos["character"].is_u64();
        match method {
            "textDocument/codeAction" => {
                if !valid(&p["range"]["start"]) || !valid(&p["range"]["end"]) {
                    return None;
                }
                Some(doc.map_or(json!([]), |d| d.actions(p)))
            }
            "textDocument/documentColor" => Some(doc.map_or(json!([]), Document::colors)),
            "textDocument/colorPresentation" => {
                if !valid(&p["range"]["start"]) || !valid(&p["range"]["end"]) {
                    return None;
                }
                let color = parse_color(&p["color"])?;
                Some(doc.map_or(json!([]), |d| d.presentation(&p["range"], color)))
            }
            _ if !valid(position) => None,
            _ => {
                let Some((doc, at)) = doc.and_then(|d| Some((d, d.text.offset(position)?))) else {
                    return Some(if method == "textDocument/completion" {
                        json!([])
                    } else {
                        Value::Null
                    });
                };
                Some(match method {
                    "textDocument/completion" => doc
                        .class_completion(at)
                        .unwrap_or_else(|| self.complete(doc, at)),
                    "textDocument/hover" => doc
                        .class_hover(at)
                        .or_else(|| self.hover(doc, at))
                        .unwrap_or_default(),
                    _ => self.definition(doc, at).unwrap_or_default(),
                })
            }
        }
    }

    fn notify(&mut self, method: &str, p: &Value) -> Option<Vec<Value>> {
        let file = &p["textDocument"];
        let uri = file["uri"].as_str()?;
        let key = uri::key(uri)?;
        let version = match file.get("version") {
            Some(v) => Some(i32::try_from(v.as_i64()?).ok()?),
            None => None,
        };
        let mut out = Vec::new();
        let doc = self.docs.get(key.as_ref());
        let previous = doc.is_some_and(|d| !d.index.declarations.is_empty());
        let text = match method {
            "textDocument/didClose" => {
                let closed = self.docs.remove(key.as_ref())?;
                out.push(json!({"method":"textDocument/publishDiagnostics","params":{"uri":closed.uri,"diagnostics":[]}}));
                None
            }
            "textDocument/didOpen" if doc.is_none() => {
                Some((uri.to_owned(), Text::new(file["text"].as_str()?.to_owned())))
            }
            "textDocument/didChange" => {
                let doc = doc?;
                if version < doc.version || (version.is_some() && version == doc.version) {
                    return None;
                }
                Some((
                    doc.uri.clone(),
                    doc.text.changed(p["contentChanges"].as_array()?)?,
                ))
            }
            _ => return None,
        };
        if let Some((uri, text)) = text {
            self.docs
                .insert(key.to_string(), Document::new(uri, &key, version, text));
        }
        // A definition can appear, disappear or become ambiguous while a caller is unchanged.
        let relink = previous
            || self
                .docs
                .get(key.as_ref())
                .is_some_and(|d| !d.index.declarations.is_empty());
        let changed = self
            .docs
            .iter()
            .filter_map(|(k, doc)| {
                let current = k == key.as_ref();
                if !current && (!relink || doc.index.calls.is_empty()) {
                    return None;
                }
                let issues = self.prop_issues(doc);
                (current || issues != doc.linked).then(|| (k.clone(), issues))
            })
            .collect::<Vec<_>>();
        for (k, issues) in changed {
            if let Some(doc) = self.docs.get_mut(&k) {
                doc.linked = issues;
                out.push(doc.publish());
            }
        }
        Some(out)
    }
}

#[cfg(test)]
mod tests {
    use super::kind_matches;

    #[test]
    fn code_action_kind_matching_follows_lsp_hierarchy() {
        assert!(kind_matches("", "quickfix"));
        assert!(kind_matches("", "refactor.extract"));
        assert!(kind_matches("quickfix", "quickfix"));
        assert!(kind_matches("quickfix", "quickfix.nativeview"));
        assert!(!kind_matches("quickfix.nativeview", "quickfix"));
        assert!(!kind_matches("quick", "quickfix"));
        assert!(!kind_matches("refactor", "quickfix"));
    }
}
