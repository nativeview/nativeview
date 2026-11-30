//! Island capability module (`packages/modules/island`): one table, [`Island`] (`nve.island`),
//! describing an independently built, lazily loaded app mounted into a host surface's node, plus
//! the shared island trigger, config codec, storage key, and lifecycle state machine.
//!
//! An island is any ES module that exports a default `init()` (wasm-bindgen style) and
//! `mount_island(app, mountId, config)` returning a controller with `suspend()`, `resume()`,
//! `reset()` and `unmount()`: NVE web-shell bundles and foreign-framework (`FrameworkKind`)
//! bundles alike. The host never links the island's code; it only knows the module URL.
//! Coordination (stylesheets, keys, focus, theme channel) runs through the per-document host of
//! `nve-backend-web` (`document_host`).

#![cfg_attr(doctest, doc = include_str!("../README.md"))]

use nve_store::{NodeId, NveTable, Str, Transaction, WordEnum};

/// When the host loads and mounts (or hydrates) an island (Astro-style client directives).
/// Single canonical trigger enum shared by `nve-island`, `nve-mdx`, `nve-docs`, and `nve-web-shell`.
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
    /// On the first pointer, focus or key interaction inside the mount root (the server-rendered
    /// Frame-0 stays inert until then; pre-hydration clicks replay after mount).
    Interaction = 3,
}

impl IslandTrigger {
    /// Stable attribute value (`data-nve-trigger` / `data-nve-hydrate`).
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
            && let (Some(hi), Some(lo)) = (hex_val(bytes[i + 1]), hex_val(bytes[i + 2]))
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

#[inline]
const fn hex_val(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

/// Typed configuration parsed from the `config` string handed to `mount_island(app, mountId, config)`
/// (`key=value&...`, e.g. `sync=wss%3A%2F%2Fhost%2Fws&room=demo&reset=1`). Never reads `window.location`.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct IslandConfig {
    pub sync_url: Option<String>,
    pub room: Option<String>,
    pub token: Option<String>,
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
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IslandState {
    Active,
    Suspended { pending_reset: bool },
    Destroyed,
}

/// Lifecycle command applied to [`IslandState::transition`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IslandCommand {
    Suspend,
    Resume,
    Reset,
    Unmount,
}

/// Side effect returned by [`IslandState::transition`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IslandAction {
    Noop,
    SuspendLive,
    ResumeLive,
    RemountFresh,
    ClearAndUnmount,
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

/// An island mounted into this node (`nve.island`). The node must have no store children: the
/// island module owns everything below its mount root.
#[derive(NveTable)]
#[nve_table(name = "nve.island", storage = "sparse", flags = "publish")]
pub struct Island {
    /// App slug (persistence namespace, `data-nve-app`).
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
    #[effect(realize)]
    pub trigger: IslandTrigger,
    /// Bumping it resets the island in place: unmount, clear its persisted state, mount fresh.
    #[effect(realize)]
    pub generation: u32,
    /// Suspended islands stop rendering, timers and sync (`LifecycleState::Paused`).
    #[effect(realize)]
    pub suspended: bool,
}

/// Island attachment, written with [`IslandProps::write_to`] (e.g. from an `nve_table` writer).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct IslandProps {
    pub app: String,
    pub src: String,
    pub instance: String,
    pub config: String,
    pub trigger: IslandTrigger,
    pub generation: u32,
    pub suspended: bool,
}

impl IslandProps {
    pub fn write_to(&self, tx: &mut Transaction<'_>, node: NodeId) {
        tx.edit::<Island>(node)
            .app(&self.app)
            .src(&self.src)
            .instance(&self.instance)
            .config(&self.config)
            .trigger(self.trigger)
            .generation(self.generation)
            .suspended(self.suspended);
    }

    pub fn clear_from(tx: &mut Transaction<'_>, node: NodeId) {
        tx.detach::<Island>(node);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nve_store::{ChangeSet, NodeStore};

    #[test]
    fn props_round_trip_through_the_table() {
        let mut store = NodeStore::new();
        let props = IslandProps {
            app: "kitchen-sink".into(),
            src: "/examples/_islands/kitchen-sink/abc/nve_web_shell.js".into(),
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
            props.write_to(&mut tx, node);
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
