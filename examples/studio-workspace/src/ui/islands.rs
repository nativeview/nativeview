//! Live Multi-Surface Orchestration Sandbox view (`ActiveView::Islands`).
//!
//! Backed directly by `nativeview_interop::{SurfaceOrchestrator, NvChannelBus}` showcasing
//! surface lifecycle transitions and binary `NvChannelBus` broadcasts. Pointer input inside the
//! islands goes through the core pointer stage (`RAW_POINTER` resolution, W3C capture).

use std::sync::{Arc, Mutex};

use nativeview_abi::SurfaceId;
use nativeview_interop::{
    ChannelPayload, ColorScheme, ContrastLevel, FrameworkKind, InteropError, LifecycleState,
    NvChannelBus, SurfaceDescriptor, SurfaceEnvironment, SurfaceOrchestrator, TOPIC_THEME,
    ThemeContext,
};
use serde::{Deserialize, Serialize};

use crate::state::AccentTheme;

/// Custom zero-copy binary pub/sub topic shared across hosted islands.
pub const TOPIC_WORKSPACE_SYNC: &str = "workspace.sync";

#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, nativeview_abi::ReprEnum)]
pub enum IslandHostKind {
    ReactNative = 0,
    Flutter = 1,
    SwiftUI = 2,
    JetpackCompose = 3,
}

impl IslandHostKind {
    pub const fn slug(self) -> &'static str {
        match self {
            Self::ReactNative => "rn",
            Self::Flutter => "flutter",
            Self::SwiftUI => "swiftui",
            Self::JetpackCompose => "compose",
        }
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::ReactNative => "React Native",
            Self::Flutter => "Flutter",
            Self::SwiftUI => "SwiftUI",
            Self::JetpackCompose => "Compose",
        }
    }
    pub const fn default_component_name(self) -> &'static str {
        match self {
            Self::ReactNative => "RNLiveMapView",
            Self::Flutter => "RevenueSparkChart",
            Self::SwiftUI => "ApplePayCheckoutCard",
            Self::JetpackCompose => "MediaPlayerSheet",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct IslandCardState {
    pub slug: String,
    pub host: IslandHostKind,
    pub surface_id: SurfaceId,
    pub component_name: String,
    pub mount_policy: String,
    pub lifecycle: String,
    pub received_messages: u32,
}

/// Serializable state of the multi-host `<Island>` sandbox persisted across Time-Travel & hot-swap.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct IslandsSnapshot {
    pub root_surface_id: SurfaceId,
    pub rail_surface_id: SurfaceId,
    pub active_surface_count: usize,
    pub cards: Vec<IslandCardState>,
    pub bus_broadcast_count: u32,
    pub bus_total_deliveries: u32,
    pub last_bus_summary: String,
}

impl Default for IslandsSnapshot {
    fn default() -> Self {
        IslandSandboxRuntime::boot(SurfaceId::NULL, SurfaceId::NULL).initial_snapshot()
    }
}

type DeliveryLogEntry = (SurfaceId, String, u64, usize);

