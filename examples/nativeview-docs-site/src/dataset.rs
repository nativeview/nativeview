//! A dataset the browser fetches and every other target embeds at build time.

use std::sync::{Arc, OnceLock, RwLock};

use nativeview_reactive::SharedSignal;

/// Holds one dataset and the signal that announces a newly fetched version of it.
pub(crate) struct DatasetStore<T: 'static> {
    /// The dataset built into the binary; `None` where the browser fetches it.
    embedded: fn() -> Option<T>,
    data: OnceLock<RwLock<Option<Arc<T>>>>,
    rev: OnceLock<SharedSignal<u64>>,
}

impl<T: Default> DatasetStore<T> {
    pub(crate) const fn new(embedded: fn() -> Option<T>) -> Self {
        Self { embedded, data: OnceLock::new(), rev: OnceLock::new() }
    }

    fn lock(&self) -> &RwLock<Option<Arc<T>>> {
        self.data.get_or_init(|| RwLock::new((self.embedded)().map(Arc::new)))
    }

    /// Bumped by every [`DatasetStore::install`].
    pub(crate) fn rev(&self) -> SharedSignal<u64> {
        self.rev.get_or_init(|| SharedSignal::new(0)).clone()
    }

    pub(crate) fn is_loaded(&self) -> bool {
        self.lock().read().unwrap_or_else(|e| e.into_inner()).is_some()
    }

    /// The dataset, or an empty one while it is being fetched.
    pub(crate) fn get(&self) -> Arc<T> {
        self.lock().read().unwrap_or_else(|e| e.into_inner()).clone().unwrap_or_default()
    }

    pub(crate) fn install(&self, dataset: T) {
        *self.lock().write().unwrap_or_else(|e| e.into_inner()) = Some(Arc::new(dataset));
        self.rev().with_mut(|v| *v = v.wrapping_add(1));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn embedded_or_empty_until_installed() {
        static EMBEDDED: DatasetStore<Vec<u8>> = DatasetStore::new(|| Some(vec![1]));
        static FETCHED: DatasetStore<Vec<u8>> = DatasetStore::new(|| None);
        assert!(EMBEDDED.is_loaded() && !FETCHED.is_loaded());
        assert_eq!((EMBEDDED.get().as_slice(), FETCHED.get().as_slice()), (&[1][..], &[][..]));
        FETCHED.install(vec![2, 3]);
        assert!(FETCHED.is_loaded());
        assert_eq!(FETCHED.get().as_slice(), [2, 3]);
        assert_eq!((FETCHED.rev().get(), EMBEDDED.rev().get()), (1, 0));
    }
}
