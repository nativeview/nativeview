//! Declarative Hybrid FFI specification for `nativeview-i18n`.
//!
//! BCP-47 locale parsing and negotiation, ICU MessageFormat catalogs with typed `MessageArg`
//! tagged-union arguments, CLDR plural rules, locale-aware number/currency/date/time/relative-time
//! formatting, and QA pseudo-localization shared across Rust, C++20, Swift 6, Kotlin, Dart, and
//! TypeScript via a single Rust implementation.

#![allow(missing_docs)]

#[nativeview_hybrid_macros::nativeview_hybrid_spec(namespace = "i18n")]
pub mod ffi {
    /// Opaque handle to a stateful multi-locale message catalog and translator.
    #[nv_hybrid_handle(close = "destroy_translator")]
    pub struct TranslatorHandle;

    /// Base inline text and layout reading direction.
    #[nv_hybrid_enum]
    pub enum LocaleDirection {
        /// Left-to-right reading direction.
        Ltr = 0,
        /// Right-to-left reading direction (for example Arabic, Hebrew, or Persian).
        Rtl = 1,
    }

    /// Semantic icon mirroring policy for right-to-left locales.
    #[nv_hybrid_enum]
    pub enum IconMirrorPolicy {
        /// Directional icon conveying reading or navigation flow; mirrored in RTL locales.
        Directional = 0,
        /// Universal or brand icon that must never be mirrored horizontally.
        Fixed = 1,
    }

    /// Calendar date formatting style.
    #[nv_hybrid_enum]
    pub enum DateStyle {
        /// Compact numeric date (for example `"3/15/2026"` or `"15.03.2026"`).
        Short = 0,
        /// Abbreviated month name with day and year (for example `"Mar 15, 2026"`).
        Medium = 1,
        /// Full month name with day and year (for example `"March 15, 2026"`).
        Long = 2,
    }

    /// Wall-clock time formatting style.
    #[nv_hybrid_enum]
    pub enum TimeStyle {
        /// Hour and minute (for example `"2:30 PM"` or `"14:30"`).
        Short = 0,
        /// Hour, minute, and second (for example `"2:30:05 PM"` or `"14:30:05"`).
        Medium = 1,
    }

    /// Display style for numeric formatting.
    #[nv_hybrid_enum]
    pub enum NumberStyle {
        /// Standard decimal formatting.
        Decimal = 0,
        /// Percentage formatting (multiplies by 100 and appends the locale percent sign).
        Percent = 1,
        /// Scientific notation.
        Scientific = 2,
    }

    /// Rounding strategy for fractional number formatting.
    #[nv_hybrid_enum]
    pub enum RoundingMode {
        /// Ties round away from zero.
        HalfAwayFromZero = 0,
        /// Ties round to the nearest even digit.
        HalfEven = 1,
        /// Rounds toward negative infinity.
        Floor = 2,
        /// Rounds toward positive infinity.
        Ceiling = 3,
        /// Truncates fractional digits toward zero.
        Truncate = 4,
    }

    /// Regional measurement system convention.
    #[nv_hybrid_enum]
    pub enum MeasurementSystem {
        /// International System of Units (meters, kilograms, Celsius).
        Metric = 0,
        /// UK imperial and metric hybrid convention.
        Uk = 1,
        /// US customary units (miles, pounds, Fahrenheit).
        Us = 2,
    }

    /// Unit for relative-time formatting.
    #[nv_hybrid_enum]
    pub enum RelativeUnit {
        /// Seconds.
        Second = 0,
        /// Minutes.
        Minute = 1,
        /// Hours.
        Hour = 2,
        /// Days.
        Day = 3,
        /// Weeks.
        Week = 4,
        /// Months.
        Month = 5,
        /// Years.
        Year = 6,
    }

    /// Whether to evaluate cardinal or ordinal CLDR plural rules.
    #[nv_hybrid_enum]
    pub enum PluralKind {
        /// Quantity counting rules (`"1 item"`, `"2 items"`).
        Cardinal = 0,
        /// Rank and ordering rules (`"1st"`, `"2nd"`, `"3rd"`).
        Ordinal = 1,
    }

    /// CLDR plural category.
    #[nv_hybrid_enum]
    pub enum PluralCategory {
        /// Zero form.
        Zero = 0,
        /// Singular form.
        One = 1,
        /// Dual form.
        Two = 2,
        /// Paucal form.
        Few = 3,
        /// Many form.
        Many = 4,
        /// General fallback form.
        Other = 5,
    }

    /// Day of the week.
    #[nv_hybrid_enum]
    pub enum Weekday {
        /// Sunday.
        Sunday = 0,
        /// Monday.
        Monday = 1,
        /// Tuesday.
        Tuesday = 2,
        /// Wednesday.
        Wednesday = 3,
        /// Thursday.
        Thursday = 4,
        /// Friday.
        Friday = 5,
        /// Saturday.
        Saturday = 6,
    }

