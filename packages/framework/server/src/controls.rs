//! Request-local response metadata shared by RPC, form handlers and SSR.
use http::{HeaderMap, HeaderName, HeaderValue, Response, StatusCode, header::*};
use std::sync::{Arc, Mutex};

fn is_reserved_header(name: &HeaderName) -> bool {
    matches!(
        name.as_str(),
        "host"
            | "content-length"
            | "transfer-encoding"
            | "connection"
            | "trailer"
            | "upgrade"
            | "te"
            | "keep-alive"
            | "proxy-connection"
    )
}

fn parse_header_name(name: &str) -> Result<HeaderName, &'static str> {
    HeaderName::from_bytes(name.as_bytes()).map_err(|_| "invalid response header name")
}

fn parse_header_value(value: &str) -> Result<HeaderValue, &'static str> {
    if value.bytes().any(|b| b == b'\r' || b == b'\n' || b == 0) {
        return Err("response header value contains forbidden control characters");
    }
    HeaderValue::from_str(value).map_err(|_| "invalid response header value")
}

/// Validated response edits. Cookies, Vary, and explicitly appended fields append without
/// overwriting existing response headers; other set fields replace.
#[derive(Debug, Default, Clone)]
pub struct ResponseEdits {
    status: Option<StatusCode>,
    set_headers: HeaderMap,
    append_headers: HeaderMap,
}

impl ResponseEdits {
    /// Set a final status. Informational responses require a transport upgrade.
    pub fn set_status(&mut self, status: StatusCode) -> Result<(), &'static str> {
        if !(200..600).contains(&status.as_u16()) {
            return Err("invalid final response status");
        }
        self.status = Some(status);
        Ok(())
    }

    /// Set an application field (replacing any existing value except for `Set-Cookie` and `Vary`,
    /// which always append). Framing and connection fields belong to the transport.
    pub fn set_header(&mut self, name: HeaderName, value: HeaderValue) -> Result<(), &'static str> {
        if is_reserved_header(&name) {
            return Err("reserved response field");
        }
        if name == SET_COOKIE || name == VARY {
            self.append_headers.append(name, value);
        } else {
            self.append_headers.remove(&name);
            self.set_headers.insert(name, value);
        }
        Ok(())
    }

    /// Append an application field without overwriting earlier values or pre-existing response
    /// headers (e.g. `Link`, `Set-Cookie`, `Vary`). Rejects reserved framing/connection fields.
    pub fn append_header(
        &mut self,
        name: HeaderName,
        value: HeaderValue,
    ) -> Result<(), &'static str> {
        if is_reserved_header(&name) {
            return Err("reserved response field");
        }
        self.append_headers.append(name, value);
        Ok(())
    }

    /// Parse and set an application header from strings, rejecting invalid names, reserved
    /// framing headers, and CRLF / control-byte injection.
    pub fn set_header_str(&mut self, name: &str, value: &str) -> Result<(), &'static str> {
        let name = parse_header_name(name)?;
        let value = parse_header_value(value)?;
        self.set_header(name, value)
    }

    /// Parse and append an application header from strings, rejecting invalid names, reserved
    /// framing headers, and CRLF / control-byte injection.
    pub fn append_header_str(&mut self, name: &str, value: &str) -> Result<(), &'static str> {
        let name = parse_header_name(name)?;
        let value = parse_header_value(value)?;
        self.append_header(name, value)
    }

    /// Append one complete `Set-Cookie` field.
    pub fn set_cookie(&mut self, value: HeaderValue) -> Result<(), &'static str> {
        self.append_header(SET_COOKIE, value)
    }

    /// Parse and append one `Set-Cookie` field from a string, rejecting CRLF / control injection.
    pub fn append_cookie(&mut self, cookie: &str) -> Result<(), &'static str> {
        let value = parse_header_value(cookie)?;
        self.append_header(SET_COOKIE, value)
    }

    /// Whether a conditional response must be recomputed.
    pub fn overrides_cache(&self) -> bool {
        self.status.is_some()
            || [SET_COOKIE, CACHE_CONTROL, VARY, ETAG]
                .iter()
                .any(|key| self.set_headers.contains_key(key) || self.append_headers.contains_key(key))
    }

    /// Merge edits into the response before the transport commits its head.
    pub fn apply<B>(self, response: &mut Response<B>) {
        if let Some(status) = self.status {
            *response.status_mut() = status;
        }
        response.headers_mut().extend(self.set_headers);
        let mut last_name: Option<HeaderName> = None;
        for (name, value) in self.append_headers {
            if let Some(key) = name {
                last_name = Some(key);
            }
            if let Some(ref key) = last_name {
                response.headers_mut().append(key.clone(), value);
            }
        }
        if response.headers().contains_key(SET_COOKIE) {
            response
                .headers_mut()
                .insert(CACHE_CONTROL, HeaderValue::from_static("private, no-store"));
            response.headers_mut().remove(ETAG);
        }
    }
}

/// A cloneable handle for editing the response until its headers are committed.
/// A retained handle cannot affect a later request or mutate an already-sent response.
#[derive(Debug, Clone)]
pub struct ResponseControl(Arc<Mutex<Option<ResponseEdits>>>);

impl ResponseControl {
    /// Begin a fresh request initialized from page defaults.
    pub fn new(edits: ResponseEdits) -> Self {
        Self(Arc::new(Mutex::new(Some(edits))))
    }

    fn edit(
        &self,
        apply: impl FnOnce(&mut ResponseEdits) -> Result<(), &'static str>,
    ) -> Result<(), &'static str> {
        let mut guard = self.0.lock().unwrap_or_else(|e| e.into_inner());
        apply(guard.as_mut().ok_or("response already committed")?)
    }
    /// Override the final HTTP status.
    pub fn set_status(&self, status: StatusCode) -> Result<(), &'static str> {
        self.edit(|v| v.set_status(status))
    }
    /// Set a validated HTTP header.
    pub fn set_header(&self, name: HeaderName, value: HeaderValue) -> Result<(), &'static str> {
        self.edit(|v| v.set_header(name, value))
    }
    /// Append a validated HTTP header without overwriting existing values.
    pub fn append_header(&self, name: HeaderName, value: HeaderValue) -> Result<(), &'static str> {
        self.edit(|v| v.append_header(name, value))
    }
    /// Parse and set a header from strings, rejecting invalid names, reserved headers, and CRLF.
    pub fn set_header_str(&self, name: &str, value: &str) -> Result<(), &'static str> {
        self.edit(|v| v.set_header_str(name, value))
    }
    /// Parse and append a header from strings, rejecting invalid names, reserved headers, and CRLF.
    pub fn append_header_str(&self, name: &str, value: &str) -> Result<(), &'static str> {
        self.edit(|v| v.append_header_str(name, value))
    }
    /// Append a cookie without overwriting earlier cookies.
    pub fn set_cookie(&self, value: HeaderValue) -> Result<(), &'static str> {
        self.append_header(SET_COOKIE, value)
    }
    /// Parse and append one `Set-Cookie` header from a string, rejecting CRLF injection.
    pub fn append_cookie(&self, cookie: &str) -> Result<(), &'static str> {
        self.edit(|v| v.append_cookie(cookie))
    }
    /// Freeze all clones and return the collected edits once.
    pub fn finish(&self) -> ResponseEdits {
        self.0
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .take()
            .unwrap_or_default()
    }
}
