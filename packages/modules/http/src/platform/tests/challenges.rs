use super::*;

#[test]
fn challenges_reach_the_app_and_its_answers_the_server() {
    use HttpAuthChallengeKind::{Basic, ClientCert};
    use std::ffi::c_void;

    use nativeview_abi::codec::{ByteReader, NvDecode};
    use nativeview_abi::{
        HostServiceId, NvDirectEventSink, SurfaceToken, set_rust_module_event_sink,
    };

    use crate::spec::{AuthChallenge, NV_MOD_HTTP_EVENT_AUTH_CHALLENGE};

    static ASKED: Mutex<Vec<AuthChallenge>> = Mutex::new(Vec::new());
    unsafe extern "C" fn record(
        _ctx: *mut c_void,
        _target: SurfaceToken,
        _service: HostServiceId,
        event: u32,
        _flags: u32,
        ptr: *const u8,
        len: usize,
    ) -> i32 {
        if event == NV_MOD_HTTP_EVENT_AUTH_CHALLENGE {
            // SAFETY: The emitter guarantees `ptr..ptr + len` for the duration of the call.
            let bytes = unsafe { core::slice::from_raw_parts(ptr, len) };
            let challenge = AuthChallenge::decode(&mut ByteReader::new(bytes)).unwrap();
            ASKED.lock().unwrap().push(challenge);
        }
        NvModStatus::Ok.as_i32()
    }

    let _sink = hold_sink();
    let wants = || reply(401, "WWW-Authenticate: Basic realm=r\r\n", "");
    let ask_at = |config, urls: &[&str], steps: Vec<Step>, answers: Vec<AuthChallengeDecision>| {
        let (http, script) = client_with(config, steps);
        let challenges = Arc::clone(&http.platform.as_ref().unwrap().challenges);
        let app = std::thread::spawn(move || {
            for decision in answers {
                let id = loop {
                    if let Some(asked) = ASKED.lock().unwrap().last()
                        && challenges
                            .respond(asked.challenge_id, decision.clone())
                            .is_ok()
                    {
                        break asked.challenge_id;
                    }
                    std::thread::sleep(Duration::from_millis(1));
                };
                assert_ne!(id, 0);
            }
        });
        let results: Vec<_> = urls
            .iter()
            .map(|url| http.send(&HttpRequest::get(*url)).map(|r| r.status))
            .collect();
        app.join().unwrap();
        (
            results,
            script.seen(),
            std::mem::take(&mut *ASKED.lock().unwrap()),
        )
    };
    let ask = |steps, answers, requests| {
        ask_at(config(), &vec!["https://A.test/"; requests], steps, answers)
    };
    let decision = |decision, user: Option<&str>| AuthChallengeDecision {
        decision,
        username: user.map(str::to_owned),
        password: Some("pw".into()),
        client_identity: None,
    };
    let credential = |user| decision(HttpAuthDecisionKind::UseCredential, Some(user));

    // Nobody listens.
    let (results, _, _) = ask(vec![wants()], vec![], 1);
    assert_eq!(results, [Ok(401)]);

    set_rust_module_event_sink(NvDirectEventSink {
        sink_ctx: core::ptr::null_mut(),
        emit_fn: Some(record),
    });
    // Wrong, then right, and remembered for the next request.
    let (results, seen, asked) = ask(
        vec![
            wants(),
            wants(),
            reply(200, "", ""),
            wants(),
            reply(200, "", ""),
        ],
        vec![credential("wrong"), credential("right")],
        2,
    );
    assert_eq!(results, [Ok(200), Ok(200)]);
    let failures: Vec<_> = asked.iter().map(|c| c.previous_failure_count).collect();
    assert_eq!(failures, [0, 1]);
    assert_eq!(
        (asked[0].kind, asked[0].realm.as_deref()),
        (Basic, Some("r"))
    );
    assert_eq!((asked[0].session_id, asked[0].port), (7, 443));
    let logins: Vec<_> = seen
        .into_iter()
        .filter(|s| matches!(s, Seen::Login(..)))
        .collect();
    let login = |user: &str| Seen::Login(Asker::Origin, Basic, format!("{user}:pw"));
    assert_eq!(logins, [login("wrong"), login("right"), login("right")]);

    // The ways to say no.
    let no = |kind| ask(vec![wants()], vec![decision(kind, None)], 1).0;
    assert_eq!(no(HttpAuthDecisionKind::Reject), [Ok(401)]);
    assert_eq!(no(HttpAuthDecisionKind::PerformDefaultHandling), [Ok(401)]);
    assert_eq!(no(HttpAuthDecisionKind::UseCredential), [Ok(401)]);
    assert_eq!(
        no(HttpAuthDecisionKind::CancelProtectionSpace),
        [Err(HttpError::Cancelled)]
    );

    // An app that keeps answering wrongly does not loop forever.
    let answers = vec![credential("wrong"); 5];
    let (results, _, asked) = ask(vec![wants(); 6], answers, 1);
    assert_eq!((results, asked.len()), (vec![Ok(401)], 5));

    // The app learns which proxy asks. What it answers goes to that proxy only, which here depends on
    // the path, as a PAC script may decide.
    let first = || to("192.0.2.9:3128", &["first.test"]);
    let second = || to("192.0.2.8:8080", &[]);
    let refusal = || reply(407, "Proxy-Authenticate: Basic realm=corp\r\n", "");
    let system = HttpClientConfig {
        proxy: HttpProxyConfig::System,
        ..config()
    };
    let (results, seen, asked) = ask_at(
        system,
        &["http://a.test/1", "http://b.test/1", "http://a.test/2"],
        vec![
            over(first(), refusal()),
            over(first(), reply(200, "", "")),
            over(first(), refusal()),
            over(first(), reply(200, "", "")),
            over(second(), refusal()),
            over(second(), reply(200, "", "")),
        ],
        vec![credential("one"), credential("two")],
    );
    assert_eq!(results, [Ok(200), Ok(200), Ok(200)]);
    let asked: Vec<_> = asked
        .iter()
        .map(|c| (c.kind, c.host.as_str(), c.port))
        .collect();
    let proxy_kind = HttpAuthChallengeKind::Proxy;
    assert_eq!(
        asked,
        [
            (proxy_kind, "first.test", 3128),
            (proxy_kind, "192.0.2.8", 8080)
        ]
    );
    let logins: Vec<_> = seen
        .iter()
        .filter(|s| matches!(s, Seen::Login(..)))
        .collect();
    let login = |user: &str| Seen::Login(Asker::Proxy, Basic, format!("{user}:pw"));
    assert_eq!(logins, [&login("one"), &login("one"), &login("two")]);
    // The answer goes to the proxy that asked, even if the settings would choose another one by now.
    let routes: Vec<_> = seen
        .iter()
        .filter_map(|s| match s {
            Seen::Open {
                route: Route::Via(p),
                ..
            } => Some((p.host.as_str(), p.port)),
            _ => None,
        })
        .collect();
    let asked = [
        ("first.test", 3128),
        ("first.test", 3128),
        ("192.0.2.8", 8080),
    ];
    assert_eq!(routes, asked);
    // WinHTTP may authenticate only in requests that carry credentials.
    let authenticates: Vec<_> = seen
        .iter()
        .filter_map(|s| match s {
            Seen::Open { authenticates, .. } => Some(*authenticates),
            _ => None,
        })
        .collect();
    assert_eq!(authenticates, [false, true, false, true, false, true]);

    // The proxy that refuses a tunnel is asked for as well, before anything counts as the origin's.
    let tunnelled = Connection {
        secured: true,
        ..first()
    };
    let config = HttpClientConfig {
        proxy: manual_proxy(None),
        ..config()
    };
    let steps = vec![
        over(first(), refusal()),
        over(tunnelled, reply(200, "", "")),
    ];
    let (results, _, asked) = ask_at(config, &["https://a.test/"], steps, vec![credential("u")]);
    assert_eq!(results, [Ok(200)]);
    assert_eq!(
        (asked[0].host.as_str(), asked[0].port),
        ("proxy.test", 3128)
    );

    // Client certificates: given, or explicitly none.
    let with_identity = AuthChallengeDecision {
        client_identity: Some(HttpClientIdentity::OsKeystoreAlias("me".into())),
        ..decision(HttpAuthDecisionKind::UseCredential, None)
    };
    for (answer, presented) in [
        (with_identity, true),
        (decision(HttpAuthDecisionKind::Reject, None), false),
    ] {
        let (results, seen, asked) = ask(
            vec![Step::CertificateNeeded, reply(200, "", "")],
            vec![answer],
            1,
        );
        assert_eq!(results, [Ok(200)]);
        assert_eq!(asked[0].kind, ClientCert);
        let identified: Vec<_> = seen
            .iter()
            .filter(|s| matches!(s, Seen::Identify(_)))
            .collect();
        assert_eq!(identified, [&Seen::Identify(presented)]);
    }
    set_rust_module_event_sink(NvDirectEventSink::EMPTY);
}

