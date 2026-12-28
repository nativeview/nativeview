//! The Rust quickstart in the App Scene guide.

// #region quickstart
use nativeview_app_scene::{
    AppPresence, AppProgress, AppSceneBackend, MemoryAppScene, ScreenRect, Size2f, SurfaceOpenSpec,
};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let scene = MemoryAppScene::new();

    // Run as an accessory process until a primary or secondary window opens.
    scene.set_app_presence(AppPresence::Adaptive)?;
    scene.set_app_badge(Some("2".into()))?;

    // Open a singleton Settings window (re-opening returns the same surface ID).
    let settings_id = scene.open_surface(SurfaceOpenSpec::secondary_singleton(
        "settings", "Settings", 680.0, 480.0,
    ))?;
    assert_eq!(scene.effective_presence(), AppPresence::Standard);

    // Toggle a transient flyout anchored to status item #1.
    let flyout_spec = SurfaceOpenSpec::status_flyout(
        "popover",
        1,
        Some(ScreenRect::new(1380.0, 0.0, 28.0, 25.0)),
        Size2f::new(340.0, 480.0),
    );
    let flyout_id = scene.toggle_surface(flyout_spec.clone())?.expect("flyout opened");
    assert_ne!(flyout_id, settings_id);

    // Query connected displays and logical work areas.
    let displays = scene.list_displays()?;
    assert!(!displays.is_empty());

    // A transfer can start before its total size is known.
    scene.set_app_progress(AppProgress::Indeterminate)?;
    scene.set_app_progress(AppProgress::Normal(45))?;
    scene.set_app_progress(AppProgress::Clear)?;

    // Closing the window returns Adaptive presence to Accessory.
    scene.close_surface(settings_id, true)?;
    assert_eq!(scene.effective_presence(), AppPresence::Accessory);
    Ok(())
}
// #endregion quickstart

#[test]
fn app_scene_quickstart() -> Result<(), Box<dyn std::error::Error>> {
    main()
}
