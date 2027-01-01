//! The docking workspace of the kitchen sink on Skia, with real pointer and key input: the preview is where the panel
//! then is, Escape ends a drag, dividers fold and open a group, the keyboard alone does all of it, and panels keep their
//! scroll position.
//!
//! Set `NV_KS_QA_DIR=<dir>` to write rendered PNGs for visual inspection.

use nativeview_abi::{ColorRgba, SurfaceId};
use nativeview_app::ReactiveRuntimeApp;
use nativeview_engine::{LayoutRect, Viewport};
use nativeview_tables::TestIdExt;
use nativeview_tables::tables::{Display, Layout, Visibility, Visual};
use winit::keyboard::ModifiersState;

use super::super::{DesktopSession, DesktopSessionTestExt, RuntimeAppDesktopBridge, write_pixel_buffer_png};
use super::e2e::{click_test_id, ensure_visible_in_viewport};

type Session = DesktopSession<RuntimeAppDesktopBridge<ReactiveRuntimeApp>>;

fn open(is_light: bool) -> Session {
    let motion_values = nativeview_motion::MotionValues::new();
    let app = nativeview_example_kitchen_sink_app::create_surface_with_motion_values(SurfaceId::ROOT, motion_values);
    let mut session = DesktopSession::new(
        RuntimeAppDesktopBridge::new(app),
        SurfaceId::ROOT,
        Viewport { width: 1280.0, height: 900.0, scale_factor: 1.0 },
        ColorRgba::BLACK,
        false,
    );
    session.attach_shell_capabilities_with_motion(motion_values);
    session.render_and_rasterize().expect("first frame");
    if is_light {
        for button in ["ks-workbench-toggle", "ks-theme-toggle", "ks-workbench-toggle"] {
            click_test_id(&mut session, button);
        }
    }
    click_test_id(&mut session, "ks-nav-layout");
    let _ = ensure_visible_in_viewport(&mut session, "ks-dock-card");
    session.render_and_rasterize().expect("layout section");
    session
}

/// Where a part of the dock is, unless it is hidden.
fn rect(session: &Session, part: &str) -> Option<LayoutRect> {
    let store = session.store();
    let id = store.find_by_test_id(&format!("ks-dock{part}"))?;
    if store.try_row::<Layout>(id).is_some_and(|layout| layout.display() == Display::None) {
        return None;
    }
    if store.try_row::<Visual>(id).is_some_and(|visual| visual.visibility() == Visibility::Hidden) {
        return None;
    }
    session.backend().layout_tree().scene().visual_rect_of(store, id)
}

fn middle(session: &Session, part: &str) -> (f32, f32) {
    let rect = rect(session, part).expect(part);
    (rect.x + rect.width * 0.5, rect.y + rect.height * 0.5)
}

fn drag(session: &mut Session, from: (f32, f32), through: &[(f32, f32)]) {
    let none = ModifiersState::empty();
    session.handle_pointer_down_logical(from.0, from.1, 0, none).expect("down");
    let mut last = from;
    for &to in through {
        for step in 1..=5 {
            let by = step as f32 / 5.0;
            let (x, y) = (last.0 + (to.0 - last.0) * by, last.1 + (to.1 - last.1) * by);
            session.handle_pointer_move_logical(x, y).expect("move");
        }
        last = to;
    }
    session.render_and_rasterize().expect("frame of the drag");
}

fn let_go(session: &mut Session, at: (f32, f32)) {
    session.handle_pointer_up_logical_ex(at.0, at.1, 0, ModifiersState::empty()).expect("up");
    session.render_and_rasterize().expect("frame after the drag");
}

fn key(session: &mut Session, key: &str) {
    session.handle_keydown(key, false, false, false, false).expect("key");
    session.render_and_rasterize().expect("frame after the key");
}

fn save(session: &mut Session, name: &str) {
    let Some(dir) = std::env::var_os("NV_KS_QA_DIR").filter(|dir| !dir.is_empty()) else {
        return;
    };
    session.render_and_rasterize().expect("rasterize");
    let _ = std::fs::create_dir_all(&dir);
    let path = std::path::Path::new(&dir).join(format!("skia-dock-{name}.png"));
    write_pixel_buffer_png(session.pixel_buffer(), &path).expect("write");
}

#[track_caller]
fn assert_near(a: f32, b: f32) {
    assert!((a - b).abs() < 1.5, "{a} is not {b}");
}

