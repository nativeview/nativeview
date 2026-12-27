//! Aligned Flight Search demo: typed query letters widen a white vertical portal while
//! matching city names spring-align horizontally inside it with pixel-exact color inversion,
//! then click-expanding into a full white detail view with a staggered 14-day interactive
//! fare chart.

use std::rc::Rc;

use nativeview_abi::{ColorRgba, Dimension, FlexAlign, FlexJustify, InteractionEvent};
use nativeview_motion::value::{use_animated_signal, with_delay, with_spring};
use nativeview_motion::{AnimationSpec, KeyframeStep, NodeMotionExt, ReducedMotionBehavior, SpringSpec};
use nativeview_reactive::{LocalSignal, ReadSignal};
use nativeview_style::TypedStyle;
use nativeview_tables::tables::{AlignSelf, AriaRole, CursorKind, Interaction, PointerEvents, TextDecoration, WhiteSpace};
use nativeview_ui::{InputKind, NativeTextInput};
use nativeview_view::{AnyView, AriaProps, IntoAnyView, Node, NodeRef, Text, table_effect, use_node_rect, use_node_ref};
use crate::primitives::{ClipInsetRect, ClipInversionPortal};

const COBALT: ColorRgba = ColorRgba::rgb(0x18, 0x38, 0xD8);
const WHITE: ColorRgba = ColorRgba::rgb(0xFF, 0xFF, 0xFF);
const PERIWINKLE: ColorRgba = ColorRgba::rgb(0x9B, 0xB1, 0xF6);
const BAR_INACTIVE: ColorRgba = ColorRgba::rgb(0xDC, 0xE2, 0xFB);
const SOFT_COBALT: ColorRgba = ColorRgba::rgb(0x6B, 0x82, 0xE8);
const BOOKED_GREEN: ColorRgba = ColorRgba::rgb(0x0E, 0x9F, 0x6E);

const STRIP_SPRING: SpringSpec = SpringSpec::from_raw(380.0, 32.0, 1.0);
const ROW_SPRING: SpringSpec = SpringSpec::from_raw(340.0, 30.0, 1.0);
const PORTAL_SPRING: SpringSpec = SpringSpec::from_raw(280.0, 29.0, 1.0);
const BAR_SPRING: SpringSpec = SpringSpec::from_raw(320.0, 26.0, 1.0);
const STRIP_PAD_LEFT: f32 = 1.0;
const STRIP_PAD_RIGHT: f32 = 2.0;
const DAY_COUNT: usize = 14;
const FIRST_DAY: u8 = 11;
const INITIAL_QUERY: &str = "or";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct CityFlight { name: &'static str, min_fare: u16, fares: [u16; DAY_COUNT] }
const fn city(name: &'static str, min_fare: u16, fares: [u16; DAY_COUNT]) -> CityFlight { CityFlight { name, min_fare, fares } }

const CITIES: [CityFlight; 15] = [
    city("Lanzarote", 68, [112, 94, 86, 108, 124, 98, 79, 88, 74, 68, 92, 118, 104, 96]),
    city("New York", 312, [428, 396, 374, 410, 462, 445, 388, 354, 312, 338, 392, 448, 419, 382]),
    city("Orlando", 364, [452, 418, 398, 434, 478, 460, 412, 388, 364, 386, 424, 468, 442, 408]),
    city("Milan", 41, [78, 64, 58, 72, 86, 82, 62, 54, 49, 41, 56, 74, 68, 61]),
    city("Singapore", 498, [612, 578, 544, 592, 648, 624, 562, 536, 514, 498, 548, 618, 590, 556]),
    city("Toronto", 287, [376, 344, 322, 358, 398, 384, 336, 308, 287, 314, 352, 394, 368, 340]),
    city("Atlanta", 341, [436, 404, 382, 418, 458, 444, 396, 368, 341, 362, 408, 452, 426, 392]),
    city("Porto", 39, [74, 62, 54, 68, 82, 76, 58, 48, 44, 39, 52, 71, 65, 57]),
    city("Casablanca", 84, [165, 131, 148, 160, 152, 139, 165, 144, 161, 84, 118, 149, 136, 158]),
    city("Florence", 62, [108, 92, 84, 102, 118, 112, 88, 78, 69, 62, 82, 106, 98, 89]),
    city("Portland", 402, [498, 466, 442, 478, 524, 506, 458, 428, 402, 424, 468, 514, 486, 452]),
    city("Malaga", 46, [84, 71, 64, 78, 92, 88, 68, 59, 52, 46, 61, 82, 75, 66]),
    city("Cork", 32, [64, 52, 46, 58, 72, 68, 49, 42, 36, 32, 44, 61, 55, 48]),
    city("Auckland", 871, [1024, 968, 932, 988, 1064, 1038, 954, 912, 894, 871, 926, 1018, 982, 944]),
    city("Bordeaux", 44, [82, 68, 61, 74, 88, 84, 64, 56, 49, 44, 58, 79, 72, 63]),
];

fn find_match_offset(city: &str, query: &str) -> Option<usize> {
    if query.is_empty() { return Some(0); }
    let (h, n) = (city.as_bytes(), query.as_bytes());
    (n.len() <= h.len()).then(|| h.windows(n.len()).position(|w| w.iter().zip(n.iter()).all(|(a, b)| a.eq_ignore_ascii_case(b))))?
}

fn city_match_prefix<'a>(city: &'a str, query: &str) -> &'a str {
    match find_match_offset(city, query) { Some(offset) if !query.is_empty() => &city[..offset], _ => "" }
}

fn estimate_text_width(text: &str, font_size: f32) -> f32 {
    text.chars().map(|c| match c {
        'i' | 'l' | 'I' | 'j' | '.' | ',' | '!' => 0.27, 'f' | 'r' | 't' => 0.36, ' ' => 0.28,
        'm' | 'w' => 0.84, 'M' | 'W' => 0.90, 'A'..='Z' => 0.67, _ => 0.54,
    }).sum::<f32>() * font_size
}

