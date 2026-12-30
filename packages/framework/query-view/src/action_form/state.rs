//! Scalar fields and array cells have exactly the same state. Paths are projections of the
//! current order. An id identifies one registration, even when its old path is reused.

use std::borrow::Cow;
use std::rc::Rc;

use nativeview_reactive::Task;

pub(super) type FieldValidatorFn = Rc<dyn Fn(&str) -> Result<(), String>>;

#[derive(Default)]
pub(super) struct Field {
    pub id: u64,
    pub name: String,
    pub value: Option<(String, String)>,
    pub revision: u64,
    pub touched: bool,
    pub error: Option<String>,
    pub async_error: Option<String>,
    pub validators: Vec<FieldValidatorFn>,
    pub validation: Option<(u64, Option<Task>)>,
    pub owner: Option<u64>,
    pub hidden: bool,
    pub control: Option<(u64, nativeview_store::NodeId)>,
    pub detached: bool,
}

impl Field {
    pub fn current(&self) -> &str {
        self.value.as_ref().map_or("", |(_, current)| current)
    }

    pub fn message(&self) -> Option<&str> {
        self.error.as_deref().or(self.async_error.as_deref())
    }

    pub fn cancel(&mut self) -> Option<Task> {
        self.validation.take()?.1
    }

    pub fn edit(&mut self, value: String) -> Option<Task> {
        self.value.get_or_insert_with(Default::default).1 = value;
        self.revision = self.revision.wrapping_add(1);
        self.error = None;
        self.async_error = None;
        self.cancel()
    }

    pub fn focusable(&self) -> bool {
        !self.hidden && !self.detached && (self.value.is_some() || self.control.is_some())
    }
}

pub(super) struct Row {
    pub id: u64,
    pub fields: Vec<Field>,
}

#[derive(Default)]
pub(super) struct Array {
    pub name: String,
    pub rows: Vec<Row>,
}

#[derive(Default, PartialEq, Eq)]
pub(super) enum InputSource {
    #[default]
    Unset,
    Controlled,
    Dom,
}

#[derive(Default)]
pub(super) struct ActionFormState {
    pub fields: Vec<Field>,
    pub arrays: Vec<Array>,
    pub serial: u64,
    pub input_source: InputSource,
    pub form_error: Option<String>,
    pub submit_count: u32,
    pub reject_seq: u32,
    pub focus_error_target: Option<(u64, u32)>,
    pub submitting: std::cell::Cell<bool>,
    pub label_focus: Option<(u64, u64)>,
}

fn parse_array_path(name: &str) -> Option<(&str, usize, &str)> {
    let (array, cell) = name.split_once('[')?;
    let (digits, suffix) = cell.split_once(']')?;
    if array.is_empty()
        || !digits.bytes().all(|b| b.is_ascii_digit())
        || (digits.len() > 1 && digits.starts_with('0'))
    {
        return None;
    }
    let sub = if suffix.is_empty() {
        ""
    } else {
        suffix.strip_prefix('.')?
    };
    if !suffix.is_empty() && (sub.is_empty() || sub.starts_with('.')) {
        return None;
    }
    Some((array, digits.parse().ok()?, sub))
}

pub(super) fn path(array: &str, index: usize, sub: &str) -> String {
    if sub.is_empty() {
        format!("{array}[{index}]")
    } else {
        format!("{array}[{index}].{sub}")
    }
}

impl ActionFormState {
    pub fn token(&mut self) -> u64 {
        self.serial = self.serial.wrapping_add(1).max(1);
        self.serial
    }

    pub fn array(&self, name: &str) -> Option<&Array> {
        self.arrays.iter().find(|a| a.name == name)
    }

    pub fn array_mut(&mut self, name: &str) -> Option<&mut Array> {
        self.arrays.iter_mut().find(|a| a.name == name)
    }

    pub fn iter(&self) -> impl Iterator<Item = &Field> {
        self.fields.iter().chain(
            self.arrays
                .iter()
                .flat_map(|a| &a.rows)
                .flat_map(|row| &row.fields),
        )
    }

    pub fn iter_mut(&mut self) -> impl Iterator<Item = &mut Field> {
        self.fields.iter_mut().chain(
            self.arrays
                .iter_mut()
                .flat_map(|a| &mut a.rows)
                .flat_map(|row| &mut row.fields),
        )
    }

    pub fn named(&self) -> impl Iterator<Item = (Cow<'_, str>, &Field)> {
        self.fields
            .iter()
            .map(|f| (Cow::Borrowed(f.name.as_str()), f))
            .chain(self.arrays.iter().flat_map(|a| {
                a.rows.iter().enumerate().flat_map(move |(i, row)| {
                    row.fields
                        .iter()
                        .map(move |f| (Cow::Owned(path(&a.name, i, &f.name)), f))
                })
            }))
    }

    pub fn by_id(&self, id: u64) -> Option<&Field> {
        self.iter().find(|f| f.id == id)
    }

    pub fn by_id_mut(&mut self, id: u64) -> Option<&mut Field> {
        self.iter_mut().find(|f| f.id == id)
    }

