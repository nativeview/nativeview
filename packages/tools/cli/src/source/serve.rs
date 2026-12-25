//! Answers [`SourceRequest`]s.

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

use crossbeam_channel::{bounded, Receiver, Sender};
use nativeview_engine::devtools::{
    DevToolsResponse, SourceAnswer, SourceChange, SourcePlace, SourceRequest,
};

use super::SharedSources;
use crate::dev::control::WatchTrigger;

/// How long the watch loop may take to say whether a change is on screen. It takes longer only while
/// it builds.
const SHOW_WITHIN: Duration = Duration::from_millis(400);

/// How long a build-verified structural edit (such as `AddVariant`) waits for Tier-2 verification
/// (and automatic rollback on failure).
const BUILD_VERIFY_WITHIN: Duration = Duration::from_secs(120);

/// Tells why only a build can show it (`Ok(Some(why))`), `Ok(None)` when shown/built, or
/// `Err(reason)` when a verified build failed and was automatically rolled back.
pub(crate) type ShowReply = Sender<Result<Option<String>, String>>;

/// What the watch loop shows on the hosts.
#[derive(Debug)]
pub(crate) enum Show {
    /// A file with the text it would have.
    Preview {
        path: PathBuf,
        text: String,
        reply: ShowReply,
        /// Whoever asked does not wait any more.
        is_too_late: Arc<AtomicBool>,
    },
    /// What is saved, again.
    EndPreview { reply: ShowReply },
    /// Files that were saved atomically in one step.
    Saved {
        paths: Vec<PathBuf>,
        reply: ShowReply,
        /// When `Some(label)`, wait for the Tier-2 rebuild and automatically roll back the last
        /// `Project` step if the build fails, returning the compiler explanation.
        rollback_on_failure: Option<String>,
    },
}

impl Show {
    /// A value that somebody dragged while a build ran is not where it is now.
    pub(crate) fn is_too_late(&self) -> bool {
        matches!(self, Self::Preview { is_too_late, .. } if is_too_late.load(Ordering::Acquire))
    }
}

/// A request that was carried out, up to what the watch loop has to say about it.
pub(crate) enum Started {
    Answered(DevToolsResponse),
    Showing {
        sources: SharedSources,
        saved: Vec<PathBuf>,
        shared: Vec<SourcePlace>,
        shown: Receiver<Result<Option<String>, String>>,
        is_too_late: Arc<AtomicBool>,
        timeout: Duration,
    },
}

impl Started {
    /// Waits for the watch loop (and for Tier-2 build verification when `rollback_on_failure` was
    /// requested).
    pub(crate) fn finish(self) -> DevToolsResponse {
        let (sources, saved, shared, shown, is_too_late, timeout) = match self {
            Self::Answered(response) => return response,
            Self::Showing { sources, saved, shared, shown, is_too_late, timeout } => {
                (sources, saved, shared, shown, is_too_late, timeout)
            }
        };
        let needs_build = match shown.recv_timeout(timeout) {
            Ok(Ok(needs)) => needs,
            Ok(Err(message)) => return DevToolsResponse::Error { code: 422, message },
            Err(_) => {
                is_too_late.store(true, Ordering::Release);
                Some("a build is running".to_owned())
            }
        };
        DevToolsResponse::Source(sources.lock().answer_with_shared(&saved, needs_build, shared))
    }
}

impl SharedSources {
    /// Carries out `request`. The source is changed here and at once. `watch_loop` shows it.
    pub(crate) fn serve(&self, request: SourceRequest, watch_loop: &Sender<WatchTrigger>) -> DevToolsResponse {
        self.start(request, watch_loop).finish()
    }

    /// Whoever sends more than one request starts them in their order. What is saved last is then also
    /// what is shown last.
    pub(crate) fn start(&self, request: SourceRequest, watch_loop: &Sender<WatchTrigger>) -> Started {
        self.try_start(request, watch_loop)
            .unwrap_or_else(|message| Started::Answered(DevToolsResponse::Error { code: 400, message }))
    }

    fn try_start(&self, request: SourceRequest, watch_loop: &Sender<WatchTrigger>) -> Result<Started, String> {
        let (reply, shown) = bounded(1);
        let is_too_late = Arc::new(AtomicBool::new(false));
        let mut sources = self.lock();
        let mut shared = Vec::new();
        let mut timeout = SHOW_WITHIN;
        let show = match request {
            SourceRequest::Read(asked) => {
                let shared_places = sources.shared_styles_for(&asked);
                let places = sources.read_places(asked);
                let answer = SourceAnswer {
                    places,
                    ..sources.answer_with_shared(&[], None, shared_places)
                };
                return Ok(Started::Answered(DevToolsResponse::Source(answer)));
            }
            SourceRequest::Open(place) => {
                sources.open(&place)?;
                return Ok(Started::Answered(DevToolsResponse::Source(sources.answer(&[], None))));
            }
            SourceRequest::EndPreview => None,
            SourceRequest::Preview(edit) => {
                let (path, text) = sources.preview(&edit)?;
                Some(Show::Preview { path, text, reply: reply.clone(), is_too_late: is_too_late.clone() })
            }
            SourceRequest::Edit(edit) => match &edit.change {
                SourceChange::AddVariant { name } => {
                    let name = name.clone();
                    let (paths, shared_places) = sources.add_variant(&edit, &name)?;
                    shared = shared_places;
                    timeout = BUILD_VERIFY_WITHIN;
                    (!paths.is_empty()).then(|| Show::Saved {
                        paths,
                        reply: reply.clone(),
                        rollback_on_failure: Some(format!("new variant `{name}`")),
                    })
                }
                _ => {
                    let paths = sources.edit(&edit)?;
                    (!paths.is_empty()).then(|| Show::Saved {
                        paths,
                        reply: reply.clone(),
                        rollback_on_failure: None,
                    })
                }
            },
            SourceRequest::Undo => Some(Show::Saved {
                paths: sources.step_back(false)?,
                reply: reply.clone(),
                rollback_on_failure: None,
            }),
            SourceRequest::Redo => Some(Show::Saved {
                paths: sources.step_back(true)?,
                reply: reply.clone(),
                rollback_on_failure: None,
            }),
        };
        // An edit that changes nothing ends what was tried out.
        let show = show.unwrap_or(Show::EndPreview { reply });
        let saved = if let Show::Saved { paths, .. } = &show { paths.clone() } else { Vec::new() };
        // `sources` is still locked, so no other request comes in between.
        watch_loop.send(WatchTrigger::Show(show)).map_err(|_| "`nv dev` is shutting down".to_owned())?;
        Ok(Started::Showing { sources: self.clone(), saved, shared, shown, is_too_late, timeout })
    }
}
