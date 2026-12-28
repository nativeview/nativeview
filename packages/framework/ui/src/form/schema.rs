//! Dynamic runtime form schema ([`FormSchema`], [`FieldSchema`], [`FieldRule`]) and custom
//! field validation binding producing actionable [`StructuredError`] diagnostics.

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::rc::Rc;

use nativeview_primitives::craft::{ErrorLivePoliteness, StructuredError};

use crate::form::value::{DraftValue, parse_array_path};

/// Runtime type expectation for a [`FieldSchema`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FieldKindSchema {
    /// UTF-8 text string.
    Text,
    /// Boolean checkbox / switch.
    Bool,
    /// Signed integer.
    Int,
    /// Finite floating-point number.
    Float,
    /// Calendar date (`YYYY-MM-DD`).
    Date,
    /// Enum variant tag.
    Enum,
    /// Any [`DraftValue`] kind (custom-bound fields).
    Any,
}

/// Custom runtime field validator returning a [`StructuredError`] on failure.
pub type SchemaCustomValidator = Rc<dyn Fn(&DraftValue) -> Result<(), StructuredError>>;

/// Declarative runtime validation rule attached to a [`FieldSchema`].
#[derive(Clone)]
pub enum FieldRule {
    /// Field must be non-null and non-empty.
    Required,
    /// Boolean field must be `true` (e.g. Terms of Service acceptance).
    MustBeTrue,
    /// Minimum character count (Unicode scalar values).
    MinLength(usize),
    /// Maximum character count (Unicode scalar values; deferred during active IME composition).
    MaxLength(usize),
    /// Basic email shape check (`local@domain.tld`).
    Email,
    /// Minimum numeric value (inclusive).
    Min(f64),
    /// Maximum numeric value (inclusive).
    Max(f64),
    /// Value must match one of the allowed variant/text options.
    OneOf(Vec<String>),
    /// Arbitrary runtime validator returning an actionable [`StructuredError`].
    Custom(SchemaCustomValidator),
}

/// Runtime definition for one field inside a [`FormSchema`].
#[derive(Clone)]
pub struct FieldSchema {
    /// Field path (flat `"email"`, nested `"address.city"`, or array pattern `"items[].sku"`).
    pub name: String,
    /// Human-readable label used in generated [`StructuredError`] copy.
    pub label: String,
    /// Expected typed value kind.
    pub kind: FieldKindSchema,
    /// Default clean baseline value when applying schema defaults to a controller.
    pub default_value: DraftValue,
    /// Ordered list of declarative validation rules.
    pub rules: Vec<FieldRule>,
    /// Marks field as sensitive so drafts always strip it even if the name is unusual.
    pub sensitive: bool,
}

impl FieldSchema {
    /// Creates a text field schema with empty string default.
    pub fn text(name: impl Into<String>) -> Self {
        let name = name.into();
        let label = default_label_from_path(&name);
        Self {
            name,
            label,
            kind: FieldKindSchema::Text,
            default_value: DraftValue::Text(String::new()),
            rules: Vec::new(),
            sensitive: false,
        }
    }

    /// Creates a boolean field schema defaulting to `false`.
    pub fn boolean(name: impl Into<String>) -> Self {
        let name = name.into();
        let label = default_label_from_path(&name);
        Self {
            name,
            label,
            kind: FieldKindSchema::Bool,
            default_value: DraftValue::Bool(false),
            rules: Vec::new(),
            sensitive: false,
        }
    }

    /// Creates an integer field schema defaulting to `Null`.
    pub fn integer(name: impl Into<String>) -> Self {
        let name = name.into();
        let label = default_label_from_path(&name);
        Self {
            name,
            label,
            kind: FieldKindSchema::Int,
            default_value: DraftValue::Null,
            rules: Vec::new(),
            sensitive: false,
        }
    }

    /// Creates a finite floating-point field schema defaulting to `Null`.
    pub fn number(name: impl Into<String>) -> Self {
        let name = name.into();
        let label = default_label_from_path(&name);
        Self {
            name,
            label,
            kind: FieldKindSchema::Float,
            default_value: DraftValue::Null,
            rules: Vec::new(),
            sensitive: false,
        }
    }

    /// Creates a calendar date field schema defaulting to `Null`.
    pub fn date(name: impl Into<String>) -> Self {
        let name = name.into();
        let label = default_label_from_path(&name);
        Self {
            name,
            label,
            kind: FieldKindSchema::Date,
            default_value: DraftValue::Null,
            rules: Vec::new(),
            sensitive: false,
        }
    }

