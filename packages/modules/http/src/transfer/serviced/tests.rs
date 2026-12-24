//! Transfers through a scripted service, across engine restarts.

use std::io::{Read, Write};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use nativeview_abi::NvModStatus;
use nativeview_test_support::loader_common::TempDirGuard;
use sha2::{Digest, Sha256};

use crate::client::{HttpClient, HttpClientConfig};
use crate::platform::service::{
    Order, SessionService, Task, TaskProgress, TaskState, TransferService,
};
use crate::session::default_session_config;
use crate::spec::{
    BackgroundTransferOptions, DownloadRequest, HttpBodySource, HttpConflictPolicy, HttpCookieMode,
    HttpHeader, HttpMethod, HttpProxyConfig, HttpRedirectPolicy, HttpSchemePolicy,
    HttpSessionConfig, HttpTlsVersion, HttpTracePropagation, HttpTransferMode, HttpTransferState,
    ResumeTransferRequest, TransferInfo, UploadRequest,
};
use crate::ssrf::SsrfPolicy;
use crate::transfer::{Journal, Owner, TransferManager};

/// A task as the service sees it, also after the app is gone.
#[derive(Debug, Clone)]
struct Job {
    id: String,
    is_upload: bool,
    path: String,
    headers: Vec<String>,
    unmetered_only: bool,
    progress: TaskProgress,
    log: Vec<&'static str>,
    /// Whether the service can pause it.
    pausable: bool,
}

#[derive(Default, Clone)]
struct Fake(Arc<Mutex<Vec<Job>>>, Arc<Slow>);

/// Makes `find` take as long as `hold` is set.
#[derive(Default)]
struct Slow {
    hold: AtomicBool,
    entered: AtomicBool,
}

impl Fake {
    fn jobs(&self) -> MutexGuard<'_, Vec<Job>> {
        self.0.lock().unwrap()
    }

    fn set(&self, index: usize, state: TaskState, bytes: u64) {
        self.jobs()[index].progress = TaskProgress {
            state,
            bytes,
            total: Some(8),
        };
    }

    fn deliver(&self, index: usize, content: &[u8]) {
        std::fs::write(&self.jobs()[index].path, content).unwrap();
        self.set(index, TaskState::Finished(200), content.len() as u64);
    }

    fn log(&self, index: usize) -> Vec<&'static str> {
        self.jobs()[index].log.clone()
    }
}

struct Handle(Fake, usize);

impl Handle {
    fn note(&self, what: &'static str) {
        self.0.jobs()[self.1].log.push(what);
    }
}

impl TransferService for Fake {
    fn create(&self, order: &Order<'_>) -> Result<Box<dyn Task>, String> {
        if order.url.contains("/refused") {
            return Err("refused".into());
        }
        let mut jobs = self.jobs();
        let index = jobs.len();
        jobs.push(Job {
            id: format!("task-{index}"),
            is_upload: order.is_upload,
            path: order.path.into(),
            headers: order
                .headers
                .iter()
                .map(|h| format!("{}: {}", h.name, h.value))
                .collect(),
            unmetered_only: order.unmetered_only,
            progress: TaskProgress {
                state: TaskState::Running,
                bytes: 0,
                total: None,
            },
            log: Vec::new(),
            pausable: !order.url.ends_with("/unpausable"),
        });
        Ok(Box::new(Handle(self.clone(), index)))
    }

    fn find(&self, id: &str, is_upload: bool) -> Option<Box<dyn Task>> {
        while self.1.hold.load(Ordering::Acquire) {
            self.1.entered.store(true, Ordering::Release);
            std::thread::sleep(Duration::from_millis(1));
        }
        let index = self
            .jobs()
            .iter()
            .position(|j| j.id == id && j.is_upload == is_upload)?;
        Some(Box::new(Handle(self.clone(), index)))
    }

    fn retain(&self, known: &[String]) {
        for job in self
            .jobs()
            .iter_mut()
            .filter(|job| !known.contains(&job.id))
        {
            job.log.push("cancel");
        }
    }
}

impl Task for Handle {
    fn id(&self) -> String {
        self.0.jobs()[self.1].id.clone()
    }

