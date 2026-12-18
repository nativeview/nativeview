//! What the host renders with: [`RealizedTables`], set with [`super::HostToolkit`] from the host's
//! `NV_EVENT_WINDOW_HOST_ENVIRONMENT` push (see [`super::dispatch_window_records`]).

use std::sync::Arc;

use super::TraitKey;

/// The node tables the host realizes (keys `NV_TABLE_*_KEY`), or unknown before the host
/// reported them.
///
/// A control with an OS-native leaf asks [`Self::realizes`] for its leaf table before choosing
/// it: a host without that leaf, or one that reported nothing, gets the control's own drawing
/// instead of an unrendered node.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct RealizedTables(Option<Arc<[u64]>>);

impl RealizedTables {
    /// No host has reported its tables (headless tests, offscreen renders).
    pub const UNKNOWN: Self = Self(None);

    /// The set of `keys` (order and duplicates do not matter).
    pub fn from_keys(keys: impl IntoIterator<Item = u64>) -> Self {
        let mut keys: Vec<u64> = keys.into_iter().collect();
        keys.sort_unstable();
        keys.dedup();
        Self(Some(keys.into()))
    }

    /// Whether the host realizes the table `key`: `None` while it has not reported its tables.
    #[inline]
    pub fn realizes(&self, key: u64) -> Option<bool> {
        self.0.as_ref().map(|keys| keys.binary_search(&key).is_ok())
    }

    /// The reported keys, ascending (`None` while unknown).
    #[inline]
    pub fn keys(&self) -> Option<&[u64]> {
        self.0.as_deref()
    }
}

impl TraitKey for RealizedTables {
    type Value = RealizedTables;

    #[inline]
    fn default_value() -> Self::Value {
        Self::UNKNOWN
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::traits::HostToolkit;

    #[test]
    fn realized_tables_answer_only_after_a_report() {
        assert_eq!(RealizedTables::UNKNOWN.realizes(7), None);
        let set = RealizedTables::from_keys([9, 7, 9, 3]);
        assert_eq!(set.keys(), Some(&[3, 7, 9][..]));
        assert_eq!(set.realizes(7), Some(true));
        assert_eq!(set.realizes(8), Some(false));
        assert_eq!(RealizedTables::from_keys([]).realizes(7), Some(false));
        assert_eq!(set, RealizedTables::from_keys([3, 7, 9]));
    }

    #[test]
    fn toolkit_values_are_the_abi_constants() {
        for (i, tk) in HostToolkit::ALL.into_iter().enumerate() {
            assert_eq!(tk as u8 as usize, i);
            assert_eq!(HostToolkit::try_from_u8(i as u8), Some(tk));
        }
        assert_eq!(HostToolkit::try_from_u8(HostToolkit::ALL.len() as u8), None);
        assert_eq!(HostToolkit::try_from_u8(u8::MAX), None);
    }
}
