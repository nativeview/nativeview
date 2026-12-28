//! RFC 9113 inbound frame dispatch, flow-control accounting, header validation, and DoS limits.

use std::sync::Arc;
use std::sync::atomic::Ordering;

use crate::error::HttpError;

use super::conn::{Driver, PendingHeaders};
use super::frame::{
    CLIENT_CONN_WINDOW, DEFAULT_MAX_FRAME_SIZE, ERR_COMPRESSION_ERROR, ERR_ENHANCE_YOUR_CALM,
    ERR_FLOW_CONTROL_ERROR, ERR_FRAME_SIZE_ERROR, ERR_PROTOCOL_ERROR, ERR_REFUSED_STREAM, FLAG_ACK,
    FLAG_END_HEADERS, FLAG_END_STREAM, FrameHeader, MAX_HEADER_BLOCK_BYTES, MAX_WINDOW_SIZE,
    SETTINGS_HEADER_TABLE_SIZE, SETTINGS_INITIAL_WINDOW_SIZE, SETTINGS_MAX_CONCURRENT_STREAMS,
    SETTINGS_MAX_FRAME_SIZE, TYPE_CONTINUATION, TYPE_DATA, TYPE_GOAWAY, TYPE_HEADERS, TYPE_PING,
    TYPE_PRIORITY, TYPE_PUSH_PROMISE, TYPE_RST_STREAM, TYPE_SETTINGS, TYPE_WINDOW_UPDATE,
    parse_h2_response_head, parse_h2_trailers, strip_padding, strip_priority, write_ping,
    write_settings_ack, write_window_update,
};

const MAX_INTERIM_RESPONSES: usize = 8;
const MAX_CONTINUATION_FRAMES: usize = 16;
const CONN_WINDOW_REFILL_THRESHOLD: u32 = CLIENT_CONN_WINDOW / 2;

impl Driver {
    pub(super) fn dispatch_frame(
        &mut self,
        hdr: FrameHeader,
        payload: &[u8],
    ) -> Result<(), HttpError> {
        if !self.saw_server_settings {
            if hdr.frame_type != TYPE_SETTINGS || hdr.stream_id != 0 || (hdr.flags & FLAG_ACK != 0)
            {
                return self.goaway_err(
                    ERR_PROTOCOL_ERROR,
                    "HTTP/2 server preface must begin with SETTINGS",
                );
            }
            self.saw_server_settings = true;
        }
        if let Some(ref pending) = self.pending_headers
            && (hdr.frame_type != TYPE_CONTINUATION || hdr.stream_id != pending.stream_id)
        {
            return self.goaway_err(ERR_PROTOCOL_ERROR, "HTTP/2 frame interleaved CONTINUATION");
        }
        match hdr.frame_type {
            TYPE_SETTINGS => self.handle_settings(hdr, payload),
            TYPE_PING => self.handle_ping(hdr, payload),
            TYPE_WINDOW_UPDATE => self.handle_window_update(hdr, payload),
            TYPE_GOAWAY => self.handle_goaway(hdr, payload),
            TYPE_RST_STREAM => self.handle_rst_stream(hdr, payload),
            TYPE_HEADERS => self.handle_headers(hdr, payload),
            TYPE_CONTINUATION => self.handle_continuation(hdr, payload),
            TYPE_DATA => self.handle_data(hdr, payload),
            TYPE_PRIORITY => {
                if hdr.stream_id == 0 {
                    self.goaway_err(ERR_PROTOCOL_ERROR, "HTTP/2 PRIORITY on stream 0")
                } else if payload.len() != 5 {
                    self.goaway_err(ERR_FRAME_SIZE_ERROR, "malformed HTTP/2 PRIORITY length")
                } else {
                    Ok(())
                }
            }
            TYPE_PUSH_PROMISE => self.goaway_err(
                ERR_PROTOCOL_ERROR,
                "unexpected PUSH_PROMISE despite ENABLE_PUSH=0",
            ),
            _ => Ok(()),
        }
    }

    fn validate_peer_stream_id(&mut self, stream_id: u32) -> Result<(), HttpError> {
        if stream_id == 0 || stream_id % 2 == 0 || stream_id > self.max_opened_stream_id {
            return self.goaway_err(
                ERR_PROTOCOL_ERROR,
                "HTTP/2 frame received on idle or server-initiated stream",
            );
        }
        Ok(())
    }

