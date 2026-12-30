//! Tests for `ConversationContext` on `NativeTextInput`/`Input`, independent pluggable
//! `SuggestionBar`, `AiProviderScope`, `use_smart_replies`, and `SmartReplyBar`.

use crate::common;

use std::future::Future;
use std::pin::Pin;
use std::sync::{Arc, Mutex};
use std::task::{Context, Poll, Waker};

use common::UiHarness;
use nativeview_ai::{
    AiAvailability, AiCapabilities, AiError, AiGenerationRequest, AiGenerationResponse,
    AiProvider, BoxFuture, FnAiProvider, SmartReplyRequest, SmartReplySuggestion,
};
use nativeview_reactive::LocalSignal;
use nativeview_tables::TestIdExt;
use nativeview_tables::tables::{Accessibility, AriaRole, Display, Layout};
use nativeview_text_input::{
    effective_conversation_context, ConversationContext, TextInput as TextInputTable,
};
use nativeview_ui::{
    AiProviderScope, Button, Input, NativeTextInput, ReplySuggestions, SuggestionBar,
    SuggestionDisplayMode, SuggestionItem, SuggestionRenderContext, Theme, ThemeProvider,
};
use nativeview_view::{component, view, IntoAnyView, Node, Text, View};

fn sample_lunch_context() -> ConversationContext {
    ConversationContext::message("thread-lunch")
        .me("u_me", "Alex")
        .participant("u_sam", "Sam")
        .say("u_sam", "Should we grab ramen or tacos for lunch?")
}

#[test]
fn native_text_input_and_input_propagate_conversation_context_and_suppress_for_password() {
    #[component]
    fn CtxApp() -> impl View {
        let secure = LocalSignal::new(false);
        let ctx = sample_lunch_context();
        view! {
            ThemeProvider(theme: Theme::DARK) {
                Button(
                    test_id: "toggle-secure",
                    on_press: move |()| secure.set(!secure.peek()),
                ) {
                    "Toggle secure"
                }
                NativeTextInput(
                    test_id: "chat-input",
                    value: "",
                    secure: secure,
                    conversation_context: ctx.clone(),
                )
                Input(
                    test_id: "labeled-chat-input",
                    label: "Reply",
                    value: "",
                    conversation_context: ctx,
                    suggestion_display_mode: SuggestionDisplayMode::NativeOnly,
                )
            }
        }
    }

    let mut h = UiHarness::new(|| CtxApp::builder().build());
    let chat_id = h.find("chat-input");
    let labeled_id = h.find("labeled-chat-input");

    {
        let store = h.surface.store();
        let row = store.try_row::<TextInputTable>(chat_id).unwrap();
        let view_ctx = effective_conversation_context(store, row)
            .expect("conversation context attached on non-password field");
        assert_eq!(view_ctx.thread_id(), "thread-lunch");
        assert_eq!(view_ctx.entries().len(), 1);

        let labeled_row = store.try_row::<TextInputTable>(labeled_id).unwrap();
        let labeled_ctx = effective_conversation_context(store, labeled_row)
            .expect("Input forwards conversation_context to NativeTextInput");
        assert_eq!(labeled_ctx.thread_id(), "thread-lunch");
    }

    h.press("toggle-secure");
    {
        let store = h.surface.store();
        let row = store.try_row::<TextInputTable>(chat_id).unwrap();
        assert!(
            effective_conversation_context(store, row).is_none(),
            "password fields must suppress conversation_context"
        );
    }
}

#[test]
fn input_without_context_has_the_same_field_tree_as_a_build_without_ai() {
    let h = UiHarness::new(|| Input::builder().test_id("plain").build());
    let field = h.find("plain");
    let store = h.surface.store();
    let root = store.parent(field).expect("input root");
    assert_eq!(store.children(root), &[field], "no unused reply listbox before the field");
}

