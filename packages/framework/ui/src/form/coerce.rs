//! Shared typed control coercion, schema baseline conversion, lossless editing text buffer, and
//! zero-allocation value comparison for [`FormController`].

use crate::form::controller::FormController;
use crate::form::ref_key::FieldRef;
use crate::form::schema::FieldKindSchema;
use crate::form::value::{DraftValue, format_array_field_path, parse_array_path};

/// Strictly parses an ISO-8601 civil date (`YYYY-MM-DD`, exact 10 ASCII bytes) into
/// [`DraftValue::Date`], rejecting invalid calendar dates such as `2026-02-30`.
pub(crate) fn parse_iso_date_str(s: &str) -> Option<DraftValue> {
    let b = s.as_bytes();
    if b.len() != 10 || b[4] != b'-' || b[7] != b'-' {
        return None;
    }
    if !b
        .iter()
        .enumerate()
        .all(|(i, &c)| i == 4 || i == 7 || c.is_ascii_digit())
    {
        return None;
    }
    let year = s.get(0..4)?.parse::<i32>().ok()?;
    let month = s.get(5..7)?.parse::<u8>().ok()?;
    let day = s.get(8..10)?.parse::<u8>().ok()?;
    DraftValue::date(year, month, day)
}

/// Parses standard HTML/wire boolean strings (`""`, `"false"`, `"0"`, `"off"`, `"no"` => `false`;
/// `"true"`, `"1"`, `"on"`, `"yes"` => `true`, ASCII case-insensitive). Returns `None` for
/// unrecognized text so unparseable user input is preserved as raw text.
pub(crate) fn parse_bool_str(s: &str) -> Option<bool> {
    let t = s.trim();
    if t.is_empty()
        || t.eq_ignore_ascii_case("false")
        || t == "0"
        || t.eq_ignore_ascii_case("off")
        || t.eq_ignore_ascii_case("no")
    {
        Some(false)
    } else if t.eq_ignore_ascii_case("true")
        || t == "1"
        || t.eq_ignore_ascii_case("on")
        || t.eq_ignore_ascii_case("yes")
    {
        Some(true)
    } else {
        None
    }
}

/// Decodes a restored draft string for a checkable control (`Checkbox`/`Switch`):
/// - For typed boolean fields (`is_bool == true`): honors explicit false wire strings
///   (`""`, `"false"`, `"0"`, `"off"`, `"no"`).
/// - For untyped HTML checkboxes (`is_bool == false`): any non-empty wire value (including
///   custom `value="0"`, `value="no"`, `value="off"`) means checked.
#[inline]
pub(crate) fn decode_checked_draft(draft: &str, is_bool: bool) -> bool {
    if is_bool {
        parse_bool_str(draft).unwrap_or(!draft.trim().is_empty())
    } else {
        !draft.is_empty()
    }
}

/// Converts an existing [`DraftValue`] (such as a schema default, pre-existing baseline, or
/// untouched live cell) to match `kind` in one shared place.
pub(crate) fn coerce_value_to_kind(kind: FieldKindSchema, v: DraftValue) -> DraftValue {
    match (kind, v) {
        (FieldKindSchema::Any, val) => val,
        (FieldKindSchema::Text, DraftValue::Null) => DraftValue::Text(String::new()),
        (FieldKindSchema::Text, DraftValue::Text(s)) => DraftValue::Text(s),
        (FieldKindSchema::Text, val) => DraftValue::Text(val.to_wire_string()),
        (FieldKindSchema::Enum, DraftValue::Text(s)) => {
            if s.is_empty() {
                DraftValue::Null
            } else {
                DraftValue::Enum(s)
            }
        }
        (FieldKindSchema::Bool, DraftValue::Text(s)) => {
            coerce_control_text(FieldKindSchema::Bool, &s)
        }
        (FieldKindSchema::Int, DraftValue::Text(s)) => {
            coerce_control_text(FieldKindSchema::Int, &s)
        }
        (FieldKindSchema::Float, DraftValue::Text(s)) => {
            coerce_control_text(FieldKindSchema::Float, &s)
        }
        (FieldKindSchema::Float, DraftValue::Int(n)) => DraftValue::Float(n as f64),
        (FieldKindSchema::Date, DraftValue::Text(s)) => {
            coerce_control_text(FieldKindSchema::Date, &s)
        }
        (_, val) => val,
    }
}

