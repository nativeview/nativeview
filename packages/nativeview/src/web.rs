//! Web DOM, WASM, and SSR backend re-exports plus the default web-systems preset
//! ([`register_default_web_systems`], [`default_web_backend`], [`WebAppConfig`]).
//!
//! Normal NativeView web applications enable `nativeview` with `features = ["web"]`, which turns
//! on the standard web capability systems (`web-html`, `web-accessibility`, `web-link`,
//! `web-image`, `web-svg`, `web-motion`, `web-paint-effects`, and `web-controls`). Minimal builds can opt out by
//! selecting `default-features = false, features = ["web-core"]` plus only the specific `web-*`
//! features they need, or by disabling defaults at runtime via
//! [`WebAppConfig::with_default_systems`].

use std::sync::Arc;

use nativeview_abi::SurfaceId;
use nativeview_app::ReactiveRuntimeApp;
pub use nativeview_backend_web::*;
use nativeview_backend_web_runtime::{ReactiveWebApp, WebAppSession};
use nativeview_engine::Viewport;
#[cfg(feature = "ssr")]
use nativeview_store::NodeStore;

type WebTableRegistrar = Arc<dyn Fn(&mut WebTableRegistry) + Send + Sync>;

/// Registers all enabled standard NativeView web table systems onto `registry`.
///
/// With `features = ["web"]`, this installs:
/// - `nativeview-web-html-web` (semantic HTML5 elements, forms, data attributes)
/// - `nativeview-accessibility-web` (`SetSemanticsWebSystem`, `TableSemanticsWebSystem`)
/// - `nativeview-linking-web` (`LinkWebSystem` for `<a href>`)
/// - `nativeview-image-web` (`ImageWebSystem` for `<img>`)
/// - `nativeview-svg-web` (`SvgWebSystem` for `<svg>`)
/// - `nativeview-motion-web` (`MotionWebSystem` for CSS transitions, springs, keyframes)
/// - `nativeview-paint-effects-web` (background patterns and fade masks)
/// - Standard UI control leaves (`Button`, `Pressable`, `Checkbox`, `ColorPicker`, `DatePicker`,
///   `Progress`, `SegmentedControl`, `Select`, `Slider`, `Stepper`, `TextInput`, `TimePicker`,
///   `Toggle`)
///
/// Registration is idempotent: [`WebTableRegistry::register`] deduplicates by `TableSlot`, so
/// calling this more than once or overriding individual systems afterwards is always safe.
pub fn register_default_web_systems(registry: &mut WebTableRegistry) {
    #[cfg(feature = "web-html")]
    nativeview_web_html_web::register_web_html_systems(registry);
    #[cfg(feature = "web-accessibility")]
    nativeview_accessibility_web::register_accessibility_web_tables(registry);
    #[cfg(feature = "web-link")]
    nativeview_linking_web::register_linking_web_tables(registry);
    #[cfg(feature = "web-image")]
    registry.register(nativeview_image_web::ImageWebSystem::new());
    #[cfg(feature = "web-svg")]
    registry.register(nativeview_svg_web::SvgWebSystem);
    #[cfg(feature = "web-motion")]
    registry.register(nativeview_motion_web::MotionWebSystem::new());
    #[cfg(feature = "web-adaptive-paint")]
    nativeview_adaptive_paint_web::register(registry);
    #[cfg(feature = "web-paint-effects")]
    nativeview_paint_effects_web::register_paint_effects_web(registry);
    #[cfg(feature = "web-controls")]
    {
        registry.register(nativeview_button_web::ButtonWebSystem);
        registry.register(nativeview_button_web::PressableWebSystem);
        registry.register(nativeview_checkbox_web::CheckboxWebSystem::new());
        registry.register(nativeview_color_picker_web::ColorPickerWebSystem::new());
        registry.register(nativeview_date_picker_web::DatePickerWebSystem::new());
        registry.register(nativeview_progress_web::ProgressWebSystem::new());
        registry.register(nativeview_segmented_control_web::SegmentedControlWebSystem::new());
        registry.register(nativeview_select_web::SelectWebSystem::new());
        registry.register(nativeview_slider_web::SliderWebSystem::new());
        registry.register(nativeview_stepper_web::StepperWebSystem::new());
        registry.register(nativeview_text_input_web::TextInputWebSystem::new());
        registry.register(nativeview_time_picker_web::TimePickerWebSystem::new());
        registry.register(nativeview_toggle_web::ToggleWebSystem::new());
    }
    let _ = registry;
}

