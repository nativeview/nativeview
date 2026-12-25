//! Calm playground composition for live stages: [`DemoPanel`] lays one compact controls toolbar
//! above the demo (centred on its canvas) and one quiet line of [`DemoStat`] readouts below it.
//! [`demo_choice`], [`demo_range`], [`demo_toggle`], and [`demo_action`] are the toolbar's control
//! kinds (a segmented control for one-of-n settings, a slider for a number, a labelled checkbox for
//! on/off, a small secondary button for one-shot actions), all adaptive `nativeview-ui` controls, so every playground's
//! toolbar looks and behaves the same on every host.
//!
//! Selected settings show once, in their control: readouts carry state the controls do not
//! (counts, last action, resolved values), never a pill repeating the selected segment.

use std::borrow::Cow;
use std::rc::Rc;

use nativeview_abi::{FlexAlign, FlexJustify};
use nativeview_reactive::{Callback, LocalSignal};
use nativeview_style::TypedStyle;
use nativeview_tables::tables::{AriaLive, FlexWrap};
use nativeview_ui::{
    use_theme, Button, ButtonSize, ButtonVariant, Checkbox, CheckboxState, ListOption, SegmentedControl, Separator, Slider,
};
use nativeview_view::{AnyView, AriaProps, Node, Text, View};

use crate::tokens::text;

/// One quiet `label value` readout in a [`DemoPanel`]'s status line. The value text carries
/// `test_id`.
#[derive(Clone)]
pub struct DemoStat {
    test_id: String,
    label: String,
    value: Rc<dyn Fn() -> String>,
}

impl DemoStat {
    /// A readout labelled `label` whose value text (`test_id`) tracks `value`.
    pub fn new(test_id: impl Into<String>, label: impl Into<String>, value: impl Fn() -> String + 'static) -> Self {
        Self { test_id: test_id.into(), label: label.into(), value: Rc::new(value) }
    }

    fn view(self) -> AnyView {
        let value = self.value;
        AnyView::new(
            Node::new()
                .style(TypedStyle::row().align_items(FlexAlign::Baseline).gap(5.0).min_width_px(0.0))
                .child(Text(self.label).style(|| {
                    let theme = use_theme();
                    text(theme.typography.caption.size, 500, theme.text.tertiary)
                }))
                .child(Text(move || value()).test_id(self.test_id).style(|| {
                    let theme = use_theme();
                    text(theme.typography.caption.size, 500, theme.text.secondary).tabular_nums()
                })),
        )
    }
}

/// A live playground: an optional controls toolbar, the demo centred on its canvas, and an
/// optional status line of [`DemoStat`]s.
#[must_use]
pub struct DemoPanel {
    test_id: String,
    controls: Vec<AnyView>,
    stats: Vec<DemoStat>,
    demo: Vec<AnyView>,
    align_start: bool,
}

impl DemoPanel {
    /// An empty panel whose root carries `test_id`.
    pub fn new(test_id: impl Into<String>) -> Self {
        Self { test_id: test_id.into(), controls: Vec::new(), stats: Vec::new(), demo: Vec::new(), align_start: false }
    }

    /// Appends a toolbar control ([`demo_choice`], [`demo_toggle`], or a small button).
    pub fn control(mut self, control: impl View + 'static) -> Self {
        self.controls.push(AnyView::new(control));
        self
    }

    /// Appends a status-line readout.
    pub fn stat(mut self, stat: DemoStat) -> Self {
        self.stats.push(stat);
        self
    }

    /// Appends a demo child to the canvas (stacked, centred at its intrinsic size: a control
    /// whose field spans its container, like a `Select` or `DatePicker`, hugs its content).
    pub fn demo(mut self, view: impl View + 'static) -> Self {
        self.demo.push(AnyView::new(view));
        self
    }

    /// Stretches demo children to the canvas width instead of centring them (forms, lists,
    /// charts).
    pub fn fill(mut self) -> Self {
        self.align_start = true;
        self
    }

