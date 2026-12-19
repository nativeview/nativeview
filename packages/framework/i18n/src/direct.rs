//! Stateful Direct-First [`I18nHybrid`](crate::spec::I18nHybrid) implementation backed by
//! `nativeview-i18n`'s BCP-47 parser, ICU MessageFormat catalogs, CLDR plurals, and formatting.

use std::collections::HashMap;

use nativeview_abi::NvModStatus;

use crate::backend::I18nBackend;
use crate::spec::{
    CalendarDate as WireCalendarDate, CalendarTime as WireCalendarTime, DateStyle as WireDateStyle,
    I18nHybrid, IconMirrorPolicy as WireIconMirrorPolicy, LocaleDirection as WireLocaleDirection,
    LocaleInfo, LocaleMetadata as WireLocaleMetadata, MeasurementSystem as WireMeasurementSystem,
    MessageArg, MessageEntry, MissingKeyDiagnostic as WireMissingKeyDiagnostic,
    NumberFormatOptions as WireNumberFormatOptions, NumberStyle as WireNumberStyle,
    PluralCategory as WirePluralCategory, PluralKind as WirePluralKind,
    RelativeUnit as WireRelativeUnit, RoundingMode as WireRoundingMode,
    TimeStyle as WireTimeStyle, TranslatorHandle, Weekday as WireWeekday,
};
use crate::{ArgLookup, LocaleId, MessageCatalog, MessageValue, PluralOperands, Translator};

#[cfg(all(target_arch = "wasm32", feature = "cdylib"))]
type DirectBackend = crate::BuiltinI18nBackend;
#[cfg(not(all(target_arch = "wasm32", feature = "cdylib")))]
type DirectBackend = crate::NativeI18nBackend;

#[inline]
fn direct_backend() -> DirectBackend {
    DirectBackend::default()
}

/// Zero-copy [`ArgLookup`] view directly over a slice of wire [`MessageArg`] tagged-union values.
struct WireArgSlice<'a>(&'a [MessageArg]);

impl ArgLookup for WireArgSlice<'_> {
    #[inline]
    fn get_arg(&self, target: &str) -> Option<MessageValue<'_>> {
        for arg in self.0 {
            match arg {
                MessageArg::Text { name, value } if name == target => {
                    return Some(MessageValue::Str(value.as_str()));
                }
                MessageArg::Integer { name, value } if name == target => {
                    return Some(MessageValue::Int(*value));
                }
                MessageArg::Unsigned { name, value } if name == target => {
                    return Some(MessageValue::UInt(*value));
                }
                MessageArg::Number { name, value } if name == target => {
                    return Some(MessageValue::Float(*value));
                }
                MessageArg::FixedDecimal {
                    name,
                    value,
                    fraction_digits,
                } if name == target => {
                    return Some(MessageValue::FixedFloat {
                        value: *value,
                        fraction_digits: *fraction_digits,
                    });
                }
                MessageArg::DecimalText { name, value } if name == target => {
                    return Some(MessageValue::DecimalStr(value.as_str()));
                }
                _ => {}
            }
        }
        None
    }
}

/// Stateful Direct-FFI localization engine owning [`Translator`] instances behind
/// [`TranslatorHandle`] IDs.
pub struct DirectI18nEngine {
    next_id: u64,
    translators: HashMap<u64, Translator<DirectBackend>>,
}

impl Default for DirectI18nEngine {
    fn default() -> Self {
        Self::new()
    }
}

impl DirectI18nEngine {
    /// Creates an empty localization engine with handle IDs starting at `1`.
    #[must_use]
    pub fn new() -> Self {
        Self {
            next_id: 1,
            translators: HashMap::new(),
        }
    }
}

#[inline]
const fn to_wire_direction(d: crate::LocaleDirection) -> WireLocaleDirection {
    match d {
        crate::LocaleDirection::Ltr => WireLocaleDirection::Ltr,
        crate::LocaleDirection::Rtl => WireLocaleDirection::Rtl,
    }
}

#[inline]
const fn from_wire_direction(d: WireLocaleDirection) -> crate::LocaleDirection {
    match d {
        WireLocaleDirection::Ltr => crate::LocaleDirection::Ltr,
        WireLocaleDirection::Rtl => crate::LocaleDirection::Rtl,
    }
}

#[inline]
const fn from_wire_mirror_policy(p: WireIconMirrorPolicy) -> crate::IconMirrorPolicy {
    match p {
        WireIconMirrorPolicy::Directional => crate::IconMirrorPolicy::Directional,
        WireIconMirrorPolicy::Fixed => crate::IconMirrorPolicy::Fixed,
    }
}