#[test]
fn kitchen_sink_skia_dock_with_the_pointer() {
    let mut s = open(false);
    save(&mut s, "start");
    let body = rect(&s, "-panel-2-0").expect("message");
    let center = (body.x + body.width * 0.5, body.y + body.height * 0.5);
    let dock = rect(&s, "").expect("dock");
    let sides = [
        ("left", (body.x + 10.0, center.1)),
        ("right", (body.x + body.width - 24.0, center.1)),
        ("top", (center.0, body.y + 10.0)),
        ("bottom", (center.0, body.y + body.height - 10.0)),
        ("center", center),
        ("swap", (center.0, body.y + body.height * 0.68)),
        ("edge", (dock.x + dock.width * 0.5, dock.y + dock.height - 6.0)),
    ];
    for (name, place) in sides {
        let tab = middle(&s, "-tab-3-0");
        drag(&mut s, tab, &[place]);
        assert!(rect(&s, "-drop-preview").is_some(), "{name}");
        save(&mut s, &format!("preview-{name}"));
        key(&mut s, "Escape");
        assert!(rect(&s, "-drop-preview").is_none(), "Escape: {name}");
        let_go(&mut s, place);
        assert!(rect(&s, "-tab-4-0").is_none(), "nothing has moved: {name}");
    }
    let tab = middle(&s, "-tab-3-0");
    let right = sides[1].1;
    drag(&mut s, tab, &[sides[0].1, right]);
    let preview = rect(&s, "-drop-preview").expect("preview");
    let_go(&mut s, right);
    let (header, panel) = (rect(&s, "-group-4").expect("header"), rect(&s, "-panel-4-0").expect("panel"));
    assert_near(preview.x, header.x);
    assert_near(preview.width, panel.width);
    assert_near(preview.y, header.y);
    assert_near(preview.height, header.height + panel.height);
    save(&mut s, "dropped");

    let (dock, bar) = (rect(&s, "").expect("dock"), middle(&s, "-divider-1"));
    drag(&mut s, bar, &[(dock.x + 50.0, bar.1)]);
    assert_near(rect(&s, "-group-1").expect("spine").width, 44.0);
    save(&mut s, "folded");
    let_go(&mut s, (dock.x + 50.0, bar.1));
    click_test_id(&mut s, "ks-dock-spine-1");
    s.render_and_rasterize().expect("frame");
    assert_near(middle(&s, "-divider-1").0, bar.0);

    click_test_id(&mut s, "ks-dock-maximize-2");
    s.render_and_rasterize().expect("frame");
    assert_near(rect(&s, "-group-2").expect("maximized").width, dock.width);
    save(&mut s, "maximized");
}

#[test]
fn kitchen_sink_skia_dock_with_the_keyboard_from_right_to_left_light_and_narrow() {
    let mut s = open(true);
    click_test_id(&mut s, "ks-dock-tab-2-0");
    key(&mut s, "ArrowRight");
    s.render_and_rasterize().expect("frame");
    assert!(rect(&s, "-panel-2-1").is_some() && rect(&s, "-panel-2-0").is_none(), "the next tab");
    key(&mut s, " ");
    assert!(rect(&s, "-drop-preview").is_some(), "lifted");
    key(&mut s, "ArrowRight");
    save(&mut s, "keyboard");
    key(&mut s, "Enter");
    assert!(rect(&s, "-drop-preview").is_none());
    assert!(rect(&s, "-tab-4-0").is_some(), "dropped");
    key(&mut s, " ");
    assert!(rect(&s, "-drop-preview").is_some(), "the focus went along");
    key(&mut s, "Escape");

    click_test_id(&mut s, "ks-dock-reset");
    click_test_id(&mut s, "ks-dock-rtl");
    s.render_and_rasterize().expect("frame");
    let (dock, inbox) = (rect(&s, "").expect("dock"), rect(&s, "-panel-1-0").expect("inbox"));
    assert_near(inbox.x + inbox.width, dock.x + dock.width);
    let tab = middle(&s, "-tab-3-0");
    drag(&mut s, tab, &[(inbox.x + 10.0, inbox.y + inbox.height * 0.5)]);
    assert_near(rect(&s, "-drop-preview").expect("preview").x, inbox.x);
    save(&mut s, "rtl");

    let mut narrow = open(false);
    narrow.resize(390, 844, 1.0).expect("resize");
    let _ = ensure_visible_in_viewport(&mut narrow, "ks-dock-card");
    narrow.render_and_rasterize().expect("narrow");
    save(&mut narrow, "narrow");
    let dock = rect(&narrow, "").expect("dock");
    let inbox = rect(&narrow, "-panel-1-0").expect("inbox");
    assert!(dock.width <= 390.0 && inbox.width >= 100.0, "{dock:?} {inbox:?}");
}
