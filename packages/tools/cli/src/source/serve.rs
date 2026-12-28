//! Answers [`SourceRequest`]s.

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use crossbeam_channel::{Receiver, Sender, bounded};
use nativeview_edit::StepId;
use nativeview_engine::devtools::{
    DevToolsRequest, DevToolsResponse, SourceAnswer, SourceChange, SourceEdit, SourcePlace,
    SourceRequest,
};

use super::SharedSources;
use crate::dev::control::WatchTrigger;

/// How long the watch loop may take to say whether a change is on screen. It takes longer only while
/// it builds.
const SHOW_WITHIN: Duration = Duration::from_millis(400);

/// How long a build-verified structural edit (such as `AddVariant`) waits for Tier-2 verification
/// (and automatic rollback on failure).
pub(crate) const BUILD_VERIFY_WITHIN: Duration = Duration::from_secs(120);

/// Minimum client-side timeout for requests that wait for Tier-2 build verification (strictly
/// longer than [`BUILD_VERIFY_WITHIN`] so CLI, MCP, and DevTools proxy never time out early).
pub(crate) const BUILD_VERIFY_CLIENT_TIMEOUT_MS: u64 = 135_000;

/// Returns `true` when `request` waits for a Tier-2 rebuild on the dev daemon.
pub(crate) fn request_awaits_build_verify(request: &DevToolsRequest) -> bool {
    match request {
        DevToolsRequest::Source(SourceRequest::Edit(SourceEdit {
            change: SourceChange::AddVariant { .. } | SourceChange::ExtractComponent { .. },
            ..
        })) => true,
        DevToolsRequest::Source(SourceRequest::Edit(SourceEdit { place, change, .. })) => {
            if super::structure::is_structural_change(change) {
                return false;
            }
            let f = place.file.replace('\\', "/");
            f.contains("/nativeview-ui")
                || f.starts_with("nativeview-ui")
                || f.contains("/packages/framework/ui/")
                || f.starts_with("packages/framework/ui/")
        }
        _ => false,
    }
}

/// Computes the effective client-side timeout for `request`, raising short interactive defaults
/// (e.g. `5_000ms`) to [`BUILD_VERIFY_CLIENT_TIMEOUT_MS`] for Tier-2 build-verified requests.
pub(crate) fn effective_request_timeout_ms(request: &DevToolsRequest, base_timeout_ms: u64) -> u64 {
    if request_awaits_build_verify(request) {
        base_timeout_ms.max(BUILD_VERIFY_CLIENT_TIMEOUT_MS)
    } else {
        base_timeout_ms
    }
}

/// Tells why only a build can show it (`Ok(Some(why))`), `Ok(None)` when shown/built, or
/// `Err(reason)` when a verified build failed and was automatically rolled back.
pub(crate) type ShowReply = Sender<Result<Option<String>, String>>;

/// How the watch loop verifies a saved edit step.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum VerifyMode {
    /// No standalone background verification required (e.g. `Undo`).
    None,
    /// Non-structural Tier-1 edit (`Classes`, `Text`, `Input`, `Argument`, `Type`, `RemoveInput`,
    /// or non-structural `Redo`): does not start background verification on its own, but joins
    /// any currently pending background structural batch so a broken follow-up edit never rolls
    /// back an innocent prior structural edit while leaving itself on disk.
    AttachIfPending(StepId, String),
    /// Tier-1-eligible structural edit (or `Redo` of a structural step): replies immediately
    /// (`Ok(None)` on Tier-1, or `Ok(Some(reason))` before `rebuild` if `live.save` falls back
    /// to Tier-2) and verifies in `BgVerifier` (or via detached Tier-2 rollback).
    Tier1Bg(StepId, String),
    /// Inherently Tier-2 edit (`ExtractComponent`, `AddVariant`, library copy): reply waits
    /// synchronously for `rebuild(...)` and rolls back (`422`) on failure.
    Tier2Sync(StepId, String),
}

