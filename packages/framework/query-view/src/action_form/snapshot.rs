//! Capture immutable wire data once. Only an unchanged registration can accept its reply.

use std::collections::{BTreeMap, BTreeSet};

use nativeview_reactive::Task;
use nativeview_rpc::{DEFAULT_MAX_FORM_FIELDS, FormPairs};

use super::state::{ActionFormState, Field, FieldValidatorFn};

#[derive(Clone, Copy, PartialEq, Eq)]
struct Stamp {
    id: u64,
    revision: u64,
}

impl From<&Field> for Stamp {
    fn from(f: &Field) -> Self {
        Self {
            id: f.id,
            revision: f.revision,
        }
    }
}

pub(super) struct SubmittedSnapshot {
    pub pairs: FormPairs,
    serial: u64,
    controlled: bool,
    stamps: BTreeMap<String, Stamp>,
}

#[derive(Default)]
pub(super) struct ValidationOutcome {
    pub sync_errors: Vec<(String, String)>,
    pub all_errors: Vec<(String, String)>,
}

struct Check<'a> {
    name: &'a str,
    value: &'a str,
    validators: Vec<FieldValidatorFn>,
    async_error: Option<String>,
}

pub(super) struct Validation<'a>(Vec<Check<'a>>);

impl Validation<'_> {
    /// User validators run without borrowing the signal, so a callback can inspect or reset it.
    pub fn run(self) -> ValidationOutcome {
        let mut outcome = ValidationOutcome::default();
        for check in self.0 {
            let error = check.validators.iter().find_map(|v| v(check.value).err());
            if let Some(message) = &error {
                outcome
                    .sync_errors
                    .push((check.name.to_owned(), message.clone()));
            }
            if let Some(message) = error.or(check.async_error) {
                outcome.all_errors.push((check.name.to_owned(), message));
            }
        }
        outcome
    }
}

impl ActionFormState {
    pub fn is_current(&self, snap: &SubmittedSnapshot) -> bool {
        self.serial == snap.serial
    }

    pub fn snapshot_current(&self) -> SubmittedSnapshot {
        let mut pairs = Vec::new();
        let mut stamps = BTreeMap::new();
        for (name, f) in self.named() {
            if f.value.is_some() {
                pairs.push((name.to_string(), f.current().to_owned()));
                if pairs.len() > DEFAULT_MAX_FORM_FIELDS {
                    break;
                }
            }
            stamps.insert(name.into_owned(), f.into());
        }
        SubmittedSnapshot {
            serial: self.serial,
            pairs: FormPairs::from_pairs(pairs),
            controlled: true,
            stamps,
        }
    }

    pub fn snapshot_from_pairs(&self, pairs: FormPairs) -> SubmittedSnapshot {
        SubmittedSnapshot {
            serial: self.serial,
            pairs,
            controlled: false,
            stamps: self
                .named()
                .map(|(name, f)| (name.into_owned(), f.into()))
                .collect(),
        }
    }

    pub fn validation<'a>(&self, snap: &'a SubmittedSnapshot) -> Validation<'a> {
        let mut seen = BTreeSet::new();
        let mut checks = Vec::new();
        for (name, val) in snap.pairs.as_slice() {
            let Some(f) = self.field(name) else { continue };
            seen.insert(f.id);
            let async_error = (snap.controlled || f.current() == val)
                .then(|| f.async_error.clone())
                .flatten();
            if !f.validators.is_empty() || async_error.is_some() {
                checks.push(Check {
                    name,
                    value: val,
                    validators: f.validators.clone(),
                    async_error,
                });
            }
        }
        for (name, stamp) in &snap.stamps {
            if !seen.contains(&stamp.id)
                && let Some(f) = self.by_id(stamp.id)
                && !f.validators.is_empty()
            {
                checks.push(Check {
                    name,
                    value: "",
                    validators: f.validators.clone(),
                    async_error: None,
                });
            }
        }
        Validation(checks)
    }

    pub fn apply_validation_errors(&mut self, errors: &[(String, String)]) {
        self.clear_errors();
        for (name, message) in errors {
            if !name.is_empty()
                && let Some(f) = self.ensure(name)
            {
                f.error.get_or_insert_with(|| message.clone());
            } else {
                self.form_error = Some(message.clone());
            }
        }
    }

    /// Server errors are returned under their current display paths. Never replay a stale
    /// positional path into a caller's controller via the rejection callback.
    pub fn apply_server_field_errors(
        &mut self,
        errors: Vec<(String, String)>,
        snap: &SubmittedSnapshot,
    ) -> Vec<(String, String)> {
        let mut applied = Vec::new();
        let mut unknown = Vec::new();
        for (name, msg) in errors {
            if name.is_empty() || snap.pairs.get(&name).is_none() {
                unknown.push(if name.is_empty() {
                    msg.clone()
                } else {
                    format!("{name}: {msg}")
                });
                applied.push((name, msg));
                continue;
            }
            let target = match snap.stamps.get(&name) {
                Some(stamp) => {
                    let Some(f) = self.by_id(stamp.id) else {
                        continue;
                    };
                    if Stamp::from(f) != *stamp {
                        continue;
                    }
                    self.name(stamp.id)
                }
                None if self.field(&name).is_none() && !snap.controlled => Some(name),
                _ => None,
            };
            if let Some(path) = target
                && let Some(f) = self.ensure(&path)
            {
                f.error.get_or_insert_with(|| msg.clone());
                applied.push((path, msg));
            }
        }
        if !unknown.is_empty() {
            self.form_error = Some(unknown.join("; "));
        }
        applied
    }

    pub fn commit_pristine_baseline(&mut self, snap: &SubmittedSnapshot, clear: bool) -> Vec<Task> {
        let mut cancelled = Vec::new();
        if snap.controlled {
            for (name, _) in snap.pairs.as_slice() {
                if let Some(stamp) = snap.stamps.get(name)
                    && let Some(f) = self.by_id_mut(stamp.id)
                    && f.revision == stamp.revision
                    && let Some((initial, current)) = &mut f.value
                {
                    if clear {
                        current.clear();
                        f.revision = f.revision.wrapping_add(1);
                        cancelled.extend(f.validation.take().and_then(|(_, task)| task));
                        f.async_error = None;
                        f.error = None;
                    }
                    initial.clone_from(current);
                    f.touched = false;
                }
            }
        }
        cancelled
    }
}