    fn handle_settings(&mut self, hdr: FrameHeader, payload: &[u8]) -> Result<(), HttpError> {
        if hdr.stream_id != 0 {
            return self.goaway_err(ERR_PROTOCOL_ERROR, "SETTINGS on non-zero stream");
        }
        if hdr.flags & FLAG_ACK != 0 {
            return if payload.is_empty() {
                Ok(())
            } else {
                self.goaway_err(ERR_FRAME_SIZE_ERROR, "SETTINGS ACK with payload")
            };
        }
        if !payload.len().is_multiple_of(6) {
            return self.goaway_err(ERR_FRAME_SIZE_ERROR, "SETTINGS length not multiple of 6");
        }
        for chunk in payload.as_chunks::<6>().0 {
            let id = u16::from_be_bytes([chunk[0], chunk[1]]);
            let val = u32::from_be_bytes([chunk[2], chunk[3], chunk[4], chunk[5]]);
            match id {
                SETTINGS_HEADER_TABLE_SIZE => {}
                SETTINGS_MAX_CONCURRENT_STREAMS => {
                    self.shared
                        .max_concurrent_streams
                        .store(val, Ordering::Release);
                }
                SETTINGS_INITIAL_WINDOW_SIZE => {
                    if val > MAX_WINDOW_SIZE as u32 {
                        return self
                            .goaway_err(ERR_FLOW_CONTROL_ERROR, "INITIAL_WINDOW_SIZE overflow");
                    }
                    let delta = i64::from(val) - i64::from(self.peer_initial_window);
                    self.peer_initial_window = val;
                    self.shared.peer_initial_window.store(val, Ordering::Release);
                    let mut overflowed = false;
                    for st in self.streams.values_mut() {
                        st.wire_send_window += delta;
                        let mut inbox = st.shared.inbox.lock().unwrap_or_else(|e| e.into_inner());
                        inbox.send_window += delta;
                        if st.wire_send_window > MAX_WINDOW_SIZE
                            || inbox.send_window > MAX_WINDOW_SIZE
                        {
                            overflowed = true;
                        }
                        st.shared.cv.notify_all();
                    }
                    if overflowed {
                        return self.goaway_err(
                            ERR_FLOW_CONTROL_ERROR,
                            "SETTINGS_INITIAL_WINDOW_SIZE caused stream window overflow",
                        );
                    }
                }
                SETTINGS_MAX_FRAME_SIZE => {
                    if !(DEFAULT_MAX_FRAME_SIZE..=0xFF_FFFF).contains(&val) {
                        return self.goaway_err(ERR_PROTOCOL_ERROR, "MAX_FRAME_SIZE out of range");
                    }
                    self.peer_max_frame_size = val;
                    self.shared.peer_max_frame_size.store(val, Ordering::Release);
                }
                _ => {}
            }
        }
        write_settings_ack(&mut self.out_buf);
        Ok(())
    }

    fn handle_ping(&mut self, hdr: FrameHeader, payload: &[u8]) -> Result<(), HttpError> {
        if hdr.stream_id != 0 {
            return self.goaway_err(ERR_PROTOCOL_ERROR, "PING on non-zero stream");
        }
        if payload.len() != 8 {
            return self.goaway_err(ERR_FRAME_SIZE_ERROR, "malformed HTTP/2 PING length");
        }
        if hdr.flags & FLAG_ACK == 0 {
            let mut opaque = [0u8; 8];
            opaque.copy_from_slice(payload);
            write_ping(&mut self.out_buf, true, opaque);
        }
        Ok(())
    }

