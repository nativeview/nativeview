//! Internal state, immutable submission snapshots, and stable row-ID resolution for
//! [`super::UseActionForm`] and [`super::ActionForm`].

use std::collections::{BTreeMap, BTreeSet};
use std::rc::Rc;

use nativeview_reactive::Task;

pub(super) type FieldValidatorFn = Rc<dyn Fn(&str) -> Result<(), String>>;

#[derive(Clone, Default)]
pub(super) struct ArrayRowState {
    pub id: u64,
    pub fields: BTreeMap<String, (String, String)>,
    pub revisions: BTreeMap<String, u64>,
    pub touched: BTreeMap<String, bool>,
    pub errors: BTreeMap<String, String>,
    pub async_errors: BTreeMap<String, (u64, String)>,
}

/// Immutable snapshot captured at submit time (with per-field value revisions, registration
/// generations, controlled provenance flag, and array row-ID maps) so validation, RPC settlement,
/// and server-error mapping never race newer user edits, unmounts, or row reorderings.
#[derive(Clone)]
pub(super) struct SubmittedSnapshot {
    pub pairs: Vec<(String, String)>,
    pub is_controlled: bool,
    pub field_revs: BTreeMap<String, u64>,
    pub reg_gens: BTreeMap<String, u64>,
    pub array_rows: BTreeMap<String, Vec<u64>>,
    pub array_revs: BTreeMap<(String, u64, String), u64>,
}

/// Tracks which input path is authoritative for empty-payload submits (`Enter` or empty HTML
/// submit) independently of dirty state, so pristine registered/reset controlled values still
/// submit cleanly while explicit DOM-serialized submits never resurrect stale controlled state.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub(super) enum InputSource {
    #[default]
    Unset,
    Controlled,
    Dom,
}

/// Result of validating an immutable [`SubmittedSnapshot`], keeping synchronous validator errors
/// strictly separated from revision-matched async errors so async errors are never copied into
/// synchronous `field_errors` / `row.errors`.
pub(super) struct ValidationOutcome {
    pub sync_errors: Vec<(String, String)>,
    pub all_errors: Vec<(String, String)>,
}

#[derive(Default)]
pub(super) struct ActionFormState {
    pub values: Vec<(String, String)>,
    pub initials: BTreeMap<String, String>,
    pub field_revs: BTreeMap<String, u64>,
    /// Monotonic registration generation per flat field (never erased on unregister so an
    /// in-flight server error can never resurrect onto an unregistered or re-registered field).
    pub reg_gens: BTreeMap<String, u64>,
    pub touched: BTreeMap<String, bool>,
    pub input_source: InputSource,
    pub controlled_dirty: bool,
    pub field_errors: Vec<(String, String)>,
    /// Completed async errors pinned to `(field_name, value_rev)` so stale results never block
    /// edited values while current async errors DO block submission.
    pub async_errors: BTreeMap<String, (u64, String)>,
    /// Sync validators keyed by stable key (`field` OR `array#row:<id>.<sub>` OR positional).
    pub validators: BTreeMap<String, Vec<FieldValidatorFn>>,
    pub async_gen: BTreeMap<String, u64>,
    pub async_tasks: BTreeMap<String, Task>,
    pub arrays: BTreeMap<String, Vec<ArrayRowState>>,
    pub next_row_id: u64,
    pub form_error: Option<String>,
    pub submit_count: u32,
    pub reject_seq: u32,
    pub focus_error_target: Option<(String, u32)>,
}

impl ActionFormState {
    pub(super) fn parse_array_path(name: &str) -> Option<(&str, usize, &str)> {
        let lb = name.find('[')?;
        let rb = name[lb + 1..].find(']')? + lb + 1;
        let idx = name[lb + 1..rb].parse::<usize>().ok()?;
        let arr = &name[..lb];
        let rest = name[rb + 1..].strip_prefix('.').unwrap_or(&name[rb + 1..]);
        (!arr.is_empty() && !rest.is_empty()).then_some((arr, idx, rest))
    }

    pub(super) fn stable_key_for(&self, name: &str) -> String {
        Self::parse_array_path(name)
            .and_then(|(a, i, s)| {
                self.arrays
                    .get(a)?
                    .get(i)
                    .map(|r| format!("{a}#row:{}.{s}", r.id))
            })
            .unwrap_or_else(|| name.to_owned())
    }

