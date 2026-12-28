//! Background I/O driver loop, command draining, socket polling, and stream lifecycle for HTTP/2.

use std::collections::{HashMap, VecDeque};
use std::io;
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

use crate::error::HttpError;
use crate::pool::TransportStream;

use super::frame::{
    CLIENT_CONN_WINDOW, CLIENT_MAX_FRAME_SIZE, CLIENT_PREFACE, CLIENT_STREAM_WINDOW,
    DEFAULT_INITIAL_WINDOW, DEFAULT_MAX_FRAME_SIZE, ERR_CANCEL, ERR_FLOW_CONTROL_ERROR,
    ERR_FRAME_SIZE_ERROR, ERR_NO_ERROR, FRAME_HEADER_LEN, FrameHeader, MAX_WINDOW_SIZE,
    SETTINGS_ENABLE_PUSH, SETTINGS_INITIAL_WINDOW_SIZE, SETTINGS_MAX_FRAME_SIZE, write_data_frame,
    write_goaway, write_headers_frames, write_rst_stream, write_settings, write_window_update,
};
use super::hpack::{DEFAULT_HEADER_TABLE_SIZE, HpackDecoder};
use super::stream::StreamShared;
use super::wake::WakeReader;
use super::{Cmd, ConnShared};

const MAX_READ_PER_TICK: usize = 64 * 1024;
const MAX_IN_BUF_BYTES: usize = 256 * 1024;
const MAX_OUT_BUF_BYTES: usize = 1024 * 1024;

pub(super) fn run_driver(
    transport: TransportStream,
    wake_reader: WakeReader,
    shared: Arc<ConnShared>,
    idle_ttl: Duration,
) {
    Driver::new(transport, wake_reader, shared, idle_ttl).run();
}

pub(super) struct ActiveStream {
    pub(super) shared: Arc<StreamShared>,
    pub(super) head_received: bool,
    pub(super) local_closed: bool,
    pub(super) is_head: bool,
    pub(super) expected_content_length: Option<u64>,
    pub(super) received_data_bytes: u64,
    pub(super) pending_data: VecDeque<(Vec<u8>, bool)>,
    pub(super) wire_send_window: i64,
    pub(super) recv_window: i64,
}

pub(super) struct PendingHeaders {
    pub(super) stream_id: u32,
    pub(super) end_stream: bool,
    pub(super) block: Vec<u8>,
    pub(super) continuation_count: usize,
}

pub(super) struct Driver {
    pub(super) transport: TransportStream,
    pub(super) wake_reader: WakeReader,
    pub(super) shared: Arc<ConnShared>,
    pub(super) idle_ttl: Duration,
    pub(super) hpack: HpackDecoder,
    pub(super) streams: HashMap<u32, ActiveStream>,
    pub(super) pending_headers: Option<PendingHeaders>,
    pub(super) out_buf: Vec<u8>,
    pub(super) out_pos: usize,
    pub(super) in_buf: Vec<u8>,
    pub(super) in_pos: usize,
    pub(super) conn_send_window: i64,
    pub(super) conn_recv_window: i64,
    pub(super) conn_unacked_recv: u32,
    pub(super) peer_initial_window: u32,
    pub(super) peer_max_frame_size: u32,
    pub(super) max_opened_stream_id: u32,
    pub(super) saw_server_settings: bool,
    pub(super) idle_since: Option<Instant>,
    pub(super) shutting_down: bool,
}