    /// Named argument value passed into ICU MessageFormat interpolation and plural/select blocks.
    #[nv_hybrid_tagged_enum]
    pub enum MessageArg {
        /// UTF-8 string argument for simple placeholders and `select` blocks.
        Text {
            /// Placeholder name in the message template.
            name: String,
            /// String value to substitute.
            value: String,
        },
        /// Signed 64-bit integer argument with exact CLDR plural operands.
        Integer {
            /// Placeholder name in the message template.
            name: String,
            /// Signed integer value.
            value: i64,
        },
        /// Unsigned 64-bit integer argument with exact CLDR plural operands.
        Unsigned {
            /// Placeholder name in the message template.
            name: String,
            /// Unsigned integer value.
            value: u64,
        },
        /// Floating-point numeric argument using shortest decimal representation.
        Number {
            /// Placeholder name in the message template.
            name: String,
            /// Floating-point value.
            value: f64,
        },
        /// Floating-point argument with an explicit count of visible fractional digits.
        FixedDecimal {
            /// Placeholder name in the message template.
            name: String,
            /// Numeric value to format.
            value: f64,
            /// Count of visible fractional digits preserved for CLDR plural rules.
            fraction_digits: u32,
        },
        /// Exact decimal string argument (for example `"1.0"` or `"1.20"`) preserving trailing zeros.
        DecimalText {
            /// Placeholder name in the message template.
            name: String,
            /// Decimal string representation.
            value: String,
        },
    }

    /// Parsed and canonicalized BCP-47 locale components and direction metadata.
    #[nv_hybrid_struct]
    pub struct LocaleInfo {
        /// Canonical hyphen-separated BCP-47 tag (for example `"zh-Hans-CN"`).
        pub canonical_tag: String,
        /// Lowercase ISO 639 primary language subtag.
        pub language: String,
        /// Optional TitleCase ISO 15924 script subtag.
        pub script: Option<String>,
        /// Optional UPPERCASE ISO 3166-1 or UN M.49 region subtag.
        pub region: Option<String>,
        /// Resolved base reading direction.
        pub direction: LocaleDirection,
        /// True when the locale reads right-to-left.
        pub is_rtl: bool,
    }

    /// Regional formatting separators, currency hints, and measurement system for a locale.
    #[nv_hybrid_struct]
    pub struct LocaleMetadata {
        /// Decimal separator string (for example `"."` or `","`).
        pub decimal_separator: String,
        /// Thousands or lakh grouping separator string.
        pub grouping_separator: String,
        /// Preferred local currency symbol when known.
        pub currency_symbol: Option<String>,
        /// Preferred ISO-4217 currency code when known.
        pub currency_code: Option<String>,
        /// Regional measurement system convention.
        pub measurement_system: MeasurementSystem,
    }

    /// Key and ICU MessageFormat template pair inserted into a translator catalog.
    #[nv_hybrid_struct]
    pub struct MessageEntry {
        /// Translation lookup key.
        pub key: String,
        /// Validated ICU MessageFormat template string.
        pub template: String,
    }

    /// Proleptic Gregorian calendar date (`month` in `1..=12`, `day` in `1..=31`).
    #[nv_hybrid_struct]
    pub struct CalendarDate {
        /// Proleptic Gregorian year.
        pub year: i32,
        /// Month of year (`1..=12`).
        pub month: u8,
        /// Day of month (`1..=31`).
        pub day: u8,
    }

    /// 24-hour wall-clock time (`hour` in `0..=23`, `minute` in `0..=59`, `second` in `0..=59`).
    #[nv_hybrid_struct]
    pub struct CalendarTime {
        /// Hour of day (`0..=23`).
        pub hour: u8,
        /// Minute of hour (`0..=59`).
        pub minute: u8,
        /// Second of minute (`0..=59`).
        pub second: u8,
    }

    /// Formatting options for decimal, percentage, and scientific numbers.
    #[nv_hybrid_struct]
    pub struct NumberFormatOptions {
        /// Display style (`Decimal`, `Percent`, or `Scientific`).
        pub style: NumberStyle,
        /// Rounding strategy when truncating fractional digits.
        pub rounding_mode: RoundingMode,
        /// Optional minimum fraction digits (pads with trailing zeros).
        pub min_fraction_digits: Option<u32>,
        /// Optional maximum fraction digits.
        pub max_fraction_digits: Option<u32>,
        /// Whether to insert locale thousands/lakh grouping separators.
        pub use_grouping: bool,
    }

    /// Diagnostic recorded when a translation key cannot be resolved in the fallback chain.
    #[nv_hybrid_struct]
    pub struct MissingKeyDiagnostic {
        /// Missing translation key.
        pub key: String,
        /// Active locale tag requested during lookup.
        pub requested_locale: String,
        /// Ordered list of fallback locale tags searched.
        pub tried_locales: Vec<String>,
    }

