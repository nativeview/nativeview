//! Reactive [`SheetPresenterContext`] and composable [`SheetPresenter`] / [`SheetHost`] wrapper.

use nativeview_interop::traits::{DisplayCornerRadii, HostToolkit, ReducedMotion, use_trait};
use nativeview_reactive::{LocalSignal, provide_context, try_use_context, untrack};
#[cfg(feature = "overlays")]
use nativeview_reactive::{ScopeId, StoredValue, Task, spawn_in_scope};
use nativeview_style::TypedStyle;
use nativeview_tables::shape::{CornerKind, CornerSpec};
use nativeview_tables::tables::{Overflow, Side};
use nativeview_view::{AnyView, Node, OptProp, OptTextProp, Prop, View, component};

use super::presenter::{
    PresenterEffectConfig, PresenterTransform, SheetPresenterState, SheetToken,
};

/// Reactive context provided by [`SheetPresenter`] so descendant sheets automatically drive its
/// scale, corner rounding, dim, and blur 1:1 with their open/drag progress.
#[derive(Clone, Copy)]
pub struct SheetPresenterContext {
    state: LocalSignal<SheetPresenterState>,
    #[cfg(feature = "overlays")]
    owner: ScopeId,
    #[cfg(feature = "overlays")]
    decay_task: StoredValue<Option<Task>>,
}

impl SheetPresenterContext {
    /// Registers a new sheet with the enclosing presenter.
    pub fn register(
        self,
        side: Side,
        initial_progress: f32,
        effect_override: Option<PresenterEffectConfig>,
    ) -> SheetToken {
        let mut token = SheetToken(0);
        self.state.with_mut(|st| {
            token = st.register(side, initial_progress, effect_override);
        });
        token
    }

    /// Updates a registered sheet's live progress (`0.0..=1.0`). Only notifies subscribers when
    /// the presenter state actually changed.
    pub fn update(
        self,
        token: SheetToken,
        side: Side,
        progress: f32,
        effect_override: Option<PresenterEffectConfig>,
    ) {
        let Ok(mut next) = self.state.try_with_untracked(|st| *st) else {
            return;
        };
        if next.update(token, side, progress, effect_override) {
            let _ = self.state.try_set(next);
        }
    }

    /// Unregisters a sheet; optionally spawns a smooth decay spring back to `progress = 0.0` on
    /// live hosts when the sheet closed abruptly (e.g. Web native Escape).
    pub fn unregister(self, token: SheetToken, animate_decay: bool) {
        let live = untrack(|| use_trait::<HostToolkit>() != HostToolkit::Headless);
        let reduced = untrack(|| use_trait::<ReducedMotion>());
        let should_decay = animate_decay && live && !reduced;
        let mut start_loop = false;
        let _ = self.state.try_write(|st| {
            st.unregister(token, should_decay);
            start_loop = st.has_decaying();
        });
        #[cfg(feature = "overlays")]
        if start_loop {
            self.ensure_decay_loop();
        }
    }

    /// Evaluates the current combined [`PresenterTransform`] reactively, incorporating live
    /// hardware [`DisplayCornerRadii`] so corner rounding starts smoothly from the screen bezel.
    pub fn transform(self) -> PresenterTransform {
        let reduced = use_trait::<ReducedMotion>();
        let display_corners = use_trait::<DisplayCornerRadii>();
        self.state
            .with(|st| st.evaluate_with_display_corners(reduced, display_corners))
    }

    /// Returns the enclosing presenter's default [`PresenterEffectConfig`].
    pub fn default_effect(self) -> PresenterEffectConfig {
        self.state.with(|st| st.default_effect())
    }

    #[cfg(feature = "overlays")]
    fn ensure_decay_loop(self) {
        let already_running = self.decay_task.try_with(|t| t.is_some()).unwrap_or(false);
        if already_running {
            return;
        }
        let state = self.state;
        let task_slot = self.decay_task;
        // The dismissing child may be gone before the spring's first tick.
        let task = spawn_in_scope(self.owner, async move {
            let mut last_ms = nativeview_timer::now_ms();
            loop {
                nativeview_timer::sleep_ms(16).await;
                let now_ms = nativeview_timer::now_ms();
                let dt_s = ((now_ms - last_ms) / 1000.0).clamp(0.001, 0.1) as f32;
                last_ms = now_ms;
                let mut keep_going = false;
                if state
                    .try_write(|st| {
                        keep_going = st.step_decay(dt_s);
                    })
                    .is_err()
                {
                    break;
                }
                if !keep_going {
                    break;
                }
            }
            let _ = task_slot.try_write(|slot| slot.take());
        });
        let _ = self.decay_task.try_write(|slot| *slot = task);
    }
}

/// Returns the nearest enclosing [`SheetPresenterContext`], if wrapped inside [`SheetPresenter`].
#[inline]
pub fn use_sheet_presenter() -> Option<SheetPresenterContext> {
    try_use_context::<SheetPresenterContext>()
}

