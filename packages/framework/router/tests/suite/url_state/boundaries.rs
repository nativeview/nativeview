//! Screens that load or failed, inside of their frames.

use super::*;

#[test]
fn a_failed_page_leaves_every_frame_and_can_be_retried() {
    let fail = Rc::new(Cell::new(true));
    let retry: Slot<nativeview_reactive::ErrorBoundaryReset> = Rc::default();
    let frames = Rc::new(Cell::new(0));
    let (f, r, fr) = (Rc::clone(&fail), Rc::clone(&retry), Rc::clone(&frames));
    let mut surface = ReactiveSurface::new(SID, move || {
        let (f, r, fr) = (Rc::clone(&f), Rc::clone(&r), Rc::clone(&fr));
        RouterProvider::new(doc("a"), move |_: &App| {
            fr.set(fr.get() + 1);
            let (f, r) = (Rc::clone(&f), Rc::clone(&r));
            Node::new().child(Text("frame")).child(
                Outlet::nested(nested, move |_: &Page| {
                    if f.get() {
                        throw_ui_error("no such document");
                    }
                    Text("page")
                })
                .on_error(move |report, reset| {
                    r.borrow_mut().replace(reset);
                    Text(format!("failed: {}", report.message))
                }),
            )
        })
    });
    let _ = surface.reconcile(FrameId(1));
    let texts = live_texts(surface.store());
    assert!(texts.iter().any(|t| t == "frame") && texts.iter().any(|t| t.contains("no such document")), "{texts:?}");
    fail.set(false);
    let reset = retry.borrow().clone().unwrap();
    surface.runtime().run(|| reset.reset());
    let _ = surface.reconcile(FrameId(2));
    let texts = live_texts(surface.store());
    assert!(texts.iter().any(|t| t == "page"), "{texts:?}");
    assert_eq!(frames.get(), 1);
}

#[test]
fn a_page_that_loads_shows_so_inside_its_frame() {
    let guard: Slot<nativeview_reactive::SuspendGuard> = Rc::default();
    let g = Rc::clone(&guard);
    let mut surface = ReactiveSurface::new(SID, move || {
        let g = Rc::clone(&g);
        RouterProvider::new(doc("a"), move |_: &App| {
            let g = Rc::clone(&g);
            Node::new().child(Text("frame")).child(
                Outlet::nested(nested, move |_: &Page| {
                    let ctx = nativeview_reactive::try_use_context::<nativeview_reactive::SuspenseContext>().unwrap();
                    g.borrow_mut().replace(ctx.suspend());
                    Text("page")
                })
                .loading(|| Text("loading")),
            )
        })
    });
    let _ = surface.reconcile(FrameId(1));
    let shown = |s: &ReactiveSurface| {
        let store = s.store();
        let mut out: Vec<String> = store
            .live_nodes()
            .filter(|&n| store.is_connected(n))
            .filter_map(|n| store.try_row::<nativeview_tables::tables::TextContent>(n).map(|t| t.text().to_owned()))
            .collect();
        out.sort();
        out
    };
    assert_eq!(shown(&surface), ["frame", "loading"]);
    surface.runtime().run(|| drop(guard.borrow_mut().take()));
    let _ = surface.reconcile(FrameId(2));
    assert_eq!(shown(&surface), ["frame", "page"]);
}