impl Driver {
    fn new(
        transport: TransportStream,
        wake_reader: WakeReader,
        shared: Arc<ConnShared>,
        idle_ttl: Duration,
    ) -> Self {
        let mut out_buf = Vec::with_capacity(256);
        out_buf.extend_from_slice(CLIENT_PREFACE);
        write_settings(
            &mut out_buf,
            &[
                (SETTINGS_ENABLE_PUSH, 0),
                (SETTINGS_INITIAL_WINDOW_SIZE, CLIENT_STREAM_WINDOW),
                (SETTINGS_MAX_FRAME_SIZE, CLIENT_MAX_FRAME_SIZE),
            ],
        );
        write_window_update(
            &mut out_buf,
            0,
            CLIENT_CONN_WINDOW.saturating_sub(DEFAULT_INITIAL_WINDOW),
        );
        Self {
            transport,
            wake_reader,
            shared,
            idle_ttl,
            hpack: HpackDecoder::new(DEFAULT_HEADER_TABLE_SIZE),
            streams: HashMap::new(),
            pending_headers: None,
            out_buf,
            out_pos: 0,
            in_buf: Vec::with_capacity(16 * 1024),
            in_pos: 0,
            conn_send_window: i64::from(DEFAULT_INITIAL_WINDOW),
            conn_recv_window: i64::from(CLIENT_CONN_WINDOW),
            conn_unacked_recv: 0,
            peer_initial_window: DEFAULT_INITIAL_WINDOW,
            peer_max_frame_size: DEFAULT_MAX_FRAME_SIZE,
            max_opened_stream_id: 0,
            saw_server_settings: false,
            idle_since: Some(Instant::now()),
            shutting_down: false,
        }
    }

    fn run(mut self) {
        let err = match self.event_loop() {
            Ok(()) => HttpError::Io("HTTP/2 connection closed".into()),
            Err(e) => e,
        };
        // Publish closed state before locking the command queue so any concurrent `open_stream`
        // either enqueued before us (drained and failed below) or sees `alive == false`.
        self.shared.alive.store(false, Ordering::Release);
        self.shared.draining.store(true, Ordering::Release);
        let queued: Vec<Cmd> = {
            let mut q = self.shared.queue.lock().unwrap_or_else(|e| e.into_inner());
            q.terminal_error.get_or_insert_with(|| err.clone());
            q.cmds.drain(..).collect()
        };
        self.fail_queued_opens(queued, &err, true);
        self.shared.waker.close();
        self.fail_all_streams(&err);
    }

    fn event_loop(&mut self) -> Result<(), HttpError> {
        loop {
            self.wake_reader.drain();
            self.drain_commands()?;
            self.flush_pending_data();
            self.check_out_buf_limit()?;
            self.flush_writes()?;
            if self.shutting_down
                && self.out_pos >= self.out_buf.len()
                && !self.transport.wants_write()
            {
                return Ok(());
            }
            let (eof, more_readable, read_err) = self.read_socket();
            self.process_frames()?;
            self.flush_pending_data();
            self.check_out_buf_limit()?;
            if eof {
                let _ = self.flush_writes();
                return Ok(());
            }
            if let Some(err) = read_err {
                return Err(err);
            }
            self.flush_writes()?;

            if self.streams.is_empty() {
                let expired =
                    self.idle_since.get_or_insert_with(Instant::now).elapsed() >= self.idle_ttl;
                if self.shutting_down || self.shared.draining.load(Ordering::Acquire) || expired {
                    let can_exit = {
                        let q = self.shared.queue.lock().unwrap_or_else(|e| e.into_inner());
                        if q.cmds.is_empty() {
                            self.shared.draining.store(true, Ordering::Release);
                            true
                        } else {
                            false
                        }
                    };
                    if !can_exit {
                        continue;
                    }
                    if !self.shutting_down {
                        write_goaway(&mut self.out_buf, 0, ERR_NO_ERROR);
                        self.shutting_down = true;
                        let _ = self.flush_writes();
                    }
                    return Ok(());
                }
            } else {
                self.idle_since = None;
            }

            if more_readable {
                continue;
            }
            let want_write = self.out_pos < self.out_buf.len() || self.transport.wants_write();
            let timeout_ms = if self.streams.is_empty() {
                let elapsed = self.idle_since.map_or(Duration::ZERO, |i| i.elapsed());
                self.idle_ttl
                    .saturating_sub(elapsed)
                    .min(Duration::from_millis(250))
                    .as_millis() as i32
            } else {
                250
            };
            self.wake_reader
                .poll_socket(self.transport.tcp_ref(), want_write, timeout_ms.max(1));
        }
    }

    fn check_out_buf_limit(&mut self) -> Result<(), HttpError> {
        if self.out_buf.len().saturating_sub(self.out_pos) > MAX_OUT_BUF_BYTES {
            return Err(HttpError::Io(
                "HTTP/2 outbound buffer limit exceeded (control-frame flood protection)".into(),
            ));
        }
        Ok(())
    }

