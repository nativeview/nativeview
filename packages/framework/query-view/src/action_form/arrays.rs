//! Array operations move complete rows. Validation and focus belong to the fields in each row.

use nativeview_rpc::{Action, CborCodec, DomainStatus, FormDecode, Procedure, RpcCodec};

use super::UseActionForm;
use super::state::InputSource;

impl<P> UseActionForm<P>
where
    P: Procedure<Effect = Action> + 'static,
    P::Args: FormDecode,
    P::Output: Clone,
    P::Error: DomainStatus + core::fmt::Debug,
    CborCodec: RpcCodec<P::Args> + RpcCodec<P::Output> + RpcCodec<P::Error>,
{
    /// Appends a row and returns its stable id.
    pub fn push_array_item(
        &self,
        array: &str,
        initial_fields: impl IntoIterator<Item = (String, String)>,
    ) -> u64 {
        self.insert_array_item(array, usize::MAX, initial_fields)
    }

    /// Inserts at the given position, appending if the index is past the end.
    pub fn insert_array_item(
        &self,
        array: &str,
        index: usize,
        initial_fields: impl IntoIterator<Item = (String, String)>,
    ) -> u64 {
        let fields = initial_fields.into_iter().collect();
        let Ok((id, cancelled)) = self.state.try_write(|st| st.insert(array, index, fields)) else {
            return 0;
        };
        for task in cancelled {
            task.cancel();
        }
        id
    }

    /// Removes the entire row including registrations, validators, errors and pending checks.
    pub fn remove_array_item(&self, array: &str, index: usize) -> Option<u64> {
        let row = self
            .state
            .try_write(|st| {
                let rows = &mut st.array_mut(array)?.rows;
                if index >= rows.len() {
                    return None;
                }
                let row = rows.remove(index);
                st.token();
                for f in &row.fields {
                    st.clear_focus(f.id);
                }
                st.input_source = InputSource::Controlled;
                Some(row)
            })
            .ok()??;
        for mut f in row.fields {
            if let Some(task) = f.cancel() {
                task.cancel();
            }
        }
        Some(row.id)
    }

    /// Reorders a row without changing its id or invalidating in-flight work.
    pub fn move_array_item(&self, array: &str, from: usize, to: usize) -> bool {
        self.state
            .try_write(|st| {
                let Some(a) = st.array_mut(array) else {
                    return false;
                };
                if from >= a.rows.len() || to >= a.rows.len() {
                    return false;
                }
                if from != to {
                    let row = a.rows.remove(from);
                    a.rows.insert(to, row);
                    st.token();
                    st.input_source = InputSource::Controlled;
                }
                true
            })
            .unwrap_or(false)
    }

    /// Returns the ordered stable ids of an array.
    pub fn array_row_ids(&self, array: &str) -> Vec<u64> {
        self.state
            .try_with(|st| {
                st.array(array)
                    .into_iter()
                    .flat_map(|a| &a.rows)
                    .map(|row| row.id)
                    .collect()
            })
            .unwrap_or_default()
    }
}
