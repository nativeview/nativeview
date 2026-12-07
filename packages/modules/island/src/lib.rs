//! Lazy interactive island boundaries for streaming SSR and partial hydration in **Native View Engine**.
//!
//! `nativeview-island` provides the data-oriented tables, Astro-style client hydration directives,
//! percent-encoded configuration codec, collision-free persistence keys, and lifecycle state
//! machine shared between server rendering (`nativeview-ssr`) and browser hydration controllers.
//!
//! Most applications use islands through the [`nativeview`](https://crates.io/crates/nativeview)
//! umbrella crate (`features = ["web"]` or `features = ["ssr"]`), or depend on `nativeview-island`
//! directly to author custom island loaders or SSR pipelines.
//!
//! ![Streaming SSR and Partial Hydration Flow](https://nativeview.org/assets/docs/fullstack-flow.svg)
//!
//! ## Two Island Models
//!
//! - [`Island`] (`nv.island`): an independently built ES/WASM module lazily loaded and mounted into
//!   a host leaf node (`mount_island(app, mountId, config)`). The host never links the island's code.
//! - [`IslandRegion`] (`nv.island.region`): an in-tree subtree of the host app (such as a live
//!   documentation demo) that stays static until its [`IslandTrigger`] fires.
//!
//! ## Quick Start
//!
//! Parse an island configuration safely, compute an unambiguous persistence key, and drive the
//! controller lifecycle state machine:
//!
//! ```rust
//! use nativeview_island::{
//!     island_storage_key, IslandAction, IslandCommand, IslandConfig, IslandState, IslandTrigger,
//! };
//!
//! // Parse client hydration directives.
//! let trigger = IslandTrigger::parse_or("viewport", IslandTrigger::Load);
//! assert_eq!(trigger, IslandTrigger::Visible);
//! assert_eq!(trigger.as_str(), "visible");
//!
//! // Parse opaque config strings without query-injection hazards.
//! let cfg = IslandConfig::parse("sync=wss%3A%2F%2Fsync.example.com%2Fws&room=lobby&reset=1");
//! assert_eq!(
//!     cfg.effective_ws_url().as_deref(),
//!     Some("wss://sync.example.com/ws?room=lobby"),
//! );
//! assert!(cfg.reset);
//!
//! // Unambiguous per-instance persistence keys.
//! assert_eq!(island_storage_key("studio", Some("demo-1")), "studio:demo-1");
//!
//! // Drive the mount controller lifecycle (Destroyed is absorbing).
//! let mut state = IslandState::Active;
//! assert_eq!(state.transition(IslandCommand::Suspend), IslandAction::SuspendLive);
//! assert_eq!(state.transition(IslandCommand::Unmount), IslandAction::Unmount);
//! assert_eq!(state.transition(IslandCommand::Resume), IslandAction::Noop);
//! ```
//!
//! ## Key Types
//!
//! - [`Island`] / [`IslandValue`] — External lazily loaded ES/WASM island table (`nv.island`).
//! - [`IslandRegion`] / [`IslandRegionValue`] — In-tree deferred-hydration region (`nv.island.region`).
//! - [`IslandTrigger`] — Activation strategy (`Load`, `Visible`, `Idle`, `Interaction`).
//! - [`IslandConfig`] — Query-encoded configuration parser and WebSocket URL builder.
//! - [`IslandState`] / [`IslandCommand`] / [`IslandAction`] — Deterministic controller lifecycle machine.
//! - [`attr`] — Canonical `data-nv-*` DOM attributes and `nv:island-hydrated` event name.

#![cfg_attr(docsrs, feature(doc_cfg))]
#![doc(html_logo_url = "https://nativeview.org/assets/docs/logo.svg")]
#![doc(html_favicon_url = "https://nativeview.org/assets/docs/favicon.svg")]
#![warn(missing_docs)]

use nativeview_store::{NvTable, Str, WordEnum};