/// Coerces control wire text `raw` according to `kind`. Unparseable `Int` / `Float` / `Date` /
/// `Bool` text preserves the caller's exact raw string as [`DraftValue::Text`] so the user's
/// input is never lost while schema validation reports a format error.
pub(crate) fn coerce_control_text(kind: FieldKindSchema, raw: &str) -> DraftValue {
    match kind {
        FieldKindSchema::Text | FieldKindSchema::Any => DraftValue::Text(raw.to_owned()),
        FieldKindSchema::Bool => {
            parse_bool_str(raw).map_or_else(|| DraftValue::Text(raw.to_owned()), DraftValue::Bool)
        }
        FieldKindSchema::Int => {
            let t = raw.trim();
            if t.is_empty() {
                DraftValue::Null
            } else if let Ok(n) = t.parse::<i64>() {
                DraftValue::Int(n)
            } else {
                DraftValue::Text(raw.to_owned())
            }
        }
        FieldKindSchema::Float => {
            let t = raw.trim();
            if t.is_empty() {
                DraftValue::Null
            } else if !t.ends_with('.')
                && let Ok(v) = t.parse::<f64>()
                && let Some(dv) = DraftValue::finite_float(v)
            {
                dv
            } else {
                DraftValue::Text(raw.to_owned())
            }
        }
        FieldKindSchema::Date => {
            let t = raw.trim();
            if t.is_empty() {
                DraftValue::Null
            } else {
                parse_iso_date_str(t).unwrap_or_else(|| DraftValue::Text(raw.to_owned()))
            }
        }
        FieldKindSchema::Enum => {
            if raw.is_empty() {
                DraftValue::Null
            } else {
                DraftValue::Enum(raw.to_owned())
            }
        }
    }
}

/// Zero-allocation check returning `true` when `current` matches `raw` under `kind` (treating
/// `Null` and `""` as equal for untouched `Text`/`Any`/`Enum` fields).
pub(crate) fn draft_value_matches_control_text(
    current: &DraftValue,
    kind: FieldKindSchema,
    raw: &str,
) -> bool {
    match kind {
        FieldKindSchema::Text | FieldKindSchema::Any => match current {
            DraftValue::Null => raw.is_empty(),
            DraftValue::Text(s) | DraftValue::Enum(s) => s == raw,
            _ => false,
        },
        FieldKindSchema::Bool => match parse_bool_str(raw) {
            Some(b) => *current == DraftValue::Bool(b) || (!b && *current == DraftValue::Null),
            None => matches!(current, DraftValue::Text(s) if s == raw),
        },
        FieldKindSchema::Int => {
            let t = raw.trim();
            if t.is_empty() {
                *current == DraftValue::Null
            } else if let Ok(n) = t.parse::<i64>() {
                *current == DraftValue::Int(n)
            } else {
                matches!(current, DraftValue::Text(s) if s == raw)
            }
        }
        FieldKindSchema::Float => {
            let t = raw.trim();
            if t.is_empty() {
                *current == DraftValue::Null
            } else if !t.ends_with('.')
                && let Ok(v) = t.parse::<f64>()
                && let Some(dv) = DraftValue::finite_float(v)
            {
                *current == dv
            } else {
                matches!(current, DraftValue::Text(s) if s == raw)
            }
        }
        FieldKindSchema::Date => {
            let t = raw.trim();
            if t.is_empty() {
                *current == DraftValue::Null
            } else if let Some(dv) = parse_iso_date_str(t) {
                *current == dv
            } else {
                matches!(current, DraftValue::Text(s) if s == raw)
            }
        }
        FieldKindSchema::Enum => {
            if raw.is_empty() {
                current.is_empty()
            } else {
                matches!(current, DraftValue::Enum(s) | DraftValue::Text(s) if s == raw)
            }
        }
    }
}