#[inline]
const fn from_wire_date_style(s: WireDateStyle) -> crate::DateStyle {
    match s {
        WireDateStyle::Short => crate::DateStyle::Short,
        WireDateStyle::Medium => crate::DateStyle::Medium,
        WireDateStyle::Long => crate::DateStyle::Long,
    }
}

#[inline]
const fn from_wire_time_style(s: WireTimeStyle) -> crate::TimeStyle {
    match s {
        WireTimeStyle::Short => crate::TimeStyle::Short,
        WireTimeStyle::Medium => crate::TimeStyle::Medium,
    }
}

#[inline]
const fn from_wire_number_style(s: WireNumberStyle) -> crate::NumberStyle {
    match s {
        WireNumberStyle::Decimal => crate::NumberStyle::Decimal,
        WireNumberStyle::Percent => crate::NumberStyle::Percent,
        WireNumberStyle::Scientific => crate::NumberStyle::Scientific,
    }
}

#[inline]
const fn from_wire_rounding_mode(m: WireRoundingMode) -> crate::RoundingMode {
    match m {
        WireRoundingMode::HalfAwayFromZero => crate::RoundingMode::HalfAwayFromZero,
        WireRoundingMode::HalfEven => crate::RoundingMode::HalfEven,
        WireRoundingMode::Floor => crate::RoundingMode::Floor,
        WireRoundingMode::Ceiling => crate::RoundingMode::Ceiling,
        WireRoundingMode::Truncate => crate::RoundingMode::Truncate,
    }
}

#[inline]
const fn to_wire_measurement(m: crate::MeasurementSystem) -> WireMeasurementSystem {
    match m {
        crate::MeasurementSystem::Metric => WireMeasurementSystem::Metric,
        crate::MeasurementSystem::Uk => WireMeasurementSystem::Uk,
        crate::MeasurementSystem::Us => WireMeasurementSystem::Us,
    }
}

#[inline]
const fn from_wire_relative_unit(u: WireRelativeUnit) -> crate::RelativeUnit {
    match u {
        WireRelativeUnit::Second => crate::RelativeUnit::Second,
        WireRelativeUnit::Minute => crate::RelativeUnit::Minute,
        WireRelativeUnit::Hour => crate::RelativeUnit::Hour,
        WireRelativeUnit::Day => crate::RelativeUnit::Day,
        WireRelativeUnit::Week => crate::RelativeUnit::Week,
        WireRelativeUnit::Month => crate::RelativeUnit::Month,
        WireRelativeUnit::Year => crate::RelativeUnit::Year,
    }
}

#[inline]
const fn from_wire_plural_kind(k: WirePluralKind) -> crate::PluralKind {
    match k {
        WirePluralKind::Cardinal => crate::PluralKind::Cardinal,
        WirePluralKind::Ordinal => crate::PluralKind::Ordinal,
    }
}

#[inline]
const fn to_wire_plural_category(c: crate::PluralCategory) -> WirePluralCategory {
    match c {
        crate::PluralCategory::Zero => WirePluralCategory::Zero,
        crate::PluralCategory::One => WirePluralCategory::One,
        crate::PluralCategory::Two => WirePluralCategory::Two,
        crate::PluralCategory::Few => WirePluralCategory::Few,
        crate::PluralCategory::Many => WirePluralCategory::Many,
        crate::PluralCategory::Other => WirePluralCategory::Other,
    }
}

#[inline]
const fn to_wire_weekday(w: crate::Weekday) -> WireWeekday {
    match w {
        crate::Weekday::Sunday => WireWeekday::Sunday,
        crate::Weekday::Monday => WireWeekday::Monday,
        crate::Weekday::Tuesday => WireWeekday::Tuesday,
        crate::Weekday::Wednesday => WireWeekday::Wednesday,
        crate::Weekday::Thursday => WireWeekday::Thursday,
        crate::Weekday::Friday => WireWeekday::Friday,
        crate::Weekday::Saturday => WireWeekday::Saturday,
    }
}

#[inline]
fn parse_locale_arg(tag: &str) -> Result<LocaleId, NvModStatus> {
    LocaleId::parse(tag).map_err(|_| NvModStatus::InvalidArg)
}

