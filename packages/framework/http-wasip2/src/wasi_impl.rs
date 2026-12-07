//! Real `wasip2` implementation of [`crate::WasiHttpExchange`] compiled only on `wasm32-wasip2`.

use wasip2::clocks::monotonic_clock;
use wasip2::http::types::{
    ErrorCode, Fields, IncomingBody, IncomingRequest, Method as RawWasiMethod, OutgoingBody,
    OutgoingResponse, ResponseOutparam, Scheme as RawWasiScheme,
};
use wasip2::io::streams::{InputStream, OutputStream, StreamError};

use crate::exchange::{
    WasiCallFailed, WasiClock, WasiFields, WasiHttpExchange, WasiIncomingBody, WasiInputStream,
    WasiMethod, WasiOutgoingBody, WasiOutgoingResponse, WasiOutputStream, WasiResponseOutparam,
    WasiScheme, WasiStreamError,
};
use crate::executor::Pollable;

fn map_stream_error(err: StreamError) -> WasiStreamError {
    match err {
        StreamError::Closed => WasiStreamError::Closed,
        StreamError::LastOperationFailed(io_err) => {
            WasiStreamError::LastOperationFailed(io_err.to_debug_string())
        }
    }
}

/// Zero-size clock binding `wasi:clocks/monotonic-clock`.
#[derive(Debug, Clone, Copy, Default)]
pub struct RealWasiClock;

impl WasiClock for RealWasiClock {
    #[inline]
    fn now_ns(&self) -> u64 {
        monotonic_clock::now()
    }

    #[inline]
    fn subscribe_instant(&self, instant_ns: u64) -> Pollable {
        monotonic_clock::subscribe_instant(instant_ns)
    }
}

impl WasiInputStream for InputStream {
    #[inline]
    fn read(&self, max_bytes: u64) -> Result<Vec<u8>, WasiStreamError> {
        InputStream::read(self, max_bytes).map_err(map_stream_error)
    }

    #[inline]
    fn subscribe(&self) -> Pollable {
        InputStream::subscribe(self)
    }
}

impl WasiIncomingBody for IncomingBody {
    type Stream = InputStream;

    #[inline]
    fn stream(&self) -> Result<Self::Stream, WasiCallFailed> {
        IncomingBody::stream(self).map_err(|()| WasiCallFailed)
    }

    #[inline]
    fn finish(self) {
        let _trailers = IncomingBody::finish(self);
    }
}

impl WasiOutputStream for OutputStream {
    #[inline]
    fn check_write(&self) -> Result<u64, WasiStreamError> {
        OutputStream::check_write(self).map_err(map_stream_error)
    }

    #[inline]
    fn write(&self, bytes: &[u8]) -> Result<(), WasiStreamError> {
        OutputStream::write(self, bytes).map_err(map_stream_error)
    }

    #[inline]
    fn flush(&self) -> Result<(), WasiStreamError> {
        OutputStream::flush(self).map_err(map_stream_error)
    }

    #[inline]
    fn subscribe(&self) -> Pollable {
        OutputStream::subscribe(self)
    }
}

impl WasiOutgoingBody for OutgoingBody {
    type Stream = OutputStream;

    #[inline]
    fn write(&self) -> Result<Self::Stream, WasiCallFailed> {
        OutgoingBody::write(self).map_err(|()| WasiCallFailed)
    }

    #[inline]
    fn finish(self) -> Result<(), String> {
        OutgoingBody::finish(self, None).map_err(|err| format!("{err:?}"))
    }
}

impl WasiFields for Fields {
    #[inline]
    fn append(&self, name: &str, value: &[u8]) -> Result<(), String> {
        Fields::append(self, name, value).map_err(|err| format!("{err:?}"))
    }
}

impl WasiOutgoingResponse for OutgoingResponse {
    type Body = OutgoingBody;

    #[inline]
    fn set_status_code(&self, status: u16) -> Result<(), WasiCallFailed> {
        OutgoingResponse::set_status_code(self, status).map_err(|()| WasiCallFailed)
    }