    fn start(&mut self) -> Result<(), String> {
        self.note("start");
        if self.0.jobs()[self.1]
            .headers
            .contains(&"X-Fails: start".to_owned())
        {
            return Err("not started".into());
        }
        Ok(())
    }

    fn progress(&self) -> TaskProgress {
        self.0.jobs()[self.1].progress.clone()
    }

    fn pause(&self) -> bool {
        self.note("pause");
        self.0.jobs()[self.1].pausable
    }

    fn cancel(&self) {
        self.note("cancel");
    }
}

/// Answers what this process requests itself with "own", as the proxy of its client. The service must
/// not get loopback URLs, so the tests use others.
fn own_client() -> (HttpClient, Arc<Mutex<Vec<String>>>) {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let seen = Arc::new(Mutex::new(Vec::new()));
    let log = Arc::clone(&seen);
    std::thread::spawn(move || {
        for mut stream in listener.incoming().flatten() {
            let mut head = Vec::new();
            let mut byte = [0];
            while !head.ends_with(b"\r\n\r\n") && stream.read(&mut byte).is_ok_and(|n| n == 1) {
                head.push(byte[0]);
            }
            log.lock().unwrap().push(String::from_utf8(head).unwrap());
            let _ = stream
                .write_all(b"HTTP/1.1 200 X\r\nContent-Length: 3\r\nConnection: close\r\n\r\nown");
        }
    });
    let client = HttpClient::with_config(HttpClientConfig {
        ssrf_policy: SsrfPolicy::AllowAll,
        proxy: HttpProxyConfig::Manual {
            url,
            username: None,
            password: None,
            bypass_hosts: Vec::new(),
        },
        ..HttpClientConfig::default()
    });
    (client, seen)
}

/// One run of the app: its transfers, and the journal it shares with the next run.
struct Run {
    transfers: TransferManager,
    owner: Owner,
}

impl Run {
    fn new(root: &TempDirGuard, fake: &Fake) -> Self {
        Self::with(root, fake, &config())
    }

    fn with(root: &TempDirGuard, fake: &Fake, config: &HttpSessionConfig) -> Self {
        let run = Self {
            transfers: TransferManager::new(),
            owner: Owner {
                session_id: 1,
                client: Arc::new(HttpClient::new()),
                journal: Some(Arc::new(
                    Journal::open(&root.path().join("state"), "bg").unwrap(),
                )),
                service: Some(session_service(config, fake).unwrap()),
            },
        };
        run.transfers.restore(&run.owner);
        run
    }

    fn only(&self) -> TransferInfo {
        let list = self.transfers.list_transfers(1);
        assert_eq!(list.len(), 1, "{list:?}");
        list.into_iter().next().unwrap()
    }

    fn wait(&self, state: HttpTransferState) -> TransferInfo {
        until(|| self.only().state == state);
        self.only()
    }
}

fn until(mut done: impl FnMut() -> bool) {
    let end = Instant::now() + Duration::from_secs(10);
    while !done() {
        assert!(Instant::now() < end, "timed out");
        std::thread::sleep(Duration::from_millis(5));
    }
}

fn config() -> HttpSessionConfig {
    HttpSessionConfig {
        proxy: HttpProxyConfig::System,
        background_session_id: Some("bg".into()),
        user_agent: Some("app/1".into()),
        ..default_session_config()
    }
}

/// `SessionService::new` takes a plain function, so the service travels through a static.
fn session_service(config: &HttpSessionConfig, fake: &Fake) -> Option<SessionService> {
    static OPENING: Mutex<Option<Fake>> = Mutex::new(None);
    static TURN: Mutex<()> = Mutex::new(());
    let _turn = TURN.lock().unwrap_or_else(|e| e.into_inner());
    *OPENING.lock().unwrap() = Some(fake.clone());
    SessionService::new(config, |id| {
        assert_eq!(id, "bg");
        let fake = OPENING.lock().unwrap().take()?;
        Some(Arc::new(fake))
    })
}

fn background(requires_unmetered: bool) -> HttpTransferMode {
    HttpTransferMode::Background(BackgroundTransferOptions {
        requires_unmetered,
        ..BackgroundTransferOptions::default()
    })
}