/// Creates a new [`WebBackend`] pre-populated with [`register_default_web_systems`].
#[must_use]
pub fn default_web_backend() -> WebBackend {
    WebAppConfig::new().build_backend()
}

/// Composable configuration for constructing a [`WebBackend`] or [`WebAppSession`] with
/// [`register_default_web_systems`] enabled by default plus optional app-specific registrars.
#[derive(Clone)]
pub struct WebAppConfig {
    default_systems: bool,
    css_class_naming: CssClassNaming,
    extra_registrars: Vec<WebTableRegistrar>,
}

impl Default for WebAppConfig {
    fn default() -> Self {
        Self::new()
    }
}

impl WebAppConfig {
    /// Creates a default configuration with [`register_default_web_systems`] enabled.
    #[must_use]
    pub fn new() -> Self {
        Self {
            default_systems: true,
            css_class_naming: CssClassNaming::default(),
            extra_registrars: Vec::new(),
        }
    }

    /// Controls whether [`register_default_web_systems`] is called automatically (defaults to
    /// `true`). Pass `false` for minimal builds that only register explicit custom systems.
    #[must_use]
    pub fn with_default_systems(mut self, enabled: bool) -> Self {
        self.default_systems = enabled;
        self
    }

    /// Sets the CSS class naming strategy applied to backends built from this configuration.
    #[must_use]
    pub fn with_css_class_naming(mut self, naming: CssClassNaming) -> Self {
        self.css_class_naming = naming;
        self
    }

    /// Appends an app-specific [`WebTableRegistry`] registrar invoked after the default preset.
    #[must_use]
    pub fn with_registrar(
        mut self,
        registrar: impl Fn(&mut WebTableRegistry) + Send + Sync + 'static,
    ) -> Self {
        self.extra_registrars.push(Arc::new(registrar));
        self
    }

    /// Applies the configured default preset (if enabled) and extra registrars onto `registry`.
    pub fn register_on(&self, registry: &mut WebTableRegistry) {
        if self.default_systems {
            register_default_web_systems(registry);
        }
        for registrar in &self.extra_registrars {
            registrar(registry);
        }
    }

    /// Builds a fresh [`WebBackend`] configured with this preset's CSS naming and web systems.
    #[must_use]
    pub fn build_backend(&self) -> WebBackend {
        let mut backend = WebBackend::new().with_css_class_naming(self.css_class_naming);
        self.register_on(backend.table_registry_mut());
        backend
    }

    /// Renders `store` into an [`SsrOutput`] using a backend configured with this preset.
    #[cfg(feature = "ssr")]
    #[must_use]
    pub fn render_ssr(&self, store: &NodeStore) -> SsrOutput {
        self.build_backend().render_ssr(store)
    }

    /// Renders `store` into an HTML fragment using a backend configured with this preset.
    #[cfg(feature = "ssr")]
    #[must_use]
    pub fn render_html(&self, store: &NodeStore) -> String {
        self.build_backend().render_html(store)
    }

