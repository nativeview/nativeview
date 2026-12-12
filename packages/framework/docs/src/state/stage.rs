//! Persistent cross-route stage identity ([`StageSlot`]), reactive stage context
//! ([`StageContext`]), and typed `"Apply to Stage"` command bus ([`StageCommand`]).

use nativeview_reactive::{LocalSignal, StoredValue, provide_context, try_use_context};

use crate::primitives::module::page_module;
use crate::route::DocsRoute;
use crate::state::{DocsAppState, DocsState};

/// Canonical stage identity for a documentation route.
///
/// Two routes resolving to the same [`StageSlot`] keep the exact same mounted
/// [`crate::InteractiveStage`] instance alive across navigation while only the reading column
/// swaps.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StageSlot {
    /// Stable stage identity key (e.g. `"camera"`, `"motion"`).
    pub stage_key: String,
    /// Registered [`crate::PlaygroundRegistry`] id rendered inside the stage.
    pub playground_id: String,
    /// Optional [`crate::ZoomHandoff`] destination key for shared-element transitions.
    pub zoom_key: Option<String>,
    /// Optional [`crate::DemoManifest`] identifier (e.g. `"camera"`, `"motion"`) enabling
    /// per-platform screenshot switching inside [`crate::InteractiveStage`].
    pub demo_id: Option<String>,
}

impl StageSlot {
    /// Constructs a [`StageSlot`] from a playground id and optional zoom destination key.
    #[must_use]
    pub fn from_playground(playground_id: &str, zoom_key: Option<String>) -> Self {
        Self {
            stage_key: stage_key_for(playground_id).to_owned(),
            playground_id: playground_id.to_owned(),
            zoom_key,
            demo_id: None,
        }
    }

    /// Attaches a [`crate::DemoManifest`] identifier to this stage slot.
    #[must_use]
    pub fn with_demo_id(mut self, demo_id: impl Into<String>) -> Self {
        let s = demo_id.into();
        self.demo_id = (!s.trim().is_empty()).then_some(s);
        self
    }
}

/// Normalizes a declared `stage:` playground id to its canonical stage key
/// (`"module-camera"` → `"camera"`, `"camera"` → `"camera"`).
#[must_use]
pub fn stage_key_for(playground_id: &str) -> &str {
    playground_id.strip_prefix("module-").unwrap_or(playground_id)
}

/// Returns `true` when a raw frontmatter `stage:` value explicitly opts out of a stage.
fn is_stage_opt_out(raw: &str) -> bool {
    raw.eq_ignore_ascii_case("none") || raw.eq_ignore_ascii_case("off")
}

/// Resolves the [`StageSlot`] for the active page in `app`.
///
/// 1. Uses the page's explicit `stage:` frontmatter when present (values `"none"` or `"off"`
///    explicitly opt out).
/// 2. Otherwise, for sibling guide pages under `/modules/<slug>/*`, inherits the `stage:` declared
///    on the module's overview page `/modules/<slug>` so the live stage stays persistent across
///    the whole module guide tree.
#[must_use]
pub fn stage_slot_for_state(app: &DocsAppState) -> Option<StageSlot> {
    let page = app.current_page()?;
    let module = page_module(&page.route);
    let declared = match page.frontmatter.stage() {
        Some(raw) if is_stage_opt_out(raw) => {
            return None;
        }
        Some(raw) => Some(raw),
        None => module.as_ref().and_then(|m| {
            let overview_route = format!("/modules/{}", m.slug);
            if page.route == overview_route {
                return None;
            }
            app.site
                .page(&overview_route)
                .and_then(|overview| overview.frontmatter.stage())
                .filter(|raw| !is_stage_opt_out(raw))
        }),
    }?;
    let demo_id = app
        .playgrounds
        .get(declared)
        .and_then(|entry| entry.meta.demo_id.clone())
        .unwrap_or_else(|| stage_key_for(declared).to_owned());
    Some(
        StageSlot::from_playground(declared, module.map(|m| m.zoom_key())).with_demo_id(demo_id),
    )
}

/// Extracts the sub-page chapter slug from a content route under `/modules/<module>/<chapter>`
/// (or `/<section>/<chapter>`). Returns `None` for overview routes like `/modules/camera`.
#[must_use]
pub fn chapter_slug_for_content_route(content_route: &str) -> Option<&str> {
    let trimmed = content_route.trim_matches('/');
    let rest = trimmed.strip_prefix("modules/")?;
    let (_module, chapter) = rest.split_once('/')?;
    let chapter = chapter.trim_matches('/');
    (!chapter.is_empty()).then_some(chapter)
}

/// Typed command sent from docs pages or stage quick-action controls to the active persistent
/// stage.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StageCommand {
    /// Target stage key (e.g. `"camera"`, `"motion"`), or `None` to target the active stage.
    pub stage_key: Option<String>,
    /// Typed action identifier (e.g. `"camera.zoom"`, `"camera.shoot"`, `"motion.preset"`).
    pub action: String,
    /// Optional command argument (e.g. `"2.0"`, `"video"`, `"bouncy"`).
    pub value: Option<String>,
    /// Monotonic sequence number so repeated identical commands trigger subscribers every time.
    pub seq: u64,
}

