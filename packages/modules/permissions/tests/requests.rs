use nativeview_permissions::*;
use std::sync::{Arc, Mutex};

#[test]
fn every_key_matches_manifest() {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../tools/cli/src/manifest/permissions/mod.rs");
    let manifest = std::fs::read_to_string(path).expect("workspace manifest registry");
    for key in [
        "camera",
        "microphone",
        "location",
        "notifications",
        "photos",
        "contacts",
        "bluetooth",
        "photos_add",
        "location_always",
        "calendars",
        "motion",
        "local_network",
    ] {
        let permission = Permission::from_manifest_key(key).expect("valid test result");
        assert_eq!(permission.manifest_key(), key);
        assert!(manifest.contains(&format!("cap(\"{key}\",")));
    }
    for key in ["Camera", "", " camera"] {
        assert!(Permission::from_manifest_key(key).is_none());
    }
}

#[test]
fn prompt_fans_out_once_and_ignores_cancelled_waiters_and_stale_answers() {
    let host = MemoryPermissions::default();
    let seen = Arc::new(Mutex::new(Vec::new()));
    let camera = Permission::Camera;
    let request = |caller| {
        let out = seen.clone();
        host.request(
            camera,
            Box::new(move |r| {
                out.lock()
                    .expect("valid test result")
                    .push((caller, r.expect("valid test result")))
            }),
        )
        .expect("valid test result")
    };
    let first = request(1);
    let second = request(2);
    assert_ne!(first, second);
    let prompt = host.pending(camera).expect("valid test result");
    host.cancel(first);
    assert_eq!(host.pending(camera), Some(prompt));
    assert!(host.answer(prompt, PermissionState::Denied));
    assert_eq!(
        *seen.lock().expect("valid test result"),
        [(2, PermissionState::Denied)]
    );
    request(3);
    assert!(!host.answer(prompt, PermissionState::Granted));
    assert_eq!(host.current(camera), PermissionState::Denied);
    let retry = host.pending(camera).expect("valid test result");
    assert!(host.answer(retry, PermissionState::PermanentlyDenied));
    host.request(
        camera,
        Box::new(|r| assert_eq!(r, Ok(PermissionState::PermanentlyDenied))),
    );
    assert_eq!(host.pending(camera), None);
}

#[test]
fn external_revocation_is_observed_and_cannot_be_overwritten_by_a_late_prompt() {
    let host = MemoryPermissions::default();
    let seen = Arc::new(Mutex::new(Vec::new()));
    let out = seen.clone();
    let _sub = host.observe(Permission::Contacts, move |s| {
        out.lock().expect("valid test result").push(s)
    });
    host.request(
        Permission::Contacts,
        Box::new(|r| assert_eq!(r, Ok(PermissionState::Restricted))),
    );
    let id = host
        .pending(Permission::Contacts)
        .expect("valid test result");
    host.set(Permission::Contacts, PermissionState::Restricted);
    host.set(Permission::Contacts, PermissionState::Restricted);
    assert!(!host.answer(id, PermissionState::Granted));
    assert_eq!(
        *seen.lock().expect("valid test result"),
        [PermissionState::NotDetermined, PermissionState::Restricted]
    );
}