#[inline]
const fn kind_from_draft_value(v: &DraftValue) -> Option<FieldKindSchema> {
    match v {
        DraftValue::Bool(_) => Some(FieldKindSchema::Bool),
        DraftValue::Int(_) => Some(FieldKindSchema::Int),
        DraftValue::Float(_) => Some(FieldKindSchema::Float),
        DraftValue::Date { .. } => Some(FieldKindSchema::Date),
        DraftValue::Enum(_) => Some(FieldKindSchema::Enum),
        DraftValue::Null | DraftValue::Text(_) => None,
    }
}

impl FormController {
    /// Returns `true` when an attached [`crate::form::FormSchema`] expects a non-text typed value
    /// for scalar `name`. Guards the zero-allocation plain-`String` fast path in `set_text`.
    #[inline]
    pub(crate) fn schema_expects_non_text_scalar(&self, name: &str) -> bool {
        self.schema
            .as_ref()
            .and_then(|s| s.get(name))
            .is_some_and(|fs| !matches!(fs.kind, FieldKindSchema::Text | FieldKindSchema::Any))
    }

    /// Resolves the expected [`FieldKindSchema`] for canonical `fref`: active [`FormSchema`]
    /// takes precedence (except `Any`), falling back to the field's existing typed baseline or
    /// current value so non-schema typed fields also coerce cleanly.
    pub(crate) fn expected_kind_for_ref(&self, fref: &FieldRef) -> FieldKindSchema {
        if let Some(fs) = self.schema_for_ref(fref)
            && fs.kind != FieldKindSchema::Any
        {
            return fs.kind;
        }
        match fref {
            FieldRef::Scalar(name) => self
                .state
                .field::<DraftValue>(name)
                .and_then(|f| {
                    kind_from_draft_value(f.initial()).or_else(|| kind_from_draft_value(f.value()))
                })
                .unwrap_or(FieldKindSchema::Text),
            FieldRef::ArrayCell {
                array,
                row_id,
                subfield,
            } => self
                .arrays
                .get(array)
                .and_then(|a| a.row_by_id(*row_id))
                .and_then(|r| r.field(subfield))
                .and_then(|f| {
                    kind_from_draft_value(f.initial()).or_else(|| kind_from_draft_value(f.value()))
                })
                .unwrap_or(FieldKindSchema::Text),
        }
    }

    /// Returns `true` when canonical `fref` expects a [`DraftValue::Bool`].
    #[inline]
    pub(crate) fn expects_bool_for_ref(&self, fref: &FieldRef) -> bool {
        self.expected_kind_for_ref(fref) == FieldKindSchema::Bool
    }

    /// Returns `true` when `name` resolves to a field expecting [`DraftValue::Bool`].
    pub(crate) fn expects_bool_for_name(&self, name: &str) -> bool {
        self.resolve_field_ref(name)
            .is_some_and(|fref| self.expects_bool_for_ref(&fref))
    }

    /// Returns the text to display inside an active text input for `fref`, preserving intermediate
    /// user-typed text (such as `"0.0"`, `"1.0"`, `"-0"`) until blur or programmatic update.
    #[cfg(feature = "text-input")]
    pub(crate) fn display_text_by_ref(&self, fref: &FieldRef) -> String {
        if let Some(raw) = self.raw_editing_text.get(fref) {
            return raw.clone();
        }
        self.text_value_by_ref(fref)
    }

    /// Returns the text to display inside an active text input for `name`.
    #[cfg(feature = "text-input")]
    pub(crate) fn display_text(&self, name: &str) -> String {
        if let Some(fref) = self.resolve_field_ref(name)
            && let Some(raw) = self.raw_editing_text.get(&fref)
        {
            return raw.clone();
        }
        self.text_value(name)
    }

