//! Complication-style dials composed from [`Dial`]: every one is the same component with a
//! different shape, scale, paint, marker, and center. Their readings step through a short loop.

use nativeview_abi::{ColorRgba, FlexAlign, FlexJustify};
use nativeview_motion::content::{ContentTransition, TransitionText};
use nativeview_motion::value::{use_animated_signal, with_repeat, with_timing, Repeat};
use nativeview_motion::EasingCurve;
use nativeview_reactive::{Memo, ReadSignal};
use nativeview_style::TypedStyle;
use nativeview_svg::{Paint, SvgPicture, SvgValue, VectorShape, parse_svg_path_data};
use nativeview_tables::tables::FlexWrap;
use nativeview_ui::{
    Appearance, GradientStop, Dial, DialMarker, DialPaint, DialScale, DialShape, Skin, ThemeConfig, ThemeProvider, use_theme,
};
use nativeview_view::{AnyView, LeafNode, Node, Prop, Text, View, component, table_value, view};

/// Diameter of one dial.
pub const DIAL_SIZE: f32 = 96.0;
/// Four dials and the space around them.
const GRID_WIDTH: f32 = DIAL_SIZE * 4.0 + 28.0 * 5.0;
/// Seconds one reading stays.
const STEP_S: f32 = 1.4;
const STEPS: usize = 6;

const GREEN: ColorRgba = ColorRgba::rgb(52, 199, 89);
const RED: ColorRgba = ColorRgba::rgb(255, 69, 58);
const BLUE: ColorRgba = ColorRgba::rgb(10, 132, 255);
const SKY: ColorRgba = ColorRgba::rgb(100, 190, 245);
const ORANGE: ColorRgba = ColorRgba::rgb(255, 149, 0);

const BOLT: &str = "M13 2 4 14h7l-1 8 9-12h-7z";
const PLANE: &str = "M12 2c-1 0-1.6 1-1.6 2.4V9L2.5 14v2l7.9-2.4v4.6L8 20v1.6l4-1 4 1V20l-2.4-1.8v-4.6L21.5 16v-2l-7.9-5V4.4C13.6 3 13 2 12 2z";
const UMBRELLA: &str = "M12 2.5A10 10 0 0 0 2 13h9v6a1.5 1.5 0 0 1-3 0H6.2a3.3 3.3 0 0 0 6.6 0v-6H22A10 10 0 0 0 12 2.5z";

/// Filled 24-unit glyph in `color`.
fn glyph(path: &'static str, size: f32, color: impl Fn() -> ColorRgba + 'static) -> AnyView {
    let shape = VectorShape::filled(parse_svg_path_data(path), Paint::CURRENT_COLOR);
    let picture = SvgPicture::new((0.0, 0.0, 24.0, 24.0), vec![shape]);
    AnyView::new(
        LeafNode::new()
            .with(table_value::<SvgValue, _>(Prop::Derived(Box::new(move || SvgValue {
                picture: Some(picture.clone()),
                tint: Some(color().into()),
                mirror_directional: false,
            }))))
            .style(TypedStyle::new().width_px(size).height_px(size)),
    )
}

/// Reading of a dial whose digits roll when it changes.
fn number(value: Memo<f32>) -> AnyView {
    AnyView::new(
        TransitionText::new(move || format!("{:.0}", value.get()), ContentTransition::numeric())
            .value(move || f64::from(value.get()))
            .style(move || TypedStyle::new().font_size(28.0).font_weight(500).color(use_theme().text.primary)),
    )
}

/// Small text under a reading.
fn caption(text: impl Fn() -> &'static str + 'static, color: impl Fn() -> ColorRgba + 'static) -> AnyView {
    AnyView::new(Text(move || text().to_owned()).style(move || TypedStyle::new().font_size(14.0).font_weight(600).color(color())))
}

/// Keeps `view` clear of the ring in the gap at the bottom of an open dial.
fn in_gap(view: AnyView) -> AnyView {
    AnyView::new(Node::new().style(TypedStyle::new().padding(3.0)).child(view))
}

fn ink() -> ColorRgba {
    use_theme().text.primary
}

/// Colors from `from` to `to` along the scale.
fn fade(from: ColorRgba, to: ColorRgba) -> DialPaint {
    DialPaint::Gradient(vec![GradientStop::new(0.0, from), GradientStop::new(1.0, to)])
}