    /// Creates an enum field schema restricted to `allowed` variants.
    pub fn enum_of<I, S>(name: impl Into<String>, allowed: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        let name = name.into();
        let label = default_label_from_path(&name);
        let opts: Vec<String> = allowed.into_iter().map(Into::into).collect();
        Self {
            name,
            label,
            kind: FieldKindSchema::Enum,
            default_value: DraftValue::Null,
            rules: vec![FieldRule::OneOf(opts)],
            sensitive: false,
        }
    }

    /// Creates an arbitrary custom-bound field schema with `validator`.
    pub fn custom<F>(name: impl Into<String>, default_value: DraftValue, validator: F) -> Self
    where
        F: Fn(&DraftValue) -> Result<(), StructuredError> + 'static,
    {
        let name = name.into();
        let label = default_label_from_path(&name);
        Self {
            name,
            label,
            kind: FieldKindSchema::Any,
            default_value,
            rules: vec![FieldRule::Custom(Rc::new(validator))],
            sensitive: false,
        }
    }

    /// Overrides the human-readable label used in generated error messages.
    pub fn with_label(mut self, label: impl Into<String>) -> Self {
        self.label = label.into();
        self
    }
    /// Sets the clean baseline default value, coercing it to this field's [`FieldKindSchema`].
    pub fn with_default(mut self, value: DraftValue) -> Self {
        self.default_value = crate::form::coerce::coerce_value_to_kind(self.kind, value);
        self
    }
    /// Marks this field as sensitive so draft persistence strips it unconditionally.
    pub fn sensitive(mut self) -> Self {
        self.sensitive = true;
        self
    }
    /// Requires a non-empty value.
    pub fn required(mut self) -> Self {
        self.rules.push(FieldRule::Required);
        self
    }
    /// Requires a boolean value to be `true`.
    pub fn must_be_true(mut self) -> Self {
        self.rules.push(FieldRule::MustBeTrue);
        self
    }
    /// Enforces a minimum character count.
    pub fn min_len(mut self, n: usize) -> Self {
        self.rules.push(FieldRule::MinLength(n));
        self
    }
    /// Enforces a maximum character count.
    pub fn max_len(mut self, n: usize) -> Self {
        self.rules.push(FieldRule::MaxLength(n));
        self
    }
    /// Enforces a basic email format.
    pub fn email(mut self) -> Self {
        self.rules.push(FieldRule::Email);
        self
    }
    /// Enforces a minimum numeric value (inclusive).
    pub fn min(mut self, min: f64) -> Self {
        self.rules.push(FieldRule::Min(min));
        self
    }
    /// Enforces a maximum numeric value (inclusive).
    pub fn max(mut self, max: f64) -> Self {
        self.rules.push(FieldRule::Max(max));
        self
    }
    /// Appends a custom runtime validator closure.
    pub fn with_custom<F: Fn(&DraftValue) -> Result<(), StructuredError> + 'static>(
        mut self,
        v: F,
    ) -> Self {
        self.rules.push(FieldRule::Custom(Rc::new(v)));
        self
    }

    /// Validates `value` against this field's kind and rules.
    pub fn validate(&self, value: &DraftValue) -> Result<(), StructuredError> {
        self.validate_with_composition(value, false)
    }

    /// Validates `value`, deferring [`FieldRule::MaxLength`] when `composing` is `true` so CJK
    /// IME composition is never prematurely flagged before commit. Non-finite floats and
    /// impossible calendar dates always fail as an invalid format.
    pub fn validate_with_composition(
        &self,
        value: &DraftValue,
        composing: bool,
    ) -> Result<(), StructuredError> {
        if !matches!(value, DraftValue::Null) {
            let kind_ok = value.is_well_formed()
                && match self.kind {
                    FieldKindSchema::Text => matches!(value, DraftValue::Text(_)),
                    FieldKindSchema::Bool => matches!(value, DraftValue::Bool(_)),
                    FieldKindSchema::Int => matches!(value, DraftValue::Int(_)),
                    FieldKindSchema::Float => {
                        matches!(value, DraftValue::Float(_) | DraftValue::Int(_))
                    }
                    FieldKindSchema::Date => matches!(value, DraftValue::Date { .. }),
                    FieldKindSchema::Enum => {
                        matches!(value, DraftValue::Enum(_) | DraftValue::Text(_))
                    }
                    FieldKindSchema::Any => true,
                };
            if !kind_ok {
                return Err(
                    StructuredError::new(format!("{} has an invalid format", self.label))
                        .with_why(format!("Expected a {:?} value", self.kind))
                        .with_next_action(format!("Enter a valid {}.", self.label.to_lowercase()))
                        .with_politeness(ErrorLivePoliteness::Polite),
                );
            }
        }
        for rule in &self.rules {
            match rule {
                FieldRule::Required => {
                    let empty = match value {
                        DraftValue::Null => true,
                        DraftValue::Text(s) | DraftValue::Enum(s) => s.trim().is_empty(),
                        _ => false,
                    };
                    if empty {
                        return Err(StructuredError::new(format!("{} is required", self.label))
                            .with_why("This field cannot be left blank")
                            .with_next_action(format!(
                                "Enter {} to continue.",
                                self.label.to_lowercase()
                            ))
                            .with_politeness(ErrorLivePoliteness::Polite));
                    }
                }
                FieldRule::MustBeTrue => {
                    if value.as_bool() != Some(true) {
                        return Err(StructuredError::new(format!(
                            "{} must be accepted",
                            self.label
                        ))
                        .with_why("Confirmation is required before submitting")
                        .with_next_action(format!(
                            "Check {} to continue.",
                            self.label.to_lowercase()
                        ))
                        .with_politeness(ErrorLivePoliteness::Polite));
                    }
                }
                FieldRule::MinLength(min) => {
                    if let Some(s) = value.as_str()
                        && !s.is_empty()
                    {
                        let count = s.chars().count();
                        if count < *min {
                            let need = min - count;
                            return Err(StructuredError::new(format!(
                                "{} is too short",
                                self.label
                            ))
                            .with_why(format!("Entered {count} characters; minimum is {min}"))
                            .with_next_action(format!("Add at least {need} more character(s)."))
                            .with_politeness(ErrorLivePoliteness::Polite));
                        }
                    }
                }
                FieldRule::MaxLength(max) => {
                    if !composing && let Some(s) = value.as_str() {
                        let count = s.chars().count();
                        if count > *max {
                            let over = count - *max;
                            return Err(StructuredError::new(format!(
                                "{} is too long",
                                self.label
                            ))
                            .with_why(format!("Entered {count} characters; maximum is {max}"))
                            .with_next_action(format!("Remove at least {over} character(s)."))
                            .with_politeness(ErrorLivePoliteness::Polite));
                        }
                    }
                }
                FieldRule::Email => {
                    if let Some(s) = value.as_str()
                        && !s.is_empty()
                        && !looks_like_email(s)
                    {
                        return Err(StructuredError::new(format!(
                            "{} is not a valid email",
                            self.label
                        ))
                        .with_why("Email addresses must include '@' and a domain name")
                        .with_next_action("Enter an address like name@company.com.")
                        .with_politeness(ErrorLivePoliteness::Polite));
                    }
                }
                FieldRule::Min(min) => {
                    if let Some(n) = value.as_f64()
                        && (!n.is_finite() || !min.is_finite() || n < *min)
                    {
                        return Err(StructuredError::new(format!(
                            "{} is below the minimum",
                            self.label
                        ))
                        .with_why(format!("Value {n} is less than {min}"))
                        .with_next_action(format!("Enter {min} or higher."))
                        .with_politeness(ErrorLivePoliteness::Polite));
                    }
                }
                FieldRule::Max(max) => {
                    if let Some(n) = value.as_f64()
                        && (!n.is_finite() || !max.is_finite() || n > *max)
                    {
                        return Err(StructuredError::new(format!(
                            "{} exceeds the maximum",
                            self.label
                        ))
                        .with_why(format!("Value {n} is greater than {max}"))
                        .with_next_action(format!("Enter {max} or lower."))
                        .with_politeness(ErrorLivePoliteness::Polite));
                    }
                }
                FieldRule::OneOf(allowed) => {
                    if let Some(s) = value.as_str()
                        && !s.is_empty()
                        && !allowed.iter().any(|opt| opt == s)
                    {
                        return Err(StructuredError::new(format!(
                            "{} has an unsupported value",
                            self.label
                        ))
                        .with_why(format!("'{s}' is not one of the allowed options"))
                        .with_next_action("Choose one of the listed options.")
                        .with_politeness(ErrorLivePoliteness::Polite));
                    }
                }
                FieldRule::Custom(validator) => validator(value)?,
            }
        }
        Ok(())
    }
}

