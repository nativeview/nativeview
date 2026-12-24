//! Continues the transfers of a background session that an earlier run of the application left in
//! its journal, and forgets them once the app has taken note.

use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use nativeview_abi::NvModStatus;

use crate::spec::{HttpTransferState, TransferInfo, UploadRequest};

use super::active::JournalSlot;
use super::journal::{Job, Journal, Record};
use super::{Origin, Owner, ResumeToken, TransferManager, forget, is_repeatable};

impl TransferManager {
    /// Continues the transfers recorded by an earlier run of the application.
    pub(crate) fn restore(&self, owner: &Owner) {
        let Some(journal) = &owner.journal else {
            return;
        };
        let records = journal.load();
        if let Some(session) = &owner.service {
            // A run that ended at the wrong moment may have left a task that nothing refers to.
            let known: Vec<String> = records
                .iter()
                .filter_map(|r| r.service_task.clone())
                .collect();
            session.service.retain(&known);
        }
        for record in records {
            let Some(job) = record.job() else {
                // Written by an incompatible version; nothing can continue it.
                journal.remove(&record.transfer_id);
                continue;
            };
            let id = record.transfer_id.clone();
            let token = record
                .resume_token
                .as_deref()
                .and_then(|t| ResumeToken::decode_cbor(t).ok());
            let queued = record.state() == HttpTransferState::Queued;
            match (job, token) {
                (Job::Download(req), Some(mut token)) if queued => {
                    token.service_task.clone_from(&record.service_task);
                    let failed = self.restored_info(owner, &record, &Job::Download(req.clone()));
                    let origin = Origin::Restored {
                        received: record.received,
                    };
                    if let Err(status) = self.run_download(owner.clone(), id, req, token, origin) {
                        self.restore_settled(owner, journal, record, failed, Some(status));
                    }
                }
                (Job::Upload(req), _)
                    if queued
                        && (is_repeatable(req.method)
                            || (record.service_task.is_some() && owner.service.is_some())) =>
                {
                    let failed = self.restored_info(owner, &record, &Job::Upload(req.clone()));
                    let req = UploadRequest {
                        transfer_id: Some(id),
                        ..req
                    };
                    let task = record.service_task.clone();
                    if let Err(status) = self.run_upload(owner.clone(), req, task) {
                        self.restore_settled(owner, journal, record, failed, Some(status));
                    }
                }
                (job, _) => {
                    let info = self.restored_info(owner, &record, &job);
                    self.restore_settled(owner, journal, record, info, None);
                }
            }
        }
    }

    fn restored_info(&self, owner: &Owner, record: &Record, job: &Job) -> TransferInfo {
        let (url, dest_path) = match job {
            Job::Download(req) => (req.url.clone(), Some(req.dest_path.clone())),
            Job::Upload(req) => (req.url.clone(), None),
        };
        TransferInfo {
            transfer_id: record.transfer_id.clone(),
            session_id: owner.session_id,
            url,
            is_upload: matches!(job, Job::Upload(_)),
            state: record.state(),
            bytes_transferred: record.bytes_transferred,
            total_bytes: record.total_bytes,
            dest_path,
            status_code: record.status_code,
            error_message: record.error_message.clone(),
        }
    }

    /// Lists a transfer that needs no worker: finished, paused, or impossible to continue.
    fn restore_settled(
        &self,
        owner: &Owner,
        journal: &Arc<Journal>,
        record: Record,
        mut info: TransferInfo,
        failure: Option<NvModStatus>,
    ) {
        if info.state == HttpTransferState::Queued {
            info.state = HttpTransferState::Failed;
            info.error_message = Some(match failure {
                Some(status) => format!("could not continue after a restart: {status:?}"),
                None => "interrupted; repeating the request could apply it twice".to_owned(),
            });
        }
        let temp_path = record
            .resume_token
            .as_deref()
            .filter(|_| info.state == HttpTransferState::Paused)
            .and_then(|t| ResumeToken::decode_cbor(t).ok())
            .map(|t| PathBuf::from(t.temp_path));
        let token = record.resume_token.clone();
        let service_task = record.service_task.clone();
        let entry = self.build_entry(
            info,
            temp_path,
            Some(JournalSlot {
                journal: Arc::clone(journal),
                record: Mutex::new(record),
            }),
            owner.service.as_ref(),
        );
        entry.set_service_task(service_task);
        *entry.resume_token.lock().unwrap_or_else(|e| e.into_inner()) = token;
        *entry.settled.lock().unwrap_or_else(|e| e.into_inner()) = true;
        entry.record();
        let id = entry.info().transfer_id.clone();
        self.lock_transfers().entry(id).or_insert(entry);
    }

