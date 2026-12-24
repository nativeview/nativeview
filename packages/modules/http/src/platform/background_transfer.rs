//! [`TransferService`] over `Windows.Networking.BackgroundTransfer`, which only apps with a package
//! identity can use.
//!
//! The bindings come from Windows metadata, so MinGW builds check their types. Never executed so
//! far: Wine has no such service, and it needs an installed MSIX package.

use std::path::Path;
use std::sync::Arc;

use windows::ApplicationModel::Package;
use windows::Foundation::Uri;
use windows::Networking::BackgroundTransfer::{
    BackgroundDownloader, BackgroundTransferCostPolicy, BackgroundTransferGroup,
    BackgroundTransferStatus, BackgroundUploader, DownloadOperation, UploadOperation,
};
use windows::Storage::{CreationCollisionOption, StorageFile, StorageFolder};
use windows::Win32::Foundation::E_NOTIMPL;
use windows::core::{HSTRING, Result};
use windows_future::{AsyncStatus, IAsyncOperationWithProgress};

use super::service::{Order, Task, TaskProgress, TaskState, TransferService};

struct BackgroundTransfer {
    group: BackgroundTransferGroup,
}

pub(super) fn open(background_session_id: &str) -> Option<Arc<dyn TransferService>> {
    Package::Current().ok()?;
    let name = HSTRING::from(format!("nativeview-http/{background_session_id}"));
    let group = BackgroundTransferGroup::CreateGroup(&name).ok()?;
    Some(Arc::new(BackgroundTransfer { group }))
}

fn message(err: windows::core::Error) -> String {
    format!("background transfer: {err}")
}

fn cost_policy(order: &Order<'_>) -> BackgroundTransferCostPolicy {
    if order.unmetered_only {
        BackgroundTransferCostPolicy::UnrestrictedOnly
    } else {
        // Uses metered networks, but neither roams nor exceeds a data limit, as `Always` would.
        BackgroundTransferCostPolicy::Default
    }
}

/// The two kinds of operations and their creators have the same methods but no common interface.
macro_rules! task {
    ($task:ident, $operation:ty, $creator:ty, $progress:ident => $counts:expr) => {
        struct $task {
            operation: $operation,
            running: Option<IAsyncOperationWithProgress<$operation, $operation>>,
        }

        impl $task {
            fn new(operation: $operation) -> Self {
                Self {
                    operation,
                    running: None,
                }
            }

            fn status(&self) -> Option<BackgroundTransferStatus> {
                let progress = self.operation.Progress();
                progress.ok().map(|progress| progress.Status)
            }

            fn prepare(group: &BackgroundTransferGroup, order: &Order<'_>) -> Result<$creator> {
                let creator = <$creator>::new()?;
                creator.SetTransferGroup(group)?;
                creator.SetMethod(&order.method.into())?;
                creator.SetCostPolicy(cost_policy(order))?;
                for header in order.headers {
                    creator.SetRequestHeader(
                        &header.name.as_str().into(),
                        &header.value.as_str().into(),
                    )?;
                }
                Ok(creator)
            }

            fn result(&self) -> TaskState {
                let status = self
                    .operation
                    .GetResponseInformation()
                    .and_then(|response| response.StatusCode())
                    .map(|status| u16::try_from(status).unwrap_or(0));
                // Raises the error of a failed operation, which a refusal of the server is as well.
                let outcome = match &self.running {
                    Some(running) => running.GetResults().map(drop),
                    None => Ok(()),
                };
                match (outcome, status) {
                    (Err(_), Ok(status)) if status >= 400 => TaskState::Finished(status),
                    (Err(err), _) | (Ok(()), Err(err)) => TaskState::Failed(message(err)),
                    (Ok(()), Ok(status)) => TaskState::Finished(status),
                }
            }
        }

        impl Task for $task {
            fn id(&self) -> String {
                self.operation
                    .Guid()
                    .map(|guid| format!("{:032x}", guid.to_u128()))
                    .unwrap_or_default()
            }

            fn start(&mut self) -> std::result::Result<(), String> {
                let status = self.status();
                // Idle is a new task, and one whose app ended right after creating it.
                let running = if status == Some(BackgroundTransferStatus::Idle) {
                    self.operation.StartAsync()
                } else {
                    self.operation.AttachAsync()
                };
                self.running = Some(running.map_err(message)?);
                if status == Some(BackgroundTransferStatus::PausedByApplication) {
                    self.resume_operation().map_err(message)?;
                }
                Ok(())
            }

            fn progress(&self) -> TaskProgress {
                let $progress = self.operation.Progress().unwrap_or_default();
                let (bytes, total): (u64, u64) = $counts;
                let status = self.running.as_ref().map(|running| running.Status());
                let state = match status {
                    Some(Ok(AsyncStatus::Started)) => match $progress.Status {
                        BackgroundTransferStatus::PausedCostedNetwork
                        | BackgroundTransferStatus::PausedNoNetwork
                        | BackgroundTransferStatus::PausedSystemPolicy
                        | BackgroundTransferStatus::PausedRecoverableWebErrorStatus => {
                            TaskState::Waiting
                        }
                        _ => TaskState::Running,
                    },
                    Some(Err(err)) => TaskState::Failed(message(err)),
                    _ => self.result(),
                };
                TaskProgress {
                    state,
                    bytes,
                    // Zero stands for unknown.
                    total: (total > 0).then_some(total),
                }
            }

            fn pause(&self) -> bool {
                self.pause_operation().is_ok()
            }

            fn cancel(&self) {
                // Cancelling the asynchronous operation is what cancels the transfer.
                match &self.running {
                    Some(running) => drop(running.Cancel()),
                    None => drop(
                        self.operation
                            .AttachAsync()
                            .and_then(|running| running.Cancel()),
                    ),
                }
            }
        }
    };
}