fn measured_or_estimated_width(text: &str, measured: Option<f32>, font_size: f32) -> f32 {
    if text.is_empty() { 0.0 } else { measured.filter(|w| w.is_finite() && *w > 0.5).unwrap_or_else(|| estimate_text_width(text, font_size)) }
}

fn matching_indices(query: &str) -> Vec<usize> {
    CITIES.iter().enumerate().filter_map(|(i, c)| find_match_offset(c.name, query).map(|_| i)).collect()
}

fn match_rank(city_idx: usize, query: &str) -> Option<usize> {
    matching_indices(query).into_iter().position(|i| i == city_idx)
}

fn cheapest_day_index(city: &CityFlight) -> usize {
    city.fares.iter().enumerate().min_by_key(|&(_, &f)| f).map_or(0, |(i, _)| i)
}

const fn day_number(day_idx: usize) -> u8 { FIRST_DAY + (day_idx as u8) }

fn format_day_label(city: &CityFlight, day_idx: usize) -> String {
    let day = day_number(day_idx);
    if day_idx == cheapest_day_index(city) { format!("Cheapest day, {day} January") } else { format!("{day} January") }
}

fn bar_height_ratio(city: &CityFlight, day_idx: usize) -> f32 {
    let max_f = city.fares.iter().copied().max().unwrap_or(1).max(1) as f32;
    let fare = city.fares.get(day_idx).copied().unwrap_or(city.min_fare) as f32;
    (fare / max_f).clamp(0.20, 1.0)
}

fn step_active_city(current: usize, query: &str, delta: isize) -> usize {
    let matches = matching_indices(query);
    if matches.is_empty() { return current; }
    let pos = matches.iter().position(|&i| i == current).unwrap_or(0);
    matches[(pos as isize + delta).rem_euclid(matches.len() as isize) as usize]
}

fn scrub_day_index(pointer_x: f32, chart_x: f32, chart_w: f32) -> usize {
    if !pointer_x.is_finite() || !chart_x.is_finite() || !chart_w.is_finite() || chart_w <= 1.0 { return 0; }
    (((pointer_x - chart_x) / chart_w).clamp(0.0, 0.9999) * (DAY_COUNT as f32)) as usize
}

fn scrub_from_event(x: f32, norm_x: Option<f32>, bounds: Option<(f32, f32)>) -> Option<usize> {
    if let Some((bx, bw)) = bounds.filter(|&(_, w)| w.is_finite() && w > 1.0) {
        Some(scrub_day_index(x, bx, bw))
    } else {
        norm_x.filter(|n| n.is_finite()).map(|n| (n.clamp(0.0, 0.9999) * (DAY_COUNT as f32)) as usize)
    }
}

fn header_count_label(query: &str, count: usize) -> String {
    if query.is_empty() { format!("{} cities", CITIES.len()) } else if count == 1 { "1 match".to_owned() } else { format!("{count} matches") }
}

fn abs_fill() -> TypedStyle {
    TypedStyle::new().position_absolute().inset_top_px(0.0).inset_right_px(0.0).inset_bottom_px(0.0).inset_left_px(0.0)
}

fn label_style(size: f32, weight: u16, color: ColorRgba) -> TypedStyle {
    TypedStyle::new().font_size(size).font_weight(weight).color(color).white_space(WhiteSpace::NoWrap)
}

#[derive(Clone, Copy, Debug)]
struct LayoutMetrics {
    w: f32, h: f32, rail_x: f32, header_h: f32, list_top: f32, row_h: f32,
    font_size: f32, pad_x: f32, pad_top: f32, title_y: f32, title_scale: f32,
}

impl LayoutMetrics {
    fn from_size(raw_w: f32, raw_h: f32) -> Self {
        let w = if raw_w.is_finite() && raw_w > 120.0 { raw_w } else { 520.0 };
        let h = if raw_h.is_finite() && raw_h > 120.0 { raw_h } else { 520.0 };
        let compact = w < 380.0 || h < 360.0;
        let header_h = if compact { 44.0 } else { 58.0 };
        let list_top = header_h + 8.0;
        let pad_top = (h * 0.05).clamp(12.0, 32.0);
        Self {
            w, h, rail_x: w * 0.35, header_h, list_top,
            row_h: ((h - list_top - 10.0) / (CITIES.len() as f32)).clamp(20.0, 34.0),
            font_size: if compact { 15.0 } else { 19.0 },
            pad_x: (w * 0.06).clamp(16.0, 42.0), pad_top, title_y: pad_top + if compact { 26.0 } else { 36.0 },
            title_scale: if compact { 1.35 } else { 1.62 },
        }
    }
}

#[derive(Clone, Copy)]
struct FlightState {
    query: LocalSignal<String>, query_gen: LocalSignal<u32>, active_city: LocalSignal<usize>,
    hovered_city: LocalSignal<Option<usize>>, selected_city: LocalSignal<Option<usize>>,
    last_selected: LocalSignal<usize>, selected_day: LocalSignal<usize>, scrubbing: LocalSignal<bool>,
    booked_day: LocalSignal<Option<(usize, usize)>>, input_focused: LocalSignal<bool>, focus_request: LocalSignal<bool>,
}

impl FlightState {
    fn new() -> Self {
        let first = matching_indices(INITIAL_QUERY).first().copied().unwrap_or(0);
        Self {
            query: LocalSignal::new(INITIAL_QUERY.to_owned()), query_gen: LocalSignal::new(0),
            active_city: LocalSignal::new(first), hovered_city: LocalSignal::new(None),
            selected_city: LocalSignal::new(None), last_selected: LocalSignal::new(first),
            selected_day: LocalSignal::new(cheapest_day_index(&CITIES[first])),
            scrubbing: LocalSignal::new(false), booked_day: LocalSignal::new(None),
            input_focused: LocalSignal::new(false), focus_request: LocalSignal::new(false),
        }
    }