    fn drain_commands(&mut self) -> Result<(), HttpError> {
        let mut q = self.shared.queue.lock().unwrap_or_else(|e| e.into_inner());
        let drained: Vec<Cmd> = q.cmds.drain(..).collect();
        drop(q);
        let mut iter = drained.into_iter();
        while let Some(cmd) = iter.next() {
            match cmd {
                Cmd::OpenStream {
                    stream_id,
                    header_block,
                    end_stream,
                    is_head,
                    init_win,
                    shared,
                } => {
                    if self.shutting_down || self.shared.draining.load(Ordering::Acquire) {
                        self.shared.active_streams.fetch_sub(1, Ordering::AcqRel);
                        let mut inbox = shared.inbox.lock().unwrap_or_else(|e| e.into_inner());
                        inbox.retryable_unprocessed = true;
                        inbox.send_closed = true;
                        inbox.pending_upload_bytes = 0;
                        inbox.error = Some(HttpError::Io("HTTP/2 connection is draining".into()));
                        shared.cv.notify_all();
                        continue;
                    }
                    let wire_send_window = i64::from(self.peer_initial_window);
                    let delta = wire_send_window - init_win;
                    if delta != 0 || wire_send_window > MAX_WINDOW_SIZE {
                        let mut inbox = shared.inbox.lock().unwrap_or_else(|e| e.into_inner());
                        inbox.send_window += delta;
                        let overflow = wire_send_window > MAX_WINDOW_SIZE
                            || inbox.send_window > MAX_WINDOW_SIZE;
                        shared.cv.notify_all();
                        drop(inbox);
                        if overflow {
                            let err = self.send_goaway_err(
                                ERR_FLOW_CONTROL_ERROR,
                                "SETTINGS_INITIAL_WINDOW_SIZE overflowed new stream window",
                            );
                            self.shared.active_streams.fetch_sub(1, Ordering::AcqRel);
                            let mut inbox =
                                shared.inbox.lock().unwrap_or_else(|e| e.into_inner());
                            inbox.retryable_unprocessed = false;
                            inbox.send_closed = true;
                            inbox.pending_upload_bytes = 0;
                            inbox.error.get_or_insert_with(|| err.clone());
                            shared.cv.notify_all();
                            drop(inbox);
                            self.fail_queued_opens(iter, &err, true);
                            return Err(err);
                        }
                    }
                    write_headers_frames(
                        &mut self.out_buf,
                        stream_id,
                        &header_block,
                        end_stream,
                        self.peer_max_frame_size as usize,
                    );
                    self.max_opened_stream_id = self.max_opened_stream_id.max(stream_id);
                    self.streams.insert(
                        stream_id,
                        ActiveStream {
                            shared,
                            head_received: false,
                            local_closed: end_stream,
                            is_head,
                            expected_content_length: None,
                            received_data_bytes: 0,
                            pending_data: VecDeque::new(),
                            wire_send_window,
                            recv_window: i64::from(CLIENT_STREAM_WINDOW),
                        },
                    );
                }
                Cmd::SendData {
                    stream_id,
                    data,
                    end_stream,
                } => {
                    if let Some(st) = self.streams.get_mut(&stream_id)
                        && !st.local_closed
                    {
                        st.pending_data.push_back((data, end_stream));
                    }
                }
                Cmd::UpdateStreamWindow {
                    stream_id,
                    increment,
                } => {
                    if let Some(st) = self.streams.get_mut(&stream_id) {
                        st.recv_window += i64::from(increment);
                        write_window_update(&mut self.out_buf, stream_id, increment);
                    }
                }
                Cmd::CancelStream { stream_id } => {
                    if let Some(st) = self.streams.remove(&stream_id) {
                        self.shared.active_streams.fetch_sub(1, Ordering::AcqRel);
                        write_rst_stream(&mut self.out_buf, stream_id, ERR_CANCEL);
                        let mut inbox = st.shared.inbox.lock().unwrap_or_else(|e| e.into_inner());
                        inbox.send_closed = true;
                        inbox.pending_upload_bytes = 0;
                        inbox.error.get_or_insert(HttpError::Cancelled);
                        st.shared.cv.notify_all();
                    }
                }
                Cmd::Shutdown => {
                    if !self.shutting_down {
                        self.shared.draining.store(true, Ordering::Release);
                        write_goaway(&mut self.out_buf, 0, ERR_NO_ERROR);
                        self.shutting_down = true;
                    }
                }
            }
        }
        Ok(())
    }