    /// Forgets the finished transfers of a background session once the app has taken note of them.
    pub(crate) fn acknowledge(&self, session_id: u64) {
        self.lock_transfers().retain(|id, entry| {
            let info = entry.info();
            let finished = matches!(
                info.state,
                HttpTransferState::Completed | HttpTransferState::Failed
            );
            let done = info.session_id == session_id && finished;
            if done {
                forget(id, entry);
            }
            !done
        });
    }
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, Instant};

    use nativeview_test_support::loader_common::TempDirGuard;

    use super::*;
    use crate::client::HttpClient;
    use crate::spec::{
        BackgroundTransferOptions, DownloadRequest, HttpConflictPolicy, HttpTransferMode,
    };
    use crate::transfer::worker::{Report, Stop};
    use std::sync::atomic::Ordering;

    /// Restores a download whose process ended after the whole file had arrived. The server is
    /// gone, so only the files on disk can complete it.
    fn restore(
        policy: HttpConflictPolicy,
        partial: Option<&[u8]>,
        dest: Option<&[u8]>,
    ) -> (HttpTransferState, Option<Vec<u8>>, bool) {
        let tmp = TempDirGuard::new("http-journal-move");
        let journal = Arc::new(Journal::open(tmp.path(), "id").expect("journal"));
        let (partial_path, dest_path) = (tmp.path().join("part"), tmp.path().join("dest"));
        for (path, content) in [(&partial_path, partial), (&dest_path, dest)] {
            if let Some(content) = content {
                std::fs::write(path, content).expect("write");
            }
        }
        let request = DownloadRequest {
            transfer_id: None,
            url: "http://127.0.0.1:1/".into(),
            method: crate::spec::HttpMethod::Get,
            headers: Vec::new(),
            dest_path: dest_path.to_string_lossy().into_owned(),
            conflict_policy: policy,
            expected_sha256: None,
            mode: HttpTransferMode::Background(BackgroundTransferOptions::default()),
            constraints: None,
            timeout_ms: 0,
        };
        let token = ResumeToken {
            url: request.url.clone(),
            etag: Some("\"v1\"".into()),
            last_modified: None,
            bytes_written: 4,
            temp_path: partial_path.to_string_lossy().into_owned(),
            dest_path: request.dest_path.clone(),
            total_bytes: Some(4),
            service_task: None,
        };
        let mut record = Record::new("dl-1", &Job::Download(request)).expect("record");
        record.resume_token = token.encode_cbor().ok();
        record.received = true;
        journal.write(&record).expect("write record");

        let transfers = TransferManager::new();
        transfers.restore(&Owner {
            session_id: 1,
            client: Arc::new(HttpClient::new()),
            journal: Some(journal),
            service: None,
        });
        let end = Instant::now() + Duration::from_secs(10);
        let state = loop {
            let state = transfers.list_transfers(1)[0].state;
            let settled = matches!(
                state,
                HttpTransferState::Completed | HttpTransferState::Failed
            );
            if settled || Instant::now() > end {
                break state;
            }
            std::thread::sleep(Duration::from_millis(5));
        };
        (state, std::fs::read(&dest_path).ok(), partial_path.exists())
    }

    #[test]
    fn an_interrupted_move_is_completed_instead_of_conflicting_with_itself() {
        use HttpConflictPolicy::{FailIfExists, Overwrite};
        let done = |content: &[u8]| (HttpTransferState::Completed, Some(content.to_vec()), false);
        for policy in [Overwrite, FailIfExists] {
            assert_eq!(
                restore(policy, Some(b"data"), None),
                done(b"data"),
                "before"
            );
            assert_eq!(restore(policy, None, Some(b"data")), done(b"data"), "after");
            assert_eq!(
                restore(policy, Some(b"data"), Some(b"data")),
                done(b"data"),
                "linked under both names"
            );
        }
        assert_eq!(
            restore(Overwrite, Some(b"data"), Some(b"old!")),
            done(b"data")
        );
        assert_eq!(
            restore(FailIfExists, Some(b"data"), Some(b"")),
            done(b"data"),
            "name claimed, file not moved yet"
        );
        assert_eq!(
            restore(FailIfExists, Some(b"data"), Some(b"mine")),
            (HttpTransferState::Failed, Some(b"mine".to_vec()), false)
        );
    }

    #[test]
    fn a_cancel_during_shutdown_wins_over_the_suspension() {
        let tmp = TempDirGuard::new("http-journal-cancel");
        let journal = Arc::new(Journal::open(tmp.path(), "id").expect("journal"));
        let partial = tmp.path().join("part");
        std::fs::write(&partial, b"data").expect("write");
        let (info, record) = running_upload();
        let slot = JournalSlot {
            journal: Arc::clone(&journal),
            record: Mutex::new(record),
        };
        let transfers = TransferManager::new();
        let entry = transfers.build_entry(info, Some(partial.clone()), Some(slot), None);
        entry.record();
        assert_eq!(journal.load().len(), 1);

        entry.suspend_requested.store(true, Ordering::Release);
        entry.conclude(Err(Stop::Interrupted(None)), Report::default());
        assert!(partial.exists(), "suspended transfers keep their files");
        assert_eq!(journal.load().len(), 1);

        entry.cancel_now();
        assert_eq!(entry.info().state, HttpTransferState::Cancelled);
        assert!(!partial.exists());
        assert!(journal.load().is_empty(), "nothing to continue");
    }

    fn running_upload() -> (TransferInfo, Record) {
        let job = Job::Upload(UploadRequest {
            transfer_id: None,
            url: "http://127.0.0.1:1/".into(),
            method: crate::spec::HttpMethod::Put,
            headers: Vec::new(),
            body: crate::spec::HttpBodySource::Empty,
            mode: HttpTransferMode::Background(BackgroundTransferOptions::default()),
            constraints: None,
            timeout_ms: 0,
        });
        let info = TransferInfo {
            transfer_id: "ul-1".into(),
            session_id: 1,
            url: "http://127.0.0.1:1/".into(),
            is_upload: true,
            state: HttpTransferState::Running,
            bytes_transferred: 0,
            total_bytes: None,
            dest_path: None,
            status_code: None,
            error_message: None,
        };
        (info, Record::new("ul-1", &job).expect("record"))
    }
}
