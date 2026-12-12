//! Standalone native stage capture app (`StageCaptureApp`) rendering the exact `CameraStage`
//! or `MotionStageDemo` widget from `nativeview-docs-site` with zero outer page chrome.
//!
//! Exported by the thin `examples/nativeview-docs-site/stage-cdylib/` leaf crate
//! (`[INV:app-export-leaf-only]`) so `scripts/capture-demo-screenshots.sh` captures the identical
//! stage instrument on Skia, macOS, Windows, Linux GTK4, and TUI.

use std::sync::Arc;

use nativeview_abi::{
    FrameId, HostServiceId, NvDirectHostEnv, NvGestureDisposition, NvHostCallbacks,
    NvIntrinsicSize, NvPropsRef, NvSizeConstraints, SurfaceId, ValidatedEvents,
};
use nativeview_app::ReactiveRuntimeApp;
use nativeview_docs::{docs_theme, snapshot_appearance};
use nativeview_engine::{HotPatchMsg, NvApp, RuntimeApp, TickHookRegistrar};
use nativeview_motion::MotionValues;
use nativeview_motion::value::provide_motion_values;
use nativeview_style::TypedStyle;
use nativeview_system_env::spec::SystemEnvBackend as DirectSystemEnvOps;
use nativeview_system_env::{
    ColorScheme, ContrastLevel, DirectSystemEnvClient, EVENT_THEME_CHANGED,
    NV_MOD_SYSTEM_ENV_SERVICE_ID, ThemeSnapshot, decode_system_env_theme_changed,
};
use nativeview_ui::{Appearance, PlatformLook, Theme, ThemeMode, ThemeProvider};
use nativeview_view::{AnyView, Node, ReactiveSurface};

use crate::playgrounds::camera_stage::CameraStage;
use crate::playgrounds::motion_stage::MotionStageDemo;

/// Default logical viewport width matching the docs sticky stage column (`420 × 520`).
pub const STAGE_CAPTURE_DEFAULT_WIDTH: f32 = 420.0;
/// Default logical viewport height matching the docs sticky stage column (`420 × 520`).
pub const STAGE_CAPTURE_DEFAULT_HEIGHT: f32 = 520.0;

/// Which interactive docs stage widget [`StageCaptureApp`] mounts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StageDemoKind {
    /// The compact live/demo viewfinder + control bar (`module-camera`).
    Camera,
    /// The spring physics & FLIP layout instrument (`module-motion`).
    Motion,
}

impl StageDemoKind {
    /// Parses a stage slug from `NV_DEMO` or `set_props("demo", ...)` (`"camera"`, `"stage-camera"`,
    /// `"motion"`, `"stage-motion"`).
    #[must_use]
    pub fn parse(raw: &str) -> Option<Self> {
        let s = raw.trim();
        if s.eq_ignore_ascii_case("camera") || s.eq_ignore_ascii_case("stage-camera") {
            Some(Self::Camera)
        } else if s.eq_ignore_ascii_case("motion") || s.eq_ignore_ascii_case("stage-motion") {
            Some(Self::Motion)
        } else {
            None
        }
    }

    fn from_env() -> Self {
        std::env::var("NV_DEMO")
            .ok()
            .and_then(|v| Self::parse(&v))
            .unwrap_or(Self::Camera)
    }
}

fn parse_color_scheme(raw: &str) -> Option<ColorScheme> {
    let s = raw.trim();
    if s.eq_ignore_ascii_case("dark") {
        Some(ColorScheme::Dark)
    } else if s.eq_ignore_ascii_case("light") {
        Some(ColorScheme::Light)
    } else {
        None
    }
}

fn theme_override_from_env() -> Option<ColorScheme> {
    std::env::var("NV_COLOR_SCHEME")
        .ok()
        .and_then(|v| parse_color_scheme(&v))
}