    fn flush_pending_data(&mut self) {
        let max_frame = self.peer_max_frame_size as usize;
        let ids: Vec<u32> = self.streams.keys().copied().collect();
        for sid in ids {
            if self.out_buf.len().saturating_sub(self.out_pos) >= MAX_OUT_BUF_BYTES / 2 {
                break;
            }
            let Some(st) = self.streams.get_mut(&sid) else {
                continue;
            };
            let mut released = 0usize;
            while let Some((mut chunk, end_stream)) = st.pending_data.pop_front() {
                if chunk.is_empty() {
                    if end_stream {
                        write_data_frame(&mut self.out_buf, sid, &[], true);
                        st.local_closed = true;
                    }
                    continue;
                }
                if self.conn_send_window <= 0
                    || st.wire_send_window <= 0
                    || self.out_buf.len().saturating_sub(self.out_pos) >= MAX_OUT_BUF_BYTES / 2
                {
                    st.pending_data.push_front((chunk, end_stream));
                    break;
                }
                let avail_conn = usize::try_from(self.conn_send_window).unwrap_or(usize::MAX);
                let avail_stream = usize::try_from(st.wire_send_window).unwrap_or(usize::MAX);
                let n = avail_conn.min(avail_stream).min(max_frame).min(chunk.len());
                let is_end = n == chunk.len() && end_stream;
                write_data_frame(&mut self.out_buf, sid, &chunk[..n], is_end);
                self.conn_send_window -= n as i64;
                st.wire_send_window -= n as i64;
                released = released.saturating_add(n);
                if is_end {
                    st.local_closed = true;
                }
                if n < chunk.len() {
                    let rest = chunk.split_off(n);
                    st.pending_data.push_front((rest, end_stream));
                }
            }
            if released > 0 {
                let mut inbox = st.shared.inbox.lock().unwrap_or_else(|e| e.into_inner());
                inbox.pending_upload_bytes = inbox.pending_upload_bytes.saturating_sub(released);
                st.shared.cv.notify_all();
            }
        }
    }

    pub(super) fn flush_writes(&mut self) -> Result<(), HttpError> {
        while self.out_pos < self.out_buf.len() {
            match self
                .transport
                .write_nonblocking(&self.out_buf[self.out_pos..])
            {
                Ok(0) => {
                    return Err(HttpError::Io(
                        "HTTP/2 connection closed while writing".into(),
                    ));
                }
                Ok(n) => self.out_pos += n,
                Err(e) if is_would_block(&e) => break,
                Err(e) => return Err(HttpError::Io(format!("HTTP/2 write failed: {e}"))),
            }
        }
        if self.out_pos >= self.out_buf.len() {
            self.out_buf.clear();
            self.out_pos = 0;
        }
        if self.transport.wants_write() {
            match self.transport.flush_nonblocking() {
                Ok(()) => {}
                Err(e) if is_would_block(&e) => {}
                Err(e) => return Err(HttpError::Io(format!("HTTP/2 flush failed: {e}"))),
            }
        }
        Ok(())
    }

    fn read_socket(&mut self) -> (bool, bool, Option<HttpError>) {
        let mut tmp = [0u8; 16 * 1024];
        let mut total_read = 0usize;
        while total_read < MAX_READ_PER_TICK
            && self.in_buf.len().saturating_sub(self.in_pos) < MAX_IN_BUF_BYTES
        {
            let cap = (MAX_READ_PER_TICK - total_read)
                .min(MAX_IN_BUF_BYTES - self.in_buf.len().saturating_sub(self.in_pos))
                .min(tmp.len());
            match self.transport.read_nonblocking(&mut tmp[..cap]) {
                Ok(0) => return (true, false, None),
                Ok(n) => {
                    self.in_buf.extend_from_slice(&tmp[..n]);
                    total_read += n;
                }
                Err(e) if is_would_block(&e) => return (false, false, None),
                Err(e) => {
                    return (
                        false,
                        false,
                        Some(HttpError::Io(format!("HTTP/2 read failed: {e}"))),
                    );
                }
            }
        }
        (false, true, None)
    }

