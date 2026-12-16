//! Pluggable AI provider context ([`AiProviderScope`], [`use_ai_provider`]) and composable
//! Smart Reply hooks & UI ([`use_smart_replies`], [`SmartReplyBar`]) bridging
//! `nativeview-text-input`'s [`ConversationContext`] with `nativeview-ai`'s [`AiProvider`].

use std::sync::Arc;
use std::task::{Context, Poll, RawWaker, RawWakerVTable, Waker};

use nativeview_ai::{AiProvider, AiRouter, SmartReplyEntry, SmartReplyRequest, SmartReplySuggestion};
use nativeview_reactive::{
    create_effect, provide_context, spawn, try_use_context, untrack, Callback, LocalSignal,
};
use nativeview_style::{StyleSpec, TypedStyle};
use nativeview_text_input::ConversationContext;
use nativeview_view::{component, AnyView, ModifierList, OptProp, OptTextProp, Prop, View};

use crate::components::inputs::suggestions::{
    SuggestionBar, SuggestionItem, SuggestionRenderContext,
};

impl From<SmartReplySuggestion> for SuggestionItem {
    fn from(s: SmartReplySuggestion) -> Self {
        Self {
            id: s.text.clone(),
            label: s.text.clone(),
            value: s.text,
            confidence: s.confidence,
        }
    }
}

/// Controls when the cross-platform [`SmartReplyBar`] renders UI chips alongside native OS
/// keyboard smart replies.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SmartReplyDisplayMode {
    /// Use native OS keyboard chips on iOS 18.4+ when the active provider is the native OS
    /// engine, and render [`SuggestionBar`] on all other platforms (or when a custom AI provider
    /// is configured).
    #[default]
    Auto,
    /// Always render [`SuggestionBar`] on every platform.
    Always,
    /// Rely exclusively on native OS keyboard integration (`UIConversationContext`); never render
    /// a UI suggestion strip.
    NativeOnly,
}

#[derive(Clone)]
struct AiProviderContext(Arc<dyn AiProvider>);

/// Provides a pluggable [`AiProvider`] to all descendant components (such as [`SmartReplyBar`]
/// and [`use_smart_replies`]).
///
/// If omitted, [`use_ai_provider`] defaults to [`AiRouter::default_smart_reply`] (Native OS AI
/// engine when available, falling back to zero-dependency offline heuristics).
#[component]
pub fn AiProviderScope(
    /// The AI provider or [`AiRouter`] fallback chain for this subtree.
    provider: Arc<dyn AiProvider>,
    /// Descendant views.
    children: AnyView,
) -> impl View {
    provide_context(AiProviderContext(provider));
    children
}

/// Returns the nearest ambient [`AiProvider`] from [`AiProviderScope`], or
/// [`AiRouter::default_smart_reply`] when no scope is mounted.
#[must_use]
pub fn use_ai_provider() -> Arc<dyn AiProvider> {
    try_use_context::<AiProviderContext>()
        .map(|ctx| ctx.0)
        .unwrap_or_else(|| Arc::new(AiRouter::default_smart_reply()))
}

/// Converts a `nativeview-text-input` [`ConversationContext`] into a `nativeview-ai`
/// [`SmartReplyRequest`], resolving participant display names and `is_self` flags.
#[must_use]
pub fn conversation_to_smart_reply_request(
    context: &ConversationContext,
    max_suggestions: u8,
    tone_hint: Option<String>,
) -> SmartReplyRequest {
    let entries = context
        .entries
        .iter()
        .map(|e| {
            let is_self = context
                .self_identifiers
                .iter()
                .any(|id| id == &e.sender_id);
            let sender_name = context
                .participants
                .iter()
                .find(|p| p.id == e.sender_id)
                .map(|p| p.display_name.clone());
            SmartReplyEntry {
                sender_id: e.sender_id.clone(),
                sender_name,
                text: e.text.clone(),
                is_self,
                sent_at_unix_ms: e.sent_at_unix_ms,
            }
        })
        .collect();
    let mut req = SmartReplyRequest::new(entries).with_max_suggestions(max_suggestions.max(1));
    if let Some(tone) = tone_hint {
        req = req.with_tone_hint(tone);
    }
    req
}

