//! Answers [`SourceRequest`]s.

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

use crossbeam_channel::{bounded, Receiver, Sender};
use nativeview_engine::devtools::{DevToolsResponse, SourceAnswer, SourceRequest};

use super::SharedSources;
use crate::dev::control::WatchTrigger;

/// How long the watch loop may take to say whether a change is on screen. It takes longer only while
/// it builds.
const SHOW_WITHIN: Duration = Duration::from_millis(400);

/// Tells why only a build can show it, or `None` when it is shown.
type Reply = Sender<Option<String>>;

/// What the watch loop shows on the hosts.
#[derive(Debug)]
pub(crate) enum Show {
    /// A file with the text it would have.
    Preview {
        path: PathBuf,
        text: String,
        reply: Reply,
        /// Whoever asked does not wait any more.
        is_too_late: Arc<AtomicBool>,
    },
    /// What is saved, again.
    EndPreview { reply: Reply },
    /// Files that were saved atomically in one step.
    Saved { paths: Vec<PathBuf>, reply: Reply },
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
        shown: Receiver<Option<String>>,
        is_too_late: Arc<AtomicBool>,
    },
}

impl Started {
    /// Waits for the watch loop, but not for a build.
    pub(crate) fn finish(self) -> DevToolsResponse {
        let (sources, saved, shown, is_too_late) = match self {
            Self::Answered(response) => return response,
            Self::Showing { sources, saved, shown, is_too_late } => (sources, saved, shown, is_too_late),
        };
        let needs_build = shown.recv_timeout(SHOW_WITHIN).unwrap_or_else(|_| {
            is_too_late.store(true, Ordering::Release);
            Some("a build is running".to_owned())
        });
        DevToolsResponse::Source(sources.lock().answer(&saved, needs_build))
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
        let show = match request {
            SourceRequest::Read(asked) => {
                let places = sources.read_places(asked);
                let answer = SourceAnswer { places, ..sources.answer(&[], None) };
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
            SourceRequest::Edit(edit) => {
                let paths = sources.edit(&edit)?;
                (!paths.is_empty()).then(|| Show::Saved { paths, reply: reply.clone() })
            }
            SourceRequest::Undo => Some(Show::Saved { paths: sources.step_back(false)?, reply: reply.clone() }),
            SourceRequest::Redo => Some(Show::Saved { paths: sources.step_back(true)?, reply: reply.clone() }),
        };
        // An edit that changes nothing ends what was tried out.
        let show = show.unwrap_or(Show::EndPreview { reply });
        let saved = if let Show::Saved { paths, .. } = &show { paths.clone() } else { Vec::new() };
        // `sources` is still locked, so no other request comes in between.
        watch_loop.send(WatchTrigger::Show(show)).map_err(|_| "`nv dev` is shutting down".to_owned())?;
        Ok(Started::Showing { sources: self.clone(), saved, shown, is_too_late })
    }
}