    fn process_frames(&mut self) -> Result<(), HttpError> {
        loop {
            let avail = self.in_buf.len().saturating_sub(self.in_pos);
            if avail < FRAME_HEADER_LEN {
                break;
            }
            let Ok(hdr_bytes): Result<[u8; FRAME_HEADER_LEN], _> =
                self.in_buf[self.in_pos..self.in_pos + FRAME_HEADER_LEN].try_into()
            else {
                break;
            };
            let hdr = FrameHeader::decode(&hdr_bytes);
            if hdr.len > CLIENT_MAX_FRAME_SIZE {
                self.goaway_err(ERR_FRAME_SIZE_ERROR, "HTTP/2 peer exceeded max frame size")?;
            }
            let total = FRAME_HEADER_LEN + hdr.len as usize;
            if avail < total {
                break;
            }
            let payload = self.in_buf[self.in_pos + FRAME_HEADER_LEN..self.in_pos + total].to_vec();
            self.in_pos += total;
            self.dispatch_frame(hdr, &payload)?;
        }
        if self.in_pos >= self.in_buf.len() {
            self.in_buf.clear();
            self.in_pos = 0;
        } else if self.in_pos > 32 * 1024 {
            self.in_buf.drain(..self.in_pos);
            self.in_pos = 0;
        }
        Ok(())
    }

    pub(super) fn finish_remote_stream(&mut self, stream_id: u32) {
        if let Some(st) = self.streams.remove(&stream_id) {
            self.shared.active_streams.fetch_sub(1, Ordering::AcqRel);
            if !st.local_closed {
                write_rst_stream(&mut self.out_buf, stream_id, ERR_NO_ERROR);
                let mut inbox = st.shared.inbox.lock().unwrap_or_else(|e| e.into_inner());
                inbox.send_closed = true;
                inbox.early_response_closed = true;
                inbox.pending_upload_bytes = 0;
                st.shared.cv.notify_all();
            }
        }
    }

    pub(super) fn reset_stream(&mut self, stream_id: u32, code: u32, err: HttpError) {
        write_rst_stream(&mut self.out_buf, stream_id, code);
        if let Some(st) = self.streams.remove(&stream_id) {
            self.shared.active_streams.fetch_sub(1, Ordering::AcqRel);
            let mut inbox = st.shared.inbox.lock().unwrap_or_else(|e| e.into_inner());
            inbox.send_closed = true;
            inbox.pending_upload_bytes = 0;
            inbox.error.get_or_insert(err);
            st.shared.cv.notify_all();
        }
    }

    fn send_goaway_err(&mut self, code: u32, msg: &str) -> HttpError {
        write_goaway(&mut self.out_buf, 0, code);
        let _ = self.flush_writes();
        HttpError::MalformedResponse(msg.to_owned())
    }

    pub(super) fn goaway_err(&mut self, code: u32, msg: &str) -> Result<(), HttpError> {
        Err(self.send_goaway_err(code, msg))
    }

    fn fail_queued_opens(
        &self,
        cmds: impl IntoIterator<Item = Cmd>,
        err: &HttpError,
        retryable: bool,
    ) {
        for cmd in cmds {
            if let Cmd::OpenStream { shared, .. } = cmd {
                self.shared.active_streams.fetch_sub(1, Ordering::AcqRel);
                let mut inbox = shared.inbox.lock().unwrap_or_else(|e| e.into_inner());
                if retryable {
                    inbox.retryable_unprocessed = true;
                }
                inbox.send_closed = true;
                inbox.pending_upload_bytes = 0;
                inbox.error.get_or_insert_with(|| err.clone());
                shared.cv.notify_all();
            }
        }
    }

    fn fail_all_streams(&mut self, err: &HttpError) {
        for (_, st) in self.streams.drain() {
            self.shared.active_streams.fetch_sub(1, Ordering::AcqRel);
            let mut inbox = st.shared.inbox.lock().unwrap_or_else(|e| e.into_inner());
            inbox.send_closed = true;
            inbox.pending_upload_bytes = 0;
            inbox.error.get_or_insert_with(|| err.clone());
            st.shared.cv.notify_all();
        }
    }
}

fn is_would_block(err: &io::Error) -> bool {
    matches!(
        err.kind(),
        io::ErrorKind::WouldBlock | io::ErrorKind::Interrupted
    )
}
