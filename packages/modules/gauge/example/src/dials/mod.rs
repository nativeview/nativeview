//! Complication-style 3×3 dials gallery composed from [`Dial`] and [`CircularArc`]:
//! AQI, Timer, Battery, Satellite radar, Analog clock, Rain, Compass, Flight, and Stock.

mod art;

use nativeview_abi::{ColorRgba, FlexAlign, FlexJustify};
use nativeview_motion::content::{ContentTransition, TransitionText};
use nativeview_motion::value::{use_animated_signal, with_repeat, with_spring, with_timing, Repeat};
use nativeview_motion::{EasingCurve, SpringSpec};
use nativeview_reactive::{Memo, ReadSignal};
use nativeview_style::TypedStyle;
use nativeview_svg::{parse_svg_path_data, Paint, SvgPicture, SvgValue, VectorShape};
use nativeview_tables::tables::FlexWrap;
use nativeview_ui::{
    use_theme, Dial, DialMarker, DialPaint, DialScale, DialShape, GradientStop, Skin, ThemeConfig,
    ThemeMode, ThemeProvider,
};
use nativeview_view::{component, table_value, view, AnyView, LeafNode, Node, Prop, Text, View};

/// Diameter of one dial.
pub const DIAL_SIZE: f32 = 96.0;
/// Three dials and the space around them (3×3 square composition).
const GRID_WIDTH: f32 = DIAL_SIZE * 3.0 + 28.0 * 4.0;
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
/// Triangle pointing left so `marker_turns: true` aims it radially outward around the dial.
const POINTER_OUTWARD: &str = "M4 12 18.5 5.5 18.5 18.5Z";
/// Satellite silhouette (solar panels + circular body), aligned along its orbit.
const SATELLITE: &str = "M3 4h4.5v16H3zM16.5 4H21v16h-4.5zM9.2 9.2h5.6v5.6H9.2z";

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

/// Reading of a dial whose changed digits roll independently in place.
fn number(value: Memo<f32>) -> AnyView {
    AnyView::new(
        TransitionText::new(move || format!("{:.0}", value.get()), ContentTransition::numeric())
            .value(move || f64::from(value.get()))
            .style(move || TypedStyle::new().font_size(27.0).font_weight(500).color(use_theme().text.primary)),
    )
}

/// Small caption under a reading.
fn caption(text: impl Fn() -> &'static str + 'static, color: impl Fn() -> ColorRgba + 'static) -> AnyView {
    AnyView::new(Text(move || text().to_owned()).style(move || TypedStyle::new().font_size(13.5).font_weight(600).color(color())))
}

/// Keeps `view` clear of the ring in the gap at the bottom of an open dial.
fn in_gap(view: AnyView) -> AnyView {
    AnyView::new(Node::new().style(TypedStyle::new().padding(3.0)).child(view))
}

fn ink() -> ColorRgba {
    use_theme().text.primary
}

fn muted_ink() -> ColorRgba {
    use_theme().text.secondary
}

/// Smooth sRGB interpolation between `a` and `b`.
fn lerp_color(a: ColorRgba, b: ColorRgba, t: f32) -> ColorRgba {
    let u = t.clamp(0.0, 1.0);
    let mix = |x: u8, y: u8| (f32::from(x) + (f32::from(y) - f32::from(x)) * u).round() as u8;
    ColorRgba::rgba(mix(a.r, b.r), mix(a.g, b.g), mix(a.b, b.b), mix(a.a, b.a))
}

/// Colors from `from` to `to` along the scale.
fn fade(from: ColorRgba, to: ColorRgba) -> DialPaint {
    DialPaint::Gradient(vec![GradientStop::new(0.0, from), GradientStop::new(1.0, to)])
}

/// 1. Air quality: rainbow scale, cut-out dot, and animated 19-dot hexagonal particle cluster.
fn air_quality(aqi: Memo<f32>, still: bool) -> AnyView {
    let pulse: ReadSignal<f32> = use_animated_signal(
        0.2,
        if still {
            with_timing(0.2, 0, EasingCurve::Linear)
        } else {
            with_repeat(with_timing(1.0, 3_600, EasingCurve::Linear), Repeat::Infinite, false)
        },
    );
    let scale = DialPaint::Gradient(vec![
        GradientStop::new(0.0, GREEN),
        GradientStop::new(0.22, ColorRgba::rgb(240, 200, 60)),
        GradientStop::new(0.45, ColorRgba::rgb(255, 100, 70)),
        GradientStop::new(0.72, ColorRgba::rgb(215, 75, 160)),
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
            {art::aqi_hex_dots(move || aqi.get(), move || pulse.get())}
        }
    })
}

/// 2. Timer: 60-dot outer ring + subtle inner bezel ring with 4 cardinal ticks.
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
            {art::timer_inner_bezel(DIAL_SIZE)}
            {number(minutes)}
        }
    })
}