    /// Localization, ICU MessageFormat catalog, CLDR formatting, and pseudo-localization service.
    #[nv_hybrid_module(name = "I18n", binding = "direct", impl = "rust")]
    pub trait I18nSpec {
        /// Parses and canonicalizes a BCP-47 locale tag (`-` or `_` separators, including `-u-` extensions).
        fn parse_locale(&self, tag: String) -> Result<LocaleInfo, NvModStatus>;

        /// Builds the deterministic BCP-47 fallback chain from `tag`, optionally followed by `default_tag`.
        fn fallback_chain(
            &self,
            tag: String,
            default_tag: Option<String>,
        ) -> Result<Vec<String>, NvModStatus>;

        /// Negotiates the best matching locale tag from `available` for `requested`.
        /// Returns empty when no candidate shares a language subtag.
        fn best_match(
            &self,
            requested: String,
            available: Vec<String>,
        ) -> Result<Option<String>, NvModStatus>;

        /// Returns true when an icon with `policy` should be horizontally mirrored for `direction`.
        fn should_mirror_icon(&self, direction: LocaleDirection, policy: IconMirrorPolicy) -> bool;

        /// Creates a stateful translator initialized with `default_locale` and `active_locale`.
        fn create_translator(
            &self,
            default_locale: String,
            active_locale: String,
        ) -> Result<TranslatorHandle, NvModStatus>;

        /// Destroys a translator handle and releases its catalog and diagnostics.
        fn destroy_translator(&self, handle: TranslatorHandle) -> Result<(), NvModStatus>;

        /// Returns the count of currently open translator handles.
        fn live_translator_count(&self) -> u32;

        /// Validates and inserts a batch of ICU MessageFormat entries for `locale` into `handle`.
        fn insert_messages(
            &self,
            handle: TranslatorHandle,
            locale: String,
            entries: Vec<MessageEntry>,
        ) -> Result<(), NvModStatus>;

        /// Switches the active locale of `handle`.
        fn set_locale(&self, handle: TranslatorHandle, locale: String) -> Result<(), NvModStatus>;

        /// Enables or disables QA pseudo-localization mode on `handle`.
        fn set_pseudo_localize(
            &self,
            handle: TranslatorHandle,
            enabled: bool,
        ) -> Result<(), NvModStatus>;

        /// Resolves and formats `key` from `handle`'s catalog using typed `MessageArg` values.
        /// Records a missing-key diagnostic and returns `key` directly when `key` is absent.
        fn translate(
            &self,
            handle: TranslatorHandle,
            key: String,
            args: Vec<MessageArg>,
        ) -> Result<String, NvModStatus>;

        /// Drains and returns all recorded missing-key diagnostics for `handle`.
        fn take_missing_diagnostics(
            &self,
            handle: TranslatorHandle,
        ) -> Result<Vec<MissingKeyDiagnostic>, NvModStatus>;

        /// Formats a floating-point number for `locale` using `opts`.
        fn format_number(
            &self,
            locale: String,
            value: f64,
            opts: NumberFormatOptions,
        ) -> Result<String, NvModStatus>;

        /// Formats a monetary amount for `locale` using a 3-letter ISO-4217 currency code.
        fn format_currency(
            &self,
            locale: String,
            amount: f64,
            currency: String,
        ) -> Result<String, NvModStatus>;

        /// Formats a validated Gregorian calendar date for `locale` using `style`.
        fn format_date(
            &self,
            locale: String,
            date: CalendarDate,
            style: DateStyle,
        ) -> Result<String, NvModStatus>;

        /// Formats a validated 24-hour wall-clock time for `locale` using `style`.
        fn format_time(
            &self,
            locale: String,
            time: CalendarTime,
            style: TimeStyle,
        ) -> Result<String, NvModStatus>;

        /// Formats a relative time offset (`value < 0` past, `value >= 0` future) for `locale`.
        fn format_relative_time(
            &self,
            locale: String,
            value: i64,
            unit: RelativeUnit,
        ) -> Result<String, NvModStatus>;

        /// Evaluates the CLDR plural category for a floating-point value in `locale`.
        fn plural_category(
            &self,
            locale: String,
            kind: PluralKind,
            value: f64,
        ) -> Result<PluralCategory, NvModStatus>;

        /// Evaluates the CLDR plural category for an exact signed integer in `locale`.
        fn plural_category_int(
            &self,
            locale: String,
            kind: PluralKind,
            value: i64,
        ) -> Result<PluralCategory, NvModStatus>;

        /// Returns the conventional first day of the week for `locale`.
        fn first_day_of_week(&self, locale: String) -> Result<Weekday, NvModStatus>;

        /// Returns decimal/grouping separators, currency hints, and measurement system for `locale`.
        fn locale_metadata(&self, locale: String) -> Result<LocaleMetadata, NvModStatus>;

        /// Transforms `input` with QA pseudo-localization while preserving ICU placeholders intact.
        fn pseudo_localize(&self, input: String) -> String;
    }
}

pub use ffi::*;
