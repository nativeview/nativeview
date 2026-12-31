//! One appearance update for the browser session, its reactive traits and any app module.

use nativeview_abi::{ColorScheme, NV_DIRECT_EVENT_FLAG_RETAINED};
use nativeview_backend_web_runtime::WebAppSession;
use nativeview_system_env::{EVENT_THEME_CHANGED, NV_MOD_SYSTEM_ENV_SERVICE_ID, ThemeSnapshot};

pub(crate) use nativeview_backend_web_runtime::WebAppearanceOverride as HostThemeOverride;

impl crate::WebAppDescriptor {
    pub(crate) fn host_theme_prop(&self, props: &[(String, String)]) -> Option<HostThemeOverride> {
        // A second scheme pin would hide live OS changes when the app returns to System.
        if self.owns_theme_prop { return None; }
        let scheme = props.iter().find(|(k, _)| k == "theme").and_then(|(_, v)| ColorScheme::parse(v));
        Some(std::cell::Cell::new((scheme, None)).into())
    }
}

pub(crate) fn resolve_theme(settings: &HostThemeOverride, mut theme: ThemeSnapshot) -> ThemeSnapshot {
    let (scheme, contrast) = settings.get();
    theme.color_scheme = scheme.or(theme.color_scheme);
    theme.contrast = contrast.unwrap_or(theme.contrast);
    theme
}

/// Stage both routes before submitting one frame. Plain reactive apps have no module to
/// interpret a direct event, while modules also consume the rest of the system snapshot.
pub(crate) fn stage_appearance(session: &mut WebAppSession, theme: ThemeSnapshot) -> bool {
    // Only browser media queries own the backend's MediaEnv.
    let app = session.app_mut();
    let mut dirty = theme.color_scheme.is_some_and(|scheme| app.set_color_scheme(scheme));
    dirty |= app.set_high_contrast(theme.contrast.is_high());
    dirty |= app.set_text_scale(theme.font_scale());
    dirty |= app.dispatch_direct_event(
        NV_MOD_SYSTEM_ENV_SERVICE_ID,
        EVENT_THEME_CHANGED,
        NV_DIRECT_EVENT_FLAG_RETAINED,
        &theme.to_repr_c_bytes(),
    );
    dirty
}

/// A scheme preference can change independently of a host-provided contrast override.
pub(crate) fn set_theme_prop(
    session: &mut WebAppSession,
    settings: &HostThemeOverride,
    value: &str,
    os: ThemeSnapshot,
) -> bool {
    let value = value.trim();
    let scheme = if value.eq_ignore_ascii_case("auto") || value.eq_ignore_ascii_case("system") {
        None
    } else if let Some(scheme) = ColorScheme::parse(value) {
        Some(scheme)
    } else {
        return false;
    };
    let (previous, contrast) = settings.get();
    settings.set((scheme, contrast));
    stage_appearance(session, resolve_theme(settings, os)) || previous != scheme
}