    fn current_city(&self) -> usize { self.selected_city.get().unwrap_or_else(|| self.last_selected.get()) }

    fn set_query(&self, next: String) {
        if find_match_offset(CITIES[self.active_city.peek()].name, &next).is_none()
            && let Some(first) = matching_indices(&next).first().copied()
        { self.active_city.set(first); }
        self.query.set(next);
    }

    fn clear_query(&self) {
        self.query.set(String::new());
        self.query_gen.set(self.query_gen.peek().wrapping_add(1));
        self.active_city.set(0);
        self.focus_request.set(true);
    }

    fn open_city(&self, idx: usize) {
        let idx = idx.min(CITIES.len() - 1);
        if self.last_selected.peek() != idx { self.booked_day.set(None); }
        self.active_city.set(idx);
        self.last_selected.set(idx);
        self.selected_day.set(cheapest_day_index(&CITIES[idx]));
        self.scrubbing.set(false);
        self.focus_request.set(false);
        self.selected_city.set(Some(idx));
    }

    fn close_detail(&self) { self.scrubbing.set(false); self.selected_city.set(None); self.focus_request.set(true); }

    fn toggle_booking(&self) {
        let key = (self.selected_city.peek().unwrap_or_else(|| self.last_selected.peek()), self.selected_day.peek());
        self.booked_day.set(if self.booked_day.peek() == Some(key) { None } else { Some(key) });
    }

    fn handle_key(&self, key: &str) -> bool {
        if self.selected_city.peek().is_some() {
            match key {
                "Escape" => self.close_detail(),
                "ArrowLeft" => self.selected_day.set(self.selected_day.peek().saturating_sub(1)),
                "ArrowRight" => self.selected_day.set((self.selected_day.peek() + 1).min(DAY_COUNT - 1)),
                "Enter" => self.toggle_booking(),
                _ => return false,
            }
            return true;
        }
        match key {
            "ArrowDown" | "ArrowUp" => {
                let q = self.query.peek();
                self.active_city.set(step_active_city(self.active_city.peek(), &q, if key == "ArrowDown" { 1 } else { -1 }));
                true
            }
            "Enter" => {
                let (q, cur) = (self.query.peek(), self.active_city.peek());
                let target = if find_match_offset(CITIES[cur].name, &q).is_some() { Some(cur) } else { matching_indices(&q).first().copied() };
                target.is_some_and(|i| { self.open_city(i); true })
            }
            "Escape" if !self.query.peek().is_empty() => { self.clear_query(); true }
            _ => false,
        }
    }
}

const PREVIEW_ROWS: [(&str, &str, &str, bool); 5] = [
    ("New Y", "ork", "£312", true),
    ("", "Orlando", "£364", false),
    ("Singap", "ore", "£498", false),
    ("T", "oronto", "£287", false),
    ("P", "orto", "£39", false),
];

/// Compact static zero-CPU gallery preview for the Aligned Flight Search demo.
#[must_use]
pub fn preview() -> AnyView {
    let base_rows: Vec<AnyView> = PREVIEW_ROWS.into_iter().map(|(prefix, rest, fare, active)| {
        let fg = if active { WHITE } else { PERIWINKLE };
        Node::new().style(TypedStyle::row().width_pct(100.0).height_px(30.0).align_items(FlexAlign::Center)).children((
            Node::new().style(TypedStyle::row().width_pct(35.0).justify_content(FlexJustify::FlexEnd)).children(Text(prefix).style(label_style(16.0, 600, fg))),
            Text(rest).style(label_style(16.0, 600, fg).flex_1()),
            Text(fare).style(label_style(12.0, 500, fg).padding_right(16.0).tabular_nums()),
        )).into_any_view()
    }).collect();
    let fg_rows: Vec<AnyView> = PREVIEW_ROWS.into_iter().map(|(_, rest, _, _)| {
        Node::new().style(TypedStyle::row().height_px(30.0).align_items(FlexAlign::Center))
            .children(Text(rest).style(label_style(16.0, 600, COBALT))).into_any_view()
    }).collect();
    let base = Node::new().style(TypedStyle::col().width_pct(100.0).height_pct(100.0).bg(COBALT)).children((
        Node::new().style(TypedStyle::row().width_pct(100.0).height_px(48.0).align_items(FlexAlign::Center).border_bottom_width(1.0).border_bottom_color(WHITE)).children((
            Node::new().style(TypedStyle::row().width_pct(35.0).padding_right(10.0).justify_content(FlexJustify::FlexEnd)).children(Text("Fly to").style(label_style(16.0, 500, PERIWINKLE))),
            Text(INITIAL_QUERY).style(label_style(16.0, 600, WHITE).padding_left(1.0).flex_1()),
            Text("9 matches").style(label_style(12.0, 500, PERIWINKLE).padding_right(16.0).tabular_nums()),
        )),
        Node::new().style(TypedStyle::col().width_pct(100.0).padding_top(10.0)).children(base_rows),
    ));
    let portal = Node::new()
        .style(TypedStyle::col().position_absolute().inset_top_px(0.0).inset_left(Dimension::Percent(35.0)).width_px(18.5).height_px(218.0).bg(WHITE).overflow_clip().pointer_events_none())
        .children((
            Node::new().style(TypedStyle::row().width_pct(100.0).height_px(48.0).align_items(FlexAlign::Center).border_bottom_width(1.0).border_bottom_color(COBALT))
                .children(Text(INITIAL_QUERY).style(label_style(16.0, 600, COBALT).padding_left(1.0))),
            Node::new().style(TypedStyle::col().padding_top(10.0)).children(fg_rows),
        ));
    Node::new().style(TypedStyle::new().position_relative().width_pct(100.0).height_pct(100.0).min_height_px(148.0).bg(COBALT).overflow_clip())
        .children((base, portal)).into_any_view()
}