/// 3. Battery: vibrant green arc, rolling digits, and green bolt.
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
            caption: in_gap(glyph(BOLT, 19.0, move || if percent.get() >= 50.0 { GREEN } else { ink() })),
        ) {
            {number(percent)}
        }
    })
}

/// 4. Satellite pass: dotted ring, sweeping radar wedge, alpha-fading blue pass arc, concentric
/// inner ring, and orbiting satellite.
fn orbit(still: bool) -> AnyView {
    let turn = use_animated_signal(
        0.22,
        if still {
            with_timing(0.22, 0, EasingCurve::Linear)
        } else {
            with_repeat(with_timing(1.22, 8_000, EasingCurve::Linear), Repeat::Infinite, false)
        },
    );
    let wrapped_turn = move || turn.get().fract();
    AnyView::new(view! {
        Dial(
            test_id: "dial-orbit",
            size_px: DIAL_SIZE,
            thickness_px: Some(3.0),
            value: wrapped_turn,
            spring: None,
            shape: DialShape::Ring,
            scale: DialScale::Dots(40),
            fill: DialPaint::None,
            marker_view: glyph(SATELLITE, 16.0, ink),
            marker_turns: true,
            marker_gap_px: Some(8.5),
            label: "Satellite pass",
        ) {
            {art::radar_sweep(DIAL_SIZE, wrapped_turn)}
        }
    })
}

/// 5. Analog clock: 60 major/minor bezel ticks, `12/3/6/9` numerals, orange hour/minute hands with
/// hollow hub, and thin sweeping second hand.
fn clock(still: bool) -> AnyView {
    let secs = use_animated_signal(
        0.0,
        if still {
            with_timing(0.0, 0, EasingCurve::Linear)
        } else {
            with_repeat(with_timing(60.0, 60_000, EasingCurve::Linear), Repeat::Infinite, false)
        },
    );
    let numeral = |label: &'static str, left: f32, top: f32| {
        Node::new()
            .style(move || {
                TypedStyle::new()
                    .position_absolute()
                    .inset_left_px(left)
                    .inset_top_px(top)
                    .width_px(24.0)
                    .height_px(16.0)
                    .flex_col()
                    .align_items(FlexAlign::Center)
                    .justify_content(FlexJustify::Center)
                    .pointer_events_none()
            })
            .child(Text(label).style(move || {
                TypedStyle::new().font_size(12.5).font_weight(600).color(use_theme().text.primary)
            }))
    };
    AnyView::new(view! {
        Dial(
            test_id: "dial-clock",
            size_px: DIAL_SIZE,
            thickness_px: Some(6.5),
            value: 0.0,
            spring: None,
            shape: DialShape::Ring,
            scale: DialScale::MajorMinorTicks { count: 60, major_every: 5 },
            fill: DialPaint::None,
            label: "Clock",
            value_text: "10:10",
        ) {
            {numeral("12", DIAL_SIZE * 0.5 - 12.0, 12.0)}
            {numeral("3", DIAL_SIZE - 30.0, DIAL_SIZE * 0.5 - 8.0)}
            {numeral("6", DIAL_SIZE * 0.5 - 12.0, DIAL_SIZE - 28.0)}
            {numeral("9", 6.0, DIAL_SIZE * 0.5 - 8.0)}
            {art::clock_hands(DIAL_SIZE, move || secs.get())}
        }
    })
}

/// 6. Chance of rain: fading blue arc, cut-out dot, animated slanted raindrops, and umbrella.
fn rain(percent: Memo<f32>, still: bool) -> AnyView {
    let phase = use_animated_signal(
        0.15,
        if still {
            with_timing(0.15, 0, EasingCurve::Linear)
        } else {
            with_repeat(with_timing(1.15, 1_800, EasingCurve::Linear), Repeat::Infinite, false)
        },
    );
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
            caption: in_gap(glyph(UMBRELLA, 19.0, ink)),
        ) {
            {art::rain_drops(DIAL_SIZE, move || phase.get())}
            {number(percent)}
        }
    })
}

/// 7. Compass: 72 major/minor bezel ticks (12 dark 30° marks), outward red triangle with cut-out
/// gap, rolling bearing, and muted cardinal label.
fn compass(degrees: Memo<f32>) -> AnyView {
    const POINTS: [&str; 8] = ["N", "NE", "E", "SE", "S", "SW", "W", "NW"];
    AnyView::new(view! {
        Dial(
            test_id: "dial-compass",
            size_px: DIAL_SIZE,
            thickness_px: Some(7.5),
            value: degrees,
            max: 360.0,
            shape: DialShape::Ring,
            scale: DialScale::MajorMinorTicks { count: 72, major_every: 6 },
            fill: DialPaint::None,
            marker_view: glyph(POINTER_OUTWARD, 13.0, || RED),
            marker_turns: true,
            marker_gap_px: Some(7.0),
            label: "Heading",
            value_text: move || format!("{:.0} degrees", degrees.get()),
            caption: AnyView::new(Node::new().style(TypedStyle::new().padding(14.0)).child(caption(
                move || POINTS[(degrees.get() / 45.0).round() as usize % 8],
                muted_ink,
            ))),
        ) {
            {number(degrees)}
        }
    })
}

