//! Root Cove Splash -> Stacked Wallet showcase component.

use nativeview_motion::projection::LayoutGroup;
use nativeview_reactive::LocalSignal;
use nativeview_splash::{provide_splash, use_splash, SplashHandoff, SplashHandle};
use nativeview_ui::{Skin, Appearance, ThemeConfig, ThemeProvider};
use nativeview_view::{component, view, View};

use crate::cards::{HandoffMode, SplashNavTab, WalletCard, LAYOUT_GROUP_NAME};
use crate::home_view::home_screen;
use crate::launch::splash_screen;

/// Resolves the active [`SplashHandle`] and publishes it into context for the child views.
fn resolve_splash_handle() -> SplashHandle {
    let handle = use_splash();
    provide_splash(handle.clone());
    handle
}

/// Root interactive `view!` component orchestrating the Cove 3-card splash screen -> stacked
/// wallet home screen shared-element handoff via [`SplashHandoff`] and [`LayoutGroup`].
#[component]
pub fn CoveSplashApp() -> impl View {
    LayoutGroup::provide(LAYOUT_GROUP_NAME);
    let splash = resolve_splash_handle();

    let ready = LocalSignal::new(false);
    let selected_card = LocalSignal::new(WalletCard::Travel);
    let active_nav = LocalSignal::new(SplashNavTab::Home);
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
            ThemeConfig::new(Skin::Precision).resolve(appearance)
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
