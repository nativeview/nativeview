use super::{HostDriver, Input, LayoutRect, NodeId, Viewport};
use nativeview_abi::{
    DispatchResult, EventBatchBuf, EventFlags, FocusMove, FrameId, KeyEventInput, KeyOutcome,
    SurfaceId, TimestampUs,
};
use nativeview_backend_headless::{
    AriaRole, FocusModality, HeadlessBackend, SemanticStyleOracle, SemanticTree,
};
use nativeview_engine::StoreBackend;
use nativeview_interop::traits::{
    ColorScheme, ContainerSize, PointerKind, TextScale, TraitStore, reactive::ReactiveTraitStore,
};
use nativeview_layout::FocusTraverseFlags;
use nativeview_tables::media::MediaEnv;
use nativeview_text_input::TextInputEventBufExt;
use nativeview_view::{ReactiveSurface, TraitProvider, View};
use std::time::Duration;

/// Real reactive surface with CPU layout and the engine's gesture and keyboard policies.
pub struct Headless {
    pub surface: ReactiveSurface,
    pub backend: HeadlessBackend,
    frame: FrameId,
    close: EventBatchBuf,
    batch: EventBatchBuf,
    canvas: nativeview_abi::ColorRgba,
}

impl Headless {
    pub fn new<V: View + 'static>(
        viewport: Viewport,
        dark: bool,
        text_scale: f32,
        root: impl FnOnce() -> V + 'static,
    ) -> Self {
        nativeview_tables::tables::register_core_tables();
        let mut backend = HeadlessBackend::new();
        backend.set_viewport(SurfaceId::ROOT, viewport);
        let coarse = viewport.width < 600.;
        backend.set_media_env(MediaEnv {
            dark_mode: dark,
            coarse_pointer: coarse,
            width_pt: viewport.width,
            height_pt: viewport.height,
            ..Default::default()
        });
        let mut traits = TraitStore::new();
        traits.set::<TextScale>(text_scale);
        traits.set::<ColorScheme>(if dark {
            ColorScheme::Dark
        } else {
            ColorScheme::Light
        });
        traits.set::<ContainerSize>(ContainerSize::new(viewport.width, viewport.height));
        traits.set::<PointerKind>(if coarse {
            PointerKind::Coarse
        } else {
            PointerKind::Fine
        });
        let traits = ReactiveTraitStore::new_root(traits);
        let surface =
            ReactiveSurface::new(SurfaceId::ROOT, move || TraitProvider::new(traits, root()));
        let mut host = Self {
            surface,
            backend,
            frame: FrameId::ZERO,
            close: EventBatchBuf::new(),
            batch: EventBatchBuf::new(),
            canvas: if dark {
                nativeview_style::ThemeValues::dark()
                    .color(nativeview_style::SemanticColor::Background)
            } else {
                nativeview_abi::ColorRgba::rgb(255, 255, 255)
            },
        };
        host.render();
        host
    }
    fn render(&mut self) {
        let waker = std::task::Waker::noop();
        self.surface.poll_work(waker);
        for pass in 0..nativeview_reactive::MAX_FLUSH_ROUNDS {
            self.frame = self.frame.next();
            self.surface
                .commit_to(self.frame, &mut self.backend)
                .expect("commit headless frame");
            self.backend.drain_events(&mut self.batch);
            let dispatched = !self.batch.is_empty();
            if dispatched {
                self.flush();
            }
            if !self.surface.poll_work(waker) && !dispatched {
                return;
            }
            assert!(
                pass + 1 < nativeview_reactive::MAX_FLUSH_ROUNDS,
                "layout events did not settle"
            );
        }
    }

    fn flush(&mut self) -> KeyOutcome {
        let mut batch = std::mem::take(&mut self.batch);
        let outcome = self.events(&batch);
        batch.clear();
        self.batch = batch;
        outcome
    }
    fn events(&mut self, batch: &EventBatchBuf) -> KeyOutcome {
        let mut key = None;
        let surface = &mut self.surface;
        self.backend.scene().dispatch_routing_close_request(
            batch.as_validated(),
            &mut self.close,
            |events| {
                let handled = surface.dispatch_events(events);
                key.get_or_insert_with(|| surface.take_key_outcome());
                DispatchResult::new(handled, surface.take_close_request())
            },
        );
        let captures = nativeview_engine::tracker::PointerCaptureRequests::collect(|sink| {
            surface.drain_pointer_capture_requests(sink)
        });
        for &req in captures.as_slice() {
            let _ = self
                .backend
                .scene_mut()
                .request_pointer_capture(surface.store(), req);
        }
        key.unwrap_or_default()
    }

    fn focus(&mut self, next: Option<NodeId>, ts: TimestampUs, modality: FocusModality) {
        let old = self.focused();
        if old == next {
            return;
        }
        self.backend.set_focus(self.surface.store(), next, modality);
        if let Some(prev) = old {
            self.batch.push_blur(SurfaceId::ROOT, prev, ts)
        }
        if let Some(id) = next {
            let flags = if modality == FocusModality::Keyboard {
                EventFlags::FOCUS_VISIBLE
            } else {
                EventFlags::EMPTY
            };
            self.batch
                .push_focus_with_flags(SurfaceId::ROOT, id, ts, flags);
        }
        self.flush();
    }
    fn key(&mut self, value: &str, ts: TimestampUs) {
        let surface = SurfaceId::ROOT;
        let old = self.focused();
        let id = old.unwrap_or(NodeId::ROOT);
        let mut key = value;
        let mut flags = EventFlags::EMPTY;
        while let Some((modifier, rest)) = key.split_once('+') {
            let flag = match modifier {
                "Ctrl" | "Control" => EventFlags::MOD_CTRL,
                "Shift" => EventFlags::MOD_SHIFT,
                "Alt" | "Option" => EventFlags::MOD_ALT,
                "Meta" | "Cmd" | "Command" => EventFlags::MOD_META,
                _ => break,
            };
            flags = flags.union(flag);
            key = rest;
        }
        let letter;
        let (code, key_code) = match key {
            "Enter" => (key, 13),
            "Tab" => (key, 9),
            "Escape" => (key, 27),
            " " => ("Space", 32),
            "Backspace" => (key, 8),
            "Delete" => (key, 46),
            "Home" => (key, 36),
            "End" => (key, 35),
            "ArrowLeft" => (key, 37),
            "ArrowUp" => (key, 38),
            "ArrowRight" => (key, 39),
            "ArrowDown" => (key, 40),
            _ if key.len() == 1 && key.as_bytes()[0].is_ascii_alphanumeric() => {
                let ch = key.as_bytes()[0].to_ascii_uppercase();
                let prefix = if ch.is_ascii_digit() { "Digit" } else { "Key" };
                letter = format!("{prefix}{}", char::from(ch));
                (letter.as_str(), u32::from(ch))
            }
            _ => (key, 0),
        };
        let event = KeyEventInput {
            surface,
            node: id,
            timestamp: ts,
            key,
            code,
            key_code,
            flags,
        };
        self.batch.push_key_down(event);
        let outcome = self.flush();
        let plain = !flags.ctrl() && !flags.alt() && !flags.meta();
        if plain && key == "Tab" && !outcome.prevents_default() {
            let next = self
                .backend
                .scene_mut()
                .traverse_focus(
                    self.surface.store(),
                    old,
                    if flags.shift() {
                        FocusMove::Prev
                    } else {
                        FocusMove::Next
                    },
                    FocusTraverseFlags::SCROLL_INTO_VIEW,
                )
                .target;
            self.focus(next, ts, FocusModality::Keyboard);
        } else if plain
            && outcome.is_unconsumed()
            && matches!(
                (key, self.tree().semantic_role(id)),
                ("Enter" | " ", Some(AriaRole::Button)) | ("Enter", Some(AriaRole::Link))
            )
        {
            self.batch.push_press(surface, id, ts, 0., 0.);
            self.flush();
        }
        self.batch.push_key_up(KeyEventInput {
            node: self.focused().unwrap_or(NodeId::ROOT),
            ..event
        });
        self.flush();
    }
}
impl HostDriver for Headless {
    fn tree(&self) -> SemanticTree<'_, impl SemanticStyleOracle + '_> {
        self.backend.semantic_tree(self.surface.store())
    }
    fn viewport(&self) -> Viewport {
        self.backend.viewport()
    }
    fn rect(&self, id: NodeId) -> Option<LayoutRect> {
        self.backend
            .scene()
            .visual_rect_of(self.surface.store(), id)
    }
    fn focused(&self) -> Option<NodeId> {
        self.backend.interaction_tracker().focused()
    }
    fn background(&self, id: NodeId) -> Option<nativeview_store::Rgba> {
        let bg = self
            .backend
            .effective_visual(self.surface.store(), id)
            .background;
        Some(
            if id == NodeId::ROOT {
                nativeview_style::color::composite(bg, self.canvas)
            } else {
                bg
            }
            .into(),
        )
    }
    fn snapshot(&self) -> String {
        self.backend.dump_tree(self.surface.store())
    }
    fn dispatch(&mut self, now: Duration, input: Input<'_>) {
        let ts = TimestampUs(u64::try_from(now.as_micros()).unwrap_or(u64::MAX));

        match input {
            Input::Touch(kind, x, y) => {
                (_, self.batch) =
                    self.backend
                        .dispatch_touch(self.surface.store(), kind, 1, x, y, ts.0);
            }
            Input::Scroll(id, dx, dy) => {
                let store = self.surface.store();
                let scene = self.backend.scene_mut();
                let (_, _, changed) = scene.apply_scroll_delta(store, id, dx, dy);
                if changed {
                    scene.push_scroll_events(store, SurfaceId::ROOT, ts, &[id], &mut self.batch)
                }
            }
            Input::ReplaceText(id, text) => {
                let store = self.surface.store();
                if !store.has::<nativeview_text_input::TextInput>(id)
                    || !nativeview_engine::is_focusable_node(
                        store,
                        &self.backend.scene().style_cascade(),
                        id,
                    )
                {
                    return;
                }
                self.focus(Some(id), ts, FocusModality::Programmatic);
                self.batch.push_text_change(SurfaceId::ROOT, id, ts, text);
            }
            Input::Key(value) => self.key(value, ts),
            Input::Frame => {
                let ms = u64::try_from(now.as_millis()).unwrap_or(u64::MAX);
                self.surface.tick(ms);
                self.backend
                    .tick_gestures(self.surface.store(), ms, &mut self.batch);
            }
        }
        if !self.batch.is_empty() {
            self.flush();
        }
        self.render();
    }
}