fn caret_blink_animation() -> AnimationSpec {
    AnimationSpec::new("flight-caret-blink", 1060, [
        KeyframeStep::at(0.0).opacity(1.0), KeyframeStep::at(0.49).opacity(1.0),
        KeyframeStep::at(0.50).opacity(0.0), KeyframeStep::at(1.0).opacity(0.0),
    ]).infinite().reduced_motion(ReducedMotionBehavior::Pause)
}

fn build_probes(state: FlightState, metrics: Rc<dyn Fn() -> LayoutMetrics>, query_ref: NodeRef, prefix_refs: &[NodeRef]) -> AnyView {
    let style_for = |m: LayoutMetrics| label_style(m.font_size, 600, WHITE).position_absolute().inset_top_px(0.0).inset_left_px(0.0);
    let mq = Rc::clone(&metrics);
    let q_probe = Node::new().node_ref(query_ref).style(move || style_for(mq())).children(Text(move || state.query.get()));
    let p_probes: Vec<AnyView> = prefix_refs.iter().copied().enumerate().map(|(i, r)| {
        let mp = Rc::clone(&metrics);
        Node::new().node_ref(r).style(move || style_for(mp())).children(Text(move || city_match_prefix(CITIES[i].name, &state.query.get()).to_owned())).into_any_view()
    }).collect();
    Node::new().aria(AriaProps::new().hidden(true))
        .style(TypedStyle::new().position_absolute().inset_top_px(0.0).inset_left_px(0.0).opacity(0.0).pointer_events_none())
        .children((q_probe, p_probes)).into_any_view()
}

#[allow(clippy::too_many_arguments)]
fn build_city_row(
    idx: usize, inverted: bool, state: FlightState, metrics: Rc<dyn Fn() -> LayoutMetrics>,
    row_x: ReadSignal<f32>, row_y: ReadSignal<f32>, row_op: ReadSignal<f32>, detail_t: ReadSignal<f32>,
) -> AnyView {
    let (city, fare_text) = (&CITIES[idx], format!("£{}", CITIES[idx].min_fare));
    let (m_name, m_fare) = (Rc::clone(&metrics), Rc::clone(&metrics));
    let name_node = Node::new().style(move || {
        let (m, t, op) = (m_name(), detail_t.get().clamp(0.0, 1.0), row_op.get().clamp(0.0, 1.0));
        let is_hero = inverted && state.last_selected.get() == idx;
        let (x, y) = if is_hero { (row_x.get() * (1.0 - t) + m.pad_x * t, row_y.get() * (1.0 - t) + m.title_y * t) } else { (row_x.get(), row_y.get()) };
        let active = state.hovered_city.get() == Some(idx) || state.active_city.get() == idx;
        let color = if inverted { COBALT } else if active { WHITE } else { PERIWINKLE };
        label_style(m.font_size, if is_hero && t > 0.35 { 700 } else { 600 }, color)
            .position_absolute().inset_left_px(x).inset_top_px(y).height_px(m.row_h).flex_row().align_items(FlexAlign::Center)
            .scale(if is_hero { 1.0 + (m.title_scale - 1.0) * t } else { 1.0 }).transform_origin(0.0, 0.0)
            .opacity(if is_hero { op * (1.0 - t) + t } else { op * (1.0 - t) }).pointer_events_none()
    }).children(Text(city.name));

    let fare_node = Node::new().style(move || {
        let active = state.hovered_city.get() == Some(idx) || state.active_city.get() == idx;
        let color = if inverted { COBALT } else if active { WHITE } else { PERIWINKLE };
        label_style(13.5, 500, color)
            .position_absolute().inset_right_px(20.0).inset_top_px(row_y.get()).height_px(m_fare().row_h)
            .flex_row().align_items(FlexAlign::Center).tabular_nums().pointer_events_none()
            .opacity(row_op.get().clamp(0.0, 1.0) * (1.0 - detail_t.get().clamp(0.0, 1.0)))
    }).children(Text(fare_text));

    if inverted { return Node::new().children((name_node, fare_node)).into_any_view(); }
    let hit = Node::new().aria(AriaProps::new().role(AriaRole::Option).label(city.name))
        .style(move || {
            let live = state.selected_city.get().is_none() && row_op.get() > 0.35;
            TypedStyle::new().position_absolute().inset_left_px(0.0).inset_right_px(0.0).inset_top_px(row_y.get())
                .height_px(metrics().row_h).cursor(CursorKind::Pointer)
                .pointer_events(if live { PointerEvents::Auto } else { PointerEvents::None })
        })
        .on_pointer(InteractionEvent::PointerEnter, move |_| { state.hovered_city.set(Some(idx)); state.active_city.set(idx); })
        .on_pointer(InteractionEvent::PointerLeave, move |_| { if state.hovered_city.peek() == Some(idx) { state.hovered_city.set(None); } })
        .on_press(move |_| state.open_city(idx));
    Node::new().children((hit, name_node, fare_node)).into_any_view()
}