    /// Zero-allocation typed-aware comparison between `fref`'s current stored value and control
    /// wire text `raw`.
    pub(crate) fn control_text_matches_by_ref(&self, fref: &FieldRef, raw: &str) -> bool {
        if let FieldRef::Scalar(name) = fref
            && !self.typed_fields.contains(name)
            && !self.schema_expects_non_text_scalar(name)
            && let Some(s) = self.state.value::<String>(name)
        {
            return s.as_str() == raw;
        }
        let kind = self.expected_kind_for_ref(fref);
        match fref {
            FieldRef::Scalar(name) => {
                if let Some(dv) = self.state.value::<DraftValue>(name) {
                    draft_value_matches_control_text(dv, kind, raw)
                } else if let Some(s) = self.state.value::<String>(name) {
                    matches!(kind, FieldKindSchema::Text | FieldKindSchema::Any)
                        && s.as_str() == raw
                } else {
                    false
                }
            }
            FieldRef::ArrayCell {
                array,
                row_id,
                subfield,
            } => self
                .arrays
                .get(array)
                .and_then(|a| a.row_by_id(*row_id))
                .and_then(|r| r.field(subfield))
                .is_some_and(|f| draft_value_matches_control_text(f.value(), kind, raw)),
        }
    }

    /// Zero-allocation typed-aware comparison between `name`'s current stored value and `raw`.
    pub(crate) fn control_text_matches(&self, name: &str, raw: &str) -> bool {
        if !name.contains('[')
            && !self.typed_fields.contains(name)
            && !self.schema_expects_non_text_scalar(name)
            && let Some(s) = self.state.value::<String>(name)
        {
            return s.as_str() == raw;
        }
        self.resolve_field_ref(name)
            .is_some_and(|fref| self.control_text_matches_by_ref(&fref, raw))
    }

    /// Returns `true` when two control wire strings coerce to the exact same value for `name`.
    pub(crate) fn control_values_equivalent(&self, name: &str, a: &str, b: &str) -> bool {
        if a == b {
            return true;
        }
        let Some(fref) = self.resolve_field_ref(name) else {
            return false;
        };
        let kind = self.expected_kind_for_ref(&fref);
        coerce_control_text(kind, a) == coerce_control_text(kind, b)
    }

    /// Ensures `name` (scalar or registered array cell) exists using a baseline coerced according
    /// to its expected [`FieldKindSchema`], unconditionally registering missing mount-owned array
    /// baseline entries even when a draft already populated the live cell. A scalar that a
    /// pre-mount draft restore auto-registered adopts `initial` as its real clean baseline once.
    pub(crate) fn ensure_control_text_field(&mut self, name: &str, initial: &str) {
        if let Some((arr_name, idx, sub)) = parse_array_path(name)
            && let Some(arr) = self.arrays.get(arr_name)
        {
            if let Some(row_id) = arr.row_at(idx).map(|r| r.id()) {
                self.ensure_control_text_field_by_ref(
                    &FieldRef::array_cell(arr_name, row_id, sub),
                    initial,
                );
            }
            return;
        }
        if self.state.has_field(name) {
            if self.restored_synthetic_baselines.contains(name) {
                let kind = self.expected_kind_for_ref(&FieldRef::scalar(name));
                let _ = self.claim_synthetic_baseline(name, coerce_control_text(kind, initial));
            }
            return;
        }
        let kind = self.expected_kind_for_ref(&FieldRef::scalar(name));
        if matches!(kind, FieldKindSchema::Text | FieldKindSchema::Any) {
            self.state
                .register_field(name.to_owned(), initial.to_owned());
        } else {
            self.register_typed_field(name.to_owned(), coerce_control_text(kind, initial));
        }
    }

