//! Ergonomic pluralized label formatting (`1 file`, `2 files`, `No files`) using
//! CLDR cardinal plural rules and locale-aware integer/number formatting.

use crate::backend::{I18nBackend, NativeI18nBackend};
use crate::format::NumberFormatOptions;
use crate::locale::LocaleId;
use crate::plural::{PluralCategory, PluralKind, PluralOperands};

/// Ergonomic set of pluralized label templates for [`format_plural`] / [`format_plural_f64`].
///
/// Each form may include `#` to place the locale-formatted count explicitly (for example
/// `"# file"` / `"# files"` or `"No files"` for `zero`), or omit `#` to prefix the formatted
/// count automatically (`PluralForms::en("file", "files")` produces `"1 file"`, `"2 files"`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PluralForms<'a> {
    /// Optional exact-zero or CLDR `zero` form (e.g. `"No files"`).
    pub zero: Option<&'a str>,
    /// Optional CLDR `one` form (e.g. `"file"` or `"# file"`).
    pub one: Option<&'a str>,
    /// Optional CLDR `two` form (Arabic/Hebrew/Welsh dual).
    pub two: Option<&'a str>,
    /// Optional CLDR `few` form (Polish/Russian/Czech/Arabic paucal).
    pub few: Option<&'a str>,
    /// Optional CLDR `many` form (Polish/Russian/Arabic/Romance millions).
    pub many: Option<&'a str>,
    /// Mandatory CLDR `other` fallback form (e.g. `"files"` or `"# files"`).
    pub other: &'a str,
}

impl<'a> PluralForms<'a> {
    /// Creates standard two-form (`one` / `other`) plural labels (e.g. `PluralForms::en("file", "files")`).
    #[inline]
    pub const fn en(one: &'a str, other: &'a str) -> Self {
        Self {
            zero: None,
            one: Some(one),
            two: None,
            few: None,
            many: None,
            other,
        }
    }

    /// Creates a fallback-only plural label set (`other` only, e.g. Japanese/Chinese/Korean).
    #[inline]
    pub const fn other(other: &'a str) -> Self {
        Self {
            zero: None,
            one: None,
            two: None,
            few: None,
            many: None,
            other,
        }
    }

    /// Sets the `zero` form (used for exact `0` when present, and CLDR `PluralCategory::Zero`).
    #[inline]
    pub const fn with_zero(mut self, zero: &'a str) -> Self {
        self.zero = Some(zero);
        self
    }

    /// Sets the `one` form.
    #[inline]
    pub const fn with_one(mut self, one: &'a str) -> Self {
        self.one = Some(one);
        self
    }

    /// Sets the `two` form.
    #[inline]
    pub const fn with_two(mut self, two: &'a str) -> Self {
        self.two = Some(two);
        self
    }

    /// Sets the `few` form.
    #[inline]
    pub const fn with_few(mut self, few: &'a str) -> Self {
        self.few = Some(few);
        self
    }

    /// Sets the `many` form.
    #[inline]
    pub const fn with_many(mut self, many: &'a str) -> Self {
        self.many = Some(many);
        self
    }

    /// Selects the template string for `category`, falling back to `other`.
    #[inline]
    pub const fn select(self, category: PluralCategory) -> &'a str {
        match category {
            PluralCategory::Zero => match self.zero {
                Some(s) => s,
                None => self.other,
            },
            PluralCategory::One => match self.one {
                Some(s) => s,
                None => self.other,
            },
            PluralCategory::Two => match self.two {
                Some(s) => s,
                None => self.other,
            },
            PluralCategory::Few => match self.few {
                Some(s) => s,
                None => self.other,
            },
            PluralCategory::Many => match self.many {
                Some(s) => s,
                None => self.other,
            },
            PluralCategory::Other => self.other,
        }
    }
}