fn build_detail_overlay(
    state: FlightState, metrics: Rc<dyn Fn() -> LayoutMetrics>,
    portal_inset: Rc<dyn Fn() -> ClipInsetRect>, detail_t: ReadSignal<f32>, bar_rises: Vec<ReadSignal<f32>>,
) -> AnyView {
    let (chart_ref, m_root, m_pb, m_ct, m_ch) = (use_node_ref(), Rc::clone(&metrics), Rc::clone(&metrics), Rc::clone(&metrics), Rc::clone(&metrics));
    let chart_rect = use_node_rect(chart_ref);
    let bars: Vec<AnyView> = (0..DAY_COUNT).map(|d| {
        let (rise, m_bar, day_str) = (bar_rises[d], Rc::clone(&metrics), day_number(d).to_string());
        Node::new().aria(AriaProps::new().role(AriaRole::Option).label(format!("{} January", day_number(d))))
            .style(TypedStyle::col().flex_1().height_pct(100.0).align_items(FlexAlign::Center).justify_content(FlexJustify::FlexEnd).gap(4.0).cursor(CursorKind::Pointer))
            .on_pointer(InteractionEvent::PointerEnter, move |_| state.selected_day.set(d))
            .on_press(move |_| state.selected_day.set(d))
            .children((
                Node::new().style(move || {
                    let bh = (m_bar().h - if m_bar().h < 360.0 { 196.0 } else { 270.0 }).clamp(36.0, 210.0);
                    let h = (bh * bar_height_ratio(&CITIES[state.current_city()], d) * rise.get().clamp(0.0, 1.15)).max(3.0);
                    TypedStyle::new().width_pct(100.0).max_width_px(28.0).height_px(h).border_radius(5.0)
                        .bg(if state.selected_day.get() == d { COBALT } else { BAR_INACTIVE })
                }),
                Text(day_str).style(move || {
                    let active = state.selected_day.get() == d;
                    label_style(11.0, if active { 700 } else { 500 }, if active { COBALT } else { SOFT_COBALT }).tabular_nums()
                }),
            )).into_any_view()
    }).collect();

    let stop_scrub = move |cx: &mut nativeview_view::EventCx<'_, nativeview_abi::ValidatedEvent<'_>>| {
        if state.scrubbing.peek() {
            state.scrubbing.set(false);
            if let Some(node) = chart_ref.peek() { let _ = cx.release_pointer_capture(node); }
        }
    };
    let chart = Node::new().node_ref(chart_ref).aria(AriaProps::new().role(AriaRole::ListBox).label("January fares"))
        .style(move || TypedStyle::row().width_pct(100.0).flex_1().min_height_px(if m_ch().h < 360.0 { 48.0 } else { 100.0 }).align_items(FlexAlign::FlexEnd).justify_content(FlexJustify::SpaceBetween).gap(4.0).cursor(CursorKind::Pointer))
        .on_pointer(InteractionEvent::PointerDown, move |cx| {
            if cx.event().pointer_button() != 0 { return; }
            state.scrubbing.set(true);
            if let Some(node) = chart_ref.peek() { let _ = cx.set_pointer_capture(node); }
            if let Some(d) = scrub_from_event(cx.event().x(), cx.event().target_norm_x(), chart_rect.peek().map(|r| (r.x, r.width))) { state.selected_day.set(d); }
        })
        .on_pointer(InteractionEvent::PointerMove, move |cx| {
            if state.scrubbing.peek() && let Some(d) = scrub_from_event(cx.event().x(), cx.event().target_norm_x(), chart_rect.peek().map(|r| (r.x, r.width))) { state.selected_day.set(d); }
        })
        .on_pointer(InteractionEvent::PointerUp, stop_scrub)
        .on_pointer(InteractionEvent::PointerCancel, stop_scrub)
        .on_pointer(InteractionEvent::LostPointerCapture, move |_| state.scrubbing.set(false))
        .children(bars);

    let back_btn = Node::new().aria(AriaProps::new().role(AriaRole::Button).label("Back to search"))
        .style(TypedStyle::new().align_self(AlignSelf::FlexStart).padding_xy(2.0, 2.0).cursor(CursorKind::Pointer))
        .on_press(move |_| state.close_detail())
        .children(Text("Back").style(label_style(14.5, 500, COBALT).text_decoration(TextDecoration::UNDERLINE)));

    let price_block = Node::new().style(move || TypedStyle::col().gap(2.0).padding_top(if m_pb().h < 360.0 { 24.0 } else { 48.0 })).children((
        Text(move || format!("£{}", CITIES[state.current_city()].fares[state.selected_day.get()])).style(label_style(30.0, 700, COBALT).letter_spacing(-0.8).tabular_nums()),
        Text(move || format_day_label(&CITIES[state.current_city()], state.selected_day.get())).style(move || {
            let cheap = state.selected_day.get() == cheapest_day_index(&CITIES[state.current_city()]);
            label_style(13.5, if cheap { 600 } else { 500 }, if cheap { COBALT } else { SOFT_COBALT })
        }),
    ));

    let cta_btn = Node::new().aria(AriaProps::new().role(AriaRole::Button).label("Choose flight"))
        .style(move || {
            let booked = state.booked_day.get() == Some((state.current_city(), state.selected_day.get()));
            let btn_h = if m_ct().h < 360.0 { 36.0 } else { 46.0 };
            TypedStyle::row().width_pct(100.0).height_px(btn_h).border_radius(999.0).align_items(FlexAlign::Center).justify_content(FlexJustify::Center)
                .bg(if booked { BOOKED_GREEN } else { COBALT }).cursor(CursorKind::Pointer)
        })
        .on_press(move |_| state.toggle_booking())
        .children(Text(move || {
            let (c, d) = (state.current_city(), state.selected_day.get());
            if state.booked_day.get() == Some((c, d)) { format!("✓ Flight selected · {} Jan · £{}", day_number(d), CITIES[c].fares[d]) } else { "Choose flight".to_owned() }
        }).style(label_style(14.5, 600, WHITE).tabular_nums()));

    Node::new().aria(AriaProps::new().hidden(move || state.selected_city.get().is_none()))
        .style(move || {
            let m = m_root();
            let reveal = ((detail_t.get().clamp(0.0, 1.0) - 0.25) / 0.75).clamp(0.0, 1.0);
            abs_fill().flex_col().padding_xy(m.pad_x, m.pad_top).gap(if m.h < 360.0 { 8.0 } else { 14.0 }).clip_path(portal_inset().to_box_shape()).opacity(reveal)
                .pointer_events(if state.selected_city.get().is_some() { PointerEvents::Auto } else { PointerEvents::None })
        })
        .children((back_btn, price_block, chart, cta_btn)).into_any_view()
}