/// Runtime collection of [`FieldSchema`] definitions for dynamic / server-driven forms.
#[derive(Clone, Default)]
pub struct FormSchema {
    order: Vec<String>,
    pub(crate) fields: BTreeMap<String, FieldSchema>,
}

impl FormSchema {
    /// Creates an empty runtime [`FormSchema`].
    pub fn new() -> Self {
        Self::default()
    }

    /// Registers a [`FieldSchema`] (replacing any existing definition with the same name).
    pub fn field(mut self, schema: FieldSchema) -> Self {
        if !self.fields.contains_key(&schema.name) {
            self.order.push(schema.name.clone());
        }
        self.fields.insert(schema.name.clone(), schema);
        self
    }

    /// Returns all field schemas in registration order.
    pub fn fields(&self) -> Vec<&FieldSchema> {
        self.order
            .iter()
            .filter_map(|k| self.fields.get(k))
            .collect()
    }

    /// Looks up the schema for exact field `path`, falling back to wildcard array pattern
    /// (`items[2].sku` -> `items[].sku`).
    pub fn get(&self, path: &str) -> Option<&FieldSchema> {
        if let Some(s) = self.fields.get(path) {
            return Some(s);
        }
        if let Some((arr, _, sub)) = parse_array_path(path) {
            return self.get_array_subfield(arr, sub);
        }
        None
    }