/// Formats a pluralized label for an integer `count` using `locale`'s CLDR cardinal plural rules
/// and locale integer formatting (`1 file`, `2 files`, `1,234 files`).
pub fn format_plural(locale: &LocaleId, count: i64, forms: PluralForms<'_>) -> String {
    format_plural_with_backend(&NativeI18nBackend, locale, count, forms)
}

/// Backend-parameterized variant of [`format_plural`].
pub fn format_plural_with_backend<B: I18nBackend + ?Sized>(
    backend: &B,
    locale: &LocaleId,
    count: i64,
    forms: PluralForms<'_>,
) -> String {
    if count == 0
        && let Some(zero_tpl) = forms.zero
    {
        return if zero_tpl.contains('#') {
            let formatted = backend.format_integer(locale, 0);
            zero_tpl.replace('#', &formatted)
        } else {
            zero_tpl.to_owned()
        };
    }
    let cat = backend.plural_category(locale, PluralKind::Cardinal, PluralOperands::from_int(count));
    let tpl = forms.select(cat);
    let formatted = backend.format_integer(locale, count);
    render_plural_template(tpl, &formatted)
}

/// Formats a pluralized label for a floating-point `count` using `locale`'s CLDR cardinal rules
/// evaluated on the **displayed/rounded** numeric value (so `1.2` with `max_fraction_digits = 0`
/// displays `"1"` and selects `One` -> `"1 file"`, and exact `0.0` honors `forms.zero`).
pub fn format_plural_f64(
    locale: &LocaleId,
    count: f64,
    opts: NumberFormatOptions,
    forms: PluralForms<'_>,
) -> String {
    let formatted = NativeI18nBackend.format_number(locale, count, opts);
    if !count.is_finite() {
        return render_plural_template(forms.select(PluralCategory::Other), &formatted);
    }

    // Re-parse the displayed value when possible so rounding (e.g. `1.2` -> `"1"`, `0.01` -> `"0"`)
    // drives exact CLDR plural operands (including visible trailing zeros `v`).
    let displayed_ops = displayed_plural_operands(locale, &formatted, count, opts);
    if displayed_ops.n == 0.0
        && let Some(zero_tpl) = forms.zero
    {
        return if zero_tpl.contains('#') {
            zero_tpl.replace('#', &formatted)
        } else {
            zero_tpl.to_owned()
        };
    }

    let cat = NativeI18nBackend.plural_category(locale, PluralKind::Cardinal, displayed_ops);
    let tpl = forms.select(cat);
    render_plural_template(tpl, &formatted)
}

fn displayed_plural_operands(
    locale: &LocaleId,
    formatted: &str,
    raw_count: f64,
    opts: NumberFormatOptions,
) -> PluralOperands {
    if opts.style == crate::format::NumberStyle::Decimal {
        let syms = crate::format::NumberSymbols::for_locale(locale);
        let dec = syms.decimal_sep.chars().next().unwrap_or('.');
        let mut ascii = String::with_capacity(formatted.len());
        for ch in formatted.chars() {
            if let Some(d) = crate::parse::normalize_unicode_digit(ch) {
                ascii.push(d);
            } else if ch == dec || ch == '\u{066B}' {
                ascii.push('.');
            } else if ch == '-' || ch == '\u{2212}' {
                ascii.push('-');
            }
        }
        if let Ok(ops) = PluralOperands::parse(&ascii) {
            return ops;
        }
    }
    if let Some(min_f) = opts.min_fraction_digits
        && opts.max_fraction_digits == Some(min_f)
        && let Ok(ops) = PluralOperands::from_f64_with_precision(raw_count, min_f)
    {
        return ops;
    }
    PluralOperands::from_f64(raw_count).unwrap_or(PluralOperands::from_int(0))
}

fn render_plural_template(tpl: &str, formatted_count: &str) -> String {
    if tpl.contains('#') {
        tpl.replace('#', formatted_count)
    } else if tpl.is_empty() {
        formatted_count.to_owned()
    } else {
        format!("{formatted_count} {tpl}")
    }
}
