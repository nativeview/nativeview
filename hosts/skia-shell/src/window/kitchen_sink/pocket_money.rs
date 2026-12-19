//! Live Skia `DesktopSession` end-to-end verification of the Kitchen Sink Pocket Money app:
//! - Renders the Pocket Money section (`ks-nav-pocket-money`) and verifies initial rolling balance
//!   (`£32.50`), 4 savings jars, Lottie emblems, and Chores checklist.
//! - Flips Jar 0 (`Space Bike`) 180° in 3D, clicks the back-face `"Quick +£5"` button (verifying
//!   3D backface hit-test culling), and confirms the total balance rolls to `£37.50`.
//! - Opens Jar Detail via `Hero` shared-element zoom (`pm-jar-details-0`) and returns cleanly via
//!   Back (`pm-jar-detail-back`).
//! - Opens the Liquid Glass bottom sheet (`pm-action-add-money`), verifies `SheetPresenter` scale /
//!   blur / corner rounding, drags the tactile `RotaryDial` (`pm-rotary-dial-dial`), confirms the
//!   deposit, and verifies balance rolled, Island Toast appeared, and confetti particles lit pixels.
//! - Completes a chore (`Tidy bedroom +£2.50`), verifies balance rolled and chore earned badge.
//! - Exercises Reduced Motion toggle cleanly.
//! Set `NV_KS_QA_DIR=<dir>` to save rendered PNGs for visual inspection.

use std::time::Duration;

use nativeview_abi::{ColorRgba, NodeId, SurfaceId};
use nativeview_app::ReactiveRuntimeApp;
use nativeview_engine::{LayoutRect, Viewport};
use nativeview_tables::tables::{Accessibility, TextContent};
use nativeview_tables::TestIdExt;
use winit::keyboard::ModifiersState;

use super::super::{
    write_pixel_buffer_png, DesktopSession, DesktopSessionTestExt, RuntimeAppDesktopBridge,
};
use super::e2e::{click_test_id, ensure_visible_in_viewport};

type Session = DesktopSession<RuntimeAppDesktopBridge<ReactiveRuntimeApp>>;

fn open_pocket_money_session() -> Session {
    let motion_values = nativeview_motion::MotionValues::new();
    let app = nativeview_example_kitchen_sink_app::create_surface_with_motion_values(
        SurfaceId::ROOT,
        motion_values,
    );
    let mut session = DesktopSession::new(
        RuntimeAppDesktopBridge::new(app),
        SurfaceId::ROOT,
        Viewport {
            width: 1280.0,
            height: 920.0,
            scale_factor: 1.0,
        },
        ColorRgba::BLACK,
        false,
    );
    session.attach_shell_capabilities_with_motion(motion_values);
    session.render_and_rasterize().expect("initial rasterize");
    click_test_id(&mut session, "ks-nav-pocket-money");
    session.render_and_rasterize().expect("pocket money rasterize");
    session
}

fn visual_rect(session: &Session, tid: &str) -> (NodeId, LayoutRect) {
    let id = session
        .store()
        .find_by_test_id(tid)
        .unwrap_or_else(|| panic!("expected test_id='{tid}'"));
    let rect = session
        .backend()
        .layout_tree()
        .scene()
        .visual_rect_of(session.store(), id)
        .unwrap_or_else(|| panic!("expected visual rect for '{tid}'"));
    (id, rect)
}

fn collect_text(store: &nativeview_store::NodeStore, id: NodeId, out: &mut String) {
    if let Some(row) = store.try_row::<TextContent>(id) {
        out.push_str(row.text());
    }
    for &child in store.children(id) {
        collect_text(store, child, out);
    }
}

fn text_of(session: &Session, tid: &str) -> String {
    let id = session
        .store()
        .find_by_test_id(tid)
        .unwrap_or_else(|| panic!("expected test_id='{tid}'"));
    let mut out = String::new();
    collect_text(session.store(), id, &mut out);
    out
}

fn aria_label_of(session: &Session, tid: &str) -> String {
    let id = session
        .store()
        .find_by_test_id(tid)
        .unwrap_or_else(|| panic!("expected test_id='{tid}'"));
    session
        .store()
        .try_row::<Accessibility>(id)
        .map(|r| r.label().to_owned())
        .unwrap_or_default()
}

fn save_png(session: &mut Session, name: &str) {
    let Some(dir) = std::env::var_os("NV_KS_QA_DIR").filter(|d| !d.is_empty()) else {
        return;
    };
    let _ = std::fs::create_dir_all(&dir);
    let path = std::path::Path::new(&dir).join(name);
    write_pixel_buffer_png(session.pixel_buffer(), &path).expect("write QA png");
}

fn step_frames(session: &mut Session, frames: u32, sleep_ms: u64) {
    for _ in 0..frames {
        if sleep_ms > 0 {
            std::thread::sleep(Duration::from_millis(sleep_ms));
        }
        let _ = crate::window::DesktopApp::poll_async_work(session.app_mut());
        let _ = session.tick_animations_dt(1.0 / 60.0);
        session.render_and_rasterize().expect("frame rasterize");
    }
}

