//! Lazy interactive island boundaries for streaming SSR and partial hydration in **Native View Engine**.
//!
//! `nativeview-island` provides the sparse `NvTable` schemas ([`Island`] and [`IslandRegion`]),
//! Astro-style hydration directives ([`IslandTrigger`]), percent-encoded configuration parser
//! ([`IslandConfig`]), collision-free persistence keys ([`island_storage_key`]), deterministic
//! lifecycle state machine ([`IslandState`]), and single-source DOM vocabulary ([`attr`]). Most
//! apps access it through the [`nativeview`](https://crates.io/crates/nativeview) umbrella crate
//! (`features = ["web"]` or `features = ["docs"]`) or depend on `nativeview-island` directly.
//!
//! **Rust-only crate:** `nativeview-island` defines Web SSR and `wasm32` partial-hydration tables
//! realized only by `nativeview-island-web`; native hosts ignore island tables and ship no foreign
//! client bindings. To embed Native View surfaces in Swift, Kotlin, Dart, C++, or TypeScript apps,
//! see [Language SDKs](https://nativeview.org/docs/sdks) and
//! [Islands & Web Embedding](https://nativeview.org/docs/guides/islands).
//!
//! ## Quick Start
//!
//! ```rust
//! use nativeview_island::{
//!     island_storage_key, IslandAction, IslandCommand, IslandConfig, IslandState, IslandTrigger,
//! };
//!
//! let trigger = IslandTrigger::parse_or("viewport", IslandTrigger::Load);
//! assert_eq!(trigger, IslandTrigger::Visible);
//!
//! let cfg = IslandConfig::parse("sync=wss%3A%2F%2Fsync.example.test%2Fws&room=lobby&reset=1");
//! assert_eq!(
//!     cfg.effective_ws_url().as_deref(),
//!     Some("wss://sync.example.test/ws?room=lobby"),
//! );
//! assert!(cfg.reset);
//!
//! assert_eq!(island_storage_key("studio", Some("demo-1")), "studio:demo-1");
//!
//! let mut state = IslandState::Active;
//! assert_eq!(state.transition(IslandCommand::Suspend), IslandAction::SuspendLive);
//! assert_eq!(state.transition(IslandCommand::Unmount), IslandAction::Unmount);
//! assert_eq!(state.transition(IslandCommand::Resume), IslandAction::Noop);
//! ```
//!
//! ## Platforms & Guides
//!
//! `nativeview-island` compiles on all Rust targets for SSR servers and headless tests; the
//! companion `nativeview-island-web` leaf provides SSR HTML emission and `wasm32` browser trigger
//! watching, ES module loading, and `IslandController` lifecycle management.
//!
//! See the full guides in [`docs/`](https://nativeview.org/docs/modules/island) (`index.mdx`,
//! `getting-started.mdx`, `lifecycle-and-config.mdx`, and `testing-and-platforms.mdx`) and the
//! runnable Web/SSR showcase in `packages/modules/island/example/`.

#![cfg_attr(docsrs, feature(doc_cfg))]
#![doc(html_logo_url = "https://nativeview.org/assets/docs/logo.svg")]
#![doc(html_favicon_url = "https://nativeview.org/assets/docs/favicon.svg")]
#![warn(missing_docs)]

mod config;
pub use config::IslandConfig;

use nativeview_store::{NvTable, Str, WordEnum};

/// The single DOM vocabulary of both island kinds, written by SSR and the browser controller
/// (`nativeview-island-web`) and read by tests, e2e and CSS. Nothing else spells these names.
pub mod attr {
    /// Island id on the island's element: the [`crate::Island`] instance or the
    /// [`crate::IslandRegion`] id.
    pub const ISLAND: &str = "data-nv-island";
    /// [`crate::IslandTrigger::as_str`] of the island.
    pub const HYDRATE: &str = "data-nv-hydrate";
    /// App slug on the island host and mount root (`data-nv-app`).
    pub const APP: &str = "data-nv-app";
    /// Module URL of the island bundle (`data-nv-src`).
    pub const SRC: &str = "data-nv-src";
    /// Opaque / percent-encoded island configuration (`data-nv-config`).
    pub const CONFIG: &str = "data-nv-config";
    /// Serialized state of the island, unpadded base64url (`data-nv-props`).
    pub const PROPS: &str = "data-nv-props";
    /// Set to `"true"` when the island starts suspended (`data-nv-suspended`).
    pub const SUSPENDED: &str = "data-nv-suspended";
    /// Set to `"true"` once the island's trigger fired.
    pub const HYDRATED: &str = "data-nv-hydrated";
    /// [`crate::Island`] mount-root lifecycle (`pending`, `loading`, `mounted`, `paused`,
    /// `resumed`, `failed`, `destroyed`).
    pub const STATE: &str = "data-nv-island-state";
    /// Bubbling `CustomEvent` dispatched on the island's element when its trigger fires
    /// (`detail: { islandId, trigger }`).
    pub const HYDRATED_EVENT: &str = "nv:island-hydrated";
    /// Marks the standalone island boot `<script>` that SSR pages embed.
    pub const BOOT_SCRIPT: &str = "data-nv-island-boot";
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
    /// Adapts to the client's device tier: behaves like [`Self::Interaction`] on `"constrained"`
    /// clients (`document.__nvHost.deviceTier` / `data-nv-tier`) and like [`Self::Load`]
    /// otherwise.
    Adaptive = 4,
}

