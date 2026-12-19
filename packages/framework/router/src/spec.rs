//! Declarative Hybrid FFI specification for `nativeview-router`.
//!
//! Pattern-based history stack, modal overlay stack, declarative guard rules with cycle
//! protection, RFC 3986 deep-link extraction, binary navigation packet codec, and retained
//! push navigation events shared across Rust, C++20, Swift 6, Kotlin, Dart, and TypeScript.

#![allow(missing_docs)]

#[nativeview_hybrid_macros::nativeview_hybrid_spec(namespace = "router")]
pub mod ffi {
    /// Owned handle to a live navigation router instance.
    #[nv_hybrid_handle(close = "destroy_router")]
    pub struct RouterHandle;

    /// Wire-compatible navigation transition action kind.
    #[nv_hybrid_enum]
    pub enum NavigationAction {
        /// Passive state snapshot broadcast without mutating history.
        Snapshot = 0,
        /// Pushed a new route onto the history stack.
        Push = 1,
        /// Replaced the current route entry in place.
        Replace = 2,
        /// Popped or stepped backward in history.
        Pop = 3,
        /// Popped all entries back to the root entry.
        PopToRoot = 4,
        /// Switched the active tab.
        SwitchTab = 5,
        /// Applied an inbound deep-link route.
        DeepLink = 6,
        /// Opened a modal overlay route.
        OpenModal = 7,
        /// Dismissed the top-most modal overlay.
        DismissModal = 8,
    }

    /// Source origin class matched during deep-link extraction.
    #[nv_hybrid_enum]
    pub enum DeepLinkOriginKind {
        /// Custom application URL scheme (for example `myapp://...`).
        CustomScheme = 0,
        /// Universal or App Link over HTTPS (or HTTP when explicitly allowed).
        UniversalLink = 1,
        /// Bare leading-slash web path (for example `"/issues/42"`).
        WebPath = 2,
    }

    /// Decision produced by a declarative navigation guard rule.
    #[nv_hybrid_enum]
    pub enum GuardRuleAction {
        /// Permit navigation to the target route.
        Allow = 0,
        /// Reject navigation without mutating router state.
        Block = 1,
        /// Redirect navigation to another URI (re-evaluated with cycle protection).
        Redirect = 2,
    }

    /// Route pattern definition registered when creating a router instance.
    #[nv_hybrid_struct]
    pub struct RoutePattern {
        /// Logical route name returned in snapshots (for example `"issue"` or `"docs"`).
        pub name: String,
        /// Path pattern supporting static segments, `:param` captures, and trailing `*wildcard`.
        pub pattern: String,
        /// Human-readable route title.
        pub title: String,
    }

    /// Single key-value parameter pair extracted from path segments or query strings.
    #[nv_hybrid_struct]
    pub struct RouteParam {
        /// Parameter name.
        pub key: String,
        /// Decoded parameter value.
        pub value: String,
    }

    /// Declarative navigation guard rule evaluated synchronously before mutating history.
    #[nv_hybrid_struct]
    pub struct GuardRule {
        /// Route pattern name to match, or empty string to match any pattern.
        pub match_pattern: String,
        /// Normalized path prefix to match (for example `"/admin"`), or empty string to match any path.
        pub match_path_prefix: String,
        /// Action taken when this rule matches.
        pub action: GuardRuleAction,
        /// Redirect destination URI used when `action` is `Redirect`.
        pub redirect_uri: String,
    }

    /// Result of evaluating route matching and declarative guard rules without mutating state.
    #[nv_hybrid_struct]
    pub struct NavigationCheckResult {
        /// Final guard decision (`Allow`, `Block`, or `Redirect`).
        pub decision: GuardRuleAction,
        /// Final resolved URI after following any declarative redirects.
        pub resolved_uri: String,
        /// Matched route pattern name for `resolved_uri` (empty if blocked).
        pub pattern_name: String,
        /// Number of declarative redirect hops followed.
        pub redirect_hops: u32,
    }

    /// Snapshot of the router's active route, extracted parameters, history flags, and modal state.
    #[nv_hybrid_struct]
    pub struct RouteSnapshot {
        /// Canonical active URI (path plus optional query and fragment).
        pub uri: String,
        /// Matched route pattern name (empty when no pattern matched).
        pub pattern_name: String,
        /// Matched route title (empty when no pattern matched).
        pub title: String,
        /// Dynamic path parameters captured from `:param` and `*wildcard` segments.
        pub params: Vec<RouteParam>,
        /// Decoded query string key-value parameters.
        pub query: Vec<RouteParam>,
        /// Optional URI fragment after `#`.
        pub fragment: Option<String>,
        /// True when backward history navigation is available.
        pub can_go_back: bool,
        /// True when forward history navigation is available.
        pub can_go_forward: bool,
        /// Active history stack depth from root through the current entry.
        pub depth: u32,
        /// URI of the top-most active modal overlay, when a modal is open.
        pub active_modal_uri: Option<String>,
    }

    /// Configuration for validating and extracting inbound deep-link URIs.
    #[nv_hybrid_struct]
    pub struct DeepLinkConfig {
        /// Allowed custom URL schemes (for example `["myapp"]`).
        pub schemes: Vec<String>,
        /// Optional authority hosts stripped from custom scheme URIs (for example `["app"]`).
        pub scheme_hosts: Vec<String>,
        /// Allowed universal-link hostnames (for example `["app.example.com"]`).
        pub universal_hosts: Vec<String>,
        /// Whether insecure `http://` universal links are accepted.
        pub allow_http: bool,
        /// Whether bare leading-slash web paths are accepted.
        pub allow_web_paths: bool,
        /// Optional leading path prefix stripped at segment boundaries (for example `"/app"`).
        pub base_prefix: Option<String>,
        /// When true and `base_prefix` is set, reject URIs missing that prefix.
        pub require_base_prefix: bool,
    }