/// The single DOM vocabulary of both island kinds, written by SSR and the browser controller
/// (`nativeview-island-web`) and read by tests, e2e and CSS. Nothing else spells these names.
pub mod attr {
    /// Island id on the island's element: the [`crate::Island`] instance or the
    /// [`crate::IslandRegion`] id.
    pub const ISLAND: &str = "data-nv-island";
    /// [`crate::IslandTrigger::as_str`] of the island.
    pub const HYDRATE: &str = "data-nv-hydrate";
    /// Set to `"true"` once the island's trigger fired.
    pub const HYDRATED: &str = "data-nv-hydrated";
    /// [`crate::Island`] mount-root lifecycle (`pending`, `loading`, `mounted`, `paused`,
    /// `resumed`, `failed`, `destroyed`).
    pub const STATE: &str = "data-nv-island-state";
    /// Bubbling `CustomEvent` dispatched on the island's element when its trigger fires
    /// (`detail: { islandId, trigger }`).
    pub const HYDRATED_EVENT: &str = "nv:island-hydrated";
}

/// When an island activates (Astro-style client directives): an [`Island`] loads and mounts its
/// module, an [`IslandRegion`] starts receiving interactions.
///
/// # Examples
///
/// ```rust
/// use nativeview_island::IslandTrigger;
///
/// assert_eq!(IslandTrigger::parse("viewport"), Some(IslandTrigger::Visible));
/// assert_eq!(IslandTrigger::Interaction.as_str(), "interaction");
/// ```
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, WordEnum)]
pub enum IslandTrigger {
    /// As soon as the host commits the node / page loads.
    #[default]
    Load = 0,
    /// When the mount root first intersects the viewport.
    Visible = 1,
    /// When the browser is idle (`requestIdleCallback`, `setTimeout` fallback).
    Idle = 2,
    /// On the first pointer, focus or key interaction inside the island.
    Interaction = 3,
}

impl IslandTrigger {
    /// Stable [`attr::HYDRATE`] value.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Load => "load",
            Self::Visible => "visible",
            Self::Idle => "idle",
            Self::Interaction => "interaction",
        }
    }

    /// Parses a trigger directive string (`load`/`eager`/`immediate`, `visible`/`viewport`,
    /// `interaction`/`interact`/`event`, `idle`).
    pub fn parse(raw: &str) -> Option<Self> {
        let s = raw.trim();
        if s.eq_ignore_ascii_case("load")
            || s.eq_ignore_ascii_case("eager")
            || s.eq_ignore_ascii_case("immediate")
        {
            Some(Self::Load)
        } else if s.eq_ignore_ascii_case("visible") || s.eq_ignore_ascii_case("viewport") {
            Some(Self::Visible)
        } else if s.eq_ignore_ascii_case("interaction")
            || s.eq_ignore_ascii_case("interact")
            || s.eq_ignore_ascii_case("event")
        {
            Some(Self::Interaction)
        } else if s.eq_ignore_ascii_case("idle") {
            Some(Self::Idle)
        } else {
            None
        }
    }

    /// Parses a trigger directive string, falling back to `default` when unrecognized.
    pub fn parse_or(raw: &str, default: Self) -> Self {
        Self::parse(raw).unwrap_or(default)
    }
}

/// Percent-encodes `raw` keeping only RFC 3986 unreserved bytes (`A-Za-z0-9-._~`).
pub fn percent_encode(raw: &str, out: &mut String) {
    const HEX: &[u8; 16] = b"0123456789ABCDEF";
    for &b in raw.as_bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'.' | b'_' | b'~') {
            out.push(b as char);
        } else {
            out.push('%');
            out.push(HEX[(b >> 4) as usize] as char);
            out.push(HEX[(b & 0x0f) as usize] as char);
        }
    }
}