fn build_headers(state: FlightState, metrics: Rc<dyn Fn() -> LayoutMetrics>, query_width: Rc<dyn Fn() -> f32>, detail_t: ReadSignal<f32>) -> (AnyView, AnyView) {
    let (m_hdr, m_fly, m_fly_t, m_inp, m_inp_s, m_cnt) = (Rc::clone(&metrics), Rc::clone(&metrics), Rc::clone(&metrics), Rc::clone(&metrics), Rc::clone(&metrics), Rc::clone(&metrics));
    let base_header = Node::new()
        .style(move || {
            TypedStyle::new().position_absolute().inset_top_px(0.0).inset_left_px(0.0).inset_right_px(0.0).height_px(m_hdr().header_h)
                .border_bottom_width(1.0).border_bottom_color(WHITE).opacity(1.0 - detail_t.get().clamp(0.0, 1.0)).cursor(CursorKind::Text)
        })
        .on_press(move |_| state.focus_request.set(true))
        .children((
            Node::new().style(move || { let m = m_fly(); TypedStyle::row().position_absolute().inset_top_px(0.0).inset_left_px(0.0).width_px((m.rail_x - 10.0).max(40.0)).height_px(m.header_h).align_items(FlexAlign::Center).justify_content(FlexJustify::FlexEnd) })
                .children(Text("Fly to").style(move || label_style(m_fly_t().font_size, 500, PERIWINKLE))),
            Node::new().style(move || { let m = m_inp(); TypedStyle::row().position_absolute().inset_top_px(0.0).inset_left_px(m.rail_x).inset_right_px(88.0).height_px(m.header_h).align_items(FlexAlign::Center) })
                .children(
                    NativeTextInput::new().accessibility_label("Destination city query").input_kind(InputKind::Text)
                        .placeholder("city").placeholder_color(PERIWINKLE)
                        .value(move || state.query.get()).value_gen(move || state.query_gen.get())
                        .read_only(move || state.selected_city.get().is_some())
                        .autofocus(move || state.selected_city.get().is_none() && state.focus_request.get())
                        .nv_style(move || Some(TypedStyle::new().width_pct(100.0).height_pct(100.0).padding(0.0).border(0.0, ColorRgba::TRANSPARENT).bg(ColorRgba::TRANSPARENT).color(WHITE).font_size(m_inp_s().font_size).font_weight(600).ring_none()))
                        .on_change(move |next: String| state.set_query(next))
                        .on_focus(move |()| state.input_focused.set(true))
                        .on_blur(move |()| { state.input_focused.set(false); state.focus_request.set(false); })
                        .on_submit(move |_: String| { if state.selected_city.peek().is_none() { let _ = state.handle_key("Enter"); } })
                        .on_key_down(Rc::new(move |cx| { if state.handle_key(cx.event().key()) { cx.prevent_default(); cx.stop_propagation(); } })),
                ),
            Node::new().style(move || TypedStyle::row().position_absolute().inset_top_px(0.0).inset_right_px(20.0).height_px(m_cnt().header_h).align_items(FlexAlign::Center).pointer_events_none())
                .children(Text(move || { let q = state.query.get(); header_count_label(&q, matching_indices(&q).len()) }).style(label_style(12.5, 500, PERIWINKLE).tabular_nums())),
        )).into_any_view();

    let (m_fg, m_qt, m_qf, m_ct) = (Rc::clone(&metrics), Rc::clone(&metrics), Rc::clone(&metrics), metrics);
    let fg_header = Node::new()
        .style(move || {
            TypedStyle::new().position_absolute().inset_top_px(0.0).inset_left_px(0.0).inset_right_px(0.0).height_px(m_fg().header_h)
                .border_bottom_width(1.0).border_bottom_color(COBALT).opacity(1.0 - detail_t.get().clamp(0.0, 1.0)).pointer_events_none()
        })
        .children((
            Node::new().style(move || { let m = m_qt(); TypedStyle::row().position_absolute().inset_top_px(0.0).inset_left_px(m.rail_x).height_px(m.header_h).align_items(FlexAlign::Center) })
                .children(Text(move || state.query.get()).style(move || label_style(m_qf().font_size, 600, COBALT))),
            Node::new().animate(caret_blink_animation()).style(move || {
                let m = m_ct();
                let show = state.selected_city.get().is_none() && state.input_focused.get();
                TypedStyle::new().position_absolute().inset_left_px(m.rail_x + query_width() + 1.5).inset_top_px((m.header_h - m.font_size * 1.15) * 0.5)
                    .width_px(2.0).height_px(m.font_size * 1.15).border_radius(1.0).bg(COBALT).opacity(if show { 1.0 } else { 0.0 })
            }),
        )).into_any_view();
    (base_header, fg_header)
}

