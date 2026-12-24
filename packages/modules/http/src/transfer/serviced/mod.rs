//! Transfers carried by a [`TransferService`] of the operating system. This process only follows
//! them; when it ends, the service goes on.

use std::path::{Path, PathBuf, absolute};
use std::sync::atomic::Ordering;
use std::time::Duration;

use sha2::{Digest, Sha256};

use crate::framing::is_idempotent_method;
use crate::platform::service::{Order, SessionService, Task, TaskState};
use crate::spec::{HttpHeader, HttpTransferState, UploadRequest};

use super::active::ActiveTransfer;
use super::resume::ResumeToken;
use super::worker::{
    DownloadPlan, ProgressThrottle, Report, Stop, finalize_file, finish_interrupted_move,
    hash_existing_prefix,
};

#[cfg(test)]
mod tests;

const POLL_INTERVAL: Duration = Duration::from_millis(100);

/// Follows the download that `task` names, or starts one.
pub(super) fn download(
    session: &SessionService,
    entry: &ActiveTransfer,
    plan: &DownloadPlan,
    unmetered_only: bool,
    mut token: ResumeToken,
    report: &mut Report,
) -> Result<(), Stop> {
    if plan.received
        && let Some(moved) = finish_interrupted_move(plan, &token)
    {
        return moved.map_err(Stop::Failed);
    }
    // Where the file stands is the service's business; without it the download starts over.
    token.bytes_written = 0;
    (token.etag, token.last_modified) = (None, None);
    let headers = session.headers(&plan.headers);
    let path = absolute_path(&token.temp_path)?;
    let order = Order {
        url: &token.url,
        method: plan.method.as_str(),
        headers: &headers,
        path: &path,
        is_upload: false,
        unmetered_only,
    };
    match follow(session, entry, &order, report) {
        Err(Stop::Interrupted(_)) => {
            token.service_task = entry.service_task();
            return Err(Stop::Interrupted(Some(Box::new(token))));
        }
        other => other?,
    }
    let len = verify(Path::new(&token.temp_path), plan).map_err(Stop::Failed)?;
    entry.set_service_task(None);
    token.bytes_written = len;
    entry.update_progress(len, Some(len), true);
    entry.mark_received(&token);
    finalize_file(plan, &token).map_err(Stop::Failed)
}

pub(super) fn upload(
    session: &SessionService,
    entry: &ActiveTransfer,
    req: &UploadRequest,
    path: &str,
    unmetered_only: bool,
    report: &mut Report,
) -> Result<(), Stop> {
    let headers: Vec<HttpHeader> = session.headers(&req.headers);
    let order = Order {
        url: &req.url,
        method: req.method.as_str(),
        headers: &headers,
        path: &absolute_path(path)?,
        is_upload: true,
        unmetered_only,
    };
    follow(session, entry, &order, report)
}

fn absolute_path(path: &str) -> Result<String, Stop> {
    let resolved = absolute(PathBuf::from(path)).map_err(|err| Stop::Failed(err.to_string()))?;
    Ok(resolved.to_string_lossy().into_owned())
}

/// Reports what the service does until it is done or the app wants something else.
fn follow(
    session: &SessionService,
    entry: &ActiveTransfer,
    order: &Order<'_>,
    report: &mut Report,
) -> Result<(), Stop> {
    let found = entry
        .service_task()
        .and_then(|id| session.service.find(&id, order.is_upload));
    let mut task = match found {
        Some(task) => task,
        None if order.is_upload
            && entry.service_task().is_some()
            && !is_idempotent_method(order.method) =>
        {
            // The service forgets a task once it was followed to its end.
            return Err(Stop::Failed(
                "interrupted; the upload may have been completed".into(),
            ));
        }
        None => {
            if entry.stop_io.load(Ordering::Acquire) {
                return Err(Stop::Interrupted(None));
            }
            if !order.is_upload
                && let Some(parent) = Path::new(order.path).parent()
            {
                std::fs::create_dir_all(parent).map_err(|err| Stop::Failed(err.to_string()))?;
            }
            let task = session.service.create(order).map_err(Stop::Failed)?;
            // Recorded before it starts: no run of the app may lose sight of a running task.
            entry.set_service_task(Some(task.id()));
            entry.record();
            task
        }
    };
    if let Err(err) = task.start() {
        task.cancel();
        return Err(Stop::Failed(err));
    }
    let mut throttle = ProgressThrottle::new(0);
    let mut shown = HttpTransferState::Running;
    loop {
        if entry.stop_io.load(Ordering::Acquire) {
            interrupt(entry, task.as_ref());
            return Err(Stop::Interrupted(None));
        }
        let progress = task.progress();
        let ended = matches!(
            progress.state,
            TaskState::Finished(_) | TaskState::Failed(_)
        );
        let emit = ended || throttle.should_emit(progress.bytes, false);
        entry.update_progress(progress.bytes, progress.total, emit);
        let state = match progress.state {
            TaskState::Running => HttpTransferState::Running,
            TaskState::Waiting => HttpTransferState::WaitingForConnectivity,
            TaskState::Failed(message) => return Err(Stop::Failed(message)),
            TaskState::Finished(status) => {
                report.status = Some(status);
                return if (200..300).contains(&status) {
                    Ok(())
                } else {
                    Err(Stop::Failed(format!("HTTP {status}")))
                };
            }
        };
        if state != shown {
            shown = state;
            entry.set_state(state, Report::default(), None);
        }
        entry.sleep(POLL_INTERVAL);
    }
}

/// Passes on why the worker was stopped. When only the process ends, the task goes on.
fn interrupt(entry: &ActiveTransfer, task: &dyn Task) {
    if entry.cancel_requested.load(Ordering::Acquire) {
        task.cancel();
    } else if entry.pause_requested.load(Ordering::Acquire) {
        task.pause();
    } else if !entry.suspend_requested.load(Ordering::Acquire) {
        task.cancel();
    }
}

/// Checks the finished file and returns its length.
fn verify(path: &Path, plan: &DownloadPlan) -> Result<u64, String> {
    let check = || -> std::io::Result<(u64, Option<Vec<u8>>)> {
        let mut file = std::fs::File::open(path)?;
        let len = file.metadata()?.len();
        let Some(_) = &plan.expected_sha256 else {
            return Ok((len, None));
        };
        let mut hasher = Sha256::new();
        hash_existing_prefix(&mut file, len, &mut hasher)?;
        Ok((len, Some(hasher.finalize().to_vec())))
    };
    let (len, digest) = check().map_err(|err| format!("failed verifying download file: {err}"))?;
    if digest == plan.expected_sha256 {
        Ok(len)
    } else {
        Err("download SHA-256 integrity mismatch".into())
    }
}