    #[inline]
    fn body(&self) -> Result<Self::Body, WasiCallFailed> {
        OutgoingResponse::body(self).map_err(|()| WasiCallFailed)
    }
}

impl WasiResponseOutparam for ResponseOutparam {
    type Response = OutgoingResponse;

    #[inline]
    fn set_ok(self, response: Self::Response) {
        ResponseOutparam::set(self, Ok(response));
    }

    #[inline]
    fn set_internal_error(self, message: &str) {
        ResponseOutparam::set(self, Err(ErrorCode::InternalError(Some(message.to_owned()))));
    }
}

/// Real WASI Preview 2 HTTP exchange wrapping `IncomingRequest` and `ResponseOutparam`.
pub struct RealWasiExchange {
    request: IncomingRequest,
    response_out: Option<ResponseOutparam>,
    clock: RealWasiClock,
}

impl RealWasiExchange {
    /// Wraps a real WASI Preview 2 `IncomingRequest` and `ResponseOutparam`.
    #[inline]
    pub const fn new(request: IncomingRequest, response_out: ResponseOutparam) -> Self {
        Self {
            request,
            response_out: Some(response_out),
            clock: RealWasiClock,
        }
    }
}

impl WasiHttpExchange for RealWasiExchange {
    type IncomingBody = IncomingBody;
    type Fields = Fields;
    type OutgoingResponse = OutgoingResponse;
    type ResponseOutparam = ResponseOutparam;
    type Clock = RealWasiClock;

    fn method(&self) -> WasiMethod {
        match self.request.method() {
            RawWasiMethod::Get => WasiMethod::Standard(http::Method::GET),
            RawWasiMethod::Head => WasiMethod::Standard(http::Method::HEAD),
            RawWasiMethod::Post => WasiMethod::Standard(http::Method::POST),
            RawWasiMethod::Put => WasiMethod::Standard(http::Method::PUT),
            RawWasiMethod::Delete => WasiMethod::Standard(http::Method::DELETE),
            RawWasiMethod::Connect => WasiMethod::Standard(http::Method::CONNECT),
            RawWasiMethod::Options => WasiMethod::Standard(http::Method::OPTIONS),
            RawWasiMethod::Trace => WasiMethod::Standard(http::Method::TRACE),
            RawWasiMethod::Patch => WasiMethod::Standard(http::Method::PATCH),
            RawWasiMethod::Other(raw) => WasiMethod::Other(raw),
        }
    }

    #[inline]
    fn path_with_query(&self) -> Option<String> {
        self.request.path_with_query()
    }

    fn scheme(&self) -> Option<WasiScheme> {
        self.request.scheme().map(|s| match s {
            RawWasiScheme::Http => WasiScheme::Http,
            RawWasiScheme::Https => WasiScheme::Https,
            RawWasiScheme::Other(raw) => WasiScheme::Other(raw),
        })
    }

    #[inline]
    fn authority(&self) -> Option<String> {
        self.request.authority()
    }

    fn visit_headers<E>(&self, mut f: impl FnMut(&str, &[u8]) -> Result<(), E>) -> Result<(), E> {
        let headers = self.request.headers();
        let entries = headers.entries();
        for (name, value) in &entries {
            f(name.as_str(), value.as_slice())?;
        }
        Ok(())
    }

    #[inline]
    fn consume_body(&mut self) -> Result<Self::IncomingBody, WasiCallFailed> {
        self.request.consume().map_err(|()| WasiCallFailed)
    }

    #[inline]
    fn new_fields(&self) -> Self::Fields {
        Fields::new()
    }

    #[inline]
    fn new_outgoing_response(&self, fields: Self::Fields) -> Self::OutgoingResponse {
        OutgoingResponse::new(fields)
    }

    #[inline]
    fn take_response_outparam(&mut self) -> Option<Self::ResponseOutparam> {
        self.response_out.take()
    }

    #[inline]
    fn clock(&self) -> &Self::Clock {
        &self.clock
    }
}