/// Reactive state returned by [`use_smart_replies`].
#[derive(Clone, Copy)]
pub struct SmartReplyState {
    /// Current suggested replies ready to display in [`SuggestionBar`] or a custom renderer.
    pub suggestions: LocalSignal<Vec<SuggestionItem>>,
    /// Whether an asynchronous AI provider request is currently in flight.
    pub loading: LocalSignal<bool>,
    /// Last provider error message, if any.
    pub error: LocalSignal<Option<String>>,
    /// Identifier of the active [`AiProvider`].
    pub provider_id: LocalSignal<String>,
}

/// Returns whether [`SmartReplyDisplayMode::Auto`] should render a UI suggestion bar on the
/// current target platform for `provider`.
#[must_use]
pub fn should_render_smart_reply_bar(mode: SmartReplyDisplayMode, provider: &dyn AiProvider) -> bool {
    match mode {
        SmartReplyDisplayMode::Always => true,
        SmartReplyDisplayMode::NativeOnly => false,
        SmartReplyDisplayMode::Auto => {
            #[cfg(target_os = "ios")]
            {
                // On iOS 18.4+, Apple Intelligence renders Smart Replies directly in the keyboard
                // when using the default native OS / router chain. Render the UI bar if the app
                // explicitly plugged in a custom remote/offline provider.
                !matches!(provider.id(), "native-os" | "router")
            }
            #[cfg(not(target_os = "ios"))]
            {
                let _ = provider;
                true
            }
        }
    }
}

/// Reactively computes Smart Reply suggestions whenever `context` changes, using the ambient
/// [`AiProvider`] from [`AiProviderScope`] (or [`AiRouter::default_smart_reply`]).
///
/// Synchronous/immediate providers (such as `HeuristicSmartReplyProvider`, `MemoryAiBackend`,
/// and `FnAiProvider`) resolve immediately on the same frame without spawning background work.
/// Asynchronous network/LLM providers resolve on a background thread (native) or microtask
/// (WASM) with generation-based stale-response cancellation.
pub fn use_smart_replies(
    context: OptProp<ConversationContext>,
    max_suggestions: u8,
    tone_hint: Option<String>,
) -> SmartReplyState {
    let provider = use_ai_provider();
    use_smart_replies_with(context, provider, max_suggestions, tone_hint)
}

/// Variant of [`use_smart_replies`] accepting an explicit [`AiProvider`].
pub fn use_smart_replies_with(
    context: OptProp<ConversationContext>,
    provider: Arc<dyn AiProvider>,
    max_suggestions: u8,
    tone_hint: Option<String>,
) -> SmartReplyState {
    let suggestions = LocalSignal::new(Vec::<SuggestionItem>::new());
    let loading = LocalSignal::new(false);
    let error = LocalSignal::new(None::<String>);
    let provider_id = LocalSignal::new(provider.id().to_owned());
    let generation = LocalSignal::new(0u64);
    let context_copy = context.into_copy();

    create_effect(move || {
        let next_gen = untrack(|| generation.peek()).wrapping_add(1);
        generation.set(next_gen);

        let Some(ctx) = context_copy.get() else {
            suggestions.set(Vec::new());
            loading.set(false);
            error.set(None);
            return;
        };

        if ctx.entries.is_empty() {
            suggestions.set(Vec::new());
            loading.set(false);
            error.set(None);
            return;
        }

        let req = conversation_to_smart_reply_request(&ctx, max_suggestions, tone_hint.clone());
        let prov = Arc::clone(&provider);
        let mut fut = Box::pin(async move { prov.suggest_replies(req).await });

        // Fast path: poll once immediately so zero-latency providers (heuristic, in-memory,
        // cached) populate suggestions synchronously on the same frame with zero flicker.
        let waker = noop_waker();
        let mut poll_cx = Context::from_waker(&waker);
        match fut.as_mut().poll(&mut poll_cx) {
            Poll::Ready(Ok(items)) => {
                suggestions.set(items.into_iter().map(SuggestionItem::from).collect());
                loading.set(false);
                error.set(None);
            }
            Poll::Ready(Err(err)) => {
                suggestions.set(Vec::new());
                loading.set(false);
                error.set(Some(err.to_string()));
            }
            Poll::Pending => {
                loading.set(true);
                error.set(None);
                let _ = spawn(async move {
                    let result = fut.await;
                    if untrack(|| generation.peek()) != next_gen {
                        return;
                    }
                    match result {
                        Ok(items) => {
                            suggestions.set(items.into_iter().map(SuggestionItem::from).collect());
                            loading.set(false);
                            error.set(None);
                        }
                        Err(err) => {
                            suggestions.set(Vec::new());
                            loading.set(false);
                            error.set(Some(err.to_string()));
                        }
                    }
                });
            }
        }
    });

    SmartReplyState {
        suggestions,
        loading,
        error,
        provider_id,
    }
}