    fn handle_window_update(&mut self, hdr: FrameHeader, payload: &[u8]) -> Result<(), HttpError> {
        if payload.len() != 4 {
            return self.goaway_err(ERR_FRAME_SIZE_ERROR, "malformed WINDOW_UPDATE");
        }
        if hdr.stream_id != 0 {
            self.validate_peer_stream_id(hdr.stream_id)?;
        }
        let inc =
            u32::from_be_bytes([payload[0], payload[1], payload[2], payload[3]]) & 0x7FFF_FFFF;
        if inc == 0 {
            if hdr.stream_id == 0 {
                return self.goaway_err(ERR_PROTOCOL_ERROR, "zero connection WINDOW_UPDATE");
            }
            self.reset_stream(
                hdr.stream_id,
                ERR_PROTOCOL_ERROR,
                HttpError::MalformedResponse("zero stream WINDOW_UPDATE".into()),
            );
            return Ok(());
        }
        if hdr.stream_id == 0 {
            self.conn_send_window += i64::from(inc);
            if self.conn_send_window > MAX_WINDOW_SIZE {
                return self.goaway_err(ERR_FLOW_CONTROL_ERROR, "connection send window overflow");
            }
        } else if let Some(st) = self.streams.get_mut(&hdr.stream_id) {
            st.wire_send_window += i64::from(inc);
            let mut inbox = st.shared.inbox.lock().unwrap_or_else(|e| e.into_inner());
            inbox.send_window += i64::from(inc);
            let overflow =
                st.wire_send_window > MAX_WINDOW_SIZE || inbox.send_window > MAX_WINDOW_SIZE;
            st.shared.cv.notify_all();
            drop(inbox);
            if overflow {
                self.reset_stream(
                    hdr.stream_id,
                    ERR_FLOW_CONTROL_ERROR,
                    HttpError::MalformedResponse("stream send window overflow".into()),
                );
            }
        }
        Ok(())
    }

    fn handle_goaway(&mut self, hdr: FrameHeader, payload: &[u8]) -> Result<(), HttpError> {
        if hdr.stream_id != 0 {
            return self.goaway_err(ERR_PROTOCOL_ERROR, "GOAWAY on non-zero stream");
        }
        if payload.len() < 8 {
            return self.goaway_err(ERR_FRAME_SIZE_ERROR, "malformed HTTP/2 GOAWAY length");
        }
        let last_id =
            u32::from_be_bytes([payload[0], payload[1], payload[2], payload[3]]) & 0x7FFF_FFFF;
        let code = u32::from_be_bytes([payload[4], payload[5], payload[6], payload[7]]);
        self.shared.draining.store(true, Ordering::Release);
        let rejected: Vec<u32> = self
            .streams
            .keys()
            .copied()
            .filter(|&s| s > last_id)
            .collect();
        for sid in rejected {
            if let Some(st) = self.streams.remove(&sid) {
                self.shared.active_streams.fetch_sub(1, Ordering::AcqRel);
                let mut inbox = st.shared.inbox.lock().unwrap_or_else(|e| e.into_inner());
                inbox.retryable_unprocessed = true;
                inbox.send_closed = true;
                inbox.pending_upload_bytes = 0;
                inbox.error = Some(HttpError::Io(format!(
                    "HTTP/2 GOAWAY (code {code}) before stream {sid}"
                )));
                st.shared.cv.notify_all();
            }
        }
        Ok(())
    }

    fn handle_rst_stream(&mut self, hdr: FrameHeader, payload: &[u8]) -> Result<(), HttpError> {
        if hdr.stream_id == 0 {
            return self.goaway_err(ERR_PROTOCOL_ERROR, "RST_STREAM on stream 0");
        }
        if payload.len() != 4 {
            return self.goaway_err(ERR_FRAME_SIZE_ERROR, "malformed HTTP/2 RST_STREAM length");
        }
        self.validate_peer_stream_id(hdr.stream_id)?;
        let code = u32::from_be_bytes([payload[0], payload[1], payload[2], payload[3]]);
        if let Some(st) = self.streams.remove(&hdr.stream_id) {
            self.shared.active_streams.fetch_sub(1, Ordering::AcqRel);
            let mut inbox = st.shared.inbox.lock().unwrap_or_else(|e| e.into_inner());
            inbox.send_closed = true;
            inbox.pending_upload_bytes = 0;
            if code == ERR_REFUSED_STREAM && !st.head_received {
                inbox.retryable_unprocessed = true;
            }
            inbox.error = Some(HttpError::Io(format!(
                "HTTP/2 stream {} reset (code {code})",
                hdr.stream_id
            )));
            st.shared.cv.notify_all();
        }
        Ok(())
    }