    pub fn name(&self, id: u64) -> Option<String> {
        self.named()
            .find(|(_, f)| f.id == id)
            .map(|(name, _)| name.into_owned())
    }

    pub fn field(&self, name: &str) -> Option<&Field> {
        let (fields, key) = if let Some((arr, idx, sub)) = parse_array_path(name)
            && let Some(array) = self.array(arr)
        {
            (&array.rows.get(idx)?.fields, sub)
        } else {
            (&self.fields, name)
        };
        fields.iter().find(|f| f.name == key)
    }

    /// Once an array owns a path, stale indices can never fall back to scalar storage.
    pub fn ensure(&mut self, name: &str) -> Option<&mut Field> {
        let array_loc = parse_array_path(name).and_then(|(arr, idx, sub)| {
            let a_idx = self.arrays.iter().position(|a| a.name == arr)?;
            Some((a_idx, idx, sub))
        });
        if let Some((a_idx, idx, sub)) = array_loc {
            let row = self.arrays[a_idx].rows.get(idx)?;
            if let Some(pos) = row.fields.iter().position(|f| f.name == sub) {
                return self.arrays[a_idx].rows[idx].fields.get_mut(pos);
            }
            let id = self.token();
            let fields = &mut self.arrays[a_idx].rows[idx].fields;
            fields.push(Field {
                id,
                name: sub.to_owned(),
                ..Field::default()
            });
            fields.last_mut()
        } else {
            if let Some(pos) = self.fields.iter().position(|f| f.name == name) {
                return self.fields.get_mut(pos);
            }
            let id = self.token();
            self.fields.push(Field {
                id,
                name: name.to_owned(),
                ..Field::default()
            });
            self.fields.last_mut()
        }
    }

    pub fn remove(&mut self, id: u64) -> Option<Field> {
        self.token();
        self.clear_focus(id);
        let fields = std::iter::once(&mut self.fields).chain(
            self.arrays
                .iter_mut()
                .flat_map(|a| &mut a.rows)
                .map(|r| &mut r.fields),
        );
        for group in fields {
            if let Some(pos) = group.iter().position(|f| f.id == id) {
                let field = group.remove(pos);
                return Some(field);
            }
        }
        None
    }

    pub fn insert(
        &mut self,
        name: &str,
        index: usize,
        values: Vec<(String, String)>,
    ) -> (u64, Vec<Task>) {
        let id = self.token();
        let mut row = Row {
            id,
            fields: Vec::new(),
        };
        let mut cancelled = Vec::new();
        if self.array(name).is_none() {
            // Adopt paths registered before the first row. Stale indices must not keep
            // validators or controlled values that can shadow future rows.
            let mut retained = Vec::with_capacity(self.fields.len());
            for mut f in core::mem::take(&mut self.fields) {
                if let Some((arr, idx, sub)) = parse_array_path(&f.name)
                    && arr == name
                {
                    if idx == 0 {
                        f.name = sub.to_owned();
                        row.fields.push(f);
                    } else {
                        cancelled.extend(f.cancel());
                        self.clear_focus(f.id);
                    }
                } else {
                    retained.push(f);
                }
            }
            self.fields = retained;
            self.arrays.push(Array {
                name: name.into(),
                ..Array::default()
            });
        }
        for (sub, value) in values {
            if let Some(f) = row.fields.iter_mut().find(|f| f.name == sub) {
                if f.value.is_none() {
                    f.value = Some((value.clone(), value));
                    f.revision = f.revision.wrapping_add(1);
                    cancelled.extend(f.cancel());
                    f.async_error = None;
                }
            } else {
                row.fields.push(Field {
                    id: self.token(),
                    name: sub,
                    value: Some((value.clone(), value)),
                    ..Field::default()
                });
            }
        }
        if let Some(a) = self.array_mut(name) {
            a.rows.insert(index.min(a.rows.len()), row);
        }
        self.input_source = InputSource::Controlled;
        (id, cancelled)
    }

    pub fn clear_focus(&mut self, id: u64) {
        if self
            .focus_error_target
            .is_some_and(|(target, _)| target == id)
        {
            self.focus_error_target = None;
        }
        if self.label_focus.is_some_and(|(target, _)| target == id) {
            self.label_focus = None;
        }
    }

    pub fn first_error(&self) -> Option<u64> {
        self.iter()
            .filter(|f| f.focusable() && f.message().is_some())
            .min_by_key(|f| f.control.map_or(u64::MAX, |c| c.0))
            .map(|f| f.id)
    }

    pub fn record_rejection(&mut self) {
        self.reject_seq = self.reject_seq.wrapping_add(1).max(1);
        self.label_focus = None;
        self.focus_error_target = self.first_error().map(|id| (id, self.reject_seq));
    }

    pub fn clear_errors(&mut self) {
        for f in self.iter_mut() {
            f.error = None;
        }
        self.form_error = None;
        self.focus_error_target = None;
        self.label_focus = None;
    }
}