    /// [`Self::ensure_control_text_field`] bound strictly to canonical `fref`: array cells resolve
    /// by stable row ID (never by a stale positional path) and are a no-op once the row is removed.
    pub(crate) fn ensure_control_text_field_by_ref(&mut self, fref: &FieldRef, initial: &str) {
        let FieldRef::ArrayCell {
            array,
            row_id,
            subfield,
        } = fref
        else {
            if let FieldRef::Scalar(name) = fref {
                self.ensure_control_text_field(name, initial);
            }
            return;
        };
        if self
            .arrays
            .get(array)
            .and_then(|a| a.index_of(*row_id))
            .is_none()
        {
            return;
        }
        let coerced = coerce_control_text(self.expected_kind_for_ref(fref), initial);
        if let Some(arr) = self.arrays.get_mut(array) {
            let _ = arr.ensure_by_id(*row_id, subfield, coerced);
        }
    }

    /// Converts existing scalar fields' baselines and untouched live values to match the newly
    /// attached [`crate::form::FormSchema`] (e.g. when a schema is installed after fields mount).
    pub(crate) fn reconcile_existing_scalars_to_schema(&mut self) {
        let Some(schema) = self.schema.clone() else {
            return;
        };
        let ids: Vec<String> = self.state.field_ids().to_vec();
        for name in ids {
            let Some(fs) = schema.get(&name) else {
                continue;
            };
            if fs.kind == FieldKindSchema::Any {
                continue;
            }
            if let Some(s_field) = self.state.field::<String>(&name) {
                if fs.kind == FieldKindSchema::Text {
                    continue;
                }
                let (init, cur, dirty) = (
                    s_field.initial().clone(),
                    s_field.value().clone(),
                    s_field.is_dirty(),
                );
                let new_init = coerce_control_text(fs.kind, &init);
                let new_cur = if dirty {
                    coerce_control_text(fs.kind, &cur)
                } else {
                    new_init.clone()
                };
                self.typed_fields.insert(name.clone());
                let _ = self.state.promote_string_field_to(
                    &name,
                    new_init,
                    new_cur,
                    DraftValue::to_wire_string,
                );
            } else if let Some(slot) = self.state.field_mut::<DraftValue>(&name) {
                let dirty = slot.is_dirty();
                let new_init = coerce_value_to_kind(fs.kind, slot.initial().clone());
                let new_val = if dirty {
                    coerce_value_to_kind(fs.kind, slot.value().clone())
                } else {
                    new_init.clone()
                };
                if slot.initial() != &new_init || slot.value() != &new_val {
                    slot.coerce_in_place(new_init, new_val);
                }
            }
        }
    }

    /// Converts existing baseline (when `update_baseline` is `true`) and live cells in
    /// `array_name` to match the active schema.
    pub(crate) fn reconcile_array_types_to_schema(
        &mut self,
        array_name: &str,
        update_baseline: bool,
    ) {
        let Some(ref schema) = self.schema else {
            return;
        };
        let Some(arr) = self.arrays.get_mut(array_name) else {
            return;
        };
        arr.reconcile_types(update_baseline, |row_idx, sub, val| {
            let concrete = schema.get(&format_array_field_path(array_name, row_idx, sub));
            let fs = concrete.or_else(|| schema.get_array_subfield(array_name, sub));
            match fs {
                Some(s) if s.kind != FieldKindSchema::Any => coerce_value_to_kind(s.kind, val),
                _ => val,
            }
        });
    }

    pub(crate) fn field_baseline_is_null(&self, fref: &FieldRef) -> bool {
        match fref {
            FieldRef::Scalar(name) => self
                .state
                .field::<DraftValue>(name)
                .is_some_and(|f| matches!(f.initial(), DraftValue::Null)),
            FieldRef::ArrayCell {
                array,
                row_id,
                subfield,
            } => self
                .arrays
                .get(array)
                .is_some_and(|a| a.cell_baseline_is_null(*row_id, subfield)),
        }
    }

    /// Writes `DraftValue::Null` when unchecking a boolean field whose clean baseline is
    /// `DraftValue::Null`, otherwise writes `DraftValue::Bool(checked)`.
    pub(crate) fn set_bool_or_null_by_ref(&mut self, fref: &FieldRef, checked: bool) {
        let next = if !checked && self.field_baseline_is_null(fref) {
            DraftValue::Null
        } else {
            DraftValue::Bool(checked)
        };
        self.set_typed_by_ref(fref, next);
    }