    fn handle_headers(&mut self, hdr: FrameHeader, payload: &[u8]) -> Result<(), HttpError> {
        self.validate_peer_stream_id(hdr.stream_id)?;
        let unpadded = match strip_padding(hdr.flags, payload) {
            Ok(p) => p,
            Err(_) => return self.goaway_err(ERR_PROTOCOL_ERROR, "invalid HTTP/2 HEADERS padding"),
        };
        let fragment = match strip_priority(hdr.flags, unpadded) {
            Ok(p) => p,
            Err(_) => {
                return self.goaway_err(ERR_PROTOCOL_ERROR, "truncated HTTP/2 HEADERS priority");
            }
        };
        let end_stream = hdr.flags & FLAG_END_STREAM != 0;
        if hdr.flags & FLAG_END_HEADERS != 0 {
            self.finish_header_block(hdr.stream_id, end_stream, fragment)
        } else if fragment.len() > MAX_HEADER_BLOCK_BYTES {
            self.goaway_err(ERR_PROTOCOL_ERROR, "header block exceeded limit")
        } else {
            self.pending_headers = Some(PendingHeaders {
                stream_id: hdr.stream_id,
                end_stream,
                block: fragment.to_vec(),
                continuation_count: 0,
            });
            Ok(())
        }
    }

    fn handle_continuation(&mut self, hdr: FrameHeader, payload: &[u8]) -> Result<(), HttpError> {
        let Some(mut pending) = self.pending_headers.take() else {
            return self.goaway_err(ERR_PROTOCOL_ERROR, "unexpected CONTINUATION frame");
        };
        pending.continuation_count += 1;
        if pending.continuation_count > MAX_CONTINUATION_FRAMES {
            return self.goaway_err(
                ERR_ENHANCE_YOUR_CALM,
                "HTTP/2 CONTINUATION frame limit exceeded",
            );
        }
        if pending.block.len().saturating_add(payload.len()) > MAX_HEADER_BLOCK_BYTES {
            return self.goaway_err(ERR_PROTOCOL_ERROR, "CONTINUATION exceeded limit");
        }
        pending.block.extend_from_slice(payload);
        if hdr.flags & FLAG_END_HEADERS != 0 {
            self.finish_header_block(pending.stream_id, pending.end_stream, &pending.block)
        } else {
            self.pending_headers = Some(pending);
            Ok(())
        }
    }

    fn finish_header_block(
        &mut self,
        stream_id: u32,
        end_stream: bool,
        block: &[u8],
    ) -> Result<(), HttpError> {
        let decoded = match self.hpack.decode(block) {
            Ok(d) => d,
            Err(_) => {
                return self.goaway_err(ERR_COMPRESSION_ERROR, "HTTP/2 HPACK decode failed");
            }
        };
        let Some(st) = self.streams.get_mut(&stream_id) else {
            return Ok(());
        };
        if st.head_received {
            if !end_stream {
                self.reset_stream(
                    stream_id,
                    ERR_PROTOCOL_ERROR,
                    HttpError::MalformedResponse("HTTP/2 trailers missing END_STREAM".into()),
                );
                return Ok(());
            }
            let trailers = match parse_h2_trailers(decoded) {
                Ok(t) => t,
                Err(err) => {
                    self.reset_stream(stream_id, ERR_PROTOCOL_ERROR, err);
                    return Ok(());
                }
            };
            if let Some(cl) = st.expected_content_length
                && st.received_data_bytes != cl
            {
                self.reset_stream(
                    stream_id,
                    ERR_PROTOCOL_ERROR,
                    HttpError::MalformedResponse(
                        "HTTP/2 body length does not match Content-Length".into(),
                    ),
                );
                return Ok(());
            }
            let shared = Arc::clone(&st.shared);
            {
                let mut inbox = shared.inbox.lock().unwrap_or_else(|e| e.into_inner());
                inbox.trailers = trailers;
                inbox.eof = true;
                shared.cv.notify_all();
            }
            self.finish_remote_stream(stream_id);
            return Ok(());
        }

        let auto_decompress = st
            .shared
            .inbox
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .auto_decompress;
        match parse_h2_response_head(decoded, auto_decompress) {
            Ok(parsed) if (100..200).contains(&parsed.status) => {
                let mut inbox = st.shared.inbox.lock().unwrap_or_else(|e| e.into_inner());
                inbox.interim_count += 1;
                let bad = end_stream || inbox.interim_count > MAX_INTERIM_RESPONSES;
                drop(inbox);
                if bad {
                    self.reset_stream(
                        stream_id,
                        ERR_PROTOCOL_ERROR,
                        HttpError::MalformedResponse("invalid HTTP/2 1xx response".into()),
                    );
                }
            }
            Ok(parsed) => {
                let expected_cl = if st.is_head || matches!(parsed.status, 204 | 304) {
                    None
                } else {
                    parsed.content_length
                };
                if end_stream && expected_cl.is_some_and(|cl| cl != 0) {
                    self.reset_stream(
                        stream_id,
                        ERR_PROTOCOL_ERROR,
                        HttpError::MalformedResponse(
                            "HTTP/2 empty response does not match Content-Length".into(),
                        ),
                    );
                    return Ok(());
                }
                st.head_received = true;
                st.expected_content_length = expected_cl;
                let shared = Arc::clone(&st.shared);
                {
                    let mut inbox = shared.inbox.lock().unwrap_or_else(|e| e.into_inner());
                    inbox.head = Some(Ok(parsed));
                    if end_stream {
                        inbox.eof = true;
                    }
                    shared.cv.notify_all();
                }
                if end_stream {
                    self.finish_remote_stream(stream_id);
                }
            }
            Err(err) => self.reset_stream(stream_id, ERR_PROTOCOL_ERROR, err),
        }
        Ok(())
    }