task!(Download, DownloadOperation, BackgroundDownloader,
    progress => (progress.BytesReceived, progress.TotalBytesToReceive));
task!(Upload, UploadOperation, BackgroundUploader,
    progress => (progress.BytesSent, progress.TotalBytesToSend));

impl Download {
    fn pause_operation(&self) -> Result<()> {
        self.operation.Pause()
    }

    fn resume_operation(&self) -> Result<()> {
        self.operation.Resume()
    }

    fn create(group: &BackgroundTransferGroup, order: &Order<'_>) -> Result<Self> {
        let path = Path::new(order.path);
        let folder = path.parent().unwrap_or(path).to_string_lossy();
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        let file = StorageFolder::GetFolderFromPathAsync(&folder.as_ref().into())?
            .join()?
            .CreateFileAsync(
                &name.as_ref().into(),
                CreationCollisionOption::ReplaceExisting,
            )?
            .join()?;
        let uri = Uri::CreateUri(&order.url.into())?;
        Ok(Self::new(
            Self::prepare(group, order)?.CreateDownload(&uri, &file)?,
        ))
    }
}

/// Windows cannot pause uploads, and `pause_transfer` refuses to.
impl Upload {
    fn pause_operation(&self) -> Result<()> {
        Err(E_NOTIMPL.into())
    }

    fn resume_operation(&self) -> Result<()> {
        Err(E_NOTIMPL.into())
    }

    fn create(group: &BackgroundTransferGroup, order: &Order<'_>) -> Result<Self> {
        let file = StorageFile::GetFileFromPathAsync(&order.path.into())?.join()?;
        let uri = Uri::CreateUri(&order.url.into())?;
        Ok(Self::new(
            Self::prepare(group, order)?.CreateUpload(&uri, &file)?,
        ))
    }
}

impl BackgroundTransfer {
    fn downloads(&self) -> Result<Vec<Download>> {
        let group = &self.group;
        let current =
            BackgroundDownloader::GetCurrentDownloadsForTransferGroupAsync(group)?.join()?;
        Ok(current.into_iter().map(Download::new).collect())
    }

    fn uploads(&self) -> Result<Vec<Upload>> {
        let group = &self.group;
        let current = BackgroundUploader::GetCurrentUploadsForTransferGroupAsync(group)?.join()?;
        Ok(current.into_iter().map(Upload::new).collect())
    }
}

fn boxed<T: Task + 'static>(task: T) -> Box<dyn Task> {
    Box::new(task)
}

impl TransferService for BackgroundTransfer {
    fn create(&self, order: &Order<'_>) -> std::result::Result<Box<dyn Task>, String> {
        if order.is_upload {
            Upload::create(&self.group, order).map(boxed)
        } else {
            Download::create(&self.group, order).map(boxed)
        }
        .map_err(message)
    }

    fn find(&self, id: &str, is_upload: bool) -> Option<Box<dyn Task>> {
        if is_upload {
            let mut tasks = self.uploads().ok()?.into_iter();
            tasks.find(|task| task.id() == id).map(boxed)
        } else {
            let mut tasks = self.downloads().ok()?.into_iter();
            tasks.find(|task| task.id() == id).map(boxed)
        }
    }

    fn retain(&self, known: &[String]) {
        let downloads = self.downloads().unwrap_or_default().into_iter().map(boxed);
        let uploads = self.uploads().unwrap_or_default().into_iter().map(boxed);
        for task in downloads.chain(uploads) {
            if !known.contains(&task.id()) {
                task.cancel();
            }
        }
    }
}
