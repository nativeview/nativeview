use super::*;

#[test]
fn a_task_that_cannot_be_paused_does_not_go_on_unseen() {
    let (root, fake) = (TempDirGuard::new("serviced-unpausable"), Fake::default());
    let run = Run::new(&root, &fake);
    let mut req = download(&root);
    req.url = "https://a.test/unpausable".into();
    run.transfers
        .start_download(run.owner.clone(), req)
        .unwrap();
    until(|| fake.jobs().len() == 1 && !fake.log(0).is_empty());
    let token = run.transfers.pause_transfer("t").unwrap().unwrap();
    assert_eq!(run.only().state, HttpTransferState::Paused);
    assert_eq!(fake.log(0), ["start", "pause", "cancel"]);
    run.transfers
        .resume_transfer(run.owner.clone(), resume(token, background(false)))
        .unwrap();
    until(|| fake.jobs().len() == 2);
    let paths: Vec<_> = fake.jobs().iter().map(|job| job.path.clone()).collect();
    assert_ne!(paths[0], paths[1]);
    fake.deliver(1, b"again");
    run.wait(HttpTransferState::Completed);
    assert_eq!(
        std::fs::read(root.path().join("sub/dest")).unwrap(),
        b"again"
    );
}

#[test]
fn a_slow_service_does_not_block_other_calls() {
    let (root, fake) = (TempDirGuard::new("serviced-slow"), Fake::default());
    let run = Run::new(&root, &fake);
    run.transfers
        .start_download(run.owner.clone(), download(&root))
        .unwrap();
    until(|| fake.jobs().len() == 1 && !fake.log(0).is_empty());
    run.transfers.pause_transfer("t").unwrap().unwrap();
    fake.1.hold.store(true, Ordering::Release);
    std::thread::scope(|scope| {
        let cancelling = scope.spawn(|| run.transfers.cancel_transfer("t"));
        until(|| fake.1.entered.load(Ordering::Acquire));
        let listing = scope.spawn(|| run.transfers.list_transfers(1));
        let end = Instant::now() + Duration::from_secs(5);
        while !listing.is_finished() && Instant::now() < end {
            std::thread::sleep(Duration::from_millis(1));
        }
        let answered = listing.is_finished();
        fake.1.hold.store(false, Ordering::Release);
        cancelling.join().unwrap().unwrap();
        assert!(answered);
    });
}

#[test]
fn the_service_gets_only_what_it_treats_as_the_session_demands() {
    let fake = Fake::default();
    let root = TempDirGuard::new("serviced-eligible");
    let offered = |change: fn(&mut HttpSessionConfig)| {
        let mut config = config();
        change(&mut config);
        session_service(&config, &fake).is_some()
    };
    assert!(offered(|_| {}));
    assert!(!offered(|c| c.background_session_id = None));
    assert!(!offered(|c| c.proxy = HttpProxyConfig::Direct));
    assert!(!offered(|c| c.scheme_policy = HttpSchemePolicy::HttpsOnly));
    assert!(!offered(|c| c.redirect_policy = HttpRedirectPolicy::Manual));
    assert!(!offered(|c| {
        c.redirect_policy = HttpRedirectPolicy::Follow { max_hops: 1 };
    }));
    assert!(!offered(|c| c.cookies.mode = HttpCookieMode::Ephemeral));
    assert!(!offered(
        |c| c.trace_propagation = HttpTracePropagation::W3cTraceContext
    ));
    assert!(!offered(|c| c.tls.min_version = HttpTlsVersion::Tls13));
    assert!(!offered(|c| c.tls.extra_ca_pem = vec![Vec::new()]));

    let service = session_service(&config(), &fake).unwrap();
    let carries = |change: fn(&mut DownloadRequest)| {
        let mut req = download(&root);
        change(&mut req);
        service.carries_download(&req)
    };
    assert!(carries(|_| {}));
    assert!(!carries(|r| r.mode = HttpTransferMode::Foreground));
    assert!(!carries(|r| r.method = HttpMethod::Post));
    assert!(!carries(|r| r.timeout_ms = 1000));
    let file = upload(&root, HttpMethod::Put);
    for name in crate::ORIGIN_BOUND_HEADERS {
        let header = HttpHeader::new(name.to_ascii_uppercase(), "value");
        let mut req = download(&root);
        req.headers.push(header.clone());
        assert!(!service.carries_download(&req), "{name}");
        let mut defaults = config();
        defaults.default_headers.push(header);
        let service = session_service(&defaults, &fake).unwrap();
        assert!(service.carries_upload(&file).is_none(), "{name}");
    }
    // Refused with the error of the client, not passed on.
    assert!(!carries(|r| r.headers[0].value = "1\r\nX-Two: 2".into()));
    assert!(!carries(|r| r.headers[0].name = "X One".into()));
    assert!(!carries(|r| r.url = "ftp://a.test/file".into()));
    // Not a matter of the system's proxies.
    assert!(!carries(|r| r.url = "http://localhost/file".into()));
    let own = [
        "Host",
        "connection",
        "Transfer-Encoding",
        "content-length",
        "X-Two",
    ];
    let own = own.map(|name| HttpHeader {
        name: name.into(),
        value: "1".into(),
    });
    let kept = service.headers(&own);
    let kept: Vec<_> = kept.iter().map(|h| h.name.as_str()).collect();
    assert_eq!(kept, ["X-Two", "User-Agent"]);
    let mut secret = config();
    secret.default_headers = vec![HttpHeader {
        name: "Cookie".into(),
        value: "a=b".into(),
    }];
    assert!(
        !session_service(&secret, &fake)
            .unwrap()
            .carries_download(&download(&root))
    );

    let mut part = file;
    assert!(service.carries_upload(&part).is_some());
    let HttpBodySource::File { offset, .. } = &mut part.body else {
        unreachable!()
    };
    *offset = 1;
    assert!(service.carries_upload(&part).is_none());
    part.body = HttpBodySource::Bytes(vec![1]);
    assert!(service.carries_upload(&part).is_none());
}