#[test]
fn input_accepts_a_conversation_that_arrives_after_mount() {
    #[component]
    fn LateContext() -> impl View {
        let active = LocalSignal::new(false);
        view! {
            ThemeProvider(theme: Theme::DARK) {
                Button(test_id: "toggle-context", on_press: move |()| active.set(!active.peek())) {
                    "Toggle"
                }
                Input(
                    test_id: "reply",
                    conversation_context: move || active.get().then(sample_lunch_context),
                    suggestion_display_mode: SuggestionDisplayMode::Always,
                )
            }
        }
    }

    let mut h = UiHarness::new(|| LateContext::builder().build());
    let field = h.find("reply");
    assert!(h.surface.store().find_by_test_id("suggestion-chip-0").is_none());
    h.press("toggle-context");
    let _ = h.find("suggestion-chip-0");
    h.press("toggle-context");
    assert!(h.surface.store().find_by_test_id("suggestion-chip-0").is_none());
    assert_eq!(h.find("reply"), field);
}

#[test]
fn suggestion_bar_standalone_selection_and_pluggable_renderer() {
    let picked: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(Vec::new()));
    let picked_default = Arc::clone(&picked);
    let picked_custom = Arc::clone(&picked);

    #[component]
    fn SuggestionsApp(
        picked_default: Arc<Mutex<Vec<String>>>,
        picked_custom: Arc<Mutex<Vec<String>>>,
    ) -> impl View {
        let items = LocalSignal::new(vec![
            SuggestionItem::new("Ramen sounds great!"),
            SuggestionItem::new("Let's do tacos"),
        ]);
        let empty = LocalSignal::new(Vec::<SuggestionItem>::new());

        view! {
            ThemeProvider(theme: Theme::DARK) {
                SuggestionBar(
                    test_id: "default-bar",
                    items: items,
                    on_select: move |item: SuggestionItem| {
                        picked_default.lock().unwrap().push(format!("default:{}", item.value));
                    },
                )
                SuggestionBar(
                    test_id: "custom-bar",
                    items: items,
                    render_item: move |rc: SuggestionRenderContext| {
                        let tid = format!("custom-chip-{}", rc.index);
                        let label = format!("★ {}", rc.item.label);
                        view! {
                            Button(
                                test_id: tid,
                                on_press: move |()| {
                                    let _ = rc.select.try_call(());
                                },
                            ) {
                                Text(label)
                            }
                        }
                        .into_any_view()
                    },
                    on_select: move |item: SuggestionItem| {
                        picked_custom.lock().unwrap().push(format!("custom:{}", item.value));
                    },
                )
                SuggestionBar(
                    test_id: "empty-bar",
                    items: empty,
                )
            }
        }
    }

    let mut h = UiHarness::new(move || {
        SuggestionsApp::builder()
            .picked_default(picked_default.clone())
            .picked_custom(picked_custom.clone())
            .build()
    });

    let bar_id = h.find("default-bar");
    let empty_id = h.find("empty-bar");
    {
        let store = h.surface.store();
        assert_eq!(
            store.try_row::<Accessibility>(bar_id).and_then(|a| a.role()),
            Some(AriaRole::ListBox)
        );
        assert_eq!(
            store.try_row::<Layout>(empty_id).map(|l| l.display()),
            Some(Display::None)
        );
    }

    h.press("suggestion-chip-0");
    h.press("custom-chip-1");

    let got = picked.lock().unwrap().clone();
    assert_eq!(
        got,
        vec![
            "default:Ramen sounds great!".to_owned(),
            "custom:Let's do tacos".to_owned(),
        ]
    );
}