/// Percent-decodes a query component (`%XX` hex escapes, invalid escapes preserved verbatim).
pub fn percent_decode(raw: &str) -> String {
    let bytes = raw.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%'
            && i + 2 < bytes.len()
            && let (Some(hi), Some(lo)) = (nativeview_abi::hex_nibble(bytes[i + 1]), nativeview_abi::hex_nibble(bytes[i + 2]))
        {
            out.push((hi << 4) | lo);
            i += 3;
            continue;
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8(out).unwrap_or_else(|e| String::from_utf8_lossy(e.as_bytes()).into_owned())
}

/// Typed configuration parsed from the `config` string handed to `mount_island(app, mountId, config)`
/// (`key=value&...`, e.g. `sync=wss%3A%2F%2Fhost%2Fws&room=demo&reset=1`). Never reads `window.location`.
///
/// # Examples
///
/// ```rust
/// use nativeview_island::IslandConfig;
///
/// let cfg = IslandConfig::parse("sync=wss%3A%2F%2Fexample.test%2Fws&room=docs&token=abc");
/// assert_eq!(cfg.room.as_deref(), Some("docs"));
/// assert_eq!(
///     cfg.effective_ws_url().as_deref(),
///     Some("wss://example.test/ws?room=docs&token=abc"),
/// );
/// ```
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct IslandConfig {
    /// Base WebSocket / WebTransport sync endpoint (`sync=` or `ws=` parameter).
    pub sync_url: Option<String>,
    /// Optional multiplayer room identifier (`room=` parameter).
    pub room: Option<String>,
    /// Optional authentication token appended to the sync URL (`token=` parameter).
    pub token: Option<String>,
    /// Whether the island should clear its persisted state on mount (`reset=1` / `reset=true`).
    pub reset: bool,
}

impl IslandConfig {
    /// Parses a percent-encoded query-style `config` string.
    pub fn parse(raw: &str) -> Self {
        let mut out = Self::default();
        for pair in raw.trim_start_matches('?').split('&') {
            let Some((k, v)) = pair.split_once('=') else {
                if pair.trim() == "reset" {
                    out.reset = true;
                }
                continue;
            };
            let decoded = percent_decode(v.trim());
            let v = decoded.trim();
            if v.is_empty() {
                continue;
            }
            match k.trim() {
                "sync" | "ws" => out.sync_url = Some(v.to_string()),
                "room" => out.room = Some(v.to_string()),
                "token" => out.token = Some(v.to_string()),
                "reset" => out.reset = v == "1" || v.eq_ignore_ascii_case("true"),
                _ => {}
            }
        }
        out
    }

    /// Builds the effective WebSocket sync URL, percent-encoding `room` and `token` so neither
    /// can inject extra query parameters or fragments.
    pub fn effective_ws_url(&self) -> Option<String> {
        let base = self.sync_url.as_deref()?;
        let mut url = base.to_string();
        let mut sep = if url.contains('?') { '&' } else { '?' };
        if let Some(ref room) = self.room {
            url.push(sep);
            url.push_str("room=");
            percent_encode(room, &mut url);
            sep = '&';
        }
        if let Some(ref token) = self.token {
            url.push(sep);
            url.push_str("token=");
            percent_encode(token, &mut url);
        }
        Some(url)
    }
}

/// Unambiguous per-instance persistence storage key (`slug` for standalone; percent-encoded
/// `slug:instance` for islands so colons in either component can never collide).
///
/// # Examples
///
/// ```rust
/// use nativeview_island::island_storage_key;
///
/// assert_eq!(island_storage_key("notes", None), "notes");
/// assert_eq!(island_storage_key("notes", Some("card-1")), "notes:card-1");
/// assert_ne!(
///     island_storage_key("a:b", Some("c")),
///     island_storage_key("a", Some("b:c")),
/// );
/// ```
pub fn island_storage_key(slug: &str, instance: Option<&str>) -> String {
    let Some(inst) = instance else {
        return slug.to_string();
    };
    let mut out = String::with_capacity(slug.len() + inst.len() + 4);
    percent_encode(slug, &mut out);
    out.push(':');
    percent_encode(inst, &mut out);
    out
}

/// Explicit lifecycle state machine of a mounted island controller.
/// Once transitioned to [`IslandState::Destroyed`], `suspend`, `resume`, and `reset` are permanent
/// no-ops so an unmounted island can never be resurrected.
///
/// # Examples
///
/// ```rust
/// use nativeview_island::{IslandAction, IslandCommand, IslandState};
///
/// let mut state = IslandState::Active;
/// assert_eq!(state.transition(IslandCommand::Suspend), IslandAction::SuspendLive);
/// assert_eq!(state.transition(IslandCommand::Reset), IslandAction::ClearAndUnmount);
/// assert_eq!(state.transition(IslandCommand::Resume), IslandAction::RemountFresh);
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IslandState {
    /// Mounted and actively rendering, running timers, and syncing.
    Active,
    /// Paused while off-screen or inactive; optionally tracks a deferred reset on next resume.
    Suspended {
        /// When `true`, resuming remounts the island from a clean slate.
        pending_reset: bool,
    },
    /// Permanently unmounted terminal state; all subsequent commands are no-ops.
    Destroyed,
}

/// Lifecycle command applied to [`IslandState::transition`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IslandCommand {
    /// Pause rendering, timers, and network sync.
    Suspend,
    /// Resume a suspended island (or remount fresh if reset while suspended).
    Resume,
    /// Clear persisted state and restart the island from a clean initial state.
    Reset,
    /// Tear down the island permanently.
    Unmount,
}