impl I18nHybrid for DirectI18nEngine {
    fn parse_locale(&mut self, tag: &str) -> Result<LocaleInfo, NvModStatus> {
        let loc = parse_locale_arg(tag)?;
        Ok(LocaleInfo {
            canonical_tag: loc.canonical_tag(),
            language: loc.language().to_owned(),
            script: loc.script().map(str::to_owned),
            region: loc.region().map(str::to_owned),
            direction: to_wire_direction(loc.text_direction()),
            is_rtl: loc.is_rtl(),
        })
    }

    fn fallback_chain(
        &mut self,
        tag: &str,
        default_tag: Option<String>,
    ) -> Result<Vec<String>, NvModStatus> {
        let loc = parse_locale_arg(tag)?;
        let default_loc = match default_tag.as_deref() {
            Some(d) => Some(parse_locale_arg(d)?),
            None => None,
        };
        Ok(loc
            .fallback_chain(default_loc.as_ref())
            .into_iter()
            .map(|l| l.canonical_tag())
            .collect())
    }

    fn best_match(
        &mut self,
        requested: &str,
        available: Vec<String>,
    ) -> Result<Option<String>, NvModStatus> {
        let req = parse_locale_arg(requested)?;
        let mut parsed = Vec::with_capacity(available.len());
        for raw in &available {
            parsed.push(parse_locale_arg(raw)?);
        }
        Ok(req.best_match(&parsed).map(LocaleId::canonical_tag))
    }

    fn should_mirror_icon(
        &mut self,
        direction: WireLocaleDirection,
        policy: WireIconMirrorPolicy,
    ) -> bool {
        crate::should_mirror_icon(from_wire_direction(direction), from_wire_mirror_policy(policy))
    }

    fn create_translator(
        &mut self,
        default_locale: &str,
        active_locale: &str,
    ) -> Result<TranslatorHandle, NvModStatus> {
        let def = parse_locale_arg(default_locale)?;
        let act = parse_locale_arg(active_locale)?;
        let catalog = MessageCatalog::new(def);
        let tr = Translator::with_backend(catalog, act, direct_backend());
        let id = self.next_id;
        self.next_id = self.next_id.checked_add(1).unwrap_or(1);
        if self.next_id == 0 {
            self.next_id = 1;
        }
        self.translators.insert(id, tr);
        Ok(TranslatorHandle(id))
    }

    fn destroy_translator(&mut self, handle: TranslatorHandle) -> Result<(), NvModStatus> {
        if self.translators.remove(&handle.raw()).is_some() {
            Ok(())
        } else {
            Err(NvModStatus::NullHandle)
        }
    }

    fn live_translator_count(&mut self) -> u32 {
        u32::try_from(self.translators.len()).unwrap_or(u32::MAX)
    }

    fn insert_messages(
        &mut self,
        handle: TranslatorHandle,
        locale: &str,
        entries: Vec<MessageEntry>,
    ) -> Result<(), NvModStatus> {
        let tr = self
            .translators
            .get_mut(&handle.raw())
            .ok_or(NvModStatus::NullHandle)?;
        let loc = parse_locale_arg(locale)?;
        tr.catalog_mut()
            .insert_bundle(loc, entries.into_iter().map(|e| (e.key, e.template)))
            .map_err(|_| NvModStatus::InvalidArg)
    }

    fn set_locale(&mut self, handle: TranslatorHandle, locale: &str) -> Result<(), NvModStatus> {
        let tr = self
            .translators
            .get_mut(&handle.raw())
            .ok_or(NvModStatus::NullHandle)?;
        let loc = parse_locale_arg(locale)?;
        tr.set_locale(loc);
        Ok(())
    }

    fn set_pseudo_localize(
        &mut self,
        handle: TranslatorHandle,
        enabled: bool,
    ) -> Result<(), NvModStatus> {
        let tr = self
            .translators
            .get_mut(&handle.raw())
            .ok_or(NvModStatus::NullHandle)?;
        tr.set_pseudo_localize(enabled);
        Ok(())
    }

    fn translate(
        &mut self,
        handle: TranslatorHandle,
        key: &str,
        args: Vec<MessageArg>,
    ) -> Result<String, NvModStatus> {
        let tr = self
            .translators
            .get(&handle.raw())
            .ok_or(NvModStatus::NullHandle)?;
        let lookup = WireArgSlice(&args);
        Ok(tr.t_args(key, &lookup))
    }