#[test]
fn smart_reply_bar_uses_default_router_and_ambient_ai_provider_scope() {
    let selected: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(Vec::new()));
    let selected_default = Arc::clone(&selected);
    let selected_scoped = Arc::clone(&selected);

    #[component]
    fn SmartReplyApp(
        selected_default: Arc<Mutex<Vec<String>>>,
        selected_scoped: Arc<Mutex<Vec<String>>>,
    ) -> impl View {
        let ctx = sample_lunch_context();
        let custom_provider: Arc<dyn AiProvider> = Arc::new(FnAiProvider::new(
            "custom-test-llm",
            |_req| {
                Ok(AiGenerationResponse {
                    text: "Definitely ramen!\nTacos at 12:30?".into(),
                    model: "custom-test-llm".into(),
                    finish_reason: Some("stop".into()),
                })
            },
        ));

        view! {
            ThemeProvider(theme: Theme::DARK) {
                ReplySuggestions(
                    test_id: "default-smart-bar",
                    context: ctx.clone(),
                    display_mode: SuggestionDisplayMode::Always,
                    on_select: move |item: SuggestionItem| {
                        selected_default.lock().unwrap().push(item.value);
                    },
                )
                AiProviderScope(provider: custom_provider) {
                    ReplySuggestions(
                        test_id: "scoped-smart-bar",
                        context: ctx,
                        display_mode: SuggestionDisplayMode::Always,
                        render_item: move |rc: SuggestionRenderContext| {
                            let tid = format!("scoped-chip-{}", rc.index);
                            Node::new()
                                .test_id(tid)
                                .on_press(move |_| {
                                    let _ = rc.select.try_call(());
                                })
                                .child(Text(rc.item.label))
                                .into_any_view()
                        },
                        on_select: move |item: SuggestionItem| {
                            selected_scoped.lock().unwrap().push(item.value);
                        },
                    )
                }
            }
        }
    }

    let mut h = UiHarness::new(move || {
        SmartReplyApp::builder()
            .selected_default(selected_default.clone())
            .selected_scoped(selected_scoped.clone())
            .build()
    });

    // Default heuristic fallback should produce chips for "ramen or tacos"
    let _ = h.find("suggestion-chip-0");
    h.press("suggestion-chip-0");
    h.press("scoped-chip-0");

    let picks = selected.lock().unwrap().clone();
    assert_eq!(picks.len(), 2);
    assert!(!picks[0].is_empty());
    assert_eq!(picks[1], "Definitely ramen!");
}

struct DeferredProvider {
    waker: Arc<Mutex<Option<Waker>>>,
    ready_value: Arc<Mutex<Option<Vec<SmartReplySuggestion>>>>,
}

impl AiProvider for DeferredProvider {
    fn id(&self) -> &str {
        "deferred-async-test"
    }

    fn capabilities(&self) -> AiCapabilities {
        AiCapabilities {
            on_device: false,
            supports_remote: true,
            supports_text_generation: false,
            supports_smart_reply: true,
            supports_streaming: false,
            backend_name: "deferred".into(),
        }
    }

    fn availability(&self) -> BoxFuture<'_, AiAvailability> {
        Box::pin(async { AiAvailability::Available })
    }

    fn generate(&self, _req: AiGenerationRequest) -> BoxFuture<'_, Result<AiGenerationResponse, AiError>> {
        Box::pin(async { Err(AiError::Unsupported("not implemented".into())) })
    }

    fn suggest_replies(
        &self,
        _req: SmartReplyRequest,
    ) -> BoxFuture<'_, Result<Vec<SmartReplySuggestion>, AiError>> {
        struct Gate {
            waker: Arc<Mutex<Option<Waker>>>,
            ready_value: Arc<Mutex<Option<Vec<SmartReplySuggestion>>>>,
        }
        impl Future for Gate {
            type Output = Result<Vec<SmartReplySuggestion>, AiError>;
            fn poll(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Self::Output> {
                if let Some(items) = self.ready_value.lock().expect("ready value").take() {
                    Poll::Ready(Ok(items))
                } else {
                    *self.waker.lock().expect("waker") = Some(cx.waker().clone());
                    Poll::Pending
                }
            }
        }
        let gate = Gate {
            waker: Arc::clone(&self.waker),
            ready_value: Arc::clone(&self.ready_value),
        };
        Box::pin(gate)
    }
}

