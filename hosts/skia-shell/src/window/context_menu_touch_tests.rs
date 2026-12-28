//! A finger over context menus in the Skia shell: the long press opens the menu (the `nv.context_menu`
//! popup this host paints, or the `Custom` one made of scene nodes), and the same contact drags onto
//! a row or an accessory control and activates it on release.

use std::sync::{Arc, Mutex};

use nativeview_abi::SurfaceId;
use nativeview_app::ReactiveRuntimeApp;
use nativeview_backend_skia_desktop::pointer::TouchPhase::{Cancelled, Ended, Moved, Started};
use nativeview_backend_skia_desktop::RuntimeAppDesktopBridge;
use nativeview_context_menu::{ContextMenuSpec, MenuAction};
use nativeview_style::TypedStyle;
use nativeview_tables::TestIdExt;
use nativeview_ui::primitives::context_menu::{Accessory, Content, Item, Root, Trigger};
use nativeview_ui::PresentationPolicy;
use nativeview_view::{table_fn, AnyView, ChildrenFn, ModifierList, Node, Text};

use super::services_tests::DIRECT_REGISTRY_TEST_LOCK;
use super::{DesktopPreviewOptions, DesktopWindowHost};
use crate::services::SkiaHostServices;

const FINGER: u64 = 7;
const SECOND: u64 = 8;

type Log = Arc<Mutex<Vec<String>>>;

struct Fx {
    host: DesktopWindowHost<RuntimeAppDesktopBridge<ReactiveRuntimeApp>>,
    log: Log,
    now_ms: u64,
    at: (f32, f32),
}

/// A trigger with two rows ("Pin", "Delete") and a "like" accessory above the menu.
fn view(presentation: PresentationPolicy, log: &Log) -> impl nativeview_view::View + use<> {
    let push = |log: &Log| {
        let log = Arc::clone(log);
        move |what: &str| log.lock().unwrap().push(what.to_owned())
    };
    let (act, like, rows, open) = (push(log), log.clone(), log.clone(), push(log));
    let spec = ContextMenuSpec::new(vec![MenuAction::new(1, "Pin").into(), MenuAction::new(2, "Delete").into()]);
    let size = |w: f32, h: f32| TypedStyle::new().width_px(w).height_px(h);
    Node::new().style(size(640.0, 480.0).padding_x(200.0).padding_y(200.0)).child(
        Root::builder()
            .presentation(presentation)
            .spec(spec)
            .on_action(move |id| act(&format!("act:{id}")))
            .on_did_open(move |()| open("open"))
            .children(AnyView::new((
                Trigger::builder()
                    .test_id("trigger")
                    .nv_style(size(140.0, 44.0))
                    .children(AnyView::new(Text("Hold me")))
                    .build(),
                Accessory::builder()
                    .nv_style(size(80.0, 36.0))
                    .children(ChildrenFn::new(move || {
                        let like = Arc::clone(&like);
                        AnyView::new(
                            Node::new()
                                .test_id("like")
                                .style(size(40.0, 36.0))
                                .with(ModifierList::new().with(table_fn(|tx, node| {
                                    tx.edit::<nativeview_tables::tables::Interaction>(node).focusable(true);
                                })))
                                .on_press(move |_| like.lock().unwrap().push("like".to_owned())),
                        )
                    }))
                    .build(),
                Content::builder()
                    .test_id("content")
                    .nv_style(size(200.0, 100.0))
                    .children(ChildrenFn::new(move || {
                        let row = |id: &'static str| {
                            let log = Arc::clone(&rows);
                            Item::builder()
                                .test_id(id)
                                .nv_style(TypedStyle::new().width_px(200.0).height_px(50.0))
                                .on_select(move |()| log.lock().unwrap().push(id.to_owned()))
                                .children(AnyView::new(Text(id)))
                                .build()
                        };
                        AnyView::new((row("pin"), row("delete")))
                    }))
                    .build(),
            )))
            .build(),
    )
}

impl Fx {
    fn new(presentation: PresentationPolicy) -> Self {
        let log = Log::default();
        let for_app = Arc::clone(&log);
        let app = ReactiveRuntimeApp::from_view(SurfaceId::ROOT, move || view(presentation, &for_app));
        let opts = DesktopPreviewOptions { width: 640.0, height: 480.0, scale_factor: 1.0, show_hud: false, ..Default::default() };
        let mut host = DesktopWindowHost::new_runtime_app_with_bridge(app, opts, SkiaHostServices::new()).expect("host");
        host.session_mut().expect("session").render_and_rasterize().expect("initial render");
        let mut f = Self { host, log, now_ms: 1_000, at: (0.0, 0.0) };
        f.at = f.center("trigger");
        f
    }

    fn center(&self, test_id: &str) -> (f32, f32) {
        let id = self.host.session().expect("session").store().find_by_test_id(test_id).expect("mounted");
        let r = self.host.session().expect("session").layout_of(id).expect("laid out");
        (r.x + r.width * 0.5, r.y + r.height * 0.5)
    }

