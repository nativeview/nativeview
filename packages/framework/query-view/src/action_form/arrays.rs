//! Dynamic field-array row operations (with stable `ArrayRowId` preservation across insert,
//! remove, and move) and debounced async field validation for [`super::UseActionForm`].

use core::future::Future;
use std::rc::Rc;

use nativeview_reactive::spawn;
use nativeview_rpc::{Action, CborCodec, DomainStatus, FormDecode, Procedure, RpcCodec};

use super::state::{ArrayRowState, InputSource};
use super::UseActionForm;

impl<P> UseActionForm<P>
where
    P: Procedure<Effect = Action> + 'static,
    P::Args: FormDecode,
    P::Output: Clone,
    P::Error: DomainStatus + core::fmt::Debug,
    CborCodec: RpcCodec<P::Args> + RpcCodec<P::Output> + RpcCodec<P::Error>,
{
    /// Appends a new row to dynamic field array `array`, returning its stable row ID.
    pub fn push_array_item(
        &self,
        array: &str,
        initial_fields: impl IntoIterator<Item = (String, String)>,
    ) -> u64 {
        let idx = self
            .state
            .with(|st| st.arrays.get(array).map_or(0, Vec::len));
        self.insert_array_item(array, idx, initial_fields)
    }

    /// Inserts a row at `index` in `array`, preserving unaffected rows' state and stable IDs.
    pub fn insert_array_item(
        &self,
        array: &str,
        index: usize,
        initial_fields: impl IntoIterator<Item = (String, String)>,
    ) -> u64 {
        let init: Vec<(String, String)> = initial_fields.into_iter().collect();
        self.state
            .try_write(|st| {
                st.next_row_id = st.next_row_id.wrapping_add(1).max(1);
                let id = st.next_row_id;
                let fields = init.into_iter().map(|(k, v)| (k, (v.clone(), v))).collect();
                let rows = st.arrays.entry(array.to_owned()).or_default();
                let pos = index.min(rows.len());
                rows.insert(
                    pos,
                    ArrayRowState {
                        id,
                        fields,
                        ..ArrayRowState::default()
                    },
                );
                st.input_source = InputSource::Controlled;
                st.controlled_dirty = true;
                id
            })
            .unwrap_or(0)
    }

    /// Removes row `index` from `array`, cancelling its in-flight async checks and clearing its
    /// stable-ID validators.
    pub fn remove_array_item(&self, array: &str, index: usize) -> Option<u64> {
        let mut cancelled = Vec::new();
        let removed = self
            .state
            .try_write(|st| {
                let rows = st.arrays.get_mut(array)?;
                if index >= rows.len() {
                    return None;
                }
                let row = rows.remove(index);
                cancelled = st.cancel_row_async_tasks(array, row.id);
                let prefix = format!("{array}#row:{}.", row.id);
                st.validators.retain(|k, _| !k.starts_with(&prefix));
                st.input_source = InputSource::Controlled;
                st.controlled_dirty = true;
                Some(row.id)
            })
            .ok()
            .flatten();
        for task in cancelled {
            task.cancel();
        }
        removed
    }

    /// Moves a row from `from` to `to` in `array`, preserving every row's state, validators,
    /// async checks, and stable ID.
    pub fn move_array_item(&self, array: &str, from: usize, to: usize) -> bool {
        self.state
            .try_write(|st| {
                let Some(rows) = st.arrays.get_mut(array) else {
                    return false;
                };
                if from >= rows.len() || to >= rows.len() {
                    return false;
                }
                if from != to {
                    let row = rows.remove(from);
                    rows.insert(to, row);
                    st.input_source = InputSource::Controlled;
                    st.controlled_dirty = true;
                }
                true
            })
            .unwrap_or(false)
    }

    /// Returns the ordered stable row IDs of dynamic field array `array`.
    pub fn array_row_ids(&self, array: &str) -> Vec<u64> {
        self.state.with(|st| {
            st.arrays
                .get(array)
                .map(|r| r.iter().map(|row| row.id).collect())
                .unwrap_or_default()
        })
    }

    /// Schedules a debounced async validator keyed by stable row identity so moving an array row
    /// mid-validation attaches the result to THAT exact row (never a shifted index!).
    pub fn validate_field_async_debounced<Fut, F>(
        &self,
        name: impl Into<String>,
        debounce_ms: u32,
        validate: F,
    ) where
        Fut: Future<Output = Result<(), String>> + 'static,
        F: FnOnce(String) -> Fut + 'static,
    {
        let name = name.into();
        let value = self.field_value(&name);
        let mut prev_task = None;
        let prep = self.state.try_write(|st| {
            let stable_key = st.stable_key_for(&name);
            let array_target = st.resolve_array_target(&name);
            let value_rev = match &array_target {
                Some((arr, rid, sub)) => st
                    .arrays
                    .get(arr)
                    .and_then(|rs| rs.iter().find(|r| r.id == *rid))
                    .and_then(|r| r.revisions.get(sub).copied())
                    .unwrap_or(0),
                None => st.field_revs.get(&name).copied().unwrap_or(0),
            };
            let entry = st.async_gen.entry(stable_key.clone()).or_insert(0);
            *entry = entry.wrapping_add(1).max(1);
            prev_task = st.async_tasks.remove(&stable_key);
            (stable_key, array_target, value_rev, *entry)
        });
        if let Some(t) = prev_task {
            t.cancel();
        }
        let Ok((stable_key, array_target, value_rev, generation)) = prep else {
            return;
        };

        let (state, field_name, async_key, mounted) = (
            self.state,
            name,
            stable_key.clone(),
            self.mounted.with(Rc::clone),
        );
        if let Some(task) = spawn(async move {
            if debounce_ms > 0 {
                nativeview_timer::sleep_ms(debounce_ms).await;
            }
            let still_current = mounted.get()
                && state
                    .try_with(|st| st.async_gen.get(&async_key).copied() == Some(generation))
                    .unwrap_or(false);
            if !still_current {
                return;
            }
            let outcome = validate(value).await;
            let _ = state.try_write(|st| {
                if st.async_gen.get(&async_key).copied() != Some(generation) {
                    return;
                }
                st.async_tasks.remove(&async_key);
                if let Some((arr, rid, sub)) = array_target {
                    if let Some(row) = st.find_row_by_id_mut(&arr, rid) {
                        match outcome {
                            Ok(()) => {
                                row.async_errors.remove(&sub);
                            }
                            Err(msg) => {
                                row.async_errors.insert(sub, (value_rev, msg));
                            }
                        }
                    }
                    return;
                }
                match outcome {
                    Ok(()) => {
                        st.async_errors.remove(&field_name);
                    }
                    Err(msg) => {
                        st.async_errors.insert(field_name, (value_rev, msg));
                    }
                }
            });
        }) {
            let mut drop_task = None;
            let _ = self.state.try_write(|st| {
                if st.async_gen.get(&stable_key).copied() == Some(generation) {
                    st.async_tasks.insert(stable_key, task);
                } else {
                    drop_task = Some(task);
                }
            });
            if let Some(t) = drop_task {
                t.cancel();
            }
        }
    }
}
