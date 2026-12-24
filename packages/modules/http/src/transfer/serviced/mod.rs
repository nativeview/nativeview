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

/// Why a transfer is not carried to its end by the service.
pub(super) enum Detour {
    Stop(Stop),
    /// The service does not take the transfer, and nothing of it has been sent: this process has to
    /// carry it.
    Refused,
}

impl From<Stop> for Detour {
    fn from(stop: Stop) -> Self {
        Self::Stop(stop)
    }
}

fn failed(message: impl ToString) -> Detour {
    Stop::Failed(message.to_string()).into()
}

/// Follows the download that `task` names, or starts one.
pub(super) fn download(
    session: &SessionService,
    entry: &ActiveTransfer,
    plan: &DownloadPlan,
    unmetered_only: bool,
    token: &mut ResumeToken,
    report: &mut Report,
) -> Result<(), Detour> {
    if plan.received
        && let Some(moved) = finish_interrupted_move(plan, token)
    {
        return moved.map_err(failed);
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
        Err(Detour::Stop(Stop::Interrupted(_))) => {
            if entry.service_task().is_none() {
                entry.leave_service(token);
            }
            token.service_task = entry.service_task();
            return Err(Stop::Interrupted(Some(Box::new(token.clone()))).into());
        }
        other => other?,
    }
    let len = verify(Path::new(&token.temp_path), plan).map_err(failed)?;
    entry.set_service_task(None);
    token.bytes_written = len;
    entry.update_progress(len, Some(len), true);
    entry.mark_received(token);
    finalize_file(plan, token).map_err(failed)
}

pub(super) fn upload(
    session: &SessionService,
    entry: &ActiveTransfer,
    req: &UploadRequest,
    path: &str,
    unmetered_only: bool,
    report: &mut Report,
) -> Result<(), Detour> {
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

fn absolute_path(path: &str) -> Result<String, Detour> {
    let resolved = absolute(PathBuf::from(path)).map_err(failed)?;
    Ok(resolved.to_string_lossy().into_owned())
}

/// Reports what the service does until it is done or the app wants something else.
fn follow(
    session: &SessionService,
    entry: &ActiveTransfer,
    order: &Order<'_>,
    report: &mut Report,
) -> Result<(), Detour> {
    let known = entry.service_task();
    let found = known
        .as_ref()
        .and_then(|id| session.service.find(id, order.is_upload));
    let may_repeat = is_idempotent_method(order.method);
    if known.is_some() && found.is_none() && !may_repeat {
        // The service forgets a task once it was followed to its end.
        return Err(failed("interrupted; the upload may have been completed"));
    }
    // What this process sends itself may use any network.
    let refuse = |message: String| {
        if order.unmetered_only {
            failed(message)
        } else {
            Detour::Refused
        }
    };
    let is_new = found.is_none();
    let mut task = match found {
        Some(task) => task,
        None => {
            if entry.stop_io.load(Ordering::Acquire) {
                return Err(Stop::Interrupted(None).into());
            }
            if !order.is_upload
                && let Some(parent) = Path::new(order.path).parent()
            {
                std::fs::create_dir_all(parent).map_err(failed)?;
            }
            let task = session.service.create(order).map_err(refuse)?;
            // Recorded before it starts: no run of the app may lose sight of a running task.
            entry.set_service_task(Some(task.id()));
            entry.record();
            task
        }
    };
    if let Err(message) = task.start() {
        task.cancel();
        entry.set_service_task(None);
        // A task from an earlier run may have been carried out in part.
        return Err(if is_new || may_repeat {
            refuse(message)
        } else {
            failed(message)
        });
    }
    let mut throttle = ProgressThrottle::new(0);
    let mut shown = HttpTransferState::Running;
    loop {
        if entry.stop_io.load(Ordering::Acquire) {
            interrupt(entry, task.as_ref());
            return Err(Stop::Interrupted(None).into());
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
            TaskState::Failed(message) => return Err(failed(message)),
            TaskState::Finished(status) => {
                report.status = Some(status);
                return if (200..300).contains(&status) {
                    Ok(())
                } else {
                    Err(failed(format!("HTTP {status}")))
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
        if !task.pause() {
            // It would go on behind a paused transfer. Without it, resuming starts over.
            task.cancel();
            entry.set_service_task(None);
        }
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
