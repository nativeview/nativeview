//! Use the browser's WebSocket API to send and receive application messages.
//!
//! The browser controls authentication and origin headers. Supplying overrides
//! returns an unsupported status before the browser opens a connection.

use nativeview_abi::NvModStatus;
use nativeview_websocket::Options;

#[cfg(target_arch = "wasm32")]
mod browser;
#[cfg(target_arch = "wasm32")]
pub use browser::Service;

/// Validate browser restrictions without opening a network connection.
pub fn validate(options: &Options) -> Result<(), NvModStatus> {
    if options.authorization.is_some() || options.origin.is_some() {
        return Err(NvModStatus::Unsupported);
    }
    options.validate()
}

#[cfg(all(test, target_arch = "wasm32"))]
mod tests {
    use super::*;
    use nativeview_websocket::WebSocketHybrid;
    use wasm_bindgen_test::{wasm_bindgen_test, wasm_bindgen_test_configure};
    wasm_bindgen_test_configure!(run_in_browser);

    #[wasm_bindgen_test]
    fn rejects_headers_and_bad_close_before_handshake() {
        let mut service = Service::default();
        for (auth, origin) in [(Some("token"), None), (None, Some("https://example.test"))] {
            let mut options = Options::new("wss://example.test/");
            options.authorization = auth.map(str::to_owned);
            options.origin = origin.map(str::to_owned);
            assert_eq!(service.connect(options), Err(NvModStatus::Unsupported));
        }
        assert_eq!(service.close(1, 1006, ""), Err(NvModStatus::InvalidArg));
        assert_eq!(service.close(1, 4001, "ok"), Err(NvModStatus::NotFound));
    }
}
