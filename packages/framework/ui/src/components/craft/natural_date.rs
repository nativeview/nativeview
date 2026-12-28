//! `nativeview-i18n` / `DatePicker` bridge for [`nativeview_primitives::craft::parse_natural_date_with_week_start`]
//! respecting `nativeview_i18n::first_day_of_week(locale)`, plus the live [`NaturalDatePreviewChip`]
//! composable with any date input or `DatePicker`.

use std::borrow::Cow;

use nativeview_abi::{FlexAlign, InteractionEvent};
use nativeview_i18n::{CalendarDate, DateStyle, LocaleId, first_day_of_week, format_date};
use nativeview_primitives::craft::{
    CivilDate, CivilWeekday, ControlCursorRole, DateLocale, NaturalDateKind,
    parse_natural_date_with_week_start, use_cursor_policy,
};
use nativeview_primitives::is_activation_key;
use nativeview_reactive::Callback;
use nativeview_style::{StyleSpec, TypedStyle};
use nativeview_tables::StylePatchExt;
use nativeview_tables::tables::{AriaLive, AriaRole};
use nativeview_view::{
    AriaProps, ModifierFn, Node, OptProp, OptTextProp, Prop, Show, Text, TextProp, View, component,
};

use crate::components::interactive::InteractionProps;
use crate::theme::use_theme;

/// Converts a headless [`CivilDate`] into a [`nativeview_i18n::CalendarDate`].
#[inline]
pub const fn to_calendar_date(date: CivilDate) -> CalendarDate {
    CalendarDate {
        year: date.year,
        month: date.month,
        day: date.day,
    }
}

/// Converts a [`nativeview_i18n::CalendarDate`] into a headless [`CivilDate`].
#[inline]
pub const fn from_calendar_date(date: CalendarDate) -> CivilDate {
    CivilDate {
        year: date.year,
        month: date.month,
        day: date.day,
    }
}

const CIVIL_WEEKDAYS: [CivilWeekday; 7] = [
    CivilWeekday::Sun,
    CivilWeekday::Mon,
    CivilWeekday::Tue,
    CivilWeekday::Wed,
    CivilWeekday::Thu,
    CivilWeekday::Fri,
    CivilWeekday::Sat,
];

/// Parses a natural-language date phrase (`"today"`, `"next Friday"`, `"in 3 days"`,
/// `"start of week"`, `"Monatsende"`, `"nächsten Freitag"`) directly into a
/// `DatePicker`-compatible [`CalendarDate`] using `locale`'s BCP-47 language tag and CLDR
/// `first_day_of_week`.
#[inline]
pub fn parse_natural_calendar_date(
    input: &str,
    anchor: CalendarDate,
    locale: &LocaleId,
) -> Option<(CalendarDate, NaturalDateKind)> {
    let resolved_locale = DateLocale::from_bcp47(locale.language());
    let week_start = CIVIL_WEEKDAYS[first_day_of_week(locale) as usize];
    let matched = parse_natural_date_with_week_start(
        input,
        from_calendar_date(anchor),
        resolved_locale,
        week_start,
    )?;
    Some((to_calendar_date(matched.date), matched.kind))
}

/// Live preview pill turning a typed natural-language phrase (`query`) into a formatted localized
/// [`CalendarDate`] chip that commits directly into a `DatePicker` on press or `Enter`/`Space`.
#[component]
#[allow(clippy::too_many_arguments)]
pub fn NaturalDatePreviewChip(
    /// Live text typed by the user (e.g. `"next Friday"`, `"in 3 days"`, `"übermorgen"`).
    query: TextProp,
    /// Anchor "today" calendar date.
    anchor: Prop<CalendarDate>,
    /// Active BCP-47 locale (defaults to `LocaleId::default()`).
    #[prop(default)]
    locale: Prop<LocaleId>,
    /// Callback receiving the resolved [`CalendarDate`] when the user accepts the suggestion.
    #[prop(optional, strip_option, into)]
    on_select: Option<Callback<CalendarDate>>,
    #[prop(default)] test_id: OptTextProp,
    #[prop(default)] class: Prop<StyleSpec>,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
    #[prop(default, into)] with: ModifierFn,
) -> impl View {
    let query = query.into_copy();
    let anchor = anchor.into_copy();
    let locale = locale.into_copy();
    let test_id = test_id.into_copy();
    let class = class.into_copy();
    let nv_style = nv_style.into_copy();

    let has_match = Prop::Derived(Box::new(move || {
        parse_natural_calendar_date(&query.get(), anchor.get(), &locale.get()).is_some()
    }));

    Show::new(has_match, move || {
        let formatted = TextProp::Derived(Box::new(move || {
            let loc = locale.get();
            match parse_natural_calendar_date(&query.get(), anchor.get(), &loc) {
                Some((date, _)) => Cow::Owned(format_date(&loc, date, DateStyle::Medium)),
                None => Cow::Borrowed(""),
            }
        }));

        let commit = move || {
            let loc = locale.get();
            if let Some((date, _)) = parse_natural_calendar_date(&query.get(), anchor.get(), &loc)
                && let Some(cb) = on_select
            {
                let _ = cb.try_call(date);
            }
        };

        Node::new()
            .test_id(test_id)
            .data_slot("natural-date-preview-chip")
            .with(InteractionProps::new().focusable(true).tab_index(Some(0)))
            .with(with.call())
            .aria(
                AriaProps::new()
                    .role(AriaRole::Button)
                    .live(AriaLive::Polite),
            )
            .class(class)
            .style(move || {
                let theme = use_theme();
                let cursor = use_cursor_policy().resolve(ControlCursorRole::InPlaceControl);
                let focus_ring = theme.border.focus;
                TypedStyle::row()
                    .align(FlexAlign::Center)
                    .gap(6.0)
                    .padding_xy(10.0, 4.0)
                    .radius(theme.radius.sm)
                    .bg(theme.status.accent.subtle)
                    .border(1.0, theme.status.accent.border)
                    .color(theme.status.accent.text)
                    .font_size(theme.typography.label.size)
                    .font_weight(600)
                    .cursor(cursor)
                    .on_focus_visible_with(|p| p.outline(2.0, focus_ring).outline_offset(2.0))
                    .merge_opt(nv_style.get().as_ref())
            })
            .on_press(move |_| commit())
            .on_key(InteractionEvent::KeyDown, move |cx| {
                if is_activation_key(cx.event()) {
                    cx.stop_propagation();
                    commit();
                }
            })
            .child(Text(formatted).data_slot("natural-date-preview-label"))
    })
}
