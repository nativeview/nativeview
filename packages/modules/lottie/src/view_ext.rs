//! Ergonomic `nativeview-view` modifiers ([`NodeLottieExt`], [`LottieModifier`],
//! [`lottie_modifier`]) and declarative [`LottieView`] component for `nv.lottie`.

use nativeview_reactive::Callback;
use nativeview_store::{NodeId, Rgba};
use nativeview_style::TypedStyle;
use nativeview_view::{
    component, table_cleanup, table_effect, IntoProp, Modifier, ModifierList, MountCx, Node, Prop,
    View,
};

use crate::{
    Lottie, LottieAsset, LottieEvent, LottieFit, LottieLoopMode, LottieSlotOverrides, LottieSpec,
};

/// Modifier attaching a [`LottieSpec`] (`nv.lottie` row) to a node, or detaching when `None`.
pub struct LottieModifier {
    spec: Prop<Option<LottieSpec>>,
}

/// Builds a reactive [`LottieModifier`] from any static or reactive `Option<LottieSpec>`.
#[inline]
pub fn lottie_modifier<M>(spec: impl IntoProp<Option<LottieSpec>, M>) -> LottieModifier {
    LottieModifier {
        spec: spec.into_prop(),
    }
}

impl Modifier for LottieModifier {
    fn apply(self, cx: &mut MountCx<'_>, node: NodeId) {
        match self.spec {
            Prop::Static(Some(spec)) => {
                spec.apply_to(cx.tx(), node);
            }
            Prop::Static(None) => {
                if cx.tx().store().has::<Lottie>(node) {
                    cx.tx().detach::<Lottie>(node);
                }
            }
            reactive => {
                table_effect(
                    move || reactive.get(),
                    |tx, nid, opt| match opt {
                        Some(spec) => spec.apply_to(tx, nid),
                        None => {
                            if tx.store().has::<Lottie>(nid) {
                                tx.detach::<Lottie>(nid);
                            }
                        }
                    },
                )
                .apply(cx, node);
            }
        }
        table_cleanup(|tx, nid| {
            if tx.store().has::<Lottie>(nid) {
                tx.detach::<Lottie>(nid);
            }
        })
        .apply(cx, node);
    }
}

/// Ergonomic Lottie animation modifiers on [`Node`].
pub trait NodeLottieExt: Sized {
    /// Attaches a static or reactive [`LottieSpec`] (`None` detaches `nv.lottie`).
    fn lottie<M>(self, spec: impl IntoProp<Option<LottieSpec>, M>) -> Self;

    /// Subscribes to [`LottieEvent::Complete`] emitted when a `Once` animation finishes.
    fn on_lottie_complete(self, handler: impl Fn() + 'static) -> Self;
}

#[nativeview_view::origins(callers)]
impl NodeLottieExt for Node {
    #[inline]
    fn lottie<M>(self, spec: impl IntoProp<Option<LottieSpec>, M>) -> Self {
        self.with(lottie_modifier(spec))
    }

    #[inline]
    fn on_lottie_complete(self, handler: impl Fn() + 'static) -> Self {
        self.on_event::<Lottie>(LottieEvent::Complete, move |_| {
            handler();
        })
    }
}

/// Declarative Lottie vector animation view component (`nv.lottie`).
#[component]
pub fn LottieView(
    asset: Prop<LottieAsset>,
    #[prop(default = true)] playing: Prop<bool>,
    #[prop(default = LottieLoopMode::Loop)] loop_mode: Prop<LottieLoopMode>,
    #[prop(default = 1.0f32)] speed: Prop<f32>,
    #[prop(default = None)] progress: Prop<Option<f32>>,
    #[prop(default = -1.0f32)] start_frame: Prop<f32>,
    #[prop(default = -1.0f32)] end_frame: Prop<f32>,
    #[prop(default = false)] reduced_motion: Prop<bool>,
    #[prop(default = -1.0f32)] reduced_motion_frame: Prop<f32>,
    #[prop(default = false)] mirror_directional: Prop<bool>,
    #[prop(default = false)] inherit_text_color: Prop<bool>,
    #[prop(default = None)] tint: Prop<Option<Rgba>>,
    #[prop(default = None)] slots: Prop<Option<LottieSlotOverrides>>,
    #[prop(default = LottieFit::Contain)] fit: Prop<LottieFit>,
    #[prop(default = 0u32)] play_seq: Prop<u32>,
    #[prop(optional, strip_option, into)] on_complete: Option<Callback<()>>,
    #[prop(default)] test_id: Option<&'static str>,
    #[prop(default)] style: Option<TypedStyle>,
    #[prop(default)] with: ModifierList,
) -> impl View {
    let playing = playing.into_copy();
    let loop_mode = loop_mode.into_copy();
    let speed = speed.into_copy();
    let progress = progress.into_copy();
    let start_frame = start_frame.into_copy();
    let end_frame = end_frame.into_copy();
    let reduced_motion = reduced_motion.into_copy();
    let reduced_motion_frame = reduced_motion_frame.into_copy();
    let mirror_directional = mirror_directional.into_copy();
    let inherit_text_color = inherit_text_color.into_copy();
    let tint = tint.into_copy();
    let fit = fit.into_copy();
    let play_seq = play_seq.into_copy();

    let mut node = Node::new().with(with).lottie(move || {
        let spec = LottieSpec::new(asset.get())
            .playing(playing.get())
            .loop_mode(loop_mode.get())
            .speed(speed.get())
            .progress(progress.get())
            .segment(start_frame.get(), end_frame.get())
            .reduced_motion(reduced_motion.get())
            .reduced_motion_frame(reduced_motion_frame.get())
            .mirror_directional(mirror_directional.get())
            .inherit_text_color(inherit_text_color.get())
            .tint(tint.get())
            .slots(slots.get())
            .fit(fit.get())
            .play_seq(play_seq.get());
        Some(spec)
    });
    if let Some(cb) = on_complete {
        node = node.on_event::<Lottie>(LottieEvent::Complete, move |_| {
            cb.call(());
        });
    }
    if let Some(st) = style {
        node = node.style(st);
    }
    if let Some(tid) = test_id {
        node = node.test_id(tid);
    }
    node
}