fn resolve_stage_theme(
    override_scheme: Option<ColorScheme>,
    host_theme: Option<&ThemeSnapshot>,
) -> Theme {
    let appearance = match override_scheme {
        Some(scheme) => Appearance {
            scheme,
            contrast: host_theme.map_or(ContrastLevel::Standard, |t| t.contrast),
        },
        None => match host_theme {
            Some(snapshot) => snapshot_appearance(snapshot, true),
            None => Appearance::DARK,
        },
    };
    docs_theme(ThemeMode::System, appearance, PlatformLook::Auto, false)
}

fn build_stage_surface(
    surface_id: SurfaceId,
    demo: StageDemoKind,
    theme: Theme,
) -> ReactiveSurface {
    ReactiveSurface::new(surface_id, move || {
        provide_motion_values(MotionValues::global());
        let stage_view = match demo {
            StageDemoKind::Camera => AnyView::new(CameraStage::new()),
            StageDemoKind::Motion => AnyView::new(MotionStageDemo::new()),
        };
        let canvas_bg = theme.surface.canvas;
        ThemeProvider::new().theme(theme).children(
            Node::new()
                .test_id("stage-capture-root")
                .style(
                    TypedStyle::col()
                        .width_pct(100.0)
                        .height_pct(100.0)
                        .min_width_px(0.0)
                        .bg(canvas_bg),
                )
                .child(stage_view),
        )
    })
}

/// Host-agnostic [`NvApp`] that mounts either [`CameraStage`] or [`MotionStageDemo`] inside
/// `nativeview-docs-site`'s exact dark/light [`Theme`] with zero outer page chrome.
pub struct StageCaptureApp {
    surface_id: SurfaceId,
    demo: StageDemoKind,
    theme_override: Option<ColorScheme>,
    host_theme: Option<ThemeSnapshot>,
    active_theme: Theme,
    app: ReactiveRuntimeApp,
}

impl StageCaptureApp {
    /// Creates a capture app with explicit initial stage and optional color-scheme override.
    #[must_use]
    pub fn with_config(
        surface_id: SurfaceId,
        demo: StageDemoKind,
        theme_override: Option<ColorScheme>,
    ) -> Self {
        let active_theme = resolve_stage_theme(theme_override, None);
        let surface = build_stage_surface(surface_id, demo, active_theme);
        Self {
            surface_id,
            demo,
            theme_override,
            host_theme: None,
            active_theme,
            app: ReactiveRuntimeApp::new(surface),
        }
    }

    /// Currently selected stage demo.
    #[must_use]
    pub const fn demo(&self) -> StageDemoKind {
        self.demo
    }

    /// Resolved [`Theme`] currently provided to the mounted stage.
    #[must_use]
    pub const fn active_theme(&self) -> Theme {
        self.active_theme
    }

    /// Underlying [`ReactiveSurface`] for inspection in unit tests.
    #[must_use]
    pub fn surface(&self) -> &ReactiveSurface {
        self.app.surface()
    }

    fn rebuild_surface(&mut self) {
        let next_theme = resolve_stage_theme(self.theme_override, self.host_theme.as_ref());
        self.active_theme = next_theme;
        let next_surface = build_stage_surface(self.surface_id, self.demo, next_theme);
        let mut next_app = ReactiveRuntimeApp::new(next_surface);
        next_app.inherit_host_state_from(&mut self.app);
        self.app = next_app;
    }

    fn apply_host_theme(&mut self, snapshot: ThemeSnapshot) -> bool {
        let _ = self.app.set_text_scale(snapshot.font_scale());
        self.host_theme = Some(snapshot);
        let next_theme = resolve_stage_theme(self.theme_override, self.host_theme.as_ref());
        if next_theme != self.active_theme {
            self.rebuild_surface();
            true
        } else {
            false
        }
    }
}

impl NvApp for StageCaptureApp {
    fn create(surface_id: SurfaceId) -> Self {
        Self::with_config(surface_id, StageDemoKind::from_env(), theme_override_from_env())
    }

    fn render(&mut self, frame_id: FrameId) -> &[u8] {
        self.app.surface_mut().render_nv02_slice(frame_id)
    }

    fn dispatch_events(&mut self, events: ValidatedEvents<'_>) -> bool {
        self.app.dispatch_events(events)
    }