fn download(root: &TempDirGuard) -> DownloadRequest {
    DownloadRequest {
        transfer_id: Some("t".into()),
        url: "https://a.test/file".into(),
        method: HttpMethod::Get,
        headers: vec![HttpHeader {
            name: "X-One".into(),
            value: "1".into(),
        }],
        dest_path: root.path().join("sub/dest").to_string_lossy().into_owned(),
        conflict_policy: HttpConflictPolicy::Overwrite,
        expected_sha256: None,
        mode: background(false),
        constraints: None,
        timeout_ms: 0,
    }
}

fn upload(root: &TempDirGuard, method: HttpMethod) -> UploadRequest {
    let path = root.path().join("source");
    std::fs::write(&path, "content").unwrap();
    UploadRequest {
        transfer_id: Some("t".into()),
        url: "https://a.test/file".into(),
        method,
        headers: Vec::new(),
        body: HttpBodySource::File {
            path: path.to_string_lossy().into_owned(),
            offset: 0,
            length: None,
        },
        mode: background(false),
        constraints: None,
        timeout_ms: 0,
    }
}

fn resume(token: Vec<u8>, mode: HttpTransferMode) -> ResumeTransferRequest {
    ResumeTransferRequest {
        transfer_id: Some("t".into()),
        resume_token: token,
        dest_path: None,
        conflict_policy: HttpConflictPolicy::Overwrite,
        expected_sha256: None,
        headers: Vec::new(),
        mode,
        constraints: None,
        timeout_ms: 0,
    }
}

#[test]
fn a_download_is_followed_verified_and_moved() {
    let (root, fake) = (TempDirGuard::new("serviced-download"), Fake::default());
    let run = Run::new(&root, &fake);
    let mut req = download(&root);
    req.mode = background(true);
    req.expected_sha256 = Some(Sha256::digest("content!").to_vec());
    let dest = req.dest_path.clone();
    run.transfers
        .start_download(run.owner.clone(), req.clone())
        .unwrap();
    until(|| !fake.jobs().is_empty());
    let job = fake.jobs()[0].clone();
    assert_eq!(job.headers, ["X-One: 1", "User-Agent: app/1"]);
    assert!(job.unmetered_only && job.path != dest);

    fake.set(0, TaskState::Waiting, 3);
    assert_eq!(
        run.wait(HttpTransferState::WaitingForConnectivity)
            .bytes_transferred,
        3
    );
    fake.set(0, TaskState::Running, 4);
    run.wait(HttpTransferState::Running);
    fake.deliver(0, b"content!");
    let info = run.wait(HttpTransferState::Completed);
    assert_eq!((info.status_code, info.bytes_transferred), (Some(200), 8));
    assert_eq!(std::fs::read(&dest).unwrap(), b"content!");
    assert!(!std::path::Path::new(&job.path).exists());

    // The wrong content never reaches the destination.
    run.transfers
        .start_download(run.owner.clone(), req)
        .unwrap();
    until(|| fake.jobs().len() == 2);
    fake.deliver(1, b"tampered");
    assert!(
        run.wait(HttpTransferState::Failed)
            .error_message
            .unwrap()
            .contains("SHA-256")
    );
    assert_eq!(std::fs::read(&dest).unwrap(), b"content!");
}

#[test]
fn errors_of_the_server_and_the_service_fail_the_transfer() {
    let (root, fake) = (TempDirGuard::new("serviced-errors"), Fake::default());
    let run = Run::new(&root, &fake);
    for (index, state) in [TaskState::Finished(404), TaskState::Failed("lost".into())]
        .into_iter()
        .enumerate()
    {
        run.transfers
            .start_download(run.owner.clone(), download(&root))
            .unwrap();
        until(|| fake.jobs().len() == index + 1);
        fake.set(index, state, 0);
        let message = run.wait(HttpTransferState::Failed).error_message.unwrap();
        assert_eq!(message, ["HTTP 404", "lost"][index]);
    }
}

