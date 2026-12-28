use nativeview_abi::NvModStatus;
use nativeview_biometrics::*;
use std::sync::{Arc, Mutex};

#[test]
fn abort_completes_once_and_stale_success_does_not_unlock_a_new_request() {
    let host = MemoryBiometrics::default();
    let out = Arc::new(Mutex::new(Vec::new()));
    let start = || {
        let result = out.clone();
        host.authenticate_passkey(
            PasskeyAssertion {
                rp_id: "example.com".into(),
                options_json: r#"{"challenge":"YQ"}"#.into(),
                conditional: true,
                user_verification: Verification::Required,
            },
            Box::new(move |r| result.lock().expect("valid test result").push(r)),
        )
        .expect("valid test result")
    };
    let first = start();
    host.abort().expect("valid test result");
    host.abort().expect("valid test result");
    let second = start();
    assert!(!host.complete_passkey(first, Ok("stale".into())));
    assert!(host.complete_passkey(second, Ok("current".into())));
    assert_eq!(
        *out.lock().expect("valid test result"),
        [Err(NvModStatus::Cancelled), Ok("current".into())]
    );
}

#[test]
fn no_implicit_success_and_transport_cancel_suppresses_callback() {
    let host = MemoryBiometrics::default();
    host.probe(
        Authenticator::TouchId,
        Box::new(|r| assert_eq!(r, Ok(Availability::Unavailable))),
    );
    let dispatched = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let flag = dispatched.clone();
    let id = host
        .authenticate(
            "Unlock",
            false,
            Box::new(move |_| flag.store(true, std::sync::atomic::Ordering::Relaxed)),
        )
        .expect("valid test result");
    host.authenticate(
        "Overlap",
        true,
        Box::new(|r| assert_eq!(r, Err(NvModStatus::InvalidArg))),
    );
    host.cancel(id);
    assert!(!host.complete_local(id, Ok(true)));
    assert!(!dispatched.load(std::sync::atomic::Ordering::Relaxed));
}