    fn take_close_request(&mut self) -> bool {
        self.app.take_close_request()
    }

    fn take_key_outcome(&mut self) -> nativeview_abi::KeyOutcome {
        self.app.take_key_outcome()
    }

    fn drain_pointer_capture_requests(
        &mut self,
        sink: &mut dyn FnMut(nativeview_engine::tracker::PointerCaptureRequest),
    ) {
        self.app.drain_pointer_capture_requests(sink);
    }

    fn poll_work(&mut self, waker: &core::task::Waker) -> bool {
        self.app.poll_work(waker)
    }

    fn install_tick_hooks(&mut self, hooks: &mut TickHookRegistrar<'_>) {
        let _ = nativeview_motion::install_tick_hooks(hooks, MotionValues::global());
    }

    fn measure(&mut self, constraints: NvSizeConstraints) -> NvIntrinsicSize {
        let width = if constraints.max_w.is_finite() && constraints.max_w > 0.0 {
            constraints.max_w.max(constraints.min_w)
        } else {
            STAGE_CAPTURE_DEFAULT_WIDTH
        };
        let height = if constraints.max_h.is_finite() && constraints.max_h > 0.0 {
            constraints.max_h.max(constraints.min_h)
        } else {
            STAGE_CAPTURE_DEFAULT_HEIGHT
        };
        NvIntrinsicSize { width, height }
    }

    fn hit_test(&mut self, _x: f32, _y: f32, _pointer_phase: u8) -> NvGestureDisposition {
        NvGestureDisposition::Claim
    }

    /// Supported launch props:
    /// - `demo`: `"camera"` | `"stage-camera"` | `"motion"` | `"stage-motion"`
    /// - `theme`: `"dark"` | `"light"` | `"auto"` | `"system"`
    fn set_props(&mut self, props: NvPropsRef<'_>) -> bool {
        let mut recognized = false;
        let mut needs_rebuild = false;

        if let Some(raw_demo) = props.get("demo").and_then(|v| v.as_str())
            && let Some(parsed) = StageDemoKind::parse(raw_demo)
        {
            recognized = true;
            if parsed != self.demo {
                self.demo = parsed;
                needs_rebuild = true;
            }
        }

        if let Some(raw_theme) = props.get("theme").and_then(|v| v.as_str()) {
            let trimmed = raw_theme.trim();
            if trimmed.eq_ignore_ascii_case("auto") || trimmed.eq_ignore_ascii_case("system") {
                recognized = true;
                if self.theme_override.is_some() {
                    self.theme_override = None;
                    needs_rebuild = true;
                }
            } else if let Some(scheme) = parse_color_scheme(trimmed) {
                recognized = true;
                if self.theme_override != Some(scheme) {
                    self.theme_override = Some(scheme);
                    needs_rebuild = true;
                }
            }
        }

        if needs_rebuild {
            self.rebuild_surface();
        }
        recognized
    }

    fn bind_host(&mut self, callbacks: Option<NvHostCallbacks>) {
        self.app.bind_host(callbacks);
    }

    fn dispatch_host_events(&mut self, batch: &[u8]) -> bool {
        self.app.dispatch_host_events(batch)
    }

    fn bind_direct_host(&mut self, env: Option<NvDirectHostEnv>) {
        self.app.bind_direct_host(env);
        if let Some(env) = env {
            let local_async = Arc::clone(self.app.direct_host().local_async());
            // SAFETY: `env` was supplied by the host in `bind_direct_host` and remains valid for
            // this synchronous call.
            let client = unsafe { DirectSystemEnvClient::from_env(env, local_async) };
            if let Some(client) = client
                && let Ok(raw) = client.get_theme()
            {
                let _ = self.apply_host_theme(ThemeSnapshot::from(raw));
            }
        }
    }

    fn dispatch_direct_completion(
        &mut self,
        local_req_id: u64,
        status: i32,
        payload: &[u8],
    ) -> bool {
        self.app
            .dispatch_direct_completion(local_req_id, status, payload)
    }