/// Multi-surface orchestration runtime coordinating `SurfaceOrchestrator` and `NvChannelBus`.
pub struct IslandSandboxRuntime {
    pub orchestrator: SurfaceOrchestrator,
    pub bus: NvChannelBus,
    pub root_id: SurfaceId,
    pub rail_id: SurfaceId,
    pub islands: Vec<(IslandHostKind, SurfaceId, &'static str)>,
    delivery_log: Arc<Mutex<Vec<DeliveryLogEntry>>>,
    boot_error: Option<String>,
}

/// `ThemeContext::accent_rgba` (big-endian RGBA) of a workspace accent choice.
const fn accent_rgba(accent: AccentTheme) -> u32 {
    let c = accent.accent().srgb();
    u32::from_be_bytes([c.r, c.g, c.b, c.a])
}

impl IslandSandboxRuntime {
    /// Boots the orchestrator and bus, registering the root, rail and island surfaces.
    ///
    /// # Errors
    /// Propagates any orchestrator / bus registration failure.
    pub fn new() -> Result<Self, InteropError> {
        let mut orchestrator = SurfaceOrchestrator::new();
        let mut bus = NvChannelBus::new();
        let delivery_log = Arc::new(Mutex::new(Vec::<DeliveryLogEntry>::new()));

        let root_env = SurfaceEnvironment {
            theme: ThemeContext {
                color_scheme: Some(ColorScheme::Dark),
                contrast: ContrastLevel::Standard,
                accent_rgba: accent_rgba(AccentTheme::Cyan),
                tokens: Default::default(),
            },
            scale_factor: 2.0,
            ..SurfaceEnvironment::default()
        };

        let root_id =
            orchestrator.register_root(FrameworkKind::Nv, "AetherWorkspaceRoot", root_env)?;
        let rail_id = orchestrator.register_child(
            root_id,
            FrameworkKind::Nv,
            "AetherIslandHorizontalRail",
        )?;

        let specs: [(IslandHostKind, FrameworkKind, &str, &'static str); 4] = [
            (
                IslandHostKind::ReactNative,
                FrameworkKind::ReactNativeFabric,
                "RNLiveMapView",
                "LazyOnVisible",
            ),
            (
                IslandHostKind::Flutter,
                FrameworkKind::Flutter,
                "RevenueSparkChart",
                "LazyOnVisible",
            ),
            (
                IslandHostKind::SwiftUI,
                FrameworkKind::SwiftUI,
                "ApplePayCheckoutCard",
                "OnFirstInteraction",
            ),
            (
                IslandHostKind::JetpackCompose,
                FrameworkKind::JetpackCompose,
                "MediaPlayerSheet",
                "EagerOnCreate",
            ),
        ];

        let _ = bus.ensure_channel(TOPIC_WORKSPACE_SYNC);

        let mut islands = Vec::with_capacity(specs.len());
        for (host, framework, name, policy) in specs {
            let sid = orchestrator
                .register_surface(SurfaceDescriptor::new(framework, name).with_parent(rail_id))?;

            for topic in [TOPIC_THEME, TOPIC_WORKSPACE_SYNC] {
                let log_ref = Arc::clone(&delivery_log);
                bus.subscribe(topic, Some(sid), false, move |msg| {
                    if let Ok(mut guard) = log_ref.lock() {
                        guard.push((sid, msg.topic.clone(), msg.seq, msg.payload.len()));
                    }
                })?;
            }

            islands.push((host, sid, policy));
        }

        // Bring root + Compose (EagerOnCreate) to Resumed at boot while lazy islands start Mounted.
        let _ = orchestrator.transition_state(root_id, LifecycleState::Resumed);
        let _ = orchestrator.transition_state(rail_id, LifecycleState::Resumed);
        if let Some((_, sid, _)) = islands
            .iter()
            .find(|(h, _, _)| *h == IslandHostKind::JetpackCompose)
        {
            let _ = orchestrator.transition_state(*sid, LifecycleState::Resumed);
        }

        Ok(Self {
            orchestrator,
            bus,
            root_id,
            rail_id,
            islands,
            delivery_log,
            boot_error: None,
        })
    }

    /// Wraps a boot result, retaining any failure message so snapshots surface
    /// `"Islands unavailable: …"` instead of silently claiming an idle bus.
    pub(crate) fn from_boot_result(
        result: Result<Self, InteropError>,
        root_id: SurfaceId,
        rail_id: SurfaceId,
    ) -> Self {
        result.unwrap_or_else(|err| Self {
            orchestrator: SurfaceOrchestrator::new(),
            bus: NvChannelBus::new(),
            root_id,
            rail_id,
            islands: Vec::new(),
            delivery_log: Arc::new(Mutex::new(Vec::new())),
            boot_error: Some(err.to_string()),
        })
    }

    /// [`Self::new`], or where it cannot boot a runtime with no registered surfaces anchored at
    /// `root_id` / `rail_id` whose snapshot surfaces `"Islands unavailable: …"`.
    fn boot(root_id: SurfaceId, rail_id: SurfaceId) -> Self {
        Self::from_boot_result(Self::new(), root_id, rail_id)
    }

    /// Boot error message when [`Self::new`] failed, if any.
    pub fn boot_error(&self) -> Option<&str> {
        self.boot_error.as_deref()
    }

    /// Reconstructs a live `IslandSandboxRuntime` hydrated to match a persisted [`IslandsSnapshot`].
    ///
    /// If the runtime cannot boot, every operation is a no-op (see [`Self::boot`]).
    pub fn from_snapshot(snap: &IslandsSnapshot) -> Self {
        let mut rt = Self::boot(snap.root_surface_id, snap.rail_surface_id);
        for card in &snap.cards {
            if let Some(sid) = rt.surface_id_for_slug(&card.slug) {
                let target = parse_lifecycle(&card.lifecycle);
                if target == LifecycleState::Destroyed {
                    let _ = rt.orchestrator.destroy_surface(sid);
                    rt.bus.unsubscribe_surface(sid);
                } else if rt
                    .orchestrator
                    .get(sid)
                    .is_some_and(|rec| rec.state != target)
                {
                    let _ = rt.orchestrator.transition_state(sid, target);
                }
            }
        }
        rt
    }

    pub fn surface_id_for_slug(&self, slug: &str) -> Option<SurfaceId> {
        self.islands
            .iter()
            .find(|(h, _, _)| h.slug() == slug)
            .map(|(_, sid, _)| *sid)
    }

    pub fn initial_snapshot(&self) -> IslandsSnapshot {
        let mut live_islands = 0usize;
        let cards = self
            .islands
            .iter()
            .map(|(host, sid, policy)| {
                let (component_name, lifecycle) = match self.orchestrator.get(*sid) {
                    Some(rec) => {
                        live_islands += 1;
                        (rec.component_name.clone(), format_lifecycle(rec.state))
                    }
                    None => (
                        host.default_component_name().into(),
                        format_lifecycle(LifecycleState::Destroyed),
                    ),
                };
                IslandCardState {
                    slug: host.slug().into(),
                    host: *host,
                    surface_id: *sid,
                    component_name,
                    mount_policy: (*policy).into(),
                    lifecycle: lifecycle.into(),
                    received_messages: 0,
                }
            })
            .collect();

        let last_bus_summary = match &self.boot_error {
            Some(err) => format!("Islands unavailable: {err}"),
            None => format!("Bus idle ({live_islands} islands subscribed)"),
        };

        IslandsSnapshot {
            root_surface_id: self.root_id,
            rail_surface_id: self.rail_id,
            active_surface_count: self.orchestrator.active_count(),
            cards,
            bus_broadcast_count: 0,
            bus_total_deliveries: 0,
            last_bus_summary,
        }
    }

    /// Toggles an island surface's lifecycle via real `SurfaceOrchestrator::transition_state`.
    pub fn toggle_island_lifecycle(&mut self, slug: &str) -> Option<(SurfaceId, LifecycleState)> {
        let sid = self.surface_id_for_slug(slug)?;
        let current = self.orchestrator.get(sid)?.state;
        let next = match current {
            LifecycleState::Mounted | LifecycleState::Paused => LifecycleState::Resumed,
            LifecycleState::Resumed => LifecycleState::Paused,
            LifecycleState::Destroyed => return None,
        };
        self.orchestrator.transition_state(sid, next).ok()?;
        Some((sid, next))
    }

    /// Broadcasts the active theme across all subscribed surfaces over `NvChannelBus` (`TOPIC_THEME`)
    /// using a compact binary payload (version 2: `scheme=dark`, accent label, big-endian RGBA).
    pub fn broadcast_theme(&mut self, accent: AccentTheme) -> usize {
        let label = accent.label().as_bytes();
        let mut bytes = Vec::with_capacity(7 + label.len());
        bytes.push(2u8); // version 2
        bytes.push(2u8); // dark scheme
        bytes.push(label.len() as u8);
        bytes.extend_from_slice(label);
        bytes.extend_from_slice(&accent_rgba(accent).to_be_bytes());
        self.bus
            .publish_bytes(
                TOPIC_THEME,
                Some(self.root_id),
                ChannelPayload::from_vec(bytes),
                true,
            )
            .unwrap_or(0)
    }

    /// Broadcasts a zero-copy binary workspace sync packet over `NvChannelBus` (`TOPIC_WORKSPACE_SYNC`).
    pub fn broadcast_sync(&mut self, frame_count: u64, task_count: usize) -> usize {
        let mut bytes = Vec::with_capacity(12);
        bytes.extend_from_slice(&frame_count.to_le_bytes());
        bytes.extend_from_slice(&(task_count as u32).to_le_bytes());
        self.bus
            .publish_bytes(
                TOPIC_WORKSPACE_SYNC,
                Some(self.root_id),
                ChannelPayload::from_vec(bytes),
                false,
            )
            .unwrap_or(0)
    }

    pub fn delivery_count_for(&self, sid: SurfaceId) -> usize {
        self.delivery_log
            .lock()
            .map(|g| g.iter().filter(|(id, _, _, _)| *id == sid).count())
            .unwrap_or(0)
    }
}

pub fn format_lifecycle(state: LifecycleState) -> &'static str {
    match state {
        LifecycleState::Mounted => "Mounted",
        LifecycleState::Resumed => "Resumed",
        LifecycleState::Paused => "Paused",
        LifecycleState::Destroyed => "Destroyed",
    }
}

fn parse_lifecycle(raw: &str) -> LifecycleState {
    match raw {
        "Resumed" => LifecycleState::Resumed,
        "Paused" => LifecycleState::Paused,
        "Destroyed" => LifecycleState::Destroyed,
        _ => LifecycleState::Mounted,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn from_snapshot_handles_destroyed_cards_including_rn_without_panicking() {
        let mut snap = IslandsSnapshot::default();
        for card in &mut snap.cards {
            if card.slug == "rn" || card.slug == "flutter" {
                card.lifecycle = "Destroyed".into();
            }
        }

        let mut rt = IslandSandboxRuntime::from_snapshot(&snap);
        let rebuilt = rt.initial_snapshot();
        // Root + rail + 2 surviving islands (swiftui, compose).
        assert_eq!(rebuilt.active_surface_count, 4);
        assert_eq!(rebuilt.last_bus_summary, "Bus idle (2 islands subscribed)");

        let rn_card = rebuilt.cards.iter().find(|c| c.slug == "rn").unwrap();
        assert_eq!(rn_card.lifecycle, "Destroyed");
        assert_eq!(rn_card.component_name, "RNLiveMapView");
        let flutter_card = rebuilt.cards.iter().find(|c| c.slug == "flutter").unwrap();
        assert_eq!(flutter_card.lifecycle, "Destroyed");
        assert_eq!(flutter_card.component_name, "RevenueSparkChart");
        assert!(rt.toggle_island_lifecycle("rn").is_none());
    }

    #[test]
    fn failed_boot_surfaces_error_in_snapshot_summary() {
        let rt = IslandSandboxRuntime::from_boot_result(
            Err(InteropError::SurfaceNotFound(SurfaceId::ROOT)),
            SurfaceId::NULL,
            SurfaceId::NULL,
        );
        assert!(rt.boot_error().is_some());
        let snap = rt.initial_snapshot();
        assert!(snap.cards.is_empty());
        assert_eq!(snap.active_surface_count, 0);
        assert!(
            snap.last_bus_summary.starts_with("Islands unavailable: "),
            "expected surfaced boot error, got {:?}",
            snap.last_bus_summary
        );
    }
}