    /// Normalized application path, query parameters, and origin extracted from a deep-link URI.
    #[nv_hybrid_struct]
    pub struct ExtractedDeepLink {
        /// Normalized application path after prefix stripping.
        pub path: String,
        /// Decoded query parameters.
        pub query: Vec<RouteParam>,
        /// Optional decoded fragment after `#`.
        pub fragment: Option<String>,
        /// Source origin class that matched the URI.
        pub origin: DeepLinkOriginKind,
        /// Matched URI scheme for custom-scheme and universal-link origins.
        pub scheme: Option<String>,
        /// Matched lowercase hostname for universal-link origins.
        pub host: Option<String>,
    }

    /// Compact binary navigation packet for cross-surface navigation synchronization.
    #[nv_hybrid_struct]
    pub struct NavPacket {
        /// Navigation action kind.
        pub action: NavigationAction,
        /// Whether backward navigation is available.
        pub can_go_back: bool,
        /// Whether forward navigation is available.
        pub can_go_forward: bool,
        /// Whether the route is presented inside a modal overlay.
        pub is_modal: bool,
        /// Active history stack depth.
        pub stack_depth: u32,
        /// Zero-based active tab index.
        pub active_tab_index: u32,
        /// Canonical relative URI string.
        pub uri: String,
        /// Active tab identifier string (empty for non-tabbed routers).
        pub tab_id: String,
    }

    /// Stateful navigation, declarative guard, deep-link, and binary packet routing engine.
    #[nv_hybrid_module(name = "Router", binding = "direct", impl = "rust")]
    pub trait RouterSpec {
        /// Creates a new router with registered route patterns and an initial root URI.
        fn create_router(
            &self,
            patterns: Vec<RoutePattern>,
            initial_uri: String,
        ) -> Result<RouterHandle, NvModStatus>;

        /// Closes and frees a router instance created by `create_router`.
        fn destroy_router(&self, router: RouterHandle) -> Result<(), NvModStatus>;

        /// Returns the count of currently open router handles.
        fn live_router_count(&self) -> u32;

        /// Returns a snapshot of the router's current route, parameters, and stack flags.
        fn current(&self, router: RouterHandle) -> Result<RouteSnapshot, NvModStatus>;

        /// Returns whether backward navigation is currently available.
        fn can_go_back(&self, router: RouterHandle) -> Result<bool, NvModStatus>;

        /// Returns whether forward navigation is currently available.
        fn can_go_forward(&self, router: RouterHandle) -> Result<bool, NvModStatus>;

        /// Returns the active history stack depth from root through the current entry.
        fn stack_depth(&self, router: RouterHandle) -> Result<u32, NvModStatus>;

        /// Replaces the router's declarative guard rules (evaluated in order with cycle protection).
        fn set_guard_rules(
            &self,
            router: RouterHandle,
            rules: Vec<GuardRule>,
        ) -> Result<(), NvModStatus>;

        /// Evaluates route matching and declarative guard rules for `uri` without mutating state.
        fn check_navigation(
            &self,
            router: RouterHandle,
            uri: String,
        ) -> Result<NavigationCheckResult, NvModStatus>;

        /// Pushes `uri` onto the history stack after running declarative guards.
        fn push(&self, router: RouterHandle, uri: String) -> Result<RouteSnapshot, NvModStatus>;

        /// Replaces the current history entry with `uri` after running declarative guards.
        fn replace(&self, router: RouterHandle, uri: String) -> Result<RouteSnapshot, NvModStatus>;

        /// Pops the current history entry and steps back one entry.
        fn pop(&self, router: RouterHandle) -> Result<RouteSnapshot, NvModStatus>;

        /// Pops all history entries back to the root entry.
        fn pop_to_root(&self, router: RouterHandle) -> Result<RouteSnapshot, NvModStatus>;

        /// Moves the history cursor by `delta` (negative for back, positive for forward).
        fn go(&self, router: RouterHandle, delta: i32) -> Result<RouteSnapshot, NvModStatus>;

        /// Opens `uri` in the isolated modal overlay stack after running declarative guards.
        fn open_modal(
            &self,
            router: RouterHandle,
            uri: String,
        ) -> Result<RouteSnapshot, NvModStatus>;

        /// Dismisses the top-most modal overlay and returns the updated route snapshot.
        fn dismiss_modal(&self, router: RouterHandle) -> Result<RouteSnapshot, NvModStatus>;

        /// Validates and extracts `raw_uri` using `config` and navigates to the resolved path.
        fn apply_deep_link(
            &self,
            router: RouterHandle,
            config: DeepLinkConfig,
            raw_uri: String,
        ) -> Result<RouteSnapshot, NvModStatus>;

        /// Validates and extracts normalized path, query parameters, and origin from `raw_uri`.
        fn extract_deep_link(
            &self,
            config: DeepLinkConfig,
            raw_uri: String,
        ) -> Result<ExtractedDeepLink, NvModStatus>;

        /// Encodes a navigation packet into the compact binary wire format.
        fn encode_nav_packet(&self, packet: NavPacket) -> Result<Vec<u8>, NvModStatus>;

        /// Decodes a compact binary navigation packet with strict framing and UTF-8 validation.
        fn decode_nav_packet(&self, bytes: Vec<u8>) -> Result<NavPacket, NvModStatus>;

        /// Retained push event emitted whenever a router commits a navigation transition.
        #[event(retained)]
        fn route_changed(&self, router_id: u64, action: NavigationAction, snapshot: RouteSnapshot);
    }
}

pub use ffi::*;