    pub(super) fn resolve_array_target(&self, name: &str) -> Option<(String, u64, String)> {
        let (arr, idx, sub) = Self::parse_array_path(name)?;
        let row = self.arrays.get(arr)?.get(idx)?;
        Some((arr.to_owned(), row.id, sub.to_owned()))
    }

    pub(super) fn find_row_by_id_mut(
        &mut self,
        arr: &str,
        row_id: u64,
    ) -> Option<&mut ArrayRowState> {
        self.arrays
            .get_mut(arr)?
            .iter_mut()
            .find(|r| r.id == row_id)
    }

    pub(super) fn array_row<'a>(&'a self, name: &'a str) -> Option<(&'a ArrayRowState, &'a str)> {
        let (arr, idx, sub) = Self::parse_array_path(name)?;
        Some((self.arrays.get(arr)?.get(idx)?, sub))
    }

    pub(super) fn array_row_mut<'a>(
        &'a mut self,
        name: &'a str,
    ) -> Option<(&'a mut ArrayRowState, &'a str)> {
        let (arr, idx, sub) = Self::parse_array_path(name)?;
        Some((self.arrays.get_mut(arr)?.get_mut(idx)?, sub))
    }

    pub(super) fn bump_field_rev(&mut self, name: &str) -> u64 {
        let rev = self.field_revs.entry(name.to_owned()).or_insert(0);
        *rev = rev.wrapping_add(1).max(1);
        *rev
    }

    pub(super) fn bump_reg_gen(&mut self, name: &str) -> u64 {
        let reg = self.reg_gens.entry(name.to_owned()).or_insert(0);
        *reg = reg.wrapping_add(1).max(1);
        *reg
    }

    pub(super) fn record_rejection(&mut self) {
        self.reject_seq = self.reject_seq.wrapping_add(1).max(1);
        self.focus_error_target = self
            .first_error_field_inner()
            .map(|f| (f, self.reject_seq));
    }

    pub(super) fn first_error_field_inner(&self) -> Option<String> {
        if let Some((f, _)) = self.field_errors.first() {
            return Some(f.clone());
        }
        for (name, (rev, _)) in &self.async_errors {
            if self.field_revs.get(name).copied().unwrap_or(0) == *rev {
                return Some(name.clone());
            }
        }
        self.arrays.iter().find_map(|(arr, rows)| {
            rows.iter().enumerate().find_map(|(i, r)| {
                r.errors
                    .keys()
                    .next()
                    .or_else(|| r.async_errors.keys().next())
                    .map(|s| format!("{arr}[{i}].{s}"))
            })
        })
    }

    pub(super) fn snapshot_current(&self) -> SubmittedSnapshot {
        let mut pairs = self.values.clone();
        let mut array_rows = BTreeMap::new();
        let mut array_revs = BTreeMap::new();
        for (arr, rows) in &self.arrays {
            array_rows.insert(arr.clone(), rows.iter().map(|r| r.id).collect());
            for (i, row) in rows.iter().enumerate() {
                for (sub, (_, val)) in &row.fields {
                    let key = format!("{arr}[{i}].{sub}");
                    let rev = row.revisions.get(sub).copied().unwrap_or(0);
                    array_revs.insert((arr.clone(), row.id, sub.clone()), rev);
                    if let Some((_, cur)) = pairs.iter_mut().find(|(k, _)| *k == key) {
                        *cur = val.clone();
                    } else {
                        pairs.push((key, val.clone()));
                    }
                }
            }
        }
        SubmittedSnapshot {
            pairs,
            is_controlled: true,
            field_revs: self.field_revs.clone(),
            reg_gens: self.reg_gens.clone(),
            array_rows,
            array_revs,
        }
    }

    /// Captures an external/DOM submission snapshot without inheriting stale controller revisions
    /// or registration generations.
    pub(super) fn snapshot_from_pairs(&self, pairs: Vec<(String, String)>) -> SubmittedSnapshot {
        let mut array_rows = BTreeMap::new();
        let mut array_revs = BTreeMap::new();
        for (arr, rows) in &self.arrays {
            array_rows.insert(arr.clone(), rows.iter().map(|r| r.id).collect());
            for row in rows {
                for (sub, &rev) in &row.revisions {
                    array_revs.insert((arr.clone(), row.id, sub.clone()), rev);
                }
            }
        }
        SubmittedSnapshot {
            pairs,
            is_controlled: false,
            field_revs: BTreeMap::new(),
            reg_gens: BTreeMap::new(),
            array_rows,
            array_revs,
        }
    }

    /// Validates strictly against the immutable `snap`, keeping sync errors separated from
    /// revision-matched async errors so async errors are never copied into synchronous state.
    pub(super) fn validate_snapshot(&self, snap: &SubmittedSnapshot) -> ValidationOutcome {
        let mut sync_errors = Vec::new();
        let mut all_errors = Vec::new();
        let mut seen = BTreeSet::new();
        for (name, val) in &snap.pairs {
            seen.insert(name.as_str());
            let stable_key = Self::parse_array_path(name)
                .and_then(|(a, i, s)| {
                    snap.array_rows
                        .get(a)?
                        .get(i)
                        .map(|rid| format!("{a}#row:{rid}.{s}"))
                })
                .unwrap_or_else(|| name.clone());

            let sync_err = self
                .validators
                .get(&stable_key)
                .and_then(|l| l.iter().find_map(|v| v(val).err()))
                .or_else(|| {
                    (stable_key != *name)
                        .then(|| self.validators.get(name))
                        .flatten()
                        .and_then(|l| l.iter().find_map(|v| v(val).err()))
                });
            if let Some(msg) = sync_err {
                sync_errors.push((name.clone(), msg.clone()));
                all_errors.push((name.clone(), msg));
                continue;
            }
            if snap.is_controlled {
                if let Some((arr, idx, sub)) = Self::parse_array_path(name)
                    && let Some(&rid) = snap.array_rows.get(arr).and_then(|ids| ids.get(idx))
                    && let Some(row) = self
                        .arrays
                        .get(arr)
                        .and_then(|rs| rs.iter().find(|r| r.id == rid))
                    && let Some((err_rev, msg)) = row.async_errors.get(sub)
                    && snap
                        .array_revs
                        .get(&(arr.to_owned(), rid, sub.to_owned()))
                        .copied()
                        .unwrap_or(0)
                        == *err_rev
                {
                    all_errors.push((name.clone(), msg.clone()));
                } else if let Some((err_rev, msg)) = self.async_errors.get(name)
                    && snap.field_revs.get(name).copied().unwrap_or(0) == *err_rev
                {
                    all_errors.push((name.clone(), msg.clone()));
                }
            }
        }
        for (key, list) in &self.validators {
            if key.contains("#row:") || seen.contains(key.as_str()) {
                continue;
            }
            if let Some(msg) = list.iter().find_map(|v| v("").err()) {
                sync_errors.push((key.clone(), msg.clone()));
                all_errors.push((key.clone(), msg));
            }
        }
        ValidationOutcome {
            sync_errors,
            all_errors,
        }
    }

    /// Stores synchronous / `FormDecode` validation errors once by stable identity (routing
    /// array paths to their stable [`ArrayRowState::errors`] instead of duplicating them into
    /// positional `field_errors`).
    pub(super) fn apply_validation_errors(
        &mut self,
        errors: &[(String, String)],
        snap: &SubmittedSnapshot,
    ) {
        self.field_errors.clear();
        for rows in self.arrays.values_mut() {
            for r in rows {
                r.errors.clear();
            }
        }
        for (field, msg) in errors {
            if let Some((arr, idx, sub)) = Self::parse_array_path(field)
                && let Some(rid) = snap.array_rows.get(arr).and_then(|ids| ids.get(idx)).copied()
                && let Some(row) = self.find_row_by_id_mut(arr, rid)
            {
                row.errors.insert(sub.to_owned(), msg.clone());
                continue;
            }
            self.field_errors.push((field.clone(), msg.clone()));
        }
    }

    pub(super) fn apply_server_field_errors(
        &mut self,
        errors: &[(String, String)],
        snap: &SubmittedSnapshot,
    ) {
        self.field_errors.clear();
        for rows in self.arrays.values_mut() {
            for r in rows {
                r.errors.clear();
            }
        }
        let mut unknown = Vec::new();
        for (field, msg) in errors {
            if field.is_empty() {
                unknown.push(msg.clone());
                continue;
            }
            if let Some((arr, idx, sub)) = Self::parse_array_path(field)
                && let Some(rid) = snap.array_rows.get(arr).and_then(|ids| ids.get(idx)).copied()
            {
                let submitted_rev = snap
                    .array_revs
                    .get(&(arr.to_owned(), rid, sub.to_owned()))
                    .copied()
                    .unwrap_or(0);
                if let Some(row) = self.find_row_by_id_mut(arr, rid) {
                    let cur_rev = row.revisions.get(sub).copied().unwrap_or(0);
                    if cur_rev == submitted_rev {
                        row.errors.insert(sub.to_owned(), msg.clone());
                    }
                }
                continue;
            }
            let in_values = self.values.iter().any(|(k, _)| k == field);
            let in_snap = snap.pairs.iter().any(|(k, _)| k == field);
            if snap.is_controlled {
                let submitted_rev = snap.field_revs.get(field).copied().unwrap_or(0);
                let cur_rev = self.field_revs.get(field).copied().unwrap_or(0);
                let submitted_reg = snap.reg_gens.get(field).copied().unwrap_or(0);
                let cur_reg = self.reg_gens.get(field).copied().unwrap_or(0);
                if in_values {
                    if cur_rev == submitted_rev && cur_reg == submitted_reg {
                        self.field_errors.push((field.clone(), msg.clone()));
                    }
                } else if !in_snap {
                    unknown.push(format!("{field}: {msg}"));
                }
            } else if in_snap {
                if !self.controlled_dirty || !in_values {
                    self.field_errors.push((field.clone(), msg.clone()));
                }
            } else {
                unknown.push(format!("{field}: {msg}"));
            }
        }
        self.form_error = (!unknown.is_empty()).then(|| unknown.join("; "));
    }

    pub(super) fn commit_pristine_baseline(
        &mut self,
        snap: &SubmittedSnapshot,
        clear_values: bool,
    ) {
        if !snap.is_controlled {
            return;
        }
        for (name, sval) in &snap.pairs {
            if let Some((arr, idx, sub)) = Self::parse_array_path(name)
                && let Some(rid) = snap.array_rows.get(arr).and_then(|ids| ids.get(idx)).copied()
                && let Some(row) = self.find_row_by_id_mut(arr, rid)
            {
                let submitted_rev = snap
                    .array_revs
                    .get(&(arr.to_owned(), rid, sub.to_owned()))
                    .copied()
                    .unwrap_or(0);
                let cur_rev = row.revisions.get(sub).copied().unwrap_or(0);
                if cur_rev == submitted_rev
                    && let Some((init, cur)) = row.fields.get_mut(sub)
                {
                    *init = sval.clone();
                    if clear_values {
                        cur.clear();
                        init.clear();
                    }
                    row.touched.remove(sub);
                    row.errors.remove(sub);
                    row.async_errors.remove(sub);
                }
                continue;
            }
            let submitted_rev = snap.field_revs.get(name).copied().unwrap_or(0);
            let cur_rev = self.field_revs.get(name).copied().unwrap_or(0);
            let submitted_reg = snap.reg_gens.get(name).copied().unwrap_or(0);
            let cur_reg = self.reg_gens.get(name).copied().unwrap_or(0);
            if cur_rev == submitted_rev
                && cur_reg == submitted_reg
                && let Some((_, cur)) = self.values.iter_mut().find(|(k, _)| k == name)
            {
                if clear_values {
                    cur.clear();
                    self.initials.insert(name.clone(), String::new());
                } else {
                    self.initials.insert(name.clone(), sval.clone());
                }
                self.touched.remove(name);
                self.async_errors.remove(name);
            }
        }
        if clear_values && self.values.iter().all(|(_, v)| v.is_empty()) {
            self.controlled_dirty = false;
        }
    }

    pub(super) fn cancel_row_async_tasks(&mut self, array: &str, row_id: u64) -> Vec<Task> {
        let prefix = format!("{array}#row:{row_id}.");
        let keys: Vec<String> = self
            .async_tasks
            .keys()
            .filter(|k| k.starts_with(&prefix))
            .cloned()
            .collect();
        keys.into_iter()
            .filter_map(|k| {
                if let Some(g) = self.async_gen.get_mut(&k) {
                    *g = g.wrapping_add(1).max(1);
                }
                self.async_tasks.remove(&k)
            })
            .collect()
    }
}
