//! [`DirectClientRef`]: a module client borrowed from one window's [`super::DirectHostHandle`].

use std::cell::Cell;
use std::fmt;
use std::ops::Deref;

/// A module client connected through [`super::DirectHostHandle::client`].
///
/// Dereferences to the client (`camera.check_permission(false)`). It borrows the handle it came
/// from and is not `Send`, so it cannot be stored past the action that connected it or moved to
/// another thread: a window's host binding is only guaranteed while control stays in the UI
/// callback. Start async work with the client's callback methods; their completions do not need
/// the client.
pub struct DirectClientRef<'a, C> {
    client: C,
    /// Live-client counter of the env binding `client` talks to; `None` for app-wide clients,
    /// which hold their own registry lease.
    env_clients: Option<&'a Cell<u32>>,
}

impl<'a, C> DirectClientRef<'a, C> {
    pub(super) fn env_bound(client: C, env_clients: &'a Cell<u32>) -> Self {
        env_clients.set(
            env_clients
                .get()
                .checked_add(1)
                .expect("nativeview-app: module client count overflow"),
        );
        Self {
            client,
            env_clients: Some(env_clients),
        }
    }

    pub(super) fn app_wide(client: C) -> Self {
        Self {
            client,
            env_clients: None,
        }
    }
}

impl<C> Deref for DirectClientRef<'_, C> {
    type Target = C;

    #[inline]
    fn deref(&self) -> &C {
        &self.client
    }
}

impl<C> Drop for DirectClientRef<'_, C> {
    #[inline]
    fn drop(&mut self) {
        if let Some(count) = self.env_clients {
            count.set(count.get() - 1);
        }
    }
}

impl<C> fmt::Debug for DirectClientRef<'_, C> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("DirectClientRef")
            .field("client", &std::any::type_name::<C>())
            .field("window_bound", &self.env_clients.is_some())
            .finish()
    }
}
