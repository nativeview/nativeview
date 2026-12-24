//! Where the Studio room is, and who signs in to it.

use nativeview_sync::{Person, RoomId};

use super::{DEFAULT_STUDIO_ROOM_NAME, STUDIO_ROOM_ID};

/// Runtime collaborative sync configuration for Studio.
///
/// Never hardcodes private or personal endpoints: when `ws_url` and `wt_url` are both `None`,
/// Studio mounts cleanly against a local `InProcessRoom` (suitable for static demos and SSR).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StudioSyncConfig {
    pub ws_url: Option<String>,
    pub wt_url: Option<String>,
    pub cert_hash: Option<[u8; 32]>,
    pub bearer_token: String,
    pub room_name: String,
    pub peer_name: String,
    pub peer_id: Option<u64>,
}

impl Default for StudioSyncConfig {
    fn default() -> Self {
        Self::local_in_process()
    }
}

impl StudioSyncConfig {
    /// Standalone offline/static fallback backed by an in-process `SyncDoc` + `PresenceTable`.
    pub fn local_in_process() -> Self {
        Self {
            ws_url: None,
            wt_url: None,
            cert_hash: None,
            bearer_token: String::new(),
            room_name: DEFAULT_STUDIO_ROOM_NAME.to_owned(),
            peer_name: "Local Peer".to_owned(),
            peer_id: Some(1),
        }
    }

    /// Parses runtime browser query parameters (e.g. `?sync=wss://...&token=...&peer=Alice`).
    pub fn from_query_string(query: &str) -> Self {
        let mut cfg = Self::local_in_process();
        let trimmed = query.strip_prefix('?').unwrap_or(query);
        if trimmed.is_empty() {
            return cfg;
        }
        let mut explicit_peer_id = None;
        for pair in trimmed.split('&') {
            let Some((raw_k, raw_v)) = pair.split_once('=') else {
                continue;
            };
            let key = nativeview_router::percent_decode(raw_k)
                .map(|c| c.into_owned())
                .unwrap_or_else(|_| raw_k.to_owned());
            let val = nativeview_router::percent_decode(raw_v)
                .map(|c| c.into_owned())
                .unwrap_or_else(|_| raw_v.to_owned());
            let v = val.trim();
            if v.is_empty() {
                continue;
            }
            match key.as_str() {
                "sync" => {
                    if v.starts_with("https://") {
                        cfg.wt_url = Some(v.to_owned());
                    } else if v.starts_with("ws://") || v.starts_with("wss://") {
                        cfg.ws_url = Some(v.to_owned());
                    }
                }
                "wt" => {
                    if v.starts_with("https://") {
                        cfg.wt_url = Some(v.to_owned());
                    }
                }
                "cert" => {
                    cfg.cert_hash = parse_sha256_hex(v);
                }
                "sync_token" | "token" => {
                    cfg.bearer_token = v.to_owned();
                }
                "room" => {
                    cfg.room_name = v.to_owned();
                }
                "peer" | "name" => {
                    cfg.peer_name = v.to_owned();
                }
                "peer_id" => {
                    if let Ok(id) = v.parse::<u64>()
                        && id > 0
                    {
                        explicit_peer_id = Some(id);
                    }
                }
                _ => {}
            }
        }
        if cfg.has_remote_endpoint() {
            cfg.peer_id = explicit_peer_id;
            if cfg.peer_name == "Local Peer" {
                cfg.peer_name = match explicit_peer_id {
                    Some(id) => format!("Peer-{id}"),
                    None => "Browser Peer".to_owned(),
                };
            }
        } else if let Some(id) = explicit_peer_id {
            cfg.peer_id = Some(id);
        }
        cfg
    }

    /// Reads query parameters from `window.location.search` on `wasm32-unknown-unknown`, or returns
    /// [`Self::local_in_process`] on native / headless / SSR targets.
    pub fn from_browser_location() -> Self {
        #[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
        {
            if let Some(search) = web_sys::window().and_then(|w| w.location().search().ok()) {
                return Self::from_query_string(&search);
            }
        }
        Self::local_in_process()
    }

    #[inline]
    pub fn has_remote_endpoint(&self) -> bool {
        self.ws_url.is_some() || self.wt_url.is_some()
    }

    #[inline]
    pub fn room_id(&self) -> RoomId {
        if self.room_name == DEFAULT_STUDIO_ROOM_NAME {
            STUDIO_ROOM_ID
        } else {
            RoomId::of(&self.room_name)
        }
    }
}

/// Parses a 64-character hex-encoded SHA-256 digest (optional `0x` prefix) without allocating.
pub fn parse_sha256_hex(raw: &str) -> Option<[u8; 32]> {
    let s = raw.trim().strip_prefix("0x").unwrap_or(raw.trim());
    if s.len() != 64 {
        return None;
    }
    let bytes = s.as_bytes();
    let mut out = [0u8; 32];
    for i in 0..32 {
        let hi = nativeview_abi::hex_nibble(bytes[i * 2])?;
        let lo = nativeview_abi::hex_nibble(bytes[i * 2 + 1])?;
        out[i] = (hi << 4) | lo;
    }
    Some(out)
}

/// Signs in to the demo server: whoever has the shared `secret` picks a name. A real app sends the
/// session of its own login instead.
pub fn demo_login_token(secret: &str, name: &str) -> String {
    format!("{secret}{DEMO_LOGIN_SEPARATOR}{name}")
}

/// The person behind a [`demo_login_token`], for the server.
pub fn demo_login_person(secret: &str, token: &str) -> Option<Person> {
    let name = token.strip_prefix(secret)?.strip_prefix(DEMO_LOGIN_SEPARATOR)?;
    Person::new(name, name).ok()
}

const DEMO_LOGIN_SEPARATOR: char = '/';

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn query_parser_handles_wss_wt_token_peer_and_local_fallback() {
        let local = StudioSyncConfig::from_query_string("?app=studio&ws=off");
        assert!(!local.has_remote_endpoint());
        assert_eq!(local.room_id(), STUDIO_ROOM_ID);
        assert_eq!(local.peer_name, "Local Peer");

        let live = StudioSyncConfig::from_query_string(
            "?app=studio&sync=wss%3A%2F%2F127.0.0.1%3A9443%2Fwire&sync_token=tok-1&peer=Alice%20Dev&peer_id=42",
        );
        assert!(live.has_remote_endpoint());
        assert_eq!(live.ws_url.as_deref(), Some("wss://127.0.0.1:9443/wire"));
        assert_eq!(live.bearer_token, "tok-1");
        assert_eq!(live.peer_name, "Alice Dev");
        assert_eq!(live.peer_id, Some(42));
    }

    #[test]
    fn the_demo_login_needs_the_secret_and_a_name() {
        let person = |token: &str| demo_login_person("secret", token);
        let alice = person(&demo_login_token("secret", "Alice / Dev")).expect("person");
        assert_eq!(alice.name(), "Alice / Dev");
        for token in ["secret", "secret/", "other/Alice", "", "secretAlice"] {
            assert!(person(token).is_none(), "{token}");
        }
    }
}