/// 8. Flight: 28-dot route with a rotated airplane clearing a cut-out gap in the dots.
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
            marker_view: glyph(PLANE, 19.0, ink),
            marker_turns: true,
            marker_gap_px: Some(11.0),
            label: "Flight to Nice",
            value_text: move || format!("{:.0} minutes left", minutes_left.get()),
            caption: in_gap(caption(|| "NCE", ink)),
        ) {
            {number(minutes_left)}
        }
    })
}

/// 9. Stock price: fills from yesterday's close (185) and smoothly blends green → amber → red as
/// the animated price crosses the origin.
fn stock(price: Memo<f32>) -> AnyView {
    const CLOSE: f32 = 185.0;
    let shown = use_animated_signal(price.get(), move || with_spring(price.get(), SpringSpec::gentle()));
    let tone = Memo::new(move || {
        // Blend smoothly across [181..189] centered at CLOSE (185): red -> warm amber -> green.
        let delta = ((shown.get() - CLOSE) / 4.0).clamp(-1.0, 1.0);
        let amber = ColorRgba::rgb(212, 132, 92);
        if delta >= 0.0 {
            lerp_color(amber, GREEN, delta)
        } else {
            lerp_color(amber, RED, -delta)
        }
    });
    AnyView::new(view! {
        Dial(
            test_id: "dial-stock",
            size_px: DIAL_SIZE,
            value: price,
            min: 165.0,
            max: 205.0,
            origin: Some(CLOSE),
            fill: move || Some(DialPaint::Solid(tone.get())),
            fill_below: move || Some(DialPaint::Solid(tone.get())),
            marker: DialMarker::Dot,
            label: "Share price",
            value_text: move || format!("{:.0} dollars", price.get()),
            caption: in_gap(caption(|| "$", move || tone.get())),
        ) {
            {number(price)}
        }
    })
}

/// The reading for the current step of the loop.
fn reading(step: Memo<usize>, readings: [f32; STEPS]) -> Memo<f32> {
    Memo::new(move || readings[step.get() % STEPS])
}

/// All nine dials in a 3×3 grid; `step` picks their readings.
fn grid(step: Memo<usize>, still: bool) -> AnyView {
    let cells = vec![
        air_quality(reading(step, [62.0, 95.0, 148.0, 176.0, 120.0, 48.0]), still),
        timer(reading(step, [15.0, 14.0, 13.0, 12.0, 11.0, 10.0])),
        battery(reading(step, [69.0, 77.0, 86.0, 98.0, 100.0, 84.0])),
        orbit(still),
        clock(still),
        rain(reading(step, [36.0, 45.0, 63.0, 71.0, 73.0, 57.0]), still),
        compass(reading(step, [318.0, 329.0, 342.0, 348.0, 308.0, 285.0])),
        flight(reading(step, [85.0, 75.0, 61.0, 48.0, 38.0, 32.0])),
        stock(reading(step, [190.0, 192.0, 187.0, 184.0, 180.0, 188.0])),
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

/// The nine dials in a light or dark theme, playing on their own, or resting at reading `still`.
#[component]
pub fn DialGallery(
    #[prop(default = false)] dark: bool,
    #[prop(default)] still: Option<usize>,
) -> impl View {
    let is_still = still.is_some();
    let seconds: ReadSignal<f32> = use_animated_signal(0.0, {
        let span = STEP_S * STEPS as f32;
        if is_still {
            with_timing(0.0, 0, EasingCurve::Linear)
        } else {
            with_repeat(with_timing(span, (span * 1_000.0) as u32, EasingCurve::Linear), Repeat::Infinite, false)
        }
    });
    let step = Memo::new(move || still.unwrap_or_else(|| (seconds.get() / STEP_S) as usize % STEPS));
    let mode = if dark { ThemeMode::Dark } else { ThemeMode::Light };
    let config = ThemeConfig::new(Skin::Precision).with_mode(mode);
    view! {
        ThemeProvider(config: Some(config)) {
            Node(style: move || {
                TypedStyle::col()
                    .align(FlexAlign::Center)
                    .justify(FlexJustify::Center)
                    .width_pct(100.0)
                    .min_height_pct(100.0)
                    .bg(use_theme().surface.base)
            }) {
                {grid(step, is_still)}
            }
        }
    }
}
