//! Every `nv_policy!` family (`nativeview_abi::policy`) `nv codegen abi` renders for its consumers.
//!
//! Core `nativeview-codegen` stays module-free, so the registry lives here, where tools may link
//! pure-spec modules. `nativeview-arch-invariants` derives its `[INV:host-policy-single-source]`
//! manifest and per-consumer read check from the same list.

use nativeview_abi::policy::Policy;

/// The registered policy families.
pub const POLICIES: &[&Policy] = &[
    &nativeview_abi::runtime::PRESS_POLICY,
    &nativeview_abi::runtime::GESTURE_POLICY,
    &nativeview_abi::runtime::VIEW_PREALLOC_POLICY,
    &nativeview_abi::runtime::DISPLAY_CORNERS_POLICY,
    &nativeview_image::policy::IMAGE_CACHE_POLICY,
    &nativeview_image::policy::IMAGE_RESPONSIVE_POLICY,
    &nativeview_linking::contract::DEEP_LINK_POLICY,
    &nativeview_media_picker::policy::MEDIA_PICKER_POLICY,
    &nativeview_app_scene::policy::APP_SCENE_POLICY,
    &nativeview_app_scene::policy::APP_SCENE_SURFACE_POLICY,
    &nativeview_webview::policy::WEBVIEW_POLICY,
    &nativeview_webview::policy::WEBVIEW_EMBED_POLICY,
    &nativeview_video::policy::VIDEO_POLICY,
    &nativeview_camera::policy::CAMERA_POLICY,
    &nativeview_camera::policy::CAMERA_BARCODE_POLICY,
    &nativeview_clipboard::contract::CLIPBOARD_POLICY,
    &nativeview_glass::policy::GLASS_POLICY,
    &nativeview_glass::policy::GLASS_OPTICS_POLICY,
    &nativeview_glass::policy::GLASS_LENS_POLICY,
    &nativeview_glass::policy::GLASS_DISPLACEMENT_POLICY,
    &nativeview_haptics::policy::HAPTICS_WEB_POLICY,
    &nativeview_http::policy::HTTP_POLICY,
    &nativeview_native_component::policy::NATIVE_COMPONENT_POLICY,
    &nativeview_notifications::contract::NOTIFICATIONS_POLICY,
    &nativeview_button::policy::BUTTON_POLICY,
    &nativeview_checkbox::policy::CHECKBOX_POLICY,
    &nativeview_color_picker::policy::COLOR_PICKER_POLICY,
    &nativeview_context_menu::policy::CONTEXT_MENU_POLICY,
    &nativeview_context_menu::policy::CONTEXT_MENU_PANEL_POLICY,
    &nativeview_context_menu::CONTEXT_MENU_WIRE_POLICY,
    &nativeview_date_picker::policy::DATE_PICKER_POLICY,
    &nativeview_lottie::policy::LOTTIE_POLICY,
    &nativeview_lottie::policy::LOTTIE_FORMAT_POLICY,
    &nativeview_particles::policy::PARTICLES_POLICY,
    &nativeview_progress::policy::PROGRESS_POLICY,
    &nativeview_segmented_control::policy::SEGMENTED_CONTROL_POLICY,
    &nativeview_select::policy::SELECT_POLICY,
    &nativeview_shader::policy::SHADER_POLICY,
    &nativeview_share::contract::SHARE_POLICY,
    &nativeview_slider::policy::SLIDER_POLICY,
    &nativeview_splash::contract::SPLASH_POLICY,
    &nativeview_splash::contract::SPLASH_EXIT_KIND_POLICY,
    &nativeview_stepper::policy::STEPPER_POLICY,
    &nativeview_text_input::controlled::TEXT_INPUT_CONTROLLED_POLICY,
    &nativeview_text_input::conversation::TEXT_INPUT_CONVERSATION_POLICY,
    &nativeview_text_input::selection::TEXT_INPUT_SELECTION_POLICY,
    &nativeview_text_input::spans::TEXT_INPUT_SPANS_POLICY,
    &nativeview_time_picker::policy::TIME_PICKER_POLICY,
    &nativeview_toggle::policy::TOGGLE_POLICY,
    &nativeview_updater::policy::UPDATER_POLICY,
    &nativeview_web_auth::contract::WEB_AUTH_POLICY,
];

/// The registered families `nv codegen abi` renders beyond the core ABI files: every family but
/// the `nativeview_abi::runtime::CORE_POLICIES` that ride with `generate_all_abi_files` (module
/// families such as `app-scene` render next to their module).
pub fn rendered_policies() -> Vec<&'static Policy> {
    let in_core = |p: &Policy| nativeview_abi::runtime::CORE_POLICIES.iter().any(|c| c.family == p.family);
    POLICIES.iter().copied().filter(|p| !in_core(p)).collect()
}

#[cfg(test)]
mod tests {
    use nativeview_abi::policy::PolicyHome;

    use super::*;

    /// Every registered family renders exactly once: either with the core ABI files
    /// (`CORE_POLICIES`, all core-homed and registered here) or through [`rendered_policies`].
    #[test]
    fn every_registered_policy_renders_exactly_once() {
        let core = nativeview_abi::runtime::CORE_POLICIES;
        for c in core {
            assert!(matches!(c.home, PolicyHome::Core), "{} is in CORE_POLICIES but not core-homed", c.family);
            assert!(POLICIES.iter().any(|p| p.family == c.family), "{} is not registered", c.family);
        }
        let rendered = rendered_policies();
        assert!(rendered.iter().all(|p| core.iter().all(|c| c.family != p.family)));
        assert_eq!(rendered.len() + core.len(), POLICIES.len());
        // A family a module declares renders next to that module, never with the core ABI files.
        assert!(rendered.iter().any(|p| p.family == "app-scene" && matches!(p.home, PolicyHome::Module("app-scene"))));
    }
}