    /// Unified control-text setter used by `set_text`, `set_text_by_ref`, and dynamic array cells.
    /// Preserves raw user-typed editing text (e.g. `"0.0"`, `"-0"`, `"1.0"`) while editing.
    pub(crate) fn set_control_text_by_ref(&mut self, fref: &FieldRef, value: String) {
        self.clear_form_errors();
        let kind = self.expected_kind_for_ref(fref);
        if let FieldRef::Scalar(key) = fref
            && !self.typed_fields.contains(key)
            && matches!(kind, FieldKindSchema::Text | FieldKindSchema::Any)
        {
            self.raw_editing_text.remove(fref);
            self.cancel_async_task_for(fref);
            if self.state.field::<String>(key).is_none() {
                self.state.register_field(key.clone(), String::new());
            }
            if self.schema.is_some() || !self.field_max_lengths.is_empty() {
                let dv = DraftValue::Text(value.clone());
                let _ = self.state.set_value(key, value);
                self.validate_schema_for_ref(fref, &dv, false);
                self.validate_max_length_for_ref(fref, &dv, false);
            } else {
                let _ = self.state.set_value(key, value);
            }
            if self.persist_key.is_some() {
                self.sync_draft_persistence();
            }
            return;
        }
        let coerced = if value.is_empty()
            && matches!(kind, FieldKindSchema::Text | FieldKindSchema::Any)
            && self.field_baseline_is_null(fref)
        {
            DraftValue::Null
        } else {
            coerce_control_text(kind, &value)
        };
        let needs_raw = coerced.to_wire_string() != value;
        self.set_typed_by_ref(fref, coerced);
        if needs_raw {
            self.raw_editing_text.insert(fref.clone(), value);
        } else {
            self.raw_editing_text.remove(fref);
        }
    }

    /// Unified typed [`DraftValue`] setter by canonical [`FieldRef`]. Malformed values (non-finite
    /// `Float`, impossible calendar `Date`) are rejected without touching the field.
    pub(crate) fn set_typed_by_ref(&mut self, fref: &FieldRef, value: DraftValue) {
        if !value.is_well_formed() {
            return;
        }
        self.clear_form_errors();
        self.raw_editing_text.remove(fref);
        self.cancel_async_task_for(fref);
        match fref {
            FieldRef::ArrayCell {
                array,
                row_id,
                subfield,
            } => {
                if self
                    .arrays
                    .get_mut(array)
                    .is_some_and(|a| a.set_by_id(*row_id, subfield, value.clone()))
                {
                    self.validate_schema_for_ref(fref, &value, false);
                    self.validate_max_length_for_ref(fref, &value, false);
                }
            }
            FieldRef::Scalar(key) => {
                if !self.typed_fields.contains(key) && self.state.field::<String>(key).is_some() {
                    if let DraftValue::Text(ref s) = value {
                        let _ = self.state.set_value(key, s.clone());
                        self.validate_schema_for_ref(fref, &value, false);
                        self.validate_max_length_for_ref(fref, &value, false);
                        self.sync_draft_persistence();
                        return;
                    }
                    let initial = self
                        .state
                        .field::<String>(key)
                        .map_or(DraftValue::Null, |f| DraftValue::Text(f.initial().clone()));
                    self.typed_fields.insert(key.clone());
                    let _ = self.state.promote_string_field_to(
                        key,
                        initial,
                        value.clone(),
                        DraftValue::to_wire_string,
                    );
                    self.validate_schema_for_ref(fref, &value, false);
                    self.validate_max_length_for_ref(fref, &value, false);
                    self.sync_draft_persistence();
                    return;
                } else if !self.state.has_field(key) {
                    self.register_typed_field(key.clone(), DraftValue::Null);
                }
                let _ = self.state.set_value(key, value.clone());
                self.validate_schema_for_ref(fref, &value, false);
                self.validate_max_length_for_ref(fref, &value, false);
            }
        }
        self.sync_draft_persistence();
    }
}