/// Air quality: a colored scale and a dot on it.
fn air_quality(aqi: Memo<f32>) -> AnyView {
    let scale = DialPaint::Gradient(vec![
        GradientStop::new(0.0, GREEN),
        GradientStop::new(0.2, ColorRgba::rgb(240, 200, 60)),
        GradientStop::new(0.45, ColorRgba::rgb(255, 100, 70)),
        GradientStop::new(0.7, ColorRgba::rgb(215, 75, 160)),
        GradientStop::new(1.0, ColorRgba::rgb(115, 90, 215)),
    ]);
    AnyView::new(view! {
        Dial(
            test_id: "dial-aqi",
            size_px: DIAL_SIZE,
            value: aqi,
            max: 300.0,
            track: scale,
            fill: DialPaint::None,
            marker: DialMarker::Dot,
            label: "Air quality",
            value_text: move || format!("{:.0}", aqi.get()),
            caption: in_gap(caption(|| "AQI", ink)),
        ) {
            {number(aqi)}
        }
    })
}

/// Charge: a plain fill and a bolt.
fn battery(percent: Memo<f32>) -> AnyView {
    AnyView::new(view! {
        Dial(
            test_id: "dial-battery",
            size_px: DIAL_SIZE,
            value: percent,
            max: 100.0,
            fill: DialPaint::Solid(GREEN),
            label: "Battery",
            value_text: move || format!("{:.0} percent", percent.get()),
            caption: in_gap(glyph(BOLT, 20.0, move || if percent.get() >= 70.0 { GREEN } else { ink() })),
        ) {
            {number(percent)}
        }
    })
}

/// Chance of rain: a fading fill that ends in a dot.
fn rain(percent: Memo<f32>) -> AnyView {
    AnyView::new(view! {
        Dial(
            test_id: "dial-rain",
            size_px: DIAL_SIZE,
            value: percent,
            max: 100.0,
            fill: fade(SKY, BLUE),
            marker: DialMarker::Dot,
            label: "Chance of rain",
            value_text: move || format!("{:.0} percent", percent.get()),
            caption: in_gap(glyph(UMBRELLA, 20.0, ink)),
        ) {
            {number(percent)}
        }
    })
}

/// Stock price: fills away from yesterday's close, green above and red below.
fn stock(price: Memo<f32>) -> AnyView {
    const CLOSE: f32 = 185.0;
    AnyView::new(view! {
        Dial(
            test_id: "dial-stock",
            size_px: DIAL_SIZE,
            value: price,
            min: 165.0,
            max: 205.0,
            origin: Some(CLOSE),
            fill: DialPaint::Solid(GREEN),
            fill_below: Some(DialPaint::Solid(RED)),
            marker: DialMarker::Dot,
            label: "Share price",
            value_text: move || format!("{:.0} dollars", price.get()),
            caption: in_gap(caption(|| "$", move || if price.get() < CLOSE { RED } else { GREEN })),
        ) {
            {number(price)}
        }
    })
}

/// Minutes left: a ring of dots.
fn timer(minutes: Memo<f32>) -> AnyView {
    AnyView::new(view! {
        Dial(
            test_id: "dial-timer",
            size_px: DIAL_SIZE,
            thickness_px: Some(3.0),
            value: minutes,
            max: 60.0,
            shape: DialShape::Ring,
            scale: DialScale::Dots(60),
            fill: DialPaint::Solid(ORANGE),
            label: "Timer",
            value_text: move || format!("{:.0} minutes left", minutes.get()),
        ) {
            {number(minutes)}
        }
    })
}

/// Flight: a plane rides the dotted route.
fn flight(minutes_left: Memo<f32>) -> AnyView {
    AnyView::new(view! {
        Dial(
            test_id: "dial-flight",
            size_px: DIAL_SIZE,
            thickness_px: Some(4.0),
            value: move || 90.0 - minutes_left.get(),
            max: 90.0,
            scale: DialScale::Dots(28),
            fill: DialPaint::Solid(BLUE),
            marker_view: glyph(PLANE, 20.0, ink),
            marker_turns: true,
            label: "Flight to Nice",
            value_text: move || format!("{:.0} minutes left", minutes_left.get()),
            caption: in_gap(caption(|| "NCE", ink)),
        ) {
            {number(minutes_left)}
        }
    })
}