#[test]
fn the_service_goes_on_while_the_app_is_gone() {
    let (root, fake) = (TempDirGuard::new("serviced-restart"), Fake::default());
    let first = Run::new(&root, &fake);
    first
        .transfers
        .start_download(first.owner.clone(), download(&root))
        .unwrap();
    until(|| fake.jobs().len() == 1 && !fake.log(0).is_empty());
    first.transfers.shut_down();
    assert_eq!(fake.log(0), ["start"], "neither paused nor cancelled");
    drop(first);
    // A leftover that no record mentions.
    let orphan = Job {
        id: "orphan".into(),
        ..fake.jobs()[0].clone()
    };
    fake.jobs().push(orphan);
    fake.deliver(0, b"while gone");

    let second = Run::new(&root, &fake);
    second.wait(HttpTransferState::Completed);
    assert_eq!(
        std::fs::read(root.path().join("sub/dest")).unwrap(),
        b"while gone"
    );
    assert_eq!(fake.jobs().len(), 2, "not requested again");
    assert_eq!(fake.log(1).last(), Some(&"cancel"));
}

#[test]
fn an_upload_that_may_have_arrived_is_not_repeated_blindly() {
    for (method, repeated) in [(HttpMethod::Put, true), (HttpMethod::Post, false)] {
        let (root, fake) = (TempDirGuard::new("serviced-upload"), Fake::default());
        let first = Run::new(&root, &fake);
        first
            .transfers
            .start_upload(first.owner.clone(), upload(&root, method))
            .unwrap();
        until(|| fake.jobs().len() == 1 && !fake.log(0).is_empty());
        first.transfers.shut_down();
        drop(first);

        // Still known to the service: followed, also when it must not be repeated.
        let second = Run::new(&root, &fake);
        until(|| fake.log(0).len() == 2);
        second.transfers.shut_down();
        drop(second);

        // Forgotten by the service.
        fake.jobs()[0].id = "gone".into();
        let third = Run::new(&root, &fake);
        if repeated {
            until(|| fake.jobs().len() == 2);
            fake.set(1, TaskState::Finished(201), 7);
            assert_eq!(
                third.wait(HttpTransferState::Completed).status_code,
                Some(201)
            );
        } else {
            third.wait(HttpTransferState::Failed);
            assert_eq!(fake.jobs().len(), 1);
        }
    }
}

#[test]
fn an_upload_does_not_leave_the_service_when_the_next_run_has_other_settings() {
    let (root, fake) = (TempDirGuard::new("serviced-settings"), Fake::default());
    let first = Run::new(&root, &fake);
    first
        .transfers
        .start_upload(first.owner.clone(), upload(&root, HttpMethod::Post))
        .unwrap();
    until(|| fake.jobs().len() == 1 && !fake.log(0).is_empty());
    first.transfers.shut_down();
    drop(first);

    // The service gets no secrets, so with this header it would not carry the upload any more.
    let mut with_secret = config();
    with_secret.default_headers.push(HttpHeader {
        name: "Authorization".into(),
        value: "Bearer x".into(),
    });
    let second = Run::with(&root, &fake, &with_secret);
    let info = second.only();
    assert_eq!(info.state, HttpTransferState::Failed, "{info:?}");
    assert_eq!(fake.jobs().len(), 1);
}

#[test]
fn pausing_keeps_the_task_and_cancelling_ends_it() {
    let (root, fake) = (TempDirGuard::new("serviced-pause"), Fake::default());
    let run = Run::new(&root, &fake);
    run.transfers
        .start_download(run.owner.clone(), download(&root))
        .unwrap();
    until(|| fake.jobs().len() == 1 && !fake.log(0).is_empty());
    let token = run.transfers.pause_transfer("t").unwrap().unwrap();
    assert_eq!(fake.log(0), ["start", "pause"]);

    // Refused: the paused transfer stays as it was.
    let mut refused = resume(token.clone(), background(false));
    refused.expected_sha256 = Some(vec![1]);
    assert_eq!(
        run.transfers.resume_transfer(run.owner.clone(), refused),
        Err(NvModStatus::InvalidArg)
    );
    assert_eq!(fake.log(0), ["start", "pause"]);

    run.transfers
        .resume_transfer(run.owner.clone(), resume(token, background(false)))
        .unwrap();
    until(|| fake.log(0).len() == 3);
    assert_eq!(
        (fake.log(0)[2], fake.jobs().len()),
        ("start", 1),
        "the same task goes on"
    );
    run.transfers.pause_transfer("t").unwrap().unwrap();
    run.transfers.cancel_transfer("t").unwrap();
    assert_eq!(run.only().state, HttpTransferState::Cancelled);
    assert_eq!(fake.log(0).last(), Some(&"cancel"));

    run.transfers
        .start_download(run.owner.clone(), download(&root))
        .unwrap();
    until(|| fake.jobs().len() == 2 && !fake.log(1).is_empty());
    run.transfers.cancel_transfer("t").unwrap();
    run.wait(HttpTransferState::Cancelled);
    assert_eq!(fake.log(1), ["start", "cancel"]);
}