    fn handle_data(&mut self, hdr: FrameHeader, payload: &[u8]) -> Result<(), HttpError> {
        self.validate_peer_stream_id(hdr.stream_id)?;
        let flow_len = i64::from(hdr.len);
        self.conn_recv_window -= flow_len;
        if self.conn_recv_window < 0 {
            return self.goaway_err(ERR_FLOW_CONTROL_ERROR, "connection recv window exceeded");
        }
        self.conn_unacked_recv = self.conn_unacked_recv.saturating_add(hdr.len);
        if self.conn_unacked_recv >= CONN_WINDOW_REFILL_THRESHOLD {
            let delta = std::mem::take(&mut self.conn_unacked_recv);
            self.conn_recv_window += i64::from(delta);
            write_window_update(&mut self.out_buf, 0, delta);
        }
        let data = match strip_padding(hdr.flags, payload) {
            Ok(d) => d,
            Err(_) => return self.goaway_err(ERR_PROTOCOL_ERROR, "invalid HTTP/2 DATA padding"),
        };
        let end_stream = hdr.flags & FLAG_END_STREAM != 0;
        let Some(st) = self.streams.get_mut(&hdr.stream_id) else {
            return Ok(());
        };
        if !st.head_received {
            self.reset_stream(
                hdr.stream_id,
                ERR_PROTOCOL_ERROR,
                HttpError::MalformedResponse("HTTP/2 DATA before HEADERS".into()),
            );
            return Ok(());
        }
        st.recv_window -= flow_len;
        if st.recv_window < 0 {
            self.reset_stream(
                hdr.stream_id,
                ERR_FLOW_CONTROL_ERROR,
                HttpError::MalformedResponse("stream recv window exceeded".into()),
            );
            return Ok(());
        }
        st.received_data_bytes = st.received_data_bytes.saturating_add(data.len() as u64);
        if let Some(cl) = st.expected_content_length {
            if st.received_data_bytes > cl {
                self.reset_stream(
                    hdr.stream_id,
                    ERR_PROTOCOL_ERROR,
                    HttpError::MalformedResponse(
                        "HTTP/2 response body exceeds Content-Length".into(),
                    ),
                );
                return Ok(());
            }
            if end_stream && st.received_data_bytes != cl {
                self.reset_stream(
                    hdr.stream_id,
                    ERR_PROTOCOL_ERROR,
                    HttpError::MalformedResponse(
                        "HTTP/2 response body shorter than Content-Length".into(),
                    ),
                );
                return Ok(());
            }
        }
        let pad = hdr.len.saturating_sub(data.len() as u32);
        if pad > 0 && !end_stream {
            st.recv_window += i64::from(pad);
            write_window_update(&mut self.out_buf, hdr.stream_id, pad);
        }
        let shared = Arc::clone(&st.shared);
        {
            let mut inbox = shared.inbox.lock().unwrap_or_else(|e| e.into_inner());
            inbox.data.extend(data);
            if end_stream {
                inbox.eof = true;
            }
            shared.cv.notify_all();
        }
        if end_stream {
            self.finish_remote_stream(hdr.stream_id);
        }
        Ok(())
    }
}