impl IslandTrigger {
    /// Stable [`attr::HYDRATE`] value.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Load => "load",
            Self::Visible => "visible",
            Self::Idle => "idle",
            Self::Interaction => "interaction",
            Self::Adaptive => "adaptive",
        }
    }

    /// Parses a trigger directive string (`load`/`eager`/`immediate`, `visible`/`viewport`,
    /// `interaction`/`interact`/`event`, `idle`, `adaptive`).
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
        } else if s.eq_ignore_ascii_case("adaptive") {
            Some(Self::Adaptive)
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
        assert_eq!(IslandTrigger::Adaptive.as_str(), "adaptive");
        assert_eq!(IslandTrigger::Adaptive as u8, 4);
        assert_eq!(IslandTrigger::parse("EAGER"), Some(IslandTrigger::Load));
        assert_eq!(IslandTrigger::parse("viewport"), Some(IslandTrigger::Visible));
        assert_eq!(IslandTrigger::parse("event"), Some(IslandTrigger::Interaction));
        assert_eq!(IslandTrigger::parse("idle"), Some(IslandTrigger::Idle));
        assert_eq!(IslandTrigger::parse("adaptive"), Some(IslandTrigger::Adaptive));
        assert_eq!(IslandTrigger::parse("  ADAPTIVE "), Some(IslandTrigger::Adaptive));
        assert_eq!(IslandTrigger::parse("unknown"), None);
    }

    #[test]
    fn adaptive_trigger_round_trips_through_node_store() {
        let mut store = NodeStore::new();
        let node = {
            let mut tx = store.tx();
            let node = tx.create();
            tx.append_child(NodeId::ROOT, node);
            IslandValue {
                app: "docs".into(),
                instance: "island-adaptive".into(),
                trigger: IslandTrigger::Adaptive,
                ..Default::default()
            }
            .write(&mut tx, node);
            tx.commit_into(&mut ChangeSet::default());
            node
        };
        let row = store.try_row::<Island>(node).expect("island row");
        assert_eq!(row.trigger(), IslandTrigger::Adaptive);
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
    fn island_config_parses_demo_theme_chrome_query_and_json() {
        let q = IslandConfig::parse("?demo=forms&theme=LIGHT&chrome=Minimal&app=kitchen-sink");
        assert_eq!(q.demo.as_deref(), Some("forms"));
        assert_eq!(q.theme.as_deref(), Some("light"));
        assert_eq!(q.chrome.as_deref(), Some("minimal"));
        assert_eq!(
            q.launch_props(),
            vec![
                ("demo".into(), "forms".into()),
                ("theme".into(), "light".into()),
                ("chrome".into(), "minimal".into()),
            ]
        );

        let j = IslandConfig::parse(
            r#"{"demo": "canvas", "theme": "Dark", "chrome": "full", "reset": true, "custom": "ok"}"#,
        );
        assert_eq!(j.demo.as_deref(), Some("canvas"));
        assert_eq!(j.theme.as_deref(), Some("dark"));
        assert_eq!(j.chrome.as_deref(), Some("full"));
        assert!(j.reset);
        assert_eq!(
            j.launch_props(),
            vec![
                ("demo".into(), "canvas".into()),
                ("theme".into(), "dark".into()),
                ("chrome".into(), "full".into()),
                ("custom".into(), "ok".into()),
            ]
        );

        let invalid = IslandConfig::parse("theme=sepia&chrome=compact");
        assert_eq!(invalid.theme, None);
        assert_eq!(invalid.chrome, None);
        assert!(invalid.launch_props().is_empty());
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

#[cfg(doctest)]
mod mdx_doctests {
    #[doc = include_str!("../docs/index.mdx")]
    mod index {}

    #[doc = include_str!("../docs/getting-started.mdx")]
    mod getting_started {}

    #[doc = include_str!("../docs/lifecycle-and-config.mdx")]
    mod lifecycle_and_config {}

    #[doc = include_str!("../docs/testing-and-platforms.mdx")]
    mod testing_and_platforms {}
}