    /// Constructs a [`WebAppSession`] hosting `app` with this configuration's web systems and CSS
    /// naming automatically applied (including across backend replacements during hydration).
    #[must_use]
    pub fn new_reactive_session(
        &self,
        surface_id: SurfaceId,
        app: ReactiveRuntimeApp,
        backend: WebBackend,
        viewport: Viewport,
    ) -> WebAppSession {
        let config = self.clone();
        let web_app = ReactiveWebApp::new(app, |_| {}).with_backend_setup(move |backend| {
            backend.set_css_class_naming(config.css_class_naming);
            config.register_on(backend.table_registry_mut());
        });
        WebAppSession::with_app(surface_id, Box::new(web_app), backend, viewport)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[cfg(all(feature = "ssr", any(feature = "web-motion", feature = "web-link", feature = "web-svg")))]
    use nativeview_store::{ChangeSet, NodeId, NodeStore};

    #[cfg(all(feature = "ssr", feature = "web-motion"))]
    #[test]
    fn default_preset_registers_motion_web_system_and_emits_transition_css() {
        let backend = default_web_backend();
        let mut store = NodeStore::new();
        {
            let mut tx = store.tx();
            let node = tx.create();
            tx.set_children(NodeId::ROOT, &[node]);
            nativeview_motion::write_transitions(
                &mut tx,
                node,
                &[nativeview_motion::TransitionSpec::new(
                    nativeview_motion::TransitionProperty::Transform,
                    250,
                )],
            );
            tx.commit_into(&mut ChangeSet::default());
        }

        let ssr = backend.render_ssr(&store);
        assert!(
            ssr.style_css.contains("transition:") && ssr.style_css.contains("transform 250ms"),
            "expected MotionWebSystem transition CSS, got: {}",
            ssr.style_css
        );
    }

    #[cfg(all(feature = "ssr", feature = "web-link"))]
    #[test]
    fn default_preset_registers_link_web_system_and_emits_anchor_href() {
        let backend = default_web_backend();
        let mut store = NodeStore::new();
        {
            let mut tx = store.tx();
            let node = tx.create();
            tx.set_children(NodeId::ROOT, &[node]);
            tx.edit::<nativeview_linking::Link>(node)
                .href("https://example.com");
            tx.commit_into(&mut ChangeSet::default());
        }

        let ssr = backend.render_ssr(&store);
        assert!(
            ssr.html.contains("<a ") && ssr.html.contains("href=\"https://example.com\""),
            "expected LinkWebSystem <a href>, got: {}",
            ssr.html
        );
    }

    #[cfg(all(feature = "ssr", feature = "web-svg"))]
    #[test]
    fn default_preset_registers_svg_web_system_and_emits_svg_markup() {
        let pic = nativeview_svg::SvgPicture::new(
            (0.0, 0.0, 24.0, 24.0),
            vec![nativeview_svg::VectorShape::filled(
                vec![
                    nativeview_svg::VectorPathCmd::MoveTo(0.0, 0.0),
                    nativeview_svg::VectorPathCmd::LineTo(12.0, 12.0),
                    nativeview_svg::VectorPathCmd::Close,
                ],
                nativeview_svg::Paint::CURRENT_COLOR,
            )],
        );

        let backend = default_web_backend();
        let mut store = NodeStore::new();
        {
            let mut tx = store.tx();
            let node = tx.create();
            tx.set_children(NodeId::ROOT, &[node]);
            tx.edit::<nativeview_svg::Svg>(node).picture(Some(&pic));
            tx.commit_into(&mut ChangeSet::default());
        }

        let ssr = backend.render_ssr(&store);
        assert!(
            ssr.html.contains("<svg ") && ssr.html.contains("viewBox=\"0 0 24 24\""),
            "expected SvgWebSystem <svg>, got: {}",
            ssr.html
        );
    }

    #[test]
    fn registering_default_web_systems_twice_is_idempotent() {
        let mut reg = WebTableRegistry::new();
        register_default_web_systems(&mut reg);
        let len_once = reg.len();
        let mask_once = reg.registered_mask();

        register_default_web_systems(&mut reg);
        assert_eq!(reg.len(), len_once);
        assert_eq!(reg.registered_mask(), mask_once);
    }

    #[test]
    fn web_app_config_allows_opting_out_of_default_systems() {
        let minimal = WebAppConfig::new()
            .with_default_systems(false)
            .build_backend();
        assert!(minimal.table_registry().is_empty());

        let with_defaults = WebAppConfig::new().build_backend();
        #[cfg(any(
            feature = "web-html",
            feature = "web-accessibility",
            feature = "web-link",
            feature = "web-image",
            feature = "web-svg",
            feature = "web-motion",
            feature = "web-paint-effects",
            feature = "web-controls",
        ))]
        assert!(!with_defaults.table_registry().is_empty());
        let _ = with_defaults;
    }

    #[cfg(feature = "ssr")]
    #[test]
    fn web_app_config_render_html_emits_root_fragment() {
        let store = nativeview_store::NodeStore::new();
        let html = WebAppConfig::new()
            .with_default_systems(false)
            .render_html(&store);
        assert!(html.contains("<div"), "expected root HTML fragment, got: {html}");
    }
}