    fn touch(&mut self, phase: nativeview_backend_skia_desktop::pointer::TouchPhase, id: u64, (x, y): (f32, f32)) {
        self.host.session_mut().expect("session").handle_touch_logical(phase, id, x, y, None).expect("touch");
    }

    fn wait(&mut self, ms: u64) {
        self.now_ms += ms;
        let _ = self.host.session_mut().expect("session").tick_demand_dt(ms as f32 / 1_000.0, self.now_ms, false);
    }

    /// The finger rests on the trigger until the menu is open.
    fn hold(&mut self) {
        let at = self.at;
        self.touch(Started, FINGER, at);
        self.wait(16);
        self.wait(520);
        assert_eq!(self.take(), ["open"], "the long press opens the menu");
    }

    fn take(&mut self) -> Vec<String> {
        std::mem::take(&mut *self.log.lock().unwrap())
    }

    /// Drags from the trigger towards `to` in steps.
    fn drag(&mut self, to: (f32, f32)) {
        let from = self.at;
        for i in 1..=8 {
            let t = i as f32 / 8.0;
            self.touch(Moved, FINGER, (from.0 + (to.0 - from.0) * t, from.1 + (to.1 - from.1) * t));
        }
    }

    fn popup_open(&self) -> bool {
        self.host.session().expect("session").has_open_transient_overlay()
    }

    /// The point of the painted popup that answers `want` to a scrub.
    fn popup_point(&self, want: impl Fn(nativeview_abi::ScrubTarget) -> bool) -> (f32, f32) {
        for y in (0..480).step_by(4) {
            for x in (0..640).step_by(4) {
                let p = (x as f32, y as f32);
                if self.host.session().expect("session").transient_overlay_target(p.0, p.1).is_some_and(&want) {
                    return (p.0 + 3.0, p.1 + 3.0);
                }
            }
        }
        panic!("no such target in the popup");
    }
}

fn is_row(t: nativeview_abi::ScrubTarget) -> bool {
    matches!(t, nativeview_abi::ScrubTarget::Host(_))
}

#[test]
fn a_finger_opens_the_popup_and_goes_on_to_a_row_or_an_accessory() {
    let _lock = DIRECT_REGISTRY_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut f = Fx::new(PresentationPolicy::NATIVE);

    f.hold();
    let row = f.popup_point(is_row);
    f.drag(row);
    assert!(f.take().is_empty(), "nothing runs before the release");
    f.touch(Ended, FINGER, row);
    assert_eq!(f.take(), ["act:1"]);
    assert!(!f.popup_open());

    f.hold();
    let button = f.host.session().expect("session").store().find_by_test_id("like").expect("mounted");
    let like = f.popup_point(|t| t == nativeview_abi::ScrubTarget::Node(button));
    f.drag(like);
    f.touch(Ended, FINGER, like);
    assert_eq!(f.take(), ["like"]);
}

#[test]
fn a_popup_finger_that_picks_nothing_leaves_it_open_and_the_next_tap_works() {
    let _lock = DIRECT_REGISTRY_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut f = Fx::new(PresentationPolicy::NATIVE);
    let at = f.at;

    f.hold();
    f.touch(Ended, FINGER, at);
    assert!(f.popup_open() && f.take().is_empty(), "a still finger activates nothing");

    let row = f.popup_point(is_row);
    f.touch(Started, FINGER, row);
    f.touch(Ended, FINGER, row);
    assert_eq!(f.take(), ["act:1"], "a tap on a row is a tap");

    for second_finger in [false, true] {
        f.hold();
        let row = f.popup_point(is_row);
        f.drag(row);
        if second_finger {
            f.touch(Started, SECOND, (620.0, 460.0));
            f.touch(Ended, SECOND, (620.0, 460.0));
            f.touch(Ended, FINGER, row);
        } else {
            f.touch(Cancelled, FINGER, row);
        }
        assert!(f.popup_open() && f.take().is_empty(), "second finger: {second_finger}");
        f.touch(Started, FINGER, (620.0, 460.0));
        f.touch(Ended, FINGER, (620.0, 460.0));
        assert!(!f.popup_open(), "a tap outside dismisses");
    }

    // Moving first is no long press.
    f.touch(Started, FINGER, at);
    f.wait(16);
    f.touch(Moved, FINGER, (at.0 + 40.0, at.1));
    f.wait(600);
    assert!(!f.popup_open());
    f.touch(Ended, FINGER, (at.0 + 40.0, at.1));
}

#[test]
fn a_finger_goes_on_into_the_custom_menu() {
    let _lock = DIRECT_REGISTRY_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    for target in ["pin", "delete", "like"] {
        let mut f = Fx::new(PresentationPolicy::CUSTOM);
        f.hold();
        f.wait(16);
        let to = f.center(target);
        f.drag(to);
        assert!(f.take().is_empty(), "nothing runs before the release");
        f.touch(Ended, FINGER, to);
        assert_eq!(f.take(), [target]);
    }

    let mut f = Fx::new(PresentationPolicy::CUSTOM);
    f.hold();
    let at = f.at;
    f.touch(Ended, FINGER, at);
    f.wait(16);
    assert!(f.take().is_empty() && f.host.session().expect("session").store().find_by_test_id("content").is_some(), "still finger");
}