/// What the watch loop shows on the hosts.
#[derive(Debug)]
pub(crate) enum Show {
    /// A file with the text it would have.
    Preview {
        path: PathBuf,
        text: String,
        /// Precomputed tracked `live_edits_since` for structural previews (preserving exact
        /// duplicate-sibling `MovedRange` identities).
        precomputed_edits: Option<Result<Vec<nativeview_edit::LiveEdit>, String>>,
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
        verify: VerifyMode,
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
        customized: Option<String>,
        focus_place: Option<SourcePlace>,
        shown: Receiver<Result<Option<String>, String>>,
        is_too_late: Arc<AtomicBool>,
        timeout: Duration,
        await_verified_build: bool,
    },
}

impl Started {
    /// Waits for the watch loop (and for Tier-2 build verification when `rollback_on_failure` was
    /// requested).
    pub(crate) fn finish(self) -> DevToolsResponse {
        let timeout = match &self {
            Self::Answered(_) => Duration::ZERO,
            Self::Showing { timeout, .. } => *timeout,
        };
        self.finish_within(timeout)
    }

    pub(crate) fn finish_within(self, timeout: Duration) -> DevToolsResponse {
        let (
            sources,
            saved,
            shared,
            customized,
            focus_place,
            shown,
            is_too_late,
            await_verified_build,
        ) = match self {
            Self::Answered(response) => return response,
            Self::Showing {
                sources,
                saved,
                shared,
                customized,
                focus_place,
                shown,
                is_too_late,
                await_verified_build,
                ..
            } => (
                sources,
                saved,
                shared,
                customized,
                focus_place,
                shown,
                is_too_late,
                await_verified_build,
            ),
        };
        let needs_build = match shown.recv_timeout(timeout) {
            Ok(Ok(needs)) => needs,
            Ok(Err(message)) => return DevToolsResponse::Error { code: 422, message },
            Err(_) => {
                is_too_late.store(true, Ordering::Release);
                if await_verified_build {
                    return DevToolsResponse::Error {
                        code: 504,
                        message: format!(
                            "timed out after {}s waiting for Tier-2 build verification; if the build fails, the change will be rolled back automatically",
                            timeout.as_secs()
                        ),
                    };
                }
                Some("a build is running".to_owned())
            }
        };
        let mut answer = sources
            .lock()
            .answer_with_shared(&saved, needs_build, shared);
        answer.customized = customized;
        answer.focus_place = focus_place;
        DevToolsResponse::Source(answer)
    }
}

impl SharedSources {
    /// Carries out `request`. The source is changed here and at once. `watch_loop` shows it.
    pub(crate) fn serve(
        &self,
        request: SourceRequest,
        watch_loop: &Sender<WatchTrigger>,
    ) -> DevToolsResponse {
        self.start(request, watch_loop).finish()
    }

    /// Whoever sends more than one request starts them in their order. What is saved last is then also
    /// what is shown last.
    pub(crate) fn start(
        &self,
        request: SourceRequest,
        watch_loop: &Sender<WatchTrigger>,
    ) -> Started {
        self.try_start(request, watch_loop)
            .unwrap_or_else(|message| {
                Started::Answered(DevToolsResponse::Error { code: 400, message })
            })
    }