/// Composable presenter wrapper (also aliased as [`SheetHost`]) that smoothly animates the
/// underlying screen with scale, subtle edge translation, continuous corner rounding, and optional
/// blur scrubbed 1:1 with descendant edge-anchored sheets.
///
/// When idle (`progress == 0.0`), the inner surface applies no `transform`, `filter`, or
/// `border_radius` so zero compositor layers or CSS containing blocks are created.
#[component]
pub fn SheetPresenter(
    /// Default presenter effect applied whenever a descendant sheet opens (individual sheets may
    /// override via `presenter_effect`).
    #[prop(default)]
    effect: Prop<PresenterEffectConfig>,
    /// Optional test ID attached to the presenter surface wrapper.
    #[prop(default)]
    test_id: OptTextProp,
    /// Optional extra style merged onto the outer presenter container.
    #[prop(default)]
    nv_style: OptProp<TypedStyle>,
    children: AnyView,
) -> impl View {
    let effect_copy = effect.into_copy();
    let tid_copy = test_id.into_copy();
    let nv_style_copy = nv_style.into_copy();

    let state = LocalSignal::new(SheetPresenterState::new(untrack(|| effect_copy.get())));

    nativeview_reactive::create_effect(move || {
        let next = effect_copy.get();
        if state.with_untracked(|st| st.default_effect() != next) {
            state.with_mut(|st| st.set_default_effect(next));
        }
    });

    let owner = nativeview_reactive::current_scope_id();
    let ctx = SheetPresenterContext {
        state,
        #[cfg(feature = "overlays")]
        owner,
        #[cfg(feature = "overlays")]
        decay_task: StoredValue::new(None),
    };
    provide_context(ctx);
    provide_context(super::obstruction::SheetObstructionContext::new_in_scope(owner));

    let outer_style = move || {
        let tf = ctx.transform();
        let mut s = TypedStyle::new()
            .width_pct(100.0)
            .height_pct(100.0)
            .flex_col();
        if tf.active {
            s = s.overflow(Overflow::Hidden);
            if tf.backdrop_color.a > 0 {
                s = s.bg(tf.backdrop_color);
            }
        }
        s.merge_opt(nv_style_copy.get().as_ref())
    };

    let surface_style = move || {
        let tf = ctx.transform();
        let mut s = TypedStyle::new()
            .width_pct(100.0)
            .height_pct(100.0)
            .flex_col();
        if let Some(t2d) = tf.to_transform_2d() {
            s = s.transform(t2d);
        }
        if tf.active && tf.corner_radii.iter().any(|&r| r > 0.1) {
            let [tl, tr, br, bl] = tf.corner_radii;
            let uniform =
                (tl - tr).abs() < 1e-3 && (tr - br).abs() < 1e-3 && (br - bl).abs() < 1e-3;
            if !tf.continuous_corners && uniform {
                s = s.radius(tl).overflow(Overflow::Hidden);
            } else {
                let kind = if tf.continuous_corners {
                    CornerKind::Squircle
                } else {
                    CornerKind::Round
                };
                s = s
                    .radius(tf.corner_radius_px)
                    .corners(
                        CornerSpec::new(tl, kind),
                        CornerSpec::new(tr, kind),
                        CornerSpec::new(br, kind),
                        CornerSpec::new(bl, kind),
                    )
                    .overflow(Overflow::Hidden);
            }
        }
        if tf.active && tf.blur_px > 0.05 {
            s = s.blur(tf.blur_px);
        }
        s
    };

    let mut outer = Node::new().data_slot("sheet-presenter").style(outer_style);
    if tid_copy.is_reactive() || untrack(|| tid_copy.get().is_some()) {
        outer = outer.test_id(move || {
            tid_copy
                .get()
                .map(|t| std::borrow::Cow::Owned(format!("{t}-backdrop")))
        });
    }

    let mut surface = Node::new()
        .data_slot("sheet-presenter-surface")
        .style(surface_style);
    if tid_copy.is_reactive() || untrack(|| tid_copy.get().is_some()) {
        surface = surface.test_id(move || tid_copy.get());
    }

    outer.child(surface.child(children))
}

/// Concise alias for [`SheetPresenter`].
pub use SheetPresenter as SheetHost;

#[cfg(all(test, feature = "overlays"))]
#[test]
fn presenter_decay_survives_disposing_the_dismissing_child() {
    use nativeview_abi::{FrameId, SurfaceId};
    use nativeview_backend_headless::HeadlessBackend;
    use nativeview_interop::traits::{ReactiveTraitStore, TraitStore};
    use nativeview_reactive::{create_child_scope, current_scope_id, dispose_scope, in_scope};
    use nativeview_view::{LazyChildren, ReactiveSurface, TraitProvider};

    let mut traits = TraitStore::new();
    let _ = traits.set::<HostToolkit>(HostToolkit::WebDom);
    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        TraitProvider::new(
            ReactiveTraitStore::new_root(traits),
            SheetPresenter::builder()
                .children(AnyView::new(LazyChildren(|| {
                    let ctx = use_sheet_presenter().expect("presenter");
                    let child = create_child_scope(current_scope_id()).expect("dialog scope");
                    let token = ctx.register(Side::Bottom, 1.0, None);
                    in_scope(child, || ctx.unregister(token, true));
                    let task = ctx.decay_task.get().expect("animated dismissal");
                    dispose_scope(child);
                    assert!(task.is_alive(), "navigating away must not freeze the presenter");
                })))
                .build(),
        )
    });
    surface.commit_to(FrameId(1), &mut HeadlessBackend::new()).expect("mount");
}