impl StageCommand {
    /// Returns `true` when this command targets `stage_key` (or has no stage filter).
    #[must_use]
    pub fn matches_stage(&self, stage_key: &str) -> bool {
        self.stage_key.as_deref().is_none_or(|k| k == stage_key)
    }
}

/// Visual status shown in [`crate::InteractiveStage`]'s header indicator.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StageStatus {
    /// Short status badge text (e.g. `"Live"`, `"Demo"`, `"Idle"`).
    pub label: String,
    /// When `true`, renders the active green indicator dot; when `false`, renders a muted dot.
    pub active: bool,
}

impl StageStatus {
    /// Active green `"Live"` stage indicator.
    #[must_use]
    pub fn live() -> Self {
        Self {
            label: "Live".to_owned(),
            active: true,
        }
    }

    /// Muted `"Demo"` stage indicator for idle / camera-off previews.
    #[must_use]
    pub fn demo() -> Self {
        Self {
            label: "Demo".to_owned(),
            active: false,
        }
    }

    /// Custom stage status pill text and active dot state.
    #[must_use]
    pub fn custom(label: impl Into<String>, active: bool) -> Self {
        Self {
            label: label.into(),
            active,
        }
    }
}

/// Reactive context bridging the docs shell, page action strips, and the persistent live stage.
///
/// Mounted once by [`crate::shell::DocsShell`] and accessible inside any stage or page view via
/// [`try_use_stage_context`] / [`use_stage_context`].
#[derive(Clone, Copy)]
pub struct StageContext {
    docs: DocsState,
    last_command: LocalSignal<Option<StageCommand>>,
    command_seq: StoredValue<u64>,
    feedback: LocalSignal<Option<String>>,
    status: LocalSignal<Option<StageStatus>>,
}

impl StageContext {
    /// Creates a new [`StageContext`] backed by `docs`.
    #[must_use]
    pub fn new(docs: DocsState) -> Self {
        Self {
            docs,
            last_command: LocalSignal::new(None),
            command_seq: StoredValue::new(0),
            feedback: LocalSignal::new(None),
            status: LocalSignal::new(None),
        }
    }

    /// Underlying [`DocsState`].
    #[inline]
    #[must_use]
    pub fn docs(&self) -> DocsState {
        self.docs
    }

    /// Reactive active public route (e.g. `/docs/modules/camera/capture-photo-and-video`).
    #[must_use]
    pub fn active_route(&self) -> DocsRoute {
        self.docs.active_route()
    }

    /// Reactive active content route stripped of `docs_prefix`
    /// (e.g. `Some("/modules/camera/capture-photo-and-video")`).
    #[must_use]
    pub fn active_content_route(&self) -> Option<String> {
        self.docs.active_content_route()
    }

    /// Reactive sub-page chapter slug under `/modules/<slug>/<chapter>`, or `None` on overview
    /// pages.
    #[must_use]
    pub fn chapter_slug(&self) -> Option<String> {
        let cr = self.active_content_route()?;
        chapter_slug_for_content_route(&cr).map(str::to_owned)
    }

    /// Reactive active [`StageSlot`] for the current route.
    #[must_use]
    pub fn active_slot(&self) -> Option<StageSlot> {
        let _ = self.docs.active_route();
        self.docs.with_untracked(stage_slot_for_state)
    }

    /// Dispatches a typed [`StageCommand`] to `stage_key` (or the active stage when `None`) and
    /// returns its monotonic sequence number.
    pub fn dispatch(
        &self,
        stage_key: Option<&str>,
        action: impl Into<String>,
        value: Option<String>,
    ) -> u64 {
        let seq = self.command_seq.with_mut(|n| {
            *n = n.wrapping_add(1);
            *n
        });
        let cmd = StageCommand {
            stage_key: stage_key.map(str::to_owned),
            action: action.into(),
            value,
            seq,
        };
        self.last_command.set(Some(cmd));
        seq
    }

    /// Dispatches a command to whichever stage is currently mounted.
    pub fn dispatch_action(&self, action: impl Into<String>, value: Option<String>) -> u64 {
        self.dispatch(None, action, value)
    }

    /// Reactive latest dispatched [`StageCommand`].
    #[must_use]
    pub fn last_command(&self) -> Option<StageCommand> {
        self.last_command.get()
    }

    /// Untracked peek of the latest dispatched [`StageCommand`]'s sequence number (`0` when none).
    ///
    /// Stages seed their local sequence cursor with this on mount so a pre-existing command can
    /// never re-fire on remount.
    #[must_use]
    pub fn latest_command_seq(&self) -> u64 {
        self.last_command
            .with_untracked(|cmd| cmd.as_ref().map_or(0, |c| c.seq))
    }

    /// Clears the pending command, status override, and feedback badge when a stage slot unmounts or swaps.
    pub fn reset_slot(&self) {
        self.last_command.set(None);
        self.feedback.set(None);
        self.status.set(None);
    }

