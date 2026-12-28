//! The Skia shell reports the Skia toolkit and exactly the table systems it registers, before
//! the app's first frame: `ADAPTIVE` keeps controls drawn, `NATIVE` gets the leaves Skia paints.

use nativeview_abi::SurfaceId;
use nativeview_app::ReactiveRuntimeApp;
use nativeview_interop::traits::{HostToolkit, RealizedTables};
use nativeview_store::{NodeStore, NvTable};
use nativeview_tables::TestIdExt;
use nativeview_ui::prelude::*;
use nativeview_ui::{ListOption, SelectValue};
use nativeview_view::{AnyView, Node};

use super::services_tests::DIRECT_REGISTRY_TEST_LOCK;
use super::{DesktopPreviewOptions, DesktopWindowHost};
use crate::services::SkiaHostServices;

fn select(test_id: &'static str) -> Select {
    Select::builder()
        .test_id(test_id)
        .options(vec![ListOption::new("en", "English"), ListOption::new("de", "Deutsch")])
        .value("en")
        .build()
}

fn native_select(store: &NodeStore, test_id: &str) -> bool {
    let node = store.find_by_test_id(test_id).expect(test_id);
    store.try_row::<<SelectValue as nativeview_store::TableValue>::Table>(node).is_some() && store.children(node).is_empty()
}

#[test]
fn skia_shell_reports_its_registered_tables_and_native_gets_only_those_leaves() {
    let _lock = DIRECT_REGISTRY_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let app = ReactiveRuntimeApp::from_view(SurfaceId::ROOT, || {
        Node::new().child(select("adaptive")).child(AnyView::new(
            PresentationPolicyProvider::builder()
                .policy(PresentationPolicy::NATIVE)
                .children(AnyView::new(select("native")))
                .build(),
        ))
    });
    let mut host = DesktopWindowHost::new_runtime_app_with_bridge(app, DesktopPreviewOptions::default(), SkiaHostServices::new())
        .expect("skia shell host");

    let session = host.session().expect("session");
    let registered = RealizedTables::from_keys(
        session.backend().table_registry().retained().order_slots().iter().map(|&s| nativeview_store::desc(s).key.0),
    );
    let traits = session.app().app().traits();
    assert_eq!(traits.peek::<HostToolkit>(), HostToolkit::Skia);
    assert_eq!(traits.peek::<RealizedTables>(), registered, "the report is the registry, nothing more or less");
    let select_key = <nativeview_select::Select as NvTable>::DESC.key.0;
    assert_eq!(registered.realizes(select_key), Some(true), "the shell registers the Skia select leaf");
    let cm_key = <nativeview_context_menu::ContextMenu as NvTable>::DESC.key.0;
    assert_eq!(
        registered.realizes(cm_key),
        Some(true),
        "skia-shell registers ContextMenuSkiaSystem with right-click, Shift+F10, and top-layer overlay paint hooks"
    );

    host.session_mut().expect("session").render_and_rasterize().expect("render");
    let store = host.session().expect("session").app().app().surface().store();
    assert!(!native_select(store, "adaptive"), "ADAPTIVE on Skia draws the select");
    assert!(native_select(store, "native"), "NATIVE gets the nv.select leaf Skia realizes");
}

#[test]
fn os_reduced_motion_reaches_the_apps_reduced_motion_trait() {
    use nativeview_interop::traits::ReducedMotion;
    use nativeview_system_env::ThemeSnapshot;

    let _lock = DIRECT_REGISTRY_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let app = ReactiveRuntimeApp::from_view(SurfaceId::ROOT, || Node::new().child(select("s")));
    let mut host = DesktopWindowHost::new_runtime_app_with_bridge(app, DesktopPreviewOptions::default(), SkiaHostServices::new())
        .expect("skia shell host");

    for os in [true, false] {
        let theme = ThemeSnapshot { reduced_motion: os, ..Default::default() };
        let _ = host.session_mut().expect("session").dispatch_host_event(&crate::services::theme_to_host_event(theme));
        assert_eq!(host.session().expect("session").app().app().traits().peek::<ReducedMotion>(), os, "declarative motion follows the OS preference");
    }
}
