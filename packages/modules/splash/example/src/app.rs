//! Root Cove Splash -> Stacked Wallet showcase component.

use std::sync::Arc;

use nativeview_app::use_direct_host;
use nativeview_motion::projection::LayoutGroup;
use nativeview_reactive::LocalSignal;
use nativeview_splash::{
    provide_splash, try_use_splash, use_splash, DirectSplashClient, SplashHandoff, SplashHandle,
};
use nativeview_ui::{AppBrand, Appearance, ThemeConfig, ThemeProvider};
use nativeview_view::{component, view, View};

use crate::cards::{HandoffMode, NavTab, WalletCard, LAYOUT_GROUP_NAME};
use crate::home_view::home_screen;
use crate::splash_view::splash_screen;

/// Resolves the active [`SplashHandle`] from reactive context, Direct-FFI host ops, or a no-op
/// fallback, publishing it into context when resolved via Direct-FFI.
fn resolve_splash_handle() -> SplashHandle {
    if let Some(existing) = try_use_splash() {
        return existing;
    }
    let host = use_direct_host();
    if let Some(env) = host.peek_env() {
        // SAFETY: `env` stays valid until the host unbinds via `bind_direct_host(None)`.
        let client = unsafe { DirectSplashClient::from_env(env, Arc::clone(host.local_async())) };
        if let Some(client) = client {
            let handle = SplashHandle::new(Arc::new(client));
            provide_splash(handle.clone());
            return handle;
        }
    }
    use_splash()
}

/// Root interactive `view!` component orchestrating the Cove 3-card splash screen -> stacked
/// wallet home screen shared-element handoff via [`SplashHandoff`] and [`LayoutGroup`].
#[component]
pub fn CoveSplashApp() -> impl View {
    LayoutGroup::provide(LAYOUT_GROUP_NAME);
    let splash = resolve_splash_handle();

    let ready = LocalSignal::new(false);
    let selected_card = LocalSignal::new(WalletCard::Travel);
    let active_nav = LocalSignal::new(NavTab::Home);
    let dark_mode = LocalSignal::new(false);
    let handoff_mode = LocalSignal::new(HandoffMode::Instant);

    let splash_for_home = splash.clone();

    view! {
        ThemeProvider(theme: move || {
            let appearance = if dark_mode.get() {
                Appearance::DARK
            } else {
                Appearance::LIGHT
            };
            ThemeConfig::new(AppBrand::Default).resolve(appearance)
        }) {
            {SplashHandoff::new(
                ready,
                move |metrics| splash_screen(metrics, ready, dark_mode, handoff_mode),
                move || {
                    home_screen(
                        splash_for_home.clone(),
                        ready,
                        selected_card,
                        active_nav,
                        dark_mode,
                        handoff_mode,
                    )
                },
            )
            .with_splash(splash)}
        }
    }
}
