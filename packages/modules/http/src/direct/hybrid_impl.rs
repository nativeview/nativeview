//! [`HttpHybrid`] trait implementations for [`DirectHttpEngine`] and `&DirectHttpEngine`
//! across native and `wasm32` targets.

#[cfg(not(target_arch = "wasm32"))]
use std::sync::{Arc, Mutex};
#[cfg(not(target_arch = "wasm32"))]
use std::thread;

use nativeview_abi::NvModStatus;

use crate::spec::{
    AuthChallengeDecision, DownloadRequest, HttpCapabilities, HttpCookie, HttpHybrid, HttpRequest,
    HttpResponse, HttpSessionConfig, ResumeTransferRequest, TransferInfo, UploadRequest,
};
#[cfg(not(target_arch = "wasm32"))]
use crate::transfer::TransferManager;

use super::DirectHttpEngine;

#[cfg(not(target_arch = "wasm32"))]
macro_rules! impl_http_hybrid_for_engine {
    ($ty:ty) => {
        impl HttpHybrid for $ty {
            fn send(
                &mut self,
                request_id: u64,
                req: HttpRequest,
                on_done: impl FnOnce(Result<HttpResponse, NvModStatus>) + Send + 'static,
            ) {
                let session_id = req.session_id;
                let _ = self.enqueue(request_id, session_id, req, Box::new(on_done));
            }

            fn send_cancel(&mut self, request_id: u64) {
                self.cancel_request(request_id);
            }

            fn capabilities(&mut self) -> Result<HttpCapabilities, NvModStatus> {
                Ok(self.inner.sessions.capabilities())
            }

            fn create_session(&mut self, config: HttpSessionConfig) -> Result<u64, NvModStatus> {
                self.create_session_impl(config)
            }

            fn close_session(&mut self, session_id: u64) -> Result<(), NvModStatus> {
                self.close_session_impl(session_id)
            }

            fn send_with_session(
                &mut self,
                request_id: u64,
                session_id: u64,
                req: HttpRequest,
                on_done: impl FnOnce(Result<HttpResponse, NvModStatus>) + Send + 'static,
            ) {
                let _ = self.enqueue(request_id, session_id, req, Box::new(on_done));
            }

            fn send_with_session_cancel(&mut self, request_id: u64) {
                self.cancel_request(request_id);
            }

            fn open_stream(
                &mut self,
                session_id: u64,
                req: HttpRequest,
                initial_read_credits: u32,
            ) -> Result<u64, NvModStatus> {
                self.open_stream_impl(session_id, req, initial_read_credits)
            }

            fn grant_read_credits(
                &mut self,
                stream_id: u64,
                additional_bytes: u32,
            ) -> Result<(), NvModStatus> {
                self.inner
                    .streams
                    .grant_read_credits(stream_id, additional_bytes)
            }

            fn write_stream_chunk(
                &mut self,
                _request_id: u64,
                stream_id: u64,
                data: &[u8],
                eof: bool,
                on_done: impl FnOnce(Result<(), NvModStatus>) + Send + 'static,
            ) {
                self.inner.streams.write_stream_chunk_async(
                    stream_id,
                    data.to_vec(),
                    eof,
                    Box::new(on_done),
                );
            }

            fn cancel_stream(&mut self, stream_id: u64) -> Result<(), NvModStatus> {
                self.inner.streams.cancel_stream(stream_id)
            }

            fn send_beacon(
                &mut self,
                session_id: u64,
                req: HttpRequest,
            ) -> Result<bool, NvModStatus> {
                self.send_beacon_impl(session_id, req)
            }

            fn start_download(
                &mut self,
                session_id: u64,
                req: DownloadRequest,
            ) -> Result<String, NvModStatus> {
                self.start_transfer(session_id, req, TransferManager::start_download)
            }

            fn start_upload(
                &mut self,
                session_id: u64,
                req: UploadRequest,
            ) -> Result<String, NvModStatus> {
                self.start_transfer(session_id, req, TransferManager::start_upload)
            }

            fn pause_transfer(
                &mut self,
                _request_id: u64,
                transfer_id: &str,
                on_done: impl FnOnce(Result<Option<Vec<u8>>, NvModStatus>) + Send + 'static,
            ) {
                let inner = Arc::clone(&self.inner);
                let tid = transfer_id.to_owned();
                let cb_slot: Arc<
                    Mutex<Option<Box<dyn FnOnce(Result<Option<Vec<u8>>, NvModStatus>) + Send>>>,
                > = Arc::new(Mutex::new(Some(Box::new(on_done))));
                let cb_worker = Arc::clone(&cb_slot);
                let spawn_res = thread::Builder::new()
                    .name("nv-http-pause".to_owned())
                    .spawn(move || {
                        let res = inner.transfers.pause_transfer(&tid);
                        if let Some(cb) = cb_worker.lock().unwrap_or_else(|e| e.into_inner()).take()
                        {
                            cb(res);
                        }
                    });
                if spawn_res.is_err()
                    && let Some(cb) = cb_slot.lock().unwrap_or_else(|e| e.into_inner()).take()
                {
                    cb(Err(NvModStatus::InternalError));
                }
            }

            fn resume_transfer(
                &mut self,
                session_id: u64,
                req: ResumeTransferRequest,
            ) -> Result<String, NvModStatus> {
                self.start_transfer(session_id, req, TransferManager::resume_transfer)
            }

            fn cancel_transfer(&mut self, transfer_id: &str) -> Result<(), NvModStatus> {
                self.inner.transfers.cancel_transfer(transfer_id)
            }

            fn list_transfers(
                &mut self,
                session_id: u64,
            ) -> Result<Vec<TransferInfo>, NvModStatus> {
                let _ = self.inner.sessions.get(session_id)?;
                Ok(self.inner.transfers.list_transfers(session_id))
            }

            fn ack_background_session(
                &mut self,
                background_session_id: &str,
            ) -> Result<(), NvModStatus> {
                self.ack_background_session_impl(background_session_id)
            }

            fn clear_cache(&mut self, session_id: u64) -> Result<(), NvModStatus> {
                self.clear_cache_impl(session_id)
            }

            fn get_cookies(
                &mut self,
                session_id: u64,
                url: &str,
            ) -> Result<Vec<HttpCookie>, NvModStatus> {
                self.get_cookies_impl(session_id, url)
            }

            fn set_cookie(
                &mut self,
                session_id: u64,
                url: &str,
                cookie: HttpCookie,
            ) -> Result<(), NvModStatus> {
                self.set_cookie_impl(session_id, url, cookie)
            }

            fn clear_cookies(&mut self, session_id: u64) -> Result<(), NvModStatus> {
                self.clear_cookies_impl(session_id)
            }

            /// Only the platform's stack emits challenges.
            fn respond_auth_challenge(
                &mut self,
                challenge_id: u64,
                decision: AuthChallengeDecision,
            ) -> Result<(), NvModStatus> {
                let sessions = &self.inner.sessions;
                if sessions.platform.is_none() {
                    return Err(NvModStatus::Unsupported);
                }
                sessions.challenges.respond(challenge_id, decision)
            }
        }
    };
}

