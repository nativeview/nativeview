//! Permission mapping between `nativeview-location` and `nativeview-permissions`.

use crate::spec::AuthorizationStatus;
use nativeview_permissions::{Permission, PermissionState};

/// Select the canonical `nativeview-permissions` key for foreground or background location access.
#[must_use]
pub const fn required_permission(always: bool) -> Permission {
    if always {
        Permission::LocationAlways
    } else {
        Permission::Location
    }
}

/// Convert a [`PermissionState`] from `nativeview-permissions` into [`AuthorizationStatus`].
#[must_use]
pub const fn from_permission_state(state: PermissionState) -> AuthorizationStatus {
    match AuthorizationStatus::from_repr(state as u8) {
        Some(status) => status,
        None => AuthorizationStatus::Limited,
    }
}

/// Convert a [`AuthorizationStatus`] back into `nativeview-permissions` [`PermissionState`].
#[must_use]
pub const fn to_permission_state(status: AuthorizationStatus) -> PermissionState {
    match PermissionState::from_repr(status as u8) {
        Some(state) => state,
        None => PermissionState::NotDetermined,
    }
}