    /// Looks up the wildcard schema for array `array_name` and `subfield` (`"{array}[]"` or
    /// `"{array}[].{subfield}"`).
    pub fn get_array_subfield(&self, array_name: &str, subfield: &str) -> Option<&FieldSchema> {
        let pattern = if subfield.is_empty() {
            format!("{array_name}[]")
        } else {
            format!("{array_name}[].{subfield}")
        };
        self.fields.get(&pattern)
    }

    /// Returns all declared wildcard subfield names for `array_name` (e.g. `items[].sku` -> `"sku"`).
    pub fn wildcard_subfields_for(&self, array_name: &str) -> Vec<&str> {
        let prefix = format!("{array_name}[]");
        let mut out = Vec::new();
        for key in &self.order {
            if key == &prefix {
                out.push("");
            } else if let Some(rest) = key.strip_prefix(&prefix)
                && let Some(sub) = rest.strip_prefix('.')
            {
                out.push(sub);
            }
        }
        out
    }

    /// Returns all concrete indexed field schemas targeting `array_name` (e.g. `items[0].sku`).
    pub fn concrete_indexed_fields_for(
        &self,
        array_name: &str,
    ) -> Vec<(usize, &str, &FieldSchema)> {
        let mut out = Vec::new();
        for key in &self.order {
            if let Some((arr, idx, sub)) = parse_array_path(key)
                && arr == array_name
                && let Some(fs) = self.fields.get(key)
            {
                out.push((idx, sub, fs));
            }
        }
        out
    }

    /// Returns `true` if `path` matches an exact schema entry marked `sensitive` (zero alloc).
    #[inline]
    pub fn is_sensitive_exact(&self, path: &str) -> bool {
        self.fields.get(path).is_some_and(|s| s.sensitive)
    }

    /// Returns `true` if `path` (or its wildcard array pattern) is marked `sensitive`, reusing
    /// `scratch` to avoid heap allocations.
    pub fn is_sensitive_in_scratch(&self, path: &str, scratch: &mut String) -> bool {
        if self.is_sensitive_exact(path) {
            return true;
        }
        if let Some((arr, _, sub)) = parse_array_path(path) {
            scratch.clear();
            let _ = if sub.is_empty() {
                write!(scratch, "{arr}[]")
            } else {
                write!(scratch, "{arr}[].{sub}")
            };
            return self.is_sensitive_exact(scratch);
        }
        false
    }

    /// Returns `true` if `path` is marked `sensitive` in this schema.
    pub fn is_sensitive(&self, path: &str) -> bool {
        self.get(path).is_some_and(|s| s.sensitive)
    }

    /// Validates `value` against the matching [`FieldSchema`], if present.
    pub fn validate_field(&self, path: &str, value: &DraftValue) -> Result<(), StructuredError> {
        let Some(schema) = self.get(path) else {
            return Ok(());
        };
        schema.validate(value)
    }
}

fn looks_like_email(raw: &str) -> bool {
    let trimmed = raw.trim();
    if trimmed.contains(char::is_whitespace) || trimmed.contains("..") {
        return false;
    }
    let Some((local, domain)) = trimmed.split_once('@') else {
        return false;
    };
    !local.is_empty()
        && !local.starts_with('.')
        && !local.ends_with('.')
        && !domain.is_empty()
        && !domain.contains('@')
        && domain.contains('.')
        && !domain.starts_with('.')
        && !domain.ends_with('.')
}

fn default_label_from_path(path: &str) -> String {
    let tail = path
        .rsplit(['.', ']'])
        .find(|s| !s.is_empty())
        .unwrap_or(path);
    let mut out = String::with_capacity(tail.len());
    let mut cap_next = true;
    for ch in tail.chars() {
        if ch == '_' || ch == '-' {
            out.push(' ');
            cap_next = true;
        } else if cap_next {
            for upper in ch.to_uppercase() {
                out.push(upper);
            }
            cap_next = false;
        } else {
            out.push(ch);
        }
    }
    if out.is_empty() {
        "Field".to_owned()
    } else {
        out
    }
}