    /// Updates the header indicator status displayed by [`crate::InteractiveStage`].
    pub fn set_status(&self, status: StageStatus) {
        self.status.set(Some(status));
    }

    /// Resets the header indicator status back to [`crate::InteractiveStage`]'s default.
    pub fn clear_status(&self) {
        self.status.set(None);
    }

    /// Reactive stage header status override (`None` uses the default active `"Live"` pill).
    #[must_use]
    pub fn status(&self) -> Option<StageStatus> {
        self.status.get()
    }

    /// Records short live feedback shown in the stage frame / action strip after handling a
    /// command (e.g. `"Zoom set to 2×"`).
    pub fn set_feedback(&self, message: impl Into<String>) {
        self.feedback.set(Some(message.into()));
    }

    /// Clears the live stage feedback badge.
    pub fn clear_feedback(&self) {
        self.feedback.set(None);
    }

    /// Reactive live stage feedback message.
    #[must_use]
    pub fn feedback(&self) -> Option<String> {
        self.feedback.get()
    }
}

/// Provides `ctx` in the current reactive scope so mounted stages and page action strips can read
/// it via [`try_use_stage_context`].
pub fn provide_stage_context(ctx: StageContext) {
    provide_context(ctx);
}

/// Fallible lookup of the enclosing [`StageContext`].
#[inline]
#[must_use]
pub fn try_use_stage_context() -> Option<StageContext> {
    try_use_context::<StageContext>()
}

/// Lookup of the enclosing [`StageContext`] inside [`crate::shell::DocsShell`].
#[cfg_attr(
    not(test),
    expect(
        clippy::expect_used,
        reason = "panicking context hook mirroring try_use_stage_context() for callers guaranteed inside DocsShell"
    )
)]
#[must_use]
pub fn use_stage_context() -> StageContext {
    try_use_stage_context().expect("use_stage_context called outside DocsShell")
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use nativeview_mdx::{CompileOptions, SiteSource, compile_site};

    use super::*;
    use crate::{DocsHostServices, DocsSiteConfig, DocsViewport, PlaygroundRegistry};

    #[test]
    fn resolves_explicit_and_inherited_module_stage_slots() {
        let mut src = SiteSource::new();
        src.insert("modules/index.mdx", "---\ntitle: Modules\n---\n\nOverview");
        src.insert(
            "modules/camera/index.mdx",
            "---\ntitle: Camera\nstage: module-camera\n---\n\nCam",
        );
        src.insert(
            "modules/camera/capture-photo-and-video.mdx",
            "---\ntitle: Capture\nstage: module-camera\n---\n\nCapture",
        );
        src.insert(
            "modules/camera/getting-started.mdx",
            "---\ntitle: Getting Started\n---\n\nInherits module-camera",
        );
        src.insert(
            "modules/camera/no-stage.mdx",
            "---\ntitle: Opt Out\nstage: none\n---\n\nNo stage",
        );
        src.insert(
            "modules/haptics/index.mdx",
            "---\ntitle: Haptics\n---\n\nNo stage on haptics",
        );
        let site = Arc::new(compile_site(&src, &CompileOptions::default()));
        let cfg = DocsSiteConfig::new("Test").with_docs_prefix("/docs");
        let mut app = DocsAppState::new(
            cfg,
            site,
            Arc::new(PlaygroundRegistry::new()),
            DocsHostServices::new(),
            DocsRoute::new("/docs/modules/camera"),
            DocsViewport::desktop_default(),
        );

        let overview = stage_slot_for_state(&app).expect("camera overview stage");
        assert_eq!(overview.stage_key, "camera");
        assert_eq!(overview.playground_id, "module-camera");
        assert_eq!(overview.zoom_key.as_deref(), Some("module-camera"));

        app.navigate(DocsRoute::new("/docs/modules/camera/capture-photo-and-video"));
        assert_eq!(stage_slot_for_state(&app), Some(overview.clone()));

        app.navigate(DocsRoute::new("/docs/modules/camera/getting-started"));
        assert_eq!(
            stage_slot_for_state(&app),
            Some(overview),
            "sibling guide inherits its module overview stage"
        );

        app.navigate(DocsRoute::new("/docs/modules/camera/no-stage"));
        assert_eq!(stage_slot_for_state(&app), None, "explicit stage: none opts out");

        app.navigate(DocsRoute::new("/docs/modules/haptics"));
        assert_eq!(stage_slot_for_state(&app), None);

        app.navigate(DocsRoute::new("/docs/modules"));
        assert_eq!(stage_slot_for_state(&app), None);
    }

    #[test]
    fn chapter_slug_parses_module_subpages() {
        assert_eq!(chapter_slug_for_content_route("/modules/camera"), None);
        assert_eq!(
            chapter_slug_for_content_route("/modules/camera/capture-photo-and-video"),
            Some("capture-photo-and-video")
        );
        assert_eq!(
            chapter_slug_for_content_route("/modules/motion/layout-and-presence/"),
            Some("layout-and-presence")
        );
        assert_eq!(chapter_slug_for_content_route("/guides/styling"), None);
    }
}
