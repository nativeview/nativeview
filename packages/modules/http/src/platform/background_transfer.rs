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
    BackgroundTransferStatus, BackgroundUploader, DownloadOperation, ResponseInformation,
    UploadOperation,
};
use windows::Storage::{CreationCollisionOption, StorageFile, StorageFolder};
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
        BackgroundTransferCostPolicy::Always
    }
}

/// The two kinds of operations and their creators have the same methods but no common interface.
macro_rules! task {
    ($task:ident, $operation:ty, $creator:ty, $progress:ident => $counts:expr) => {
        struct $task {
            operation: $operation,
            is_new: bool,
            running: Option<IAsyncOperationWithProgress<$operation, $operation>>,
        }

        impl $task {
            fn found(operation: $operation) -> Self {
                Self {
                    operation,
                    is_new: false,
                    running: None,
                }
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

            fn result(&self) -> Result<TaskState> {
                // Raises the error of a failed operation.
                if let Some(running) = &self.running {
                    running.GetResults()?;
                }
                Ok(response_state(self.operation.GetResponseInformation()))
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
                self.running = Some(
                    if self.is_new {
                        self.operation.StartAsync()
                    } else {
                        let attached = self.operation.AttachAsync();
                        self.resume_operation();
                        attached
                    }
                    .map_err(message)?,
                );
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
                    _ => self
                        .result()
                        .unwrap_or_else(|err| TaskState::Failed(message(err))),
                };
                TaskProgress {
                    state,
                    bytes,
                    // Zero stands for unknown.
                    total: (total > 0).then_some(total),
                }
            }

            fn pause(&self) {
                self.pause_operation();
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

fn response_state(response: Result<ResponseInformation>) -> TaskState {
    match response.and_then(|response| response.StatusCode()) {
        Ok(status) => TaskState::Finished(u16::try_from(status).unwrap_or(0)),
        Err(err) => TaskState::Failed(message(err)),
    }
}

task!(Download, DownloadOperation, BackgroundDownloader,
    progress => (progress.BytesReceived, progress.TotalBytesToReceive));
task!(Upload, UploadOperation, BackgroundUploader,
    progress => (progress.BytesSent, progress.TotalBytesToSend));

impl Download {
    fn pause_operation(&self) {
        let _ = self.operation.Pause();
    }

    /// Fails when the download is not paused, which is fine.
    fn resume_operation(&self) {
        let _ = self.operation.Resume();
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
        Ok(Self {
            operation: Self::prepare(group, order)?.CreateDownload(&uri, &file)?,
            is_new: true,
            running: None,
        })
    }
}

/// Windows cannot pause uploads, and `pause_transfer` refuses to.
impl Upload {
    fn pause_operation(&self) {}

    fn resume_operation(&self) {}

    fn create(group: &BackgroundTransferGroup, order: &Order<'_>) -> Result<Self> {
        let file = StorageFile::GetFileFromPathAsync(&order.path.into())?.join()?;
        let uri = Uri::CreateUri(&order.url.into())?;
        Ok(Self {
            operation: Self::prepare(group, order)?.CreateUpload(&uri, &file)?,
            is_new: true,
            running: None,
        })
    }
}

impl BackgroundTransfer {
    fn downloads(&self) -> Result<Vec<Download>> {
        let group = &self.group;
        let current =
            BackgroundDownloader::GetCurrentDownloadsForTransferGroupAsync(group)?.join()?;
        Ok(current.into_iter().map(Download::found).collect())
    }

    fn uploads(&self) -> Result<Vec<Upload>> {
        let group = &self.group;
        let current = BackgroundUploader::GetCurrentUploadsForTransferGroupAsync(group)?.join()?;
        Ok(current.into_iter().map(Upload::found).collect())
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
