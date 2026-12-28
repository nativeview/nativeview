//! Request-local response metadata shared by RPC, form handlers and SSR.
use http::{HeaderMap, HeaderName, HeaderValue, Response, StatusCode, header::*};
use std::sync::{Arc, Mutex};

/// Validated response edits. Cookies and Vary fields append, other fields replace.
#[derive(Debug, Default, Clone)]
pub struct ResponseEdits {
    status: Option<StatusCode>,
    headers: HeaderMap,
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

    /// Set an application field. Framing and connection fields belong to the transport.
    pub fn set_header(&mut self, name: HeaderName, value: HeaderValue) -> Result<(), &'static str> {
        if matches!(
            name.as_str(),
            "content-length"
                | "transfer-encoding"
                | "connection"
                | "trailer"
                | "upgrade"
                | "te"
                | "keep-alive"
                | "proxy-connection"
        ) {
            return Err("reserved response field");
        }
        if name == SET_COOKIE || name == VARY {
            self.headers.append(name, value);
        } else {
            self.headers.insert(name, value);
        }
        Ok(())
    }

    /// Append one complete Set-Cookie field.
    pub fn set_cookie(&mut self, value: HeaderValue) -> Result<(), &'static str> {
        self.set_header(SET_COOKIE, value)
    }

    /// Whether a conditional response must be recomputed.
    pub fn overrides_cache(&self) -> bool {
        self.status.is_some()
            || [SET_COOKIE, CACHE_CONTROL, VARY, ETAG]
                .iter()
                .any(|key| self.headers.contains_key(key))
    }

    /// Merge edits into the response before the transport commits its head.
    pub fn apply<B>(mut self, response: &mut Response<B>) {
        if let Some(status) = self.status {
            *response.status_mut() = status;
        }
        for name in [SET_COOKIE, VARY] {
            for value in self.headers.get_all(&name) {
                response.headers_mut().append(name.clone(), value.clone());
            }
            self.headers.remove(name);
        }
        response.headers_mut().extend(self.headers);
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
    /// Append a cookie without overwriting earlier cookies.
    pub fn set_cookie(&self, value: HeaderValue) -> Result<(), &'static str> {
        self.set_header(SET_COOKIE, value)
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