    fn try_start(
        &self,
        request: SourceRequest,
        watch_loop: &Sender<WatchTrigger>,
    ) -> Result<Started, String> {
        let (reply, shown) = bounded(1);
        let is_too_late = Arc::new(AtomicBool::new(false));
        let mut sources = self.lock();
        let mut shared = Vec::new();
        let mut customized = None;
        let mut focus_place = None;
        let mut timeout = SHOW_WITHIN;
        let mut await_verified_build = false;
        let show = match request {
            SourceRequest::Read(asked) => {
                let shared_places = sources.shared_styles_for(&asked);
                let customized_label = sources.customized_for(&asked);
                let places = sources.read_places(asked);
                let answer = SourceAnswer {
                    places,
                    customized: customized_label,
                    ..sources.answer_with_shared(&[], None, shared_places)
                };
                return Ok(Started::Answered(DevToolsResponse::Source(answer)));
            }
            SourceRequest::Open(place) => {
                sources.open(&place)?;
                return Ok(Started::Answered(DevToolsResponse::Source(
                    sources.answer(&[], None),
                )));
            }
            SourceRequest::Component(query) => {
                let info = sources.inspect_component(&query)?;
                return Ok(Started::Answered(DevToolsResponse::Component(info)));
            }
            SourceRequest::ListComponents => {
                let components = sources.list_components();
                let answer = SourceAnswer {
                    components,
                    ..sources.answer(&[], None)
                };
                return Ok(Started::Answered(DevToolsResponse::Source(answer)));
            }
            SourceRequest::EndPreview => None,
            SourceRequest::Preview(edit) => {
                let plan = sources.preview(&edit)?;
                Some(Show::Preview {
                    path: plan.path,
                    text: plan.text,
                    precomputed_edits: plan.live_edits,
                    reply: reply.clone(),
                    is_too_late: is_too_late.clone(),
                })
            }
            SourceRequest::Edit(edit) => {
                if super::structure::is_structural_change(&edit.change) {
                    let res = sources.structural_edit(&edit)?;
                    focus_place = res.focus_place;
                    let verify = match res.step_id {
                        Some(id) if res.is_tier2 && !res.paths.is_empty() => {
                            timeout = BUILD_VERIFY_WITHIN;
                            await_verified_build = true;
                            VerifyMode::Tier2Sync(id, res.label)
                        }
                        Some(id) => VerifyMode::Tier1Bg(id, res.label),
                        None => VerifyMode::None,
                    };
                    (!res.paths.is_empty()).then(|| Show::Saved {
                        paths: res.paths,
                        reply: reply.clone(),
                        verify,
                    })
                } else if let Some(lib_res) = super::library::try_library_edit(&mut sources, &edit)
                {
                    let lib = lib_res?;
                    shared = lib.shared;
                    customized = lib.customized;
                    timeout = BUILD_VERIFY_WITHIN;
                    await_verified_build = !lib.paths.is_empty();
                    (!lib.paths.is_empty()).then(|| Show::Saved {
                        paths: lib.paths,
                        reply: reply.clone(),
                        verify: VerifyMode::Tier2Sync(lib.step_id, lib.label),
                    })
                } else {
                    match &edit.change {
                        SourceChange::AddVariant { name } => {
                            let name = name.clone();
                            let (step_id, paths, shared_places) =
                                sources.add_variant(&edit, &name)?;
                            shared = shared_places;
                            timeout = BUILD_VERIFY_WITHIN;
                            await_verified_build = !paths.is_empty();
                            (!paths.is_empty()).then(|| Show::Saved {
                                paths,
                                reply: reply.clone(),
                                verify: VerifyMode::Tier2Sync(
                                    step_id,
                                    format!("new variant `{name}`"),
                                ),
                            })
                        }
                        _ => {
                            let paths = sources.edit(&edit)?;
                            let verify = if paths.is_empty() {
                                VerifyMode::None
                            } else {
                                sources.top_undo_step_id().map_or(VerifyMode::None, |id| {
                                    VerifyMode::AttachIfPending(id, "source edit".to_owned())
                                })
                            };
                            (!paths.is_empty()).then(|| Show::Saved {
                                paths,
                                reply: reply.clone(),
                                verify,
                            })
                        }
                    }
                }
            }
            SourceRequest::Undo => Some(Show::Saved {
                paths: sources.step_back(false)?,
                reply: reply.clone(),
                verify: VerifyMode::None,
            }),
            SourceRequest::Redo => {
                let paths = sources.step_back(true)?;
                let verify = match sources.top_undo_step_id() {
                    Some(id) => match sources.structural_step_label(id) {
                        Some(label) => VerifyMode::Tier1Bg(id, label),
                        None => VerifyMode::AttachIfPending(id, "redo".to_owned()),
                    },
                    None => VerifyMode::None,
                };
                Some(Show::Saved {
                    paths,
                    reply: reply.clone(),
                    verify,
                })
            }
        };
        // An edit that changes nothing ends what was tried out.
        let show = show.unwrap_or(Show::EndPreview { reply });
        let saved = if let Show::Saved { paths, .. } = &show {
            paths.clone()
        } else {
            Vec::new()
        };
        // `sources` is still locked, so no other request comes in between.
        watch_loop
            .send(WatchTrigger::Show(show))
            .map_err(|_| "`nv dev` is shutting down".to_owned())?;
        Ok(Started::Showing {
            sources: self.clone(),
            saved,
            shared,
            customized,
            focus_place,
            shown,
            is_too_late,
            timeout,
            await_verified_build,
        })
    }
}