/// Composable Smart Reply bar connecting [`ConversationContext`], the ambient [`AiProvider`],
/// and the pluggable [`SuggestionBar`].
///
/// Drop this next to any [`crate::NativeTextInput`] or [`crate::Input`]. Pass `render_item` to
/// replace the default themed suggestion chips with your own UI.
#[component]
pub fn SmartReplyBar(
    /// Conversation history used to generate contextual reply suggestions.
    #[prop(default)]
    context: OptProp<ConversationContext>,
    /// Optional explicit AI provider overriding [`AiProviderScope`].
    #[prop(optional, strip_option)]
    provider: Option<Arc<dyn AiProvider>>,
    /// Controls whether the UI bar renders alongside native OS keyboard chips.
    #[prop(default)]
    display_mode: SmartReplyDisplayMode,
    /// Maximum number of reply chips to request (default `3`).
    #[prop(default = 3)]
    max_suggestions: u8,
    /// Optional tone hint forwarded to the [`AiProvider`] (e.g. `"casual"`, `"concise"`).
    #[prop(optional, strip_option)]
    tone_hint: Option<String>,
    /// Called when the user selects a suggested reply.
    #[prop(optional, strip_option, into)]
    on_select: Option<Callback<SuggestionItem>>,
    /// Optional pluggable chip renderer forwarded to [`SuggestionBar`].
    #[prop(optional, strip_option, into)]
    render_item: Option<Callback<SuggestionRenderContext, AnyView>>,
    /// Optional `test_id` for automated tests.
    #[prop(default)]
    test_id: OptTextProp,
    /// Optional extra style classes.
    #[prop(default)]
    class: Prop<StyleSpec>,
    /// Optional inline style overrides.
    #[prop(default)]
    nv_style: OptProp<TypedStyle>,
    /// Optional extra node modifiers.
    #[prop(default)]
    with: ModifierList,
) -> impl View {
    let active_provider = provider.unwrap_or_else(use_ai_provider);
    let show_bar = should_render_smart_reply_bar(display_mode, active_provider.as_ref());
    let state = use_smart_replies_with(context, active_provider, max_suggestions, tone_hint);

    let items_prop = Prop::Derived(Box::new(move || {
        if show_bar {
            state.suggestions.get()
        } else {
            Vec::new()
        }
    }));
    let loading_prop = Prop::Derived(Box::new(move || show_bar && state.loading.get()));

    let mut bar = SuggestionBar::builder()
        .items(items_prop)
        .loading(loading_prop)
        .aria_label("Smart replies")
        .test_id(test_id)
        .class(class)
        .nv_style(nv_style)
        .with(with);
    if let Some(cb) = on_select {
        bar = bar.on_select(cb);
    }
    if let Some(renderer) = render_item {
        bar = bar.render_item(renderer);
    }
    bar.build()
}

fn noop_waker() -> Waker {
    const VTABLE: RawWakerVTable = RawWakerVTable::new(
        |_| RawWaker::new(core::ptr::null(), &VTABLE),
        |_| {},
        |_| {},
        |_| {},
    );
    // SAFETY: The vtable methods are pure no-ops that never dereference the null pointer.
    unsafe { Waker::from_raw(RawWaker::new(core::ptr::null(), &VTABLE)) }
}
