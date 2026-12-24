/// Outbound HTTP client service with isolated sessions, credit-gated streaming,
/// resumable file transfers, RFC 9111 caching, RFC 6265 cookies, and metrics.
#[nv_hybrid_module(name = "Http", binding = "direct", impl = "rust")]
pub trait HttpSpec {
    /// Sends a buffered HTTP request asynchronously off the UI thread with SSRF protection,
    /// connection pooling, per-hop redirect validation, bounded streaming decompression,
    /// and cooperative cancellation.
    async fn send(&self, req: HttpRequest) -> Result<HttpResponse, NvModStatus>;

    /// Queries the networking capabilities supported by the active host engine.
    fn capabilities(&self) -> Result<HttpCapabilities, NvModStatus>;

    /// Creates an isolated HTTP session with explicit TLS, proxy, cache, cookie, and SSRF policy,
    /// returning a non-zero session identifier.
    fn create_session(&self, config: HttpSessionConfig) -> Result<u64, NvModStatus>;

    /// Closes a previously created session, cancelling its active streams and releasing pooled sockets.
    fn close_session(&self, session_id: u64) -> Result<(), NvModStatus>;

    /// Sends a buffered HTTP request asynchronously bound to `session_id` (`0` selects the default session).
    async fn send_with_session(
        &self,
        session_id: u64,
        req: HttpRequest,
    ) -> Result<HttpResponse, NvModStatus>;

    /// Opens a credit-gated streaming HTTP request/response on `session_id`, returning a non-zero `stream_id`.
    ///
    /// Response headers arrive via `response_head`, payload chunks via `stream_chunk` bounded by
    /// remaining read credits, and completion via `stream_closed`.
    fn open_stream(
        &self,
        session_id: u64,
        req: HttpRequest,
        initial_read_credits: u32,
    ) -> Result<u64, NvModStatus>;

    /// Refills the response read credit window for `stream_id` by `additional_bytes`. Does nothing
    /// once the stream has ended.
    fn grant_read_credits(&self, stream_id: u64, additional_bytes: u32) -> Result<(), NvModStatus>;

    /// Pushes an outgoing request body chunk to an open streaming upload request.
    async fn write_stream_chunk(
        &self,
        stream_id: u64,
        data: Vec<u8>,
        eof: bool,
    ) -> Result<(), NvModStatus>;

    /// Cancels an active stream immediately and releases its underlying network resources.
    fn cancel_stream(&self, stream_id: u64) -> Result<(), NvModStatus>;

    /// Dispatches a lifecycle-safe fire-and-forget beacon request bounded by `MAX_BEACON_BYTES`,
    /// returning true if accepted for delivery.
    fn send_beacon(&self, session_id: u64, req: HttpRequest) -> Result<bool, NvModStatus>;

    /// Starts a foreground or background file download streaming directly to disk, returning its `transfer_id`.
    fn start_download(&self, session_id: u64, req: DownloadRequest) -> Result<String, NvModStatus>;

    /// Starts a foreground or background file or multipart upload streaming directly from disk, returning its `transfer_id`.
    fn start_upload(&self, session_id: u64, req: UploadRequest) -> Result<String, NvModStatus>;

    /// Pauses an active download and returns an opaque token to continue it with `resume_transfer`.
    /// Uploads cannot be resumed, so pausing one fails with `Unsupported` and leaves it running.
    async fn pause_transfer(&self, transfer_id: String) -> Result<Option<Vec<u8>>, NvModStatus>;

    /// Resumes a previously paused transfer using its opaque resume token, returning the active `transfer_id`.
    fn resume_transfer(
        &self,
        session_id: u64,
        req: ResumeTransferRequest,
    ) -> Result<String, NvModStatus>;

    /// Cancels an active or paused transfer and removes any incomplete temporary files.
    fn cancel_transfer(&self, transfer_id: String) -> Result<(), NvModStatus>;

    /// Lists all tracked transfers belonging to `session_id`.
    fn list_transfers(&self, session_id: u64) -> Result<Vec<TransferInfo>, NvModStatus>;

    /// Acknowledges completion of an OS background transfer session after persisting app state.
    fn ack_background_session(&self, background_session_id: String) -> Result<(), NvModStatus>;

    /// Purges all HTTP cache entries stored in `session_id`.
    fn clear_cache(&self, session_id: u64) -> Result<(), NvModStatus>;

    /// Returns cookies stored in `session_id` matching `url` according to RFC 6265 rules.
    fn get_cookies(&self, session_id: u64, url: String) -> Result<Vec<HttpCookie>, NvModStatus>;

    /// Inserts or updates a cookie in `session_id` scoped to `url`.
    fn set_cookie(
        &self,
        session_id: u64,
        url: String,
        cookie: HttpCookie,
    ) -> Result<(), NvModStatus>;

    /// Removes all cookies stored in `session_id`.
    fn clear_cookies(&self, session_id: u64) -> Result<(), NvModStatus>;

    /// Delivers the caller decision for a pending `auth_challenge` event.
    fn respond_auth_challenge(
        &self,
        challenge_id: u64,
        decision: AuthChallengeDecision,
    ) -> Result<(), NvModStatus>;

    /// Emitted once response status and headers have been received for `stream_id`.
    #[event]
    fn response_head(
        &self,
        /// Non-zero stream identifier returned by `open_stream`.
        stream_id: u64,
        /// Response status, headers, final URL, and protocol.
        head: HttpResponseHead,
    );

    /// Emitted with incremental response payload bytes for `stream_id` within remaining read credits.
    #[event]
    fn stream_chunk(
        &self,
        /// Non-zero stream identifier returned by `open_stream`.
        stream_id: u64,
        /// Decoded response payload bytes for this chunk.
        chunk: Vec<u8>,
        /// True when this chunk marks end-of-stream.
        eof: bool,
    );

    /// Emitted once when `stream_id` terminates normally, fails, or is cancelled.
    #[event]
    fn stream_closed(
        &self,
        /// Non-zero stream identifier returned by `open_stream`.
        stream_id: u64,
        /// Completion status code.
        status: NvModStatus,
        /// Optional per-phase timing and transfer metrics.
        metrics: Option<HttpTransactionMetrics>,
    );

    /// Emitted periodically while a file download or upload transfers bytes, throttled by `HTTP_POLICY`.
    #[event]
    fn transfer_progress(
        &self,
        /// Throttled transfer progress snapshot.
        progress: TransferProgress,
    );

    /// Emitted whenever a tracked transfer transitions lifecycle state.
    #[event]
    fn transfer_state(
        &self,
        /// Lifecycle transition payload.
        event: TransferStateEvent,
    );

    /// Emitted when an origin or proxy requires interactive authentication or client credentials.
    #[event]
    fn auth_challenge(
        &self,
        /// Authentication challenge details.
        challenge: AuthChallenge,
    );
}
