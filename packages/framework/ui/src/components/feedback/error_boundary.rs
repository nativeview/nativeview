//! Theme-aware [`ErrorBoundary`] wrapper built directly on `nativeview_view::ErrorBoundary`.

pub use nativeview_reactive::{
    throw_error, throw_ui_error, ui_error, CapturedError, ErrorBoundaryReset, ErrorContext,
    UiError, UiErrorReport,
};
use nativeview_reactive::Callback;
use nativeview_style::TypedStyle;
use nativeview_tables::tables::{AriaLive, AriaRole, OverflowWrap, TextAlign};
use nativeview_view::{
    component, AnyView, AriaProps, ChildrenFn, Node, OptTextProp, Text, View,
};

use crate::components::roles::error_text;
use crate::components::{Button, ButtonSize, ButtonVariant, Card, CardVariant};
use crate::surface::{SurfaceStyleExt, TypedTextStyle};
use crate::theme::use_theme;

type FallbackRenderFn = Box<dyn Fn(UiErrorReport, ErrorBoundaryReset) -> AnyView>;

/// Optional custom fallback renderer for [`ErrorBoundary`].
///
/// Defaults to `None` (renders the built-in themed [`Card`] + Retry [`Button`] fallback).
#[derive(Default)]
pub struct ErrorFallback(Option<FallbackRenderFn>);

impl ErrorFallback {
    /// Creates a custom [`ErrorFallback`] from any repeatable view closure.
    #[inline]
    pub fn new<V: View + 'static>(
        f: impl Fn(UiErrorReport, ErrorBoundaryReset) -> V + 'static,
    ) -> Self {
        Self(Some(Box::new(move |report, reset| {
            AnyView::new(f(report, reset))
        })))
    }

    /// Returns `true` when a custom fallback closure was supplied.
    #[inline]
    pub fn is_custom(&self) -> bool {
        self.0.is_some()
    }

    #[inline]
    pub(crate) fn into_inner(self) -> Option<FallbackRenderFn> {
        self.0
    }
}

impl<V: View + 'static, F: Fn(UiErrorReport, ErrorBoundaryReset) -> V + 'static> From<F>
    for ErrorFallback
{
    #[inline]
    fn from(f: F) -> Self {
        Self::new(f)
    }
}

/// Theme-aware subtree [`ErrorBoundary`] isolating render `Result` errors and panics.
///
/// Delegates directly to `nativeview_view::ErrorBoundary` (backed by
/// `nativeview_reactive::ErrorContext`), rendering a themed [`Card`] + Retry [`Button`] fallback
/// by default when `fallback` is unset.
#[component]
pub fn ErrorBoundary(
    #[prop(default, into)] fallback: ErrorFallback,
    #[prop(optional, strip_option, into)] on_error: Option<Callback<UiErrorReport>>,
    #[prop(optional, strip_option, into)] on_reset: Option<Callback<u32>>,
    #[prop(optional, strip_option, into)] title: Option<String>,
    #[prop(optional, strip_option, into)] retry_label: Option<String>,
    #[prop(optional, strip_option, into)] test_id: Option<String>,
    children: ChildrenFn,
) -> impl View {
    let fallback_fn: FallbackRenderFn = match fallback.into_inner() {
        Some(custom) => custom,
        None => {
            let fallback_title = title.unwrap_or_else(|| "Something went wrong".to_owned());
            let fallback_retry = retry_label.unwrap_or_else(|| "Retry".to_owned());
            let fallback_tid = test_id;
            Box::new(move |report: UiErrorReport, reset: ErrorBoundaryReset| {
                let mut fb = DefaultErrorFallbackView::builder()
                    .title(fallback_title.clone())
                    .retry_label(fallback_retry.clone())
                    .report(report)
                    .reset(reset);
                if let Some(ref tid) = fallback_tid {
                    fb = fb.test_id(tid.clone());
                }
                AnyView::new(fb.build())
            })
        }
    };

    let mut boundary =
        nativeview_view::ErrorBoundary::new(move || children.call(), move |report, reset| {
            fallback_fn(report, reset)
        });
    if let Some(cb) = on_error {
        boundary = boundary.on_error(move |report| {
            let _ = cb.try_call(report.clone());
        });
    }
    if let Some(cb) = on_reset {
        boundary = boundary.on_reset(cb);
    }
    boundary
}

#[component]
fn DefaultErrorFallbackView(
    title: String,
    retry_label: String,
    report: UiErrorReport,
    reset: ErrorBoundaryReset,
    #[prop(default)] test_id: OptTextProp,
) -> impl View {
    let base_id = nativeview_reactive::untrack(|| test_id.get())
        .map(std::borrow::Cow::into_owned)
        .unwrap_or_else(|| "nv-error-boundary".to_owned());
    let title_id = format!("{base_id}-title");
    let msg_id = format!("{base_id}-message");
    let retry_id = format!("{base_id}-retry");

    Node::new()
        .test_id(base_id)
        .aria(
            AriaProps::new()
                .role(AriaRole::Alert)
                .live(AriaLive::Assertive),
        )
        .child(
            Card::builder()
                .variant(CardVariant::Outlined)
                .children((
                    Text(title).test_id(title_id).style(move || {
                        let theme = use_theme();
                        TypedStyle::new()
                            .min_width_px(0.0)
                            .overflow_wrap(OverflowWrap::BreakWord)
                            .line_height_ratio(theme.typography.body.line_height)
                            .text_style(TypedTextStyle {
                                color: error_text(&theme),
                                font_size: theme.typography.body.size,
                                font_weight: 600,
                                text_align: TextAlign::Start,
                                opacity: 1.0,
                            })
                    }),
                    Text(report.message).test_id(msg_id).style(move || {
                        let theme = use_theme();
                        TypedStyle::new()
                            .min_width_px(0.0)
                            .overflow_wrap(OverflowWrap::BreakWord)
                            .line_height_ratio(theme.typography.ui.line_height)
                            .text_style(TypedTextStyle {
                                color: theme.text.secondary,
                                font_size: theme.typography.ui.size,
                                font_weight: 400,
                                text_align: TextAlign::Start,
                                opacity: 1.0,
                            })
                    }),
                    Button::builder()
                        .test_id(retry_id)
                        .variant(ButtonVariant::Secondary)
                        .size(ButtonSize::Sm)
                        .on_press(move |()| reset.reset())
                        .children(Text(retry_label))
                        .build(),
                ))
                .build(),
        )
}