/// Full interactive Aligned Flight Search demo view.
#[must_use]
pub fn view() -> AnyView {
    let (state, root_ref, query_probe_ref) = (FlightState::new(), use_node_ref(), use_node_ref());
    let (root_rect, query_probe_rect) = (use_node_rect(root_ref), use_node_rect(query_probe_ref));
    let metrics: Rc<dyn Fn() -> LayoutMetrics> = Rc::new(move || match root_rect.get() {
        Some(r) => LayoutMetrics::from_size(r.width, r.height), None => LayoutMetrics::from_size(520.0, 520.0),
    });
    let prefix_refs: Vec<NodeRef> = (0..CITIES.len()).map(|_| use_node_ref()).collect();
    let prefix_rects: Vec<_> = prefix_refs.iter().copied().map(use_node_rect).collect();

    let m_q = Rc::clone(&metrics);
    let query_width: Rc<dyn Fn() -> f32> = Rc::new(move || measured_or_estimated_width(&state.query.get(), query_probe_rect.get().map(|r| r.width), m_q().font_size));
    let detail_t = use_animated_signal(0.0, move || with_spring(if state.selected_city.get().is_some() { 1.0 } else { 0.0 }, PORTAL_SPRING));

    let init_m = LayoutMetrics::from_size(520.0, 520.0);
    let init_qw = estimate_text_width(INITIAL_QUERY, init_m.font_size);
    let init_sh = (init_m.list_top + (matching_indices(INITIAL_QUERY).len() as f32) * init_m.row_h + 10.0).min(init_m.h);
    let (m_sl, qw_sw, m_sh, m_inset) = (Rc::clone(&metrics), Rc::clone(&query_width), Rc::clone(&metrics), Rc::clone(&metrics));
    let strip_left = use_animated_signal(init_m.rail_x - STRIP_PAD_LEFT, move || {
        let m = m_sl();
        with_spring((m.rail_x - STRIP_PAD_LEFT).max(0.0), STRIP_SPRING)
    });
    let strip_w = use_animated_signal(init_qw + STRIP_PAD_LEFT + STRIP_PAD_RIGHT, move || with_spring(if state.query.get().is_empty() { 2.0 } else { (qw_sw() + STRIP_PAD_LEFT + STRIP_PAD_RIGHT).max(10.0) }, STRIP_SPRING));
    let strip_h = use_animated_signal(init_sh, move || {
        let (m, count) = (m_sh(), matching_indices(&state.query.get()).len());
        with_spring(if count == 0 { m.header_h } else { (m.list_top + (count as f32) * m.row_h + 10.0).min(m.h) }, STRIP_SPRING)
    });
    let portal_inset: Rc<dyn Fn() -> ClipInsetRect> = Rc::new(move || {
        let m = m_inset();
        ClipInsetRect::from_rect(m.w, m.h, strip_left.get(), 0.0, strip_w.get(), strip_h.get(), 0.0).lerp(ClipInsetRect::ZERO, detail_t.get())
    });

    let (mut row_x, mut row_y, mut row_op) = (Vec::with_capacity(15), Vec::with_capacity(15), Vec::with_capacity(15));
    for idx in 0..CITIES.len() {
        let (p_rect, init_rank) = (prefix_rects[idx], match_rank(idx, INITIAL_QUERY));
        let init_x = (init_m.rail_x - estimate_text_width(city_match_prefix(CITIES[idx].name, INITIAL_QUERY), init_m.font_size)).max(10.0);
        let (mx, my) = (Rc::clone(&metrics), Rc::clone(&metrics));
        row_x.push(use_animated_signal(init_x, move || {
            let (m, q) = (mx(), state.query.get());
            let target = if q.is_empty() || find_match_offset(CITIES[idx].name, &q).is_none() { m.rail_x } else {
                (m.rail_x - measured_or_estimated_width(city_match_prefix(CITIES[idx].name, &q), p_rect.get().map(|r| r.width), m.font_size)).max(10.0)
            };
            with_spring(target, ROW_SPRING)
        }));
        row_y.push(use_animated_signal(init_m.list_top + (init_rank.unwrap_or(idx) as f32) * init_m.row_h, move || {
            with_spring(my().list_top + (match_rank(idx, &state.query.get()).unwrap_or(idx) as f32) * my().row_h, ROW_SPRING)
        }));
        row_op.push(use_animated_signal(if init_rank.is_some() { 1.0 } else { 0.0 }, move || {
            with_spring(if find_match_offset(CITIES[idx].name, &state.query.get()).is_some() { 1.0 } else { 0.0 }, ROW_SPRING)
        }));
    }

    let bar_rises: Vec<ReadSignal<f32>> = (0..DAY_COUNT).map(|d| use_animated_signal(0.0, move || if state.selected_city.get().is_some() { with_delay((d as u32) * 24, with_spring(1.0, BAR_SPRING)) } else { with_spring(0.0, STRIP_SPRING) })).collect();
    let base_rows: Vec<AnyView> = (0..CITIES.len()).map(|i| build_city_row(i, false, state, Rc::clone(&metrics), row_x[i], row_y[i], row_op[i], detail_t)).collect();
    let fg_rows: Vec<AnyView> = (0..CITIES.len()).map(|i| build_city_row(i, true, state, Rc::clone(&metrics), row_x[i], row_y[i], row_op[i], detail_t)).collect();
    let (base_header, fg_header) = build_headers(state, Rc::clone(&metrics), query_width, detail_t);

    let m_empty = Rc::clone(&metrics);
    let empty_state = Node::new().style(move || {
        let show = state.selected_city.get().is_none() && matching_indices(&state.query.get()).is_empty();
        TypedStyle::col().position_absolute().inset_top_px(m_empty().list_top + 48.0).inset_left_px(0.0).inset_right_px(0.0)
            .align_items(FlexAlign::Center).gap(10.0).opacity(if show { 1.0 } else { 0.0 })
            .pointer_events(if show { PointerEvents::Auto } else { PointerEvents::None })
    }).children((
        Text("No cities match").style(label_style(16.0, 500, WHITE)),
        Node::new().aria(AriaProps::new().role(AriaRole::Button).label("Clear search"))
            .style(TypedStyle::new().padding_xy(14.0, 6.0).border_radius(999.0).border(1.0, PERIWINKLE).cursor(CursorKind::Pointer))
            .on_press(move |_| state.clear_query()).children(Text("Clear search").style(label_style(13.0, 500, WHITE))),
    ));

    let portal = ClipInversionPortal::new(
        Node::new().style(TypedStyle::new().width_pct(100.0).height_pct(100.0).position_relative().bg(COBALT)).children((base_header, base_rows, empty_state)),
        Node::new().style(TypedStyle::new().width_pct(100.0).height_pct(100.0).position_relative()).children((fg_header, fg_rows)),
    ).inset({ let f = Rc::clone(&portal_inset); move || f() }).background(WHITE)
        .container_style(TypedStyle::new().width_pct(100.0).height_pct(100.0).overflow_clip());

    let detail_overlay = build_detail_overlay(state, Rc::clone(&metrics), portal_inset, detail_t, bar_rises);
    let probes = build_probes(state, metrics, query_probe_ref, &prefix_refs);

    Node::new().node_ref(root_ref)
        .with(table_effect(true, |tx, node, _: &bool| { tx.edit::<Interaction>(node).focusable(true).tab_index(Some(0)); }))
        .on_key(InteractionEvent::KeyDown, move |cx| {
            let ev = cx.event();
            if ev.in_text_input() || ev.is_composing() || ev.meta() || ev.ctrl() || ev.alt() { return; }
            if state.handle_key(ev.key()) { cx.prevent_default(); cx.stop_propagation(); }
        })
        .style(TypedStyle::new().width_pct(100.0).height_pct(100.0).position_relative().bg(COBALT).overflow_clip())
        .children((probes, portal, detail_overlay)).into_any_view()
}