    fn take_missing_diagnostics(
        &mut self,
        handle: TranslatorHandle,
    ) -> Result<Vec<WireMissingKeyDiagnostic>, NvModStatus> {
        let tr = self
            .translators
            .get(&handle.raw())
            .ok_or(NvModStatus::NullHandle)?;
        Ok(tr
            .take_missing_diagnostics()
            .into_iter()
            .map(|d| WireMissingKeyDiagnostic {
                key: d.key,
                requested_locale: d.requested_locale.canonical_tag(),
                tried_locales: d
                    .tried_locales
                    .into_iter()
                    .map(|l| l.canonical_tag())
                    .collect(),
            })
            .collect())
    }

    fn format_number(
        &mut self,
        locale: &str,
        value: f64,
        opts: WireNumberFormatOptions,
    ) -> Result<String, NvModStatus> {
        let loc = parse_locale_arg(locale)?;
        let native_opts = crate::NumberFormatOptions {
            use_grouping: opts.use_grouping,
            min_fraction_digits: opts.min_fraction_digits,
            max_fraction_digits: opts.max_fraction_digits,
            style: from_wire_number_style(opts.style),
            rounding_mode: from_wire_rounding_mode(opts.rounding_mode),
        };
        Ok(direct_backend().format_number(&loc, value, native_opts))
    }

    fn format_currency(
        &mut self,
        locale: &str,
        amount: f64,
        currency: &str,
    ) -> Result<String, NvModStatus> {
        let loc = parse_locale_arg(locale)?;
        if currency.len() != 3 || !currency.bytes().all(|b| b.is_ascii_alphabetic()) {
            return Err(NvModStatus::InvalidArg);
        }
        Ok(direct_backend().format_currency(&loc, amount, currency))
    }

    fn format_date(
        &mut self,
        locale: &str,
        date: WireCalendarDate,
        style: WireDateStyle,
    ) -> Result<String, NvModStatus> {
        let loc = parse_locale_arg(locale)?;
        let native_date =
            crate::CalendarDate::new(date.year, date.month, date.day).map_err(|_| NvModStatus::InvalidArg)?;
        Ok(direct_backend().format_date(&loc, native_date, from_wire_date_style(style)))
    }

    fn format_time(
        &mut self,
        locale: &str,
        time: WireCalendarTime,
        style: WireTimeStyle,
    ) -> Result<String, NvModStatus> {
        let loc = parse_locale_arg(locale)?;
        let native_time = crate::CalendarTime::new(time.hour, time.minute, time.second)
            .map_err(|_| NvModStatus::InvalidArg)?;
        Ok(direct_backend().format_time(&loc, native_time, from_wire_time_style(style)))
    }

    fn format_relative_time(
        &mut self,
        locale: &str,
        value: i64,
        unit: WireRelativeUnit,
    ) -> Result<String, NvModStatus> {
        let loc = parse_locale_arg(locale)?;
        Ok(direct_backend().format_relative_time(&loc, value, from_wire_relative_unit(unit)))
    }

    fn plural_category(
        &mut self,
        locale: &str,
        kind: WirePluralKind,
        value: f64,
    ) -> Result<WirePluralCategory, NvModStatus> {
        let loc = parse_locale_arg(locale)?;
        let ops = PluralOperands::from_f64(value).map_err(|_| NvModStatus::InvalidArg)?;
        Ok(to_wire_plural_category(direct_backend().plural_category(
            &loc,
            from_wire_plural_kind(kind),
            ops,
        )))
    }

    fn plural_category_int(
        &mut self,
        locale: &str,
        kind: WirePluralKind,
        value: i64,
    ) -> Result<WirePluralCategory, NvModStatus> {
        let loc = parse_locale_arg(locale)?;
        let ops = PluralOperands::from_int(value);
        Ok(to_wire_plural_category(direct_backend().plural_category(
            &loc,
            from_wire_plural_kind(kind),
            ops,
        )))
    }

    fn first_day_of_week(&mut self, locale: &str) -> Result<WireWeekday, NvModStatus> {
        let loc = parse_locale_arg(locale)?;
        Ok(to_wire_weekday(direct_backend().first_day_of_week(&loc)))
    }

    fn locale_metadata(&mut self, locale: &str) -> Result<WireLocaleMetadata, NvModStatus> {
        let loc = parse_locale_arg(locale)?;
        let meta = direct_backend().locale_metadata(&loc);
        Ok(WireLocaleMetadata {
            decimal_separator: meta.decimal_separator,
            grouping_separator: meta.grouping_separator,
            currency_symbol: meta.currency_symbol,
            currency_code: meta.currency_code,
            measurement_system: to_wire_measurement(meta.measurement_system),
        })
    }

    fn pseudo_localize(&mut self, input: &str) -> String {
        crate::pseudo_localize(input)
    }
}
