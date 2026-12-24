//! Transfers through a scripted service, across engine restarts.

use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use nativeview_abi::NvModStatus;
use nativeview_test_support::loader_common::TempDirGuard;
use sha2::{Digest, Sha256};

use crate::client::HttpClient;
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
}

#[derive(Default, Clone)]
struct Fake(Arc<Mutex<Vec<Job>>>);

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
        if order.url.ends_with("/refused") {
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
        });
        Ok(Box::new(Handle(self.clone(), index)))
    }

    fn find(&self, id: &str, is_upload: bool) -> Option<Box<dyn Task>> {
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
        Ok(())
    }

    fn progress(&self) -> TaskProgress {
        self.0.jobs()[self.1].progress.clone()
    }

    fn pause(&self) {
        self.note("pause");
    }

    fn cancel(&self) {
        self.note("cancel");
    }
}

/// One run of the app: its transfers, and the journal it shares with the next run.
struct Run {
    transfers: TransferManager,
    owner: Owner,
}

impl Run {
    fn new(root: &TempDirGuard, fake: &Fake) -> Self {
        let run = Self {
            transfers: TransferManager::new(),
            owner: Owner {
                session_id: 1,
                client: Arc::new(HttpClient::new()),
                journal: Some(Arc::new(
                    Journal::open(&root.path().join("state"), "bg").unwrap(),
                )),
                service: Some(session_service(&config(), fake).unwrap()),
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
    let mut req = download(&root);
    req.url = "https://a.test/refused".into();
    run.transfers
        .start_download(run.owner.clone(), req)
        .unwrap();
    until(|| run.only().error_message.as_deref() == Some("refused"));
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

#[test]
fn a_download_resumed_in_the_foreground_leaves_the_service() {
    let (root, fake) = (TempDirGuard::new("serviced-foreground"), Fake::default());
    let run = Run::new(&root, &fake);
    run.transfers
        .start_download(run.owner.clone(), download(&root))
        .unwrap();
    until(|| fake.jobs().len() == 1 && !fake.log(0).is_empty());
    let token = run.transfers.pause_transfer("t").unwrap().unwrap();
    run.transfers
        .resume_transfer(
            run.owner.clone(),
            resume(token, HttpTransferMode::Foreground),
        )
        .unwrap();
    assert_eq!(fake.log(0).last(), Some(&"cancel"));
    assert_eq!(fake.jobs().len(), 1);
    run.transfers.cancel_transfer("t").unwrap();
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