#[test]
fn smart_reply_bar_resolves_async_provider_via_reactive_spawn() {
    let waker = Arc::new(Mutex::new(None::<Waker>));
    let ready_value = Arc::new(Mutex::new(None::<Vec<SmartReplySuggestion>>));
    let provider: Arc<dyn AiProvider> = Arc::new(DeferredProvider {
        waker: Arc::clone(&waker),
        ready_value: Arc::clone(&ready_value),
    });
    let picked = Arc::new(Mutex::new(Vec::<String>::new()));
    let picked_cb = Arc::clone(&picked);

    #[component]
    fn AsyncSmartReplyApp(
        provider: Arc<dyn AiProvider>,
        picked: Arc<Mutex<Vec<String>>>,
    ) -> impl View {
        let ctx = sample_lunch_context();
        view! {
            ThemeProvider(theme: Theme::DARK) {
                AiProviderScope(provider: provider) {
                    ReplySuggestions(
                        test_id: "async-smart-bar",
                        context: ctx,
                        display_mode: SuggestionDisplayMode::Always,
                        on_select: move |item: SuggestionItem| {
                            picked.lock().unwrap().push(item.value);
                        },
                    )
                }
            }
        }
    }

    let mut h = UiHarness::new(move || {
        AsyncSmartReplyApp::builder()
            .provider(Arc::clone(&provider))
            .picked(Arc::clone(&picked_cb))
            .build()
    });

    // Pending initially: no suggestion chips yet.
    assert!(nativeview_tables::TestIdExt::find_by_test_id(
        h.surface.store(),
        "suggestion-chip-0"
    )
    .is_none());

    // Resolve the async provider and wake the reactive executor.
    *ready_value.lock().unwrap() = Some(vec![SmartReplySuggestion {
        text: "Async ramen!".into(),
        confidence: Some(0.99),
    }]);
    if let Some(w) = waker.lock().unwrap().take() {
        w.wake();
    }
    let _ = h.surface.poll_work(std::task::Waker::noop());
    h.render();

    let _ = h.find("suggestion-chip-0");
    h.press("suggestion-chip-0");
    assert_eq!(*picked.lock().unwrap(), vec!["Async ramen!".to_owned()]);
}

#[test]
fn input_single_conversation_context_prop_drives_both_field_and_suggestions() {
    let changes: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(Vec::new()));
    let changes_cb = Arc::clone(&changes);

    #[component]
    fn SinglePropInputApp(changes: Arc<Mutex<Vec<String>>>) -> impl View {
        let draft = LocalSignal::new(String::new());
        let ctx = sample_lunch_context();
        view! {
            ThemeProvider(theme: Theme::DARK) {
                Input(
                    test_id: "unified-chat-input",
                    label: "Message",
                    value: draft,
                    conversation_context: ctx,
                    suggestion_display_mode: SuggestionDisplayMode::Always,
                    on_change: move |next: String| {
                        draft.set(next.clone());
                        changes.lock().unwrap().push(next);
                    },
                )
            }
        }
    }

    let mut h = UiHarness::new(move || {
        SinglePropInputApp::builder()
            .changes(Arc::clone(&changes_cb))
            .build()
    });

    // 1. NativeTextInput received conversation_context directly.
    let input_id = h.find("unified-chat-input");
    {
        let store = h.surface.store();
        let row = store.try_row::<TextInputTable>(input_id).unwrap();
        let ctx_view = effective_conversation_context(store, row)
            .expect("Input propagates conversation_context to NativeTextInput");
        assert_eq!(ctx_view.thread_id(), "thread-lunch");
    }

    // 2. Attached ReplySuggestions chip bar rendered and clicking a chip calls on_change.
    let _ = h.find("suggestion-chip-0");
    h.press("suggestion-chip-0");
    let recorded = changes.lock().unwrap().clone();
    assert_eq!(recorded.len(), 1);
    assert!(!recorded[0].is_empty());
}