#[test]
fn settings_the_platform_cannot_honour_are_refused() {
    use NvModStatus::{InvalidArg, Unsupported};
    let platform = || HttpSessionConfig {
        engine: HttpEngine::Platform,
        ssrf_policy: HttpSsrfPolicy::AllowAll,
        ..default_session_config()
    };
    assert!(TransportConfig::new(&platform()).is_ok());
    let refused = |change: fn(&mut HttpSessionConfig)| {
        let mut config = platform();
        change(&mut config);
        TransportConfig::new(&config).unwrap_err()
    };
    for ssrf in [
        HttpSsrfPolicy::BlockNonGlobal,
        HttpSsrfPolicy::BlockPrivate,
        HttpSsrfPolicy::AllowLoopback,
    ] {
        let config = HttpSessionConfig {
            ssrf_policy: ssrf,
            ..platform()
        };
        assert_eq!(TransportConfig::new(&config).unwrap_err(), Unsupported);
    }
    assert_eq!(
        refused(|c| c.constraints.allows_cellular = false),
        Unsupported
    );
    assert_eq!(
        refused(|c| c.constraints.allows_expensive = false),
        Unsupported
    );
    assert_eq!(
        refused(|c| c.constraints.allows_constrained = false),
        Unsupported
    );
    assert_eq!(
        refused(|c| c.constraints.waits_for_connectivity = true),
        Unsupported
    );
    let webview = |c: &mut HttpSessionConfig| {
        c.cookies = HttpCookieConfig {
            mode: HttpCookieMode::SharedWithWebView,
            storage_path: None,
        };
    };
    assert_eq!(refused(webview), Unsupported);
    let socks = |c: &mut HttpSessionConfig| {
        c.proxy = HttpProxyConfig::Manual {
            url: "socks5://127.0.0.1:1080".into(),
            username: None,
            password: None,
            bypass_hosts: Vec::new(),
        };
    };
    assert_eq!(refused(socks), Unsupported);
    let inverted = |c: &mut HttpSessionConfig| {
        c.tls.min_version = HttpTlsVersion::Tls13;
        c.tls.max_version = HttpTlsVersion::Tls12;
    };
    assert_eq!(refused(inverted), InvalidArg);
    assert_eq!(
        refused(|c| c.tls.extra_ca_pem = vec![b"no certificate".to_vec()]),
        InvalidArg
    );
    let alias = |c: &mut HttpSessionConfig| {
        c.tls.client_identity = Some(HttpClientIdentity::OsKeystoreAlias(" ".into()));
    };
    assert_eq!(refused(alias), InvalidArg);
}

#[test]
fn pins_reach_the_transport_for_their_hosts_only() {
    let (mut http, script) = client(vec![reply(200, "", ""), reply(200, "", "")]);
    let pin = HttpHostPin {
        host: "a.test".into(),
        spki_sha256_pins: vec![vec![1; 32], vec![2; 32]],
        include_subdomains: true,
    };
    Arc::get_mut(http.platform.as_mut().unwrap()).unwrap().pins = HostPins::new(&[pin]).unwrap();
    http.send(&HttpRequest::get("https://sub.a.test/")).unwrap();
    http.send(&HttpRequest::get("https://b.test/")).unwrap();
    let pins: Vec<_> = script
        .seen()
        .into_iter()
        .filter_map(|seen| match seen {
            Seen::Open { pins, .. } => Some(pins),
            _ => None,
        })
        .collect();
    assert_eq!(pins, [64, 0]);
}