/// Bearing: ticks all around and a pointer.
fn compass(degrees: Memo<f32>) -> AnyView {
    const POINTS: [&str; 8] = ["N", "NE", "E", "SE", "S", "SW", "W", "NW"];
    const POINTER: &str = "M12 6 18 17H6z";
    AnyView::new(view! {
        Dial(
            test_id: "dial-compass",
            size_px: DIAL_SIZE,
            thickness_px: Some(7.0),
            value: degrees,
            max: 360.0,
            shape: DialShape::Ring,
            scale: DialScale::Ticks(72),
            fill: DialPaint::None,
            marker_view: glyph(POINTER, 16.0, || RED),
            label: "Heading",
            value_text: move || format!("{:.0} degrees", degrees.get()),
            caption: AnyView::new(Node::new().style(TypedStyle::new().padding(14.0)).child(caption(
                move || POINTS[(degrees.get() / 45.0).round() as usize % 8],
                ink,
            ))),
        ) {
            {number(degrees)}
        }
    })
}

/// Satellite pass: a marker in constant motion on its orbit.
fn orbit() -> AnyView {
    const SATELLITE: &str = "M3 4h5v16H3zM16 4h5v16h-5zM8 11h8v2H8z";
    let turn = use_animated_signal(0.0, with_repeat(with_timing(1.0, 9_000, EasingCurve::Linear), Repeat::Infinite, false));
    AnyView::new(view! {
        Dial(
            test_id: "dial-orbit",
            size_px: DIAL_SIZE,
            thickness_px: Some(4.0),
            value: 0.25,
            shape: DialShape::Ring,
            scale: DialScale::Dots(40),
            fill: DialPaint::Solid(BLUE),
            label: "Satellite pass",
        ) {
            Dial(
                size_px: DIAL_SIZE,
                thickness_px: Some(4.0),
                value: turn,
                spring: None,
                shape: DialShape::Ring,
                track: DialPaint::None,
                fill: DialPaint::None,
                marker_view: glyph(SATELLITE, 18.0, ink),
                marker_turns: true,
            ) {
                Node(style: TypedStyle::new().width_px(12.0).height_px(12.0).radius(6.0).border(6.0, BLUE))
            }
        }
    })
}

/// The reading for the current step of the loop.
fn reading(step: Memo<usize>, readings: [f32; STEPS]) -> Memo<f32> {
    Memo::new(move || readings[step.get() % STEPS])
}

/// All dials in a grid; `step` picks their readings.
fn grid(step: Memo<usize>) -> AnyView {
    let cells = vec![
        air_quality(reading(step, [62.0, 95.0, 148.0, 176.0, 120.0, 48.0])),
        timer(reading(step, [15.0, 14.0, 13.0, 12.0, 11.0, 10.0])),
        battery(reading(step, [69.0, 72.0, 86.0, 98.0, 100.0, 84.0])),
        orbit(),
        compass(reading(step, [318.0, 329.0, 342.0, 348.0, 308.0, 285.0])),
        rain(reading(step, [36.0, 45.0, 63.0, 72.0, 74.0, 57.0])),
        flight(reading(step, [85.0, 75.0, 61.0, 45.0, 28.0, 6.0])),
        stock(reading(step, [187.0, 191.0, 192.0, 182.0, 177.0, 180.0])),
    ];
    AnyView::new(
        Node::new()
            .test_id("dial-gallery")
            .style(move || {
                let theme = use_theme();
                TypedStyle::row()
                    .flex_wrap(FlexWrap::Wrap)
                    .justify(FlexJustify::Center)
                    .align(FlexAlign::Center)
                    .width_pct(100.0)
                    .max_width_px(GRID_WIDTH)
                    .gap(28.0)
                    .padding(28.0)
                    .bg(theme.surface.base)
            })
            .child(cells),
    )
}

/// The dials in a light or dark theme, playing on their own, or resting at reading `still`.
#[component]
pub fn DialGallery(
    #[prop(default = false)] dark: bool,
    #[prop(default)] still: Option<usize>,
) -> impl View {
    let seconds: ReadSignal<f32> = use_animated_signal(0.0, {
        let span = STEP_S * STEPS as f32;
        with_repeat(with_timing(span, (span * 1_000.0) as u32, EasingCurve::Linear), Repeat::Infinite, false)
    });
    let step = Memo::new(move || still.unwrap_or_else(|| (seconds.get() / STEP_S) as usize % STEPS));
    let appearance = if dark { Appearance::DARK } else { Appearance::LIGHT };
    let theme = ThemeConfig::new(Skin::Precision).resolve(appearance);
    view! {
        ThemeProvider(theme: theme) {
            Node(style: move || {
                TypedStyle::col()
                    .align(FlexAlign::Center)
                    .justify(FlexJustify::Center)
                    .width_pct(100.0)
                    .min_height_pct(100.0)
                    .bg(use_theme().surface.base)
            }) {
                {grid(step)}
            }
        }
    }
}
