//! `WebAppSession` reports the browser DOM toolkit and exactly the tables its backend registered,
//! before the first frame and again whenever the backend is replaced.

use nativeview_backend_web::WebTableSystem;
use nativeview_interop::traits::{HostToolkit, RealizedTables};
use nativeview_store::{NvTable, TableSlot};

use super::*;

macro_rules! leaf_tables {
    ($($table:ident $sys:ident $name:tt),* $(,)?) => {$(
        #[derive(NvTable)]
        #[nv_table(name = $name, storage = "sparse")]
        #[allow(dead_code)]
        struct $table {
            #[effect(paint)]
            value: u32,
        }
        struct $sys;
        impl WebTableSystem for $sys {
            fn slot(&self) -> TableSlot {
                $table::slot()
            }
        }
    )*};
}

leaf_tables! {
    LeafA SysA "nv.test.web_env_a",
    LeafB SysB "nv.test.web_env_b",
    LeafC SysC "nv.test.web_env_c",
}

/// The environment the session's app received, and the keys its backend registered.
#[expect(clippy::disallowed_methods, reason = "test reads the concrete reactive app behind the session")]
fn reported(session: &WebAppSession) -> (HostToolkit, RealizedTables, RealizedTables) {
    let app = session.app().as_any().downcast_ref::<ReactiveWebApp>().expect("reactive app");
    let registered = session.backend().table_registry().order_slots().iter().map(|&s| nativeview_store::desc(s).key.0);
    (app.traits().peek::<HostToolkit>(), app.traits().peek::<RealizedTables>(), RealizedTables::from_keys(registered))
}

fn keys(tables: &[u64]) -> RealizedTables {
    RealizedTables::from_keys(tables.iter().copied())
}

#[test]
fn session_reports_the_dom_toolkit_and_its_registered_tables_before_the_first_frame() {
    let mut backend = WebBackend::new();
    backend.register_table_system(SysB);
    let surface = ReactiveSurface::new(SurfaceId::ROOT, || ());
    let session = WebAppSession::new_reactive_surface(
        SurfaceId::ROOT,
        surface,
        |r| {
            r.register(SysA);
        },
        backend,
        Viewport::default(),
    );
    assert_eq!(session.frame_id(), FrameId::ZERO);
    let (toolkit, realized, registered) = reported(&session);
    assert_eq!(toolkit, HostToolkit::WebDom);
    assert_eq!(realized, registered, "the report is the registry, nothing more or less");
    assert_eq!(realized, keys(&[LeafA::DESC.key.0, LeafB::DESC.key.0]));
}

#[test]
fn replacing_the_backend_reports_the_new_registry() {
    let mut backend = WebBackend::new();
    backend.register_table_system(SysB);
    let surface = ReactiveSurface::new(SurfaceId::ROOT, || ());
    let mut session = WebAppSession::new_reactive_surface(
        SurfaceId::ROOT,
        surface,
        |r| {
            r.register(SysA);
        },
        backend,
        Viewport::default(),
    );
    let mut hydrating = WebBackend::new();
    hydrating.register_table_system(SysC);
    session.replace_backend_with_viewport(hydrating, Viewport::default());
    let (toolkit, realized, registered) = reported(&session);
    assert_eq!(toolkit, HostToolkit::WebDom);
    assert_eq!(realized, registered);
    assert_eq!(realized, keys(&[LeafA::DESC.key.0, LeafC::DESC.key.0]), "SysB left with the old backend");
}