/// Side effect returned by [`IslandState::transition`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IslandAction {
    /// State did not require any host side effect.
    Noop,
    /// Pause the live island controller (`suspend()`).
    SuspendLive,
    /// Resume the paused island controller (`resume()`).
    ResumeLive,
    /// Unmount, clear persisted state, and mount a fresh instance.
    RemountFresh,
    /// Clear persisted state and tear down the suspended instance until resumed.
    ClearAndUnmount,
    /// Permanently unmount and dispose of the island controller.
    Unmount,
}

impl IslandState {
    /// Applies `cmd` to this island lifecycle state and returns the side effect to execute.
    pub fn transition(&mut self, cmd: IslandCommand) -> IslandAction {
        let (next, action) = match (*self, cmd) {
            (Self::Destroyed, _) => (Self::Destroyed, IslandAction::Noop),
            (Self::Active, IslandCommand::Suspend) => {
                (Self::Suspended { pending_reset: false }, IslandAction::SuspendLive)
            }
            (Self::Suspended { .. }, IslandCommand::Suspend) => (*self, IslandAction::Noop),
            (Self::Suspended { pending_reset: true }, IslandCommand::Resume) => {
                (Self::Active, IslandAction::RemountFresh)
            }
            (Self::Suspended { pending_reset: false }, IslandCommand::Resume) => {
                (Self::Active, IslandAction::ResumeLive)
            }
            (Self::Active, IslandCommand::Resume) => (Self::Active, IslandAction::Noop),
            (Self::Active, IslandCommand::Reset) => (Self::Active, IslandAction::RemountFresh),
            (Self::Suspended { .. }, IslandCommand::Reset) => (
                Self::Suspended { pending_reset: true },
                IslandAction::ClearAndUnmount,
            ),
            (Self::Active | Self::Suspended { .. }, IslandCommand::Unmount) => {
                (Self::Destroyed, IslandAction::Unmount)
            }
        };
        *self = next;
        action
    }
}

/// An island mounted into this node (`nv.island`). The node must have no store children: the
/// island module owns everything below its mount root.
#[derive(NvTable)]
#[nv_table(name = "nv.island", storage = "sparse", flags = "publish", priority = 110)]
pub struct Island {
    /// App slug (persistence namespace, the mount root's `data-nv-app`).
    #[effect(realize)]
    pub app: Str,
    /// URL of the island's ES module (baked at build time; no runtime manifest).
    #[effect(realize)]
    pub src: Str,
    /// Mount root element id, unique per document; also the persistence instance.
    #[effect(realize)]
    pub instance: Str,
    /// Opaque app configuration handed to `mount_island` (e.g. `sync=wss://…&room=…`).
    #[effect(realize)]
    pub config: Str,
    /// Hydration directive controlling when the island module is loaded and mounted.
    #[effect(realize)]
    pub trigger: IslandTrigger,
    /// Bumping it resets the island in place: unmount, clear its persisted state, mount fresh.
    #[effect(realize)]
    pub generation: u32,
    /// Suspended islands stop rendering, timers and sync (`LifecycleState::Paused`).
    #[effect(realize)]
    pub suspended: bool,
}

/// An in-tree island (`nv.island.region`): this node's subtree belongs to the host app; the
/// region activates (see [`attr`]) when `trigger` fires.
#[derive(NvTable)]
#[nv_table(name = "nv.island.region", storage = "sparse", flags = "publish", priority = 110)]
pub struct IslandRegion {
    /// Island id, unique per document ([`attr::ISLAND`]).
    #[effect(realize)]
    pub id: Str,
    /// Hydration directive controlling when the region becomes interactive.
    #[effect(realize)]
    pub trigger: IslandTrigger,
}