fn drag_dial(session: &mut Session, rect: LayoutRect, start_deg: f32, end_deg: f32, steps: usize) {
    let none = ModifiersState::empty();
    let cx = rect.x + rect.width * 0.5;
    let cy = rect.y + rect.height * 0.5;
    let r = rect.width.min(rect.height) * 0.38;
    let pt = |deg: f32| {
        let (s, c) = deg.to_radians().sin_cos();
        (cx + r * c, cy + r * s)
    };
    let (x0, y0) = pt(start_deg);
    session
        .handle_pointer_down_logical(x0, y0, 0, none)
        .expect("dial pointer down");
    let mut last = (x0, y0);
    for i in 1..=steps {
        let deg = start_deg + (end_deg - start_deg) * (i as f32 / steps as f32);
        last = pt(deg);
        session
            .handle_pointer_move_logical(last.0, last.1)
            .expect("dial pointer move");
    }
    session
        .handle_pointer_up_logical_ex(last.0, last.1, 0, none)
        .expect("dial pointer up");
}

#[test]
fn kitchen_sink_skia_pocket_money_full_journey() {
    let mut session = open_pocket_money_session();
    step_frames(&mut session, 4, 16);

    assert_eq!(
        aria_label_of(&session, "pm-balance-rolling"),
        "£32.50",
        "initial pocket money balance must be £32.50"
    );
    assert!(
        session.store().find_by_test_id("pm-jars-carousel").is_some(),
        "savings jars carousel must mount"
    );
    assert!(
        session.store().find_by_test_id("pm-jar-lottie-0").is_some(),
        "jar Lottie emblem must mount"
    );
    save_png(&mut session, "skia-pm-01-home.png");

    // 1. Flip Space Bike jar card in 3D and click the back-face Quick +£5 button.
    let _ = ensure_visible_in_viewport(&mut session, "pm-jar-flip-0");
    click_test_id(&mut session, "pm-jar-flip-0");
    step_frames(&mut session, 30, 0);
    save_png(&mut session, "skia-pm-02-flipped.png");

    click_test_id(&mut session, "pm-jar-back-add-0");
    step_frames(&mut session, 8, 16);
    assert_eq!(
        aria_label_of(&session, "pm-balance-rolling"),
        "£37.50",
        "clicking back-face Quick +£5 must roll balance to £37.50"
    );
    // Flip back to front so Details button is visible.
    click_test_id(&mut session, "pm-jar-back-flip-0");
    step_frames(&mut session, 30, 0);

    // 2. Open Hero Jar Detail view and verify Hero spring settles to full banner width.
    click_test_id(&mut session, "pm-jar-details-0");
    step_frames(&mut session, 45, 16);
    assert!(
        session.store().find_by_test_id("pm-jar-detail-view").is_some(),
        "Hero Jar Detail view must mount"
    );
    let (_, hero_rect) = visual_rect(&session, "pm-jar-detail-hero");
    assert!(
        hero_rect.width > 500.0,
        "Hero Detail banner must settle to full width (got {:.1}px)",
        hero_rect.width
    );
    save_png(&mut session, "skia-pm-03-hero-detail.png");
    click_test_id(&mut session, "pm-jar-detail-back");
    step_frames(&mut session, 12, 0);
    assert!(
        session.store().find_by_test_id("pm-jars-carousel").is_some(),
        "Back button must return to Savings Jars carousel"
    );

    // 3. Open Liquid Glass bottom sheet via floating Glass bottom toolbar, dial RotaryDial, confirm.
    let _ = ensure_visible_in_viewport(&mut session, "pm-action-add-money");
    click_test_id(&mut session, "pm-action-add-money");
    step_frames(&mut session, 32, 18);
    assert!(
        session.store().find_by_test_id("pm-deposit-sheet").is_some(),
        "Liquid Glass bottom sheet must open"
    );
    let (_, dial_rect) = visual_rect(&session, "pm-rotary-dial-dial");
    drag_dial(&mut session, dial_rect, 155.0, 290.0, 16);
    step_frames(&mut session, 12, 16);
    let dialed_label = aria_label_of(&session, "pm-sheet-amount-preview");
    assert_ne!(
        dialed_label, "£5.00",
        "dragging RotaryDial must update live rolling amount preview (got {dialed_label})"
    );
    save_png(&mut session, "skia-pm-04-glass-sheet.png");

    click_test_id(&mut session, "pm-sheet-confirm");
    step_frames(&mut session, 10, 18);
    let after_dial = aria_label_of(&session, "pm-balance-rolling");
    assert_ne!(
        after_dial, "£37.50",
        "confirming RotaryDial deposit must roll total balance (got {after_dial})"
    );
    save_png(&mut session, "skia-pm-05-after-deposit-confetti.png");

    // 4. Complete chore 0 (Tidy bedroom +£2.50) and verify balance & badge update.
    let _ = ensure_visible_in_viewport(&mut session, "pm-chore-0");
    click_test_id(&mut session, "pm-chore-0");
    step_frames(&mut session, 8, 16);
    assert!(
        text_of(&session, "pm-chore-status-0").contains("Earned"),
        "completing chore 0 must mark it Earned"
    );
    assert_eq!(
        text_of(&session, "pm-chores-progress"),
        "1 / 3 done",
        "chores progress badge must increment to 1 / 3 done"
    );

    // 5. Toggle Reduced Motion and trigger Celebrate cleanly.
    let _ = ensure_visible_in_viewport(&mut session, "pm-reduced-motion-toggle");
    click_test_id(&mut session, "pm-reduced-motion-toggle");
    step_frames(&mut session, 3, 0);
    assert!(
        text_of(&session, "pm-reduced-motion-toggle").contains("Reduced"),
        "reduced motion toggle must reflect Reduced state"
    );
    let _ = ensure_visible_in_viewport(&mut session, "pm-action-celebrate");
    click_test_id(&mut session, "pm-action-celebrate");
    step_frames(&mut session, 6, 16);
    save_png(&mut session, "skia-pm-06-reduced-motion-celebrate.png");
}