/// The service may still hold or delete its partial file, so nothing else may write to it.
#[test]
fn a_download_resumed_in_the_foreground_leaves_the_service() {
    let (root, fake) = (TempDirGuard::new("serviced-foreground"), Fake::default());
    let mut run = Run::new(&root, &fake);
    let (client, seen) = own_client();
    run.owner.client = Arc::new(client);
    let mut req = download(&root);
    req.url = "http://a.test/file".into();
    run.transfers
        .start_download(run.owner.clone(), req)
        .unwrap();
    until(|| fake.jobs().len() == 1 && !fake.log(0).is_empty());
    let token = run.transfers.pause_transfer("t").unwrap().unwrap();
    let serviced = fake.jobs()[0].path.clone();
    std::fs::write(&serviced, "partial").unwrap();
    run.transfers
        .resume_transfer(
            run.owner.clone(),
            resume(token, HttpTransferMode::Foreground),
        )
        .unwrap();
    assert_eq!(fake.log(0).last(), Some(&"cancel"));
    // Held open by the service until now, and written to once more.
    let _ = std::fs::write(&serviced, "late");
    run.wait(HttpTransferState::Completed);
    assert_eq!(std::fs::read(root.path().join("sub/dest")).unwrap(), b"own");
    assert_eq!(std::fs::read(&serviced).unwrap(), b"late");
    assert_eq!((fake.jobs().len(), seen.lock().unwrap().len()), (1, 1));
    assert!(
        !seen.lock().unwrap()[0]
            .to_lowercase()
            .contains("\r\nrange:")
    );
}

#[test]
fn a_transfer_that_the_service_refuses_runs_in_this_process() {
    let fails = || HttpHeader {
        name: "X-Fails".into(),
        value: "start".into(),
    };
    for refused_at_once in [true, false] {
        let (root, fake) = (TempDirGuard::new("serviced-refused"), Fake::default());
        let mut run = Run::new(&root, &fake);
        let (client, seen) = own_client();
        run.owner.client = Arc::new(client);
        let (url, headers) = if refused_at_once {
            ("http://a.test/refused".to_owned(), Vec::new())
        } else {
            ("http://a.test/file".to_owned(), vec![fails()])
        };
        let mut req = download(&root);
        (req.url, req.headers) = (url.clone(), headers.clone());
        run.transfers
            .start_download(run.owner.clone(), req.clone())
            .unwrap();
        run.wait(HttpTransferState::Completed);
        assert_eq!(std::fs::read(root.path().join("sub/dest")).unwrap(), b"own");

        let mut up = upload(&root, HttpMethod::Post);
        (up.url, up.headers) = (url, headers);
        run.transfers.start_upload(run.owner.clone(), up).unwrap();
        until(|| seen.lock().unwrap().len() == 2);
        run.wait(HttpTransferState::Completed);
        assert!(seen.lock().unwrap()[1].starts_with("POST "));

        // This process cannot tell what a network costs.
        req.mode = background(true);
        run.transfers
            .start_download(run.owner.clone(), req)
            .unwrap();
        run.wait(HttpTransferState::Failed);
        assert_eq!(seen.lock().unwrap().len(), 2);
        for job in fake.jobs().iter() {
            assert_eq!(job.log, ["start", "cancel"]);
        }
        assert_eq!(fake.jobs().len(), if refused_at_once { 0 } else { 3 });
    }
}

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
    assert!(!carries(|r| r.headers[0].name = "authorization".into()));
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

    let mut part = upload(&root, HttpMethod::Put);
    assert!(service.carries_upload(&part).is_some());
    let HttpBodySource::File { offset, .. } = &mut part.body else {
        unreachable!()
    };
    *offset = 1;
    assert!(service.carries_upload(&part).is_none());
    part.body = HttpBodySource::Bytes(vec![1]);
    assert!(service.carries_upload(&part).is_none());
}