#[cfg(test)]
mod tests {
    use nativeview_abi::{FrameId, SurfaceId};
    use nativeview_tables::shape::BoxShapeRes;
    use nativeview_tables::tables::{Visual, register_core_tables};
    use nativeview_view::ReactiveSurface;

    use super::*;

    #[test]
    fn substring_matching_and_prefix_alignment() {
        assert_eq!((find_match_offset("New York", "or"), find_match_offset("Orlando", "OR"), find_match_offset("Casablanca", "or")), (Some(5), Some(0), None));
        assert_eq!((city_match_prefix("New York", "or"), city_match_prefix("Orlando", "or"), city_match_prefix("Toronto", "or")), ("New Y", "", "T"));
        let names: Vec<&str> = matching_indices("or").iter().map(|&i| CITIES[i].name).collect();
        assert_eq!(names, vec!["New York", "Orlando", "Singapore", "Toronto", "Porto", "Florence", "Portland", "Cork", "Bordeaux"]);
        assert_eq!((matching_indices("").len(), matching_indices("zzz").len()), (15, 0));
        assert!(estimate_text_width("New Y", 19.0) > estimate_text_width("T", 19.0));
        assert_eq!(measured_or_estimated_width("", None, 19.0), 0.0);
        assert_eq!((header_count_label("", 15).as_str(), header_count_label("cork", 1).as_str(), header_count_label("or", 9).as_str()), ("15 cities", "1 match", "9 matches"));
    }

    #[test]
    fn fare_curves_and_cheapest_day_match_spec() {
        assert_eq!(CITIES.len(), 15);
        for c in &CITIES {
            assert_eq!(c.fares.iter().copied().min(), Some(c.min_fare), "min fare mismatch for {}", c.name);
            let cheap = cheapest_day_index(c);
            assert_eq!(c.fares[cheap], c.min_fare);
            assert!(format_day_label(c, cheap).starts_with("Cheapest day, "));
            assert!((0.20..=1.0).contains(&bar_height_ratio(c, cheap)));
        }
        let casa = CITIES.iter().find(|c| c.name == "Casablanca").expect("Casablanca");
        assert_eq!((casa.fares[0], casa.fares[1], casa.fares[3], casa.fares[6], casa.fares[8], casa.fares[9]), (165, 131, 160, 165, 161, 84));
        assert_eq!((format_day_label(casa, 9).as_str(), format_day_label(casa, 3).as_str()), ("Cheapest day, 20 January", "14 January"));
    }

    #[test]
    fn keyboard_navigation_scrubbing_and_detail_transitions() {
        assert_eq!((scrub_day_index(10.0, 10.0, 280.0), scrub_day_index(150.0, 10.0, 280.0), scrub_day_index(290.0, 10.0, 280.0)), (0, 7, 13));
        assert_eq!(scrub_from_event(0.0, Some(0.5), None), Some(7));
        let _store = ReactiveSurface::render_to_store(|| {
            let state = FlightState::new();
            assert_eq!((state.query.peek().as_str(), state.selected_city.peek()), ("or", None));
            assert!(state.handle_key("ArrowDown") && CITIES[state.active_city.peek()].name == "Orlando");
            assert!(state.handle_key("ArrowUp") && CITIES[state.active_city.peek()].name == "New York");
            assert!(state.handle_key("Enter") && state.selected_city.peek() == Some(1));
            let d0 = state.selected_day.peek();
            assert!(state.handle_key("ArrowRight") && state.selected_day.peek() == (d0 + 1).min(DAY_COUNT - 1));
            assert!(state.handle_key("ArrowLeft") && state.selected_day.peek() == d0);
            state.toggle_booking();
            assert_eq!(state.booked_day.peek(), Some((1, d0)));
            state.toggle_booking();
            assert_eq!(state.booked_day.peek(), None);
            assert!(state.handle_key("Escape") && state.selected_city.peek().is_none() && state.query.peek() == "or");
            assert!(state.handle_key("Escape") && state.query.peek().is_empty());
            Node::new()
        });
    }

    #[test]
    fn preview_and_view_mount_cleanly_with_clip_portal() {
        register_core_tables();
        let mut p = ReactiveSurface::new(SurfaceId::from_raw_or_null(101), preview);
        p.reconcile(FrameId(1));
        assert!(p.store().live_nodes().count() > 5);
        let mut live = ReactiveSurface::new(SurfaceId::from_raw_or_null(102), view);
        live.reconcile(FrameId(1));
        assert!(live.store().live_nodes().count() > 30);
        assert!(live.store().live_nodes().any(|id| {
            live.store().try_row::<Visual>(id).is_some_and(|v| {
                let h = v.clip_path();
                !h.is_none() && live.store().resources().get::<BoxShapeRes>(h).is_some()
            })
        }));
    }
}