#[cfg(not(target_arch = "wasm32"))]
impl_http_hybrid_for_engine!(DirectHttpEngine);
#[cfg(not(target_arch = "wasm32"))]
impl_http_hybrid_for_engine!(&DirectHttpEngine);

#[cfg(target_arch = "wasm32")]
macro_rules! impl_wasm_unsupported_http_hybrid {
    ($ty:ty) => {
        impl HttpHybrid for $ty {
            fn send(
                &mut self,
                _request_id: u64,
                _req: HttpRequest,
                on_done: impl FnOnce(Result<HttpResponse, NvModStatus>) + Send + 'static,
            ) {
                on_done(Err(NvModStatus::Unsupported));
            }
            fn capabilities(&mut self) -> Result<HttpCapabilities, NvModStatus> {
                Err(NvModStatus::Unsupported)
            }
            fn create_session(&mut self, _config: HttpSessionConfig) -> Result<u64, NvModStatus> {
                Err(NvModStatus::Unsupported)
            }
            fn close_session(&mut self, _session_id: u64) -> Result<(), NvModStatus> {
                Err(NvModStatus::Unsupported)
            }
            fn send_with_session(
                &mut self,
                _request_id: u64,
                _session_id: u64,
                _req: HttpRequest,
                on_done: impl FnOnce(Result<HttpResponse, NvModStatus>) + Send + 'static,
            ) {
                on_done(Err(NvModStatus::Unsupported));
            }
            fn open_stream(
                &mut self,
                _session_id: u64,
                _req: HttpRequest,
                _initial_read_credits: u32,
            ) -> Result<u64, NvModStatus> {
                Err(NvModStatus::Unsupported)
            }
            fn grant_read_credits(
                &mut self,
                _stream_id: u64,
                _additional_bytes: u32,
            ) -> Result<(), NvModStatus> {
                Err(NvModStatus::Unsupported)
            }
            fn write_stream_chunk(
                &mut self,
                _request_id: u64,
                _stream_id: u64,
                _data: &[u8],
                _eof: bool,
                on_done: impl FnOnce(Result<(), NvModStatus>) + Send + 'static,
            ) {
                on_done(Err(NvModStatus::Unsupported));
            }
            fn cancel_stream(&mut self, _stream_id: u64) -> Result<(), NvModStatus> {
                Err(NvModStatus::Unsupported)
            }
            fn send_beacon(
                &mut self,
                _session_id: u64,
                _req: HttpRequest,
            ) -> Result<bool, NvModStatus> {
                Err(NvModStatus::Unsupported)
            }
            fn start_download(
                &mut self,
                _session_id: u64,
                _req: DownloadRequest,
            ) -> Result<String, NvModStatus> {
                Err(NvModStatus::Unsupported)
            }
            fn start_upload(
                &mut self,
                _session_id: u64,
                _req: UploadRequest,
            ) -> Result<String, NvModStatus> {
                Err(NvModStatus::Unsupported)
            }
            fn pause_transfer(
                &mut self,
                _request_id: u64,
                _transfer_id: &str,
                on_done: impl FnOnce(Result<Option<Vec<u8>>, NvModStatus>) + Send + 'static,
            ) {
                on_done(Err(NvModStatus::Unsupported));
            }
            fn resume_transfer(
                &mut self,
                _session_id: u64,
                _req: ResumeTransferRequest,
            ) -> Result<String, NvModStatus> {
                Err(NvModStatus::Unsupported)
            }
            fn cancel_transfer(&mut self, _transfer_id: &str) -> Result<(), NvModStatus> {
                Err(NvModStatus::Unsupported)
            }
            fn list_transfers(
                &mut self,
                _session_id: u64,
            ) -> Result<Vec<TransferInfo>, NvModStatus> {
                Err(NvModStatus::Unsupported)
            }
            fn ack_background_session(
                &mut self,
                _background_session_id: &str,
            ) -> Result<(), NvModStatus> {
                Err(NvModStatus::Unsupported)
            }
            fn clear_cache(&mut self, _session_id: u64) -> Result<(), NvModStatus> {
                Err(NvModStatus::Unsupported)
            }
            fn get_cookies(
                &mut self,
                _session_id: u64,
                _url: &str,
            ) -> Result<Vec<HttpCookie>, NvModStatus> {
                Err(NvModStatus::Unsupported)
            }
            fn set_cookie(
                &mut self,
                _session_id: u64,
                _url: &str,
                _cookie: HttpCookie,
            ) -> Result<(), NvModStatus> {
                Err(NvModStatus::Unsupported)
            }
            fn clear_cookies(&mut self, _session_id: u64) -> Result<(), NvModStatus> {
                Err(NvModStatus::Unsupported)
            }
            fn respond_auth_challenge(
                &mut self,
                _challenge_id: u64,
                _decision: AuthChallengeDecision,
            ) -> Result<(), NvModStatus> {
                Err(NvModStatus::Unsupported)
            }
        }
    };
}

#[cfg(target_arch = "wasm32")]
impl_wasm_unsupported_http_hybrid!(DirectHttpEngine);
#[cfg(target_arch = "wasm32")]
impl_wasm_unsupported_http_hybrid!(&DirectHttpEngine);