#[cfg(test)]
mod tests {
    use super::*;
    use nativeview_store::{ChangeSet, NodeId, NodeStore};

    #[test]
    fn props_round_trip_through_the_table() {
        let mut store = NodeStore::new();
        let props = IslandValue {
            app: "kitchen-sink".into(),
            src: "/examples/_islands/kitchen-sink/abc/nativeview_web_shell.js".into(),
            instance: "island-kitchen-sink".into(),
            config: "sync=wss://example.test".into(),
            trigger: IslandTrigger::Visible,
            generation: 3,
            suspended: true,
        };
        let node = {
            let mut tx = store.tx();
            let node = tx.create();
            tx.append_child(NodeId::ROOT, node);
            props.write(&mut tx, node);
            tx.commit_into(&mut ChangeSet::default());
            node
        };
        let row = store.try_row::<Island>(node).expect("row");
        assert_eq!(row.app(), "kitchen-sink");
        assert_eq!(row.src(), props.src);
        assert_eq!(row.instance(), "island-kitchen-sink");
        assert_eq!(row.config(), "sync=wss://example.test");
        assert_eq!(row.trigger(), IslandTrigger::Visible);
        assert_eq!(row.generation(), 3);
        assert!(row.suspended());
        assert_eq!(IslandTrigger::Interaction.as_str(), "interaction");
        assert_eq!(IslandTrigger::parse("EAGER"), Some(IslandTrigger::Load));
        assert_eq!(IslandTrigger::parse("viewport"), Some(IslandTrigger::Visible));
        assert_eq!(IslandTrigger::parse("event"), Some(IslandTrigger::Interaction));
        assert_eq!(IslandTrigger::parse("idle"), Some(IslandTrigger::Idle));
        assert_eq!(IslandTrigger::parse("unknown"), None);
    }

    #[test]
    fn island_config_prevents_query_injection_via_percent_encoding() {
        let cfg = IslandConfig::parse(
            "sync=wss%3A%2F%2Fsync.example.test%2Fws%3Fv%3D1&room=a%26admin%3D1&token=t%23frag&reset=1",
        );
        assert_eq!(cfg.sync_url.as_deref(), Some("wss://sync.example.test/ws?v=1"));
        assert_eq!(cfg.room.as_deref(), Some("a&admin=1"));
        assert_eq!(cfg.token.as_deref(), Some("t#frag"));
        assert!(cfg.reset);
        assert_eq!(
            cfg.effective_ws_url().as_deref(),
            Some("wss://sync.example.test/ws?v=1&room=a%26admin%3D1&token=t%23frag")
        );
    }

    #[test]
    fn island_storage_key_delimiter_is_unambiguous() {
        assert_eq!(island_storage_key("studio", None), "studio");
        let a = island_storage_key("a:b", Some("c"));
        let b = island_storage_key("a", Some("b:c"));
        assert_ne!(a, b);
        assert_eq!(a, "a%3Ab:c");
        assert_eq!(b, "a:b%3Ac");
    }

    #[test]
    fn island_state_machine_never_resurrects_destroyed_island() {
        let mut st = IslandState::Active;
        assert_eq!(st.transition(IslandCommand::Suspend), IslandAction::SuspendLive);
        assert_eq!(st, IslandState::Suspended { pending_reset: false });
        assert_eq!(st.transition(IslandCommand::Suspend), IslandAction::Noop);
        assert_eq!(st.transition(IslandCommand::Reset), IslandAction::ClearAndUnmount);
        assert_eq!(st, IslandState::Suspended { pending_reset: true });
        assert_eq!(st.transition(IslandCommand::Resume), IslandAction::RemountFresh);
        assert_eq!(st, IslandState::Active);
        assert_eq!(st.transition(IslandCommand::Unmount), IslandAction::Unmount);
        assert_eq!(st, IslandState::Destroyed);
        assert_eq!(st.transition(IslandCommand::Resume), IslandAction::Noop);
        assert_eq!(st.transition(IslandCommand::Reset), IslandAction::Noop);
        assert_eq!(st.transition(IslandCommand::Suspend), IslandAction::Noop);
        assert_eq!(st.transition(IslandCommand::Unmount), IslandAction::Noop);
        assert_eq!(st, IslandState::Destroyed);
    }
}