    fn dispatch_direct_event(
        &mut self,
        service_id: HostServiceId,
        event_id: u32,
        flags: u32,
        payload: &[u8],
    ) -> bool {
        let surface_handled =
            self.app
                .dispatch_direct_event(service_id, event_id, flags, payload);
        if service_id == NV_MOD_SYSTEM_ENV_SERVICE_ID
            && event_id == EVENT_THEME_CHANGED
            && let Ok(ev) = decode_system_env_theme_changed(payload)
        {
            return self.apply_host_theme(ThemeSnapshot::from(ev.snapshot)) || surface_handled;
        }
        surface_handled
    }

    fn apply_hot_patch(&mut self, msg: &HotPatchMsg) -> bool {
        self.app.apply_hot_patch(msg).unwrap_or(false)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nativeview_abi::{NodeId, NvMapEntry, NvValue};
    use nativeview_store::Rgba;
    use nativeview_tables::tables::{DebugId, Visual};

    fn has_test_id(app: &StageCaptureApp, needle: &str) -> bool {
        fn walk(store: &nativeview_store::NodeStore, id: NodeId, needle: &str) -> bool {
            if store.try_row::<DebugId>(id).is_some_and(|d| d.test_id() == needle) {
                return true;
            }
            store.children(id).iter().any(|&c| walk(store, c, needle))
        }
        walk(app.surface().store(), NodeId::ROOT, needle)
    }

    fn root_capture_bg(app: &StageCaptureApp) -> Option<Rgba> {
        fn walk(store: &nativeview_store::NodeStore, id: NodeId) -> Option<Rgba> {
            if store
                .try_row::<DebugId>(id)
                .is_some_and(|d| d.test_id() == "stage-capture-root")
            {
                return store.try_row::<Visual>(id).map(|v| v.background());
            }
            for &c in store.children(id) {
                if let Some(bg) = walk(store, c) {
                    return Some(bg);
                }
            }
            None
        }
        walk(app.surface().store(), NodeId::ROOT)
    }

    fn rgba_of(c: nativeview_abi::ColorRgba) -> Rgba {
        Rgba::new(c.r, c.g, c.b, c.a)
    }

    #[test]
    fn parses_stage_demo_slugs() {
        assert_eq!(StageDemoKind::parse("camera"), Some(StageDemoKind::Camera));
        assert_eq!(StageDemoKind::parse("stage-camera"), Some(StageDemoKind::Camera));
        assert_eq!(StageDemoKind::parse(" MOTION "), Some(StageDemoKind::Motion));
        assert_eq!(StageDemoKind::parse("stage-motion"), Some(StageDemoKind::Motion));
        assert_eq!(StageDemoKind::parse("studio"), None);
    }

    #[test]
    fn switches_stage_and_theme_via_set_props() {
        let mut app = StageCaptureApp::with_config(
            SurfaceId::ROOT,
            StageDemoKind::Camera,
            Some(ColorScheme::Dark),
        );
        let frame1 = app.render(FrameId(1));
        assert!(!frame1.is_empty());
        assert!(has_test_id(&app, "camera-stage-root"));
        assert!(!has_test_id(&app, "pg-mod-motion-root"));
        assert!(app.active_theme().is_dark());
        assert_eq!(
            root_capture_bg(&app),
            Some(rgba_of(app.active_theme().surface.canvas))
        );

        let props = [
            NvMapEntry::new("demo", NvValue::from_str("motion")),
            NvMapEntry::new("theme", NvValue::from_str("light")),
        ];
        // SAFETY: `props` lives for the duration of `set_props` and holds valid UTF-8 strings.
        assert!(app.set_props(unsafe { NvPropsRef::from_slice(&props) }));
        let frame2 = app.render(FrameId(2));
        assert!(!frame2.is_empty());
        assert_eq!(app.demo(), StageDemoKind::Motion);
        assert!(!app.active_theme().is_dark());
        assert!(has_test_id(&app, "pg-mod-motion-root"));
        assert!(!has_test_id(&app, "camera-stage-root"));
        assert_eq!(
            root_capture_bg(&app),
            Some(rgba_of(app.active_theme().surface.canvas))
        );
    }
}