    /// Builds the panel.
    pub fn build(self) -> Node {
        let Self { test_id, controls, stats, demo, align_start } = self;
        let toolbar = (!controls.is_empty()).then(|| {
            AnyView::new((
                Node::new()
                    .test_id(format!("{test_id}-toolbar"))
                    .style(
                        TypedStyle::row()
                            .width_pct(100.0)
                            .min_width_px(0.0)
                            .flex_wrap(FlexWrap::Wrap)
                            .align_items(FlexAlign::Center)
                            .gap(8.0)
                            .padding_xy(12.0, 8.0),
                    )
                    .children(controls),
                Separator::new(),
            ))
        });
        let status = (!stats.is_empty()).then(|| {
            let items: Vec<AnyView> = stats.into_iter().map(DemoStat::view).collect();
            AnyView::new((
                Separator::new(),
                Node::new()
                    .test_id(format!("{test_id}-status"))
                    .aria(AriaProps::new().live(AriaLive::Polite))
                    .style(
                        TypedStyle::row()
                            .width_pct(100.0)
                            .min_width_px(0.0)
                            .flex_wrap(FlexWrap::Wrap)
                            .align_items(FlexAlign::Center)
                            .gap(14.0)
                            .padding_xy(12.0, 7.0),
                    )
                    .children(items),
            ))
        });
        let canvas = Node::new()
            .test_id(format!("{test_id}-canvas"))
            .style(move || {
                let st = TypedStyle::col()
                    .width_pct(100.0)
                    .min_width_px(0.0)
                    .min_height_px(132.0)
                    .justify_content(FlexJustify::Center)
                    .gap(12.0)
                    .padding_xy(20.0, 22.0);
                if align_start { st.align_items(FlexAlign::Stretch) } else { st.align_items(FlexAlign::Center) }
            })
            .children(if align_start { demo } else { demo.into_iter().map(hug).collect() });
        Node::new()
            .test_id(test_id)
            .style(TypedStyle::col().width_pct(100.0).min_width_px(0.0))
            .child(toolbar)
            .child(canvas)
            .child(status)
    }
}

/// `view` in a shrink-to-fit box: a centred flex item sizes to its content, so a child sized
/// `width: 100%` resolves against that content width instead of spanning the canvas.
fn hug(view: AnyView) -> AnyView {
    AnyView::new(Node::new().style(TypedStyle::col().max_width_pct(100.0).min_width_px(0.0)).child(view))
}

/// A one-of-n toolbar setting: an adaptive [`SegmentedControl`] (`test_id`; each segment is
/// `<test_id>-option-<slug>`) over `options` (`(value, slug, label)`), showing `get()` and
/// reporting choices to `set`.
pub fn demo_choice<T: Copy + PartialEq + 'static>(
    test_id: impl Into<String>,
    label: impl Into<String>,
    options: &'static [(T, &'static str, &'static str)],
    get: impl Fn() -> T + 'static,
    set: impl Fn(T) + 'static,
) -> AnyView {
    let list: Vec<ListOption> = options.iter().map(|(_, slug, label)| ListOption::new(*slug, *label)).collect();
    AnyView::new(
        SegmentedControl::builder()
            .test_id(test_id.into())
            .accessibility_label(label.into())
            .options(list)
            .value(move || {
                let current = get();
                options.iter().find(|(v, _, _)| *v == current).map(|(_, slug, _)| Cow::Borrowed(*slug))
            })
            .on_change(Callback::new(move |slug: String| {
                if let Some((v, _, _)) = options.iter().find(|(_, s, _)| *s == slug) {
                    set(*v);
                }
            }))
            .nv_style(TypedStyle::new().width_auto())
            .build(),
    )
}

/// A number toolbar setting: a labelled [`Slider`] (`test_id`) over `(min, max, step)`, showing
/// `get()` and reporting every move to `set`.
pub fn demo_range(
    test_id: impl Into<String>,
    label: impl Into<String>,
    (min, max, step): (f64, f64, f64),
    get: impl Fn() -> f64 + 'static,
    set: impl Fn(f64) + 'static,
) -> AnyView {
    let label = label.into();
    AnyView::new(
        Node::new()
            .style(TypedStyle::row().align_items(FlexAlign::Center).gap(8.0))
            .child(Text(label.clone()).style(|| {
                let theme = use_theme();
                text(theme.typography.ui.size, 400, theme.text.primary)
            }))
            .child(
                Node::new().style(TypedStyle::new().width_px(140.0)).child(
                    Slider::builder()
                        .test_id(test_id.into())
                        .accessibility_label(label)
                        .value(move || get())
                        .min(min)
                        .max(max)
                        .step(step)
                        .on_change(Callback::new(move |v: f64| set(v)))
                        .build(),
                ),
            ),
    )
}

/// An on/off toolbar setting: an adaptive labelled [`Checkbox`] (`test_id`) bound to `value`.
pub fn demo_toggle(test_id: impl Into<String>, label: impl Into<String>, value: LocalSignal<bool>) -> AnyView {
    AnyView::new(
        Checkbox::builder()
            .test_id(test_id.into())
            .label(label.into())
            .checked(move || if value.get() { CheckboxState::Checked } else { CheckboxState::Unchecked })
            .on_change(Callback::new(move |next: bool| value.set(next)))
            .build(),
    )
}

/// A one-shot toolbar action (`Reset`, `Load sample`): a small secondary [`Button`] (`test_id`).
pub fn demo_action(test_id: impl Into<String>, label: impl Into<String>, on_press: impl Fn() + 'static) -> AnyView {
    let label = label.into();
    AnyView::new(
        Button::builder()
            .test_id(test_id.into())
            .variant(ButtonVariant::Secondary)
            .size(ButtonSize::Sm)
            .on_press(Callback::new(move |()| on_press()))
            .children(AnyView::new(Text(label)))
            .build(),
    )
}
