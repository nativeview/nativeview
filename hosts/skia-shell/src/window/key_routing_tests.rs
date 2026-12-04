//! The shell's key interceptor chain is shared and re-entrant: an interceptor that registers
//! another and handles a nested key down while it runs loses neither the registration nor the
//! built-in interceptors of the nested key.

use std::cell::RefCell;
use std::rc::Rc;

use nativeview_abi::{ColorRgba, SurfaceId, ValidatedEvent};
use nativeview_inspector_skia::InspectorFlags;
use nativeview_dioxus::prelude::*;
use nativeview_dioxus::{DioxusRuntimeApp, DioxusSurface};
use nativeview_engine::ext::input::{Disposition, InputInterceptor, KEY_DOWN};
use nativeview_engine::Viewport;
use winit::keyboard::{Key, ModifiersState, NamedKey};

use super::{DesktopApp, DesktopSession, DesktopSessionTestExt, RuntimeAppDesktopBridge};

type Log = Rc<RefCell<Vec<String>>>;

/// On `x`: registers [`Late`], then handles a nested `F12` before passing `x` on.
struct Reentrant(Log);
struct Late(Log);

impl<A: DesktopApp> InputInterceptor<DesktopSession<A>> for Reentrant {
    fn intercept(&mut self, ev: &ValidatedEvent<'_>, session: &mut DesktopSession<A>) -> Disposition {
        if ev.key() != "x" {
            return Disposition::PassThrough;
        }
        self.0.borrow_mut().push("reentrant x".into());
        session.push_key_interceptor(KEY_DOWN, Box::new(Late(Rc::clone(&self.0))));
        let nested = session.handle_keyboard_input(&Key::Named(NamedKey::F12), None, ModifiersState::empty());
        assert!(nested.expect("nested F12"), "the nested key reached the inspector toggle");
        Disposition::PassThrough
    }
}

impl<A: DesktopApp> InputInterceptor<DesktopSession<A>> for Late {
    fn intercept(&mut self, ev: &ValidatedEvent<'_>, _: &mut DesktopSession<A>) -> Disposition {
        self.0.borrow_mut().push(format!("late {}", ev.key()));
        Disposition::PassThrough
    }
}

#[test]
fn interceptors_may_register_and_dispatch_while_they_run() {
    let surface = DioxusSurface::new(SurfaceId::ROOT, || rsx! { view {} });
    let mut session = DesktopSession::new(
        RuntimeAppDesktopBridge::new(DioxusRuntimeApp::new(surface)),
        SurfaceId::ROOT,
        Viewport { width: 100.0, height: 100.0, scale_factor: 1.0 },
        ColorRgba::BLACK,
        false,
    );
    session.attach_shell_capabilities();
    session.render_and_rasterize().expect("render");
    let log = Log::default();
    session.push_key_interceptor(KEY_DOWN, Box::new(Reentrant(Rc::clone(&log))));
    assert!(session.inspector_flags().is_empty());

    session.handle_keyboard_input(&Key::Character("x".into()), None, ModifiersState::empty()).expect("x");
    assert_eq!(session.inspector_flags(), InspectorFlags::ALL, "the nested F12 ran the built-in toggle");
    assert_eq!(*log.borrow(), ["reentrant x", "late x"], "an interceptor added meanwhile runs after it");
    assert_eq!(session.key_interceptor_count(), 6, "4 built-ins + 2 registered, none lost");

    session.handle_keyboard_input(&Key::Character("y".into()), None, ModifiersState::empty()).expect("y");
    assert_eq!(log.borrow().last().map(String::as_str), Some("late y"));
}
