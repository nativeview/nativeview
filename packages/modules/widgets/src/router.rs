//! Explicit sorted-slice [`WidgetActionRouter`] with zero static-init registration.
//!
//! Dispatches both local `#[widget_action]` mutations (into the HLC outbox) and async
//! `#[widget_rpc]` mutations (returning [`WidgetActionResult::PerformHttp`] with CBOR payload and
//! optional optimistic `PendingApply` op, finalized by [`WidgetActionRouter::complete_http_action`]).

use std::fmt;
use std::path::Path;

use nativeview_abi::ReprEnum;
use nativeview_codec::{NvCodec, NvEncode};
use nativeview_rpc::{CborCodec, CodecFormat, Procedure, RpcCodec};

use crate::domain::{
    IntoRpcIntent, WidgetActionDescriptor, WidgetActionId, WidgetActionSpec, WidgetDomain,
    WidgetRpcDescriptor,
};
use crate::store::{
    current_wall_ns, OpId, OutboxOpKind, WidgetOutboxStore, DEFAULT_PENDING_OP_TTL_NS,
};
use crate::tables::WIDGET_ACTION_OPENS_APP;

/// Binary-encoded action request sent by an OS widget host (`AppIntent`, `BroadcastReceiver`,
/// `IWidgetProvider::OnActionInvoked`).
#[derive(Debug, Clone, PartialEq, Eq, NvCodec)]
pub struct WidgetActionRequest {
    pub action_id: WidgetActionId,
    pub schema_hash: u64,
    pub payload: Vec<u8>,
    pub toggle_value: Option<bool>,
    /// Optional wall-clock timestamp in nanoseconds (`0` uses current system wall time).
    pub now_ns: u64,
}

/// Binary-encoded action dispatch outcome returned to the OS widget host.
#[derive(Debug, Clone, PartialEq, Eq, NvCodec)]
pub enum WidgetActionResult {
    /// Action completed locally (or HTTP completion settled); reload `reload_kind` if `Some`.
    Completed { reload_kind: Option<String> },
    /// `schema_hash` mismatched between rendered widget tree and current binary; host should
    /// trigger an immediate timeline reload.
    SchemaMismatch { reload_kind: Option<String> },
    /// Host should execute an OS-native HTTP request (`URLSession` / `HttpURLConnection` /
    /// WinRT `HttpClient`) and pass the response to `nv_widget_complete_http_action`.
    PerformHttp {
        op_id: OpId,
        reload_kind: String,
        method: String,
        path: String,
        content_type: String,
        body: Vec<u8>,
        reload_optimistic: bool,
    },
    /// Host should open the containing app at `route`.
    OpenApp { route: String },
}

/// Categorized transport outcome reported back to `nv_widget_complete_http_action`.
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, ReprEnum, NvCodec)]
pub enum HttpCompletionErrorKind {
    #[default]
    None = 0,
    Network = 1,
    Timeout = 2,
    Auth = 3,
    Cancelled = 4,
    Other = 5,
}

/// Binary-encoded OS HTTP completion passed into `nv_widget_complete_http_action`.
#[derive(Debug, Clone, PartialEq, Eq, NvCodec)]
pub struct HttpActionCompletion {
    pub op_id: OpId,
    pub reload_kind: String,
    pub http_status: u16,
    pub err_kind: HttpCompletionErrorKind,
    pub body: Vec<u8>,
}

/// Action dispatch errors.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DispatchError {
    UnknownAction(u64),
    SchemaMismatch {
        action_id: u64,
        expected: u64,
        actual: u64,
    },
    MissingToggleValue,
    DuplicateActionId {
        action_id: u64,
        name: &'static str,
    },
    Codec(String),
    Outbox(String),
}

impl fmt::Display for DispatchError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::UnknownAction(id) => write!(f, "unknown widget action_id 0x{id:016x}"),
            Self::SchemaMismatch {
                action_id,
                expected,
                actual,
            } => write!(
                f,
                "schema_hash mismatch for action 0x{action_id:016x}: expected 0x{expected:016x}, got 0x{actual:016x}"
            ),
            Self::MissingToggleValue => {
                write!(f, "toggle widget action dispatched without toggle_value")
            }
            Self::DuplicateActionId { action_id, name } => {
                write!(
                    f,
                    "duplicate widget action_id 0x{action_id:016x} while registering `{name}`"
                )
            }
            Self::Codec(msg) => write!(f, "widget action codec error: {msg}"),
            Self::Outbox(msg) => write!(f, "widget action outbox error: {msg}"),
        }
    }
}

impl std::error::Error for DispatchError {}

type DispatchFn = dyn Fn(&WidgetOutboxStore, &WidgetActionRequest, u64, u64) -> Result<WidgetActionResult, DispatchError>
    + Send
    + Sync
    + 'static;

struct RouterEntry {
    action_id: WidgetActionId,
    spec: WidgetActionSpec,
    handler: Box<DispatchFn>,
}

/// Builder assembling an immutable sorted-slice [`WidgetActionRouter`].
pub struct WidgetActionRouterBuilder {
    entries: Vec<RouterEntry>,
    pending_op_ttl_ns: u64,
}

impl Default for WidgetActionRouterBuilder {
    fn default() -> Self {
        Self::new()
    }
}

impl WidgetActionRouterBuilder {
    #[inline]
    pub fn new() -> Self {
        Self {
            entries: Vec::new(),
            pending_op_ttl_ns: DEFAULT_PENDING_OP_TTL_NS,
        }
    }

    /// Overrides the TTL for optimistic pending HTTP operations (default: 120 seconds).
    #[inline]
    pub const fn pending_op_ttl_ns(mut self, ttl_ns: u64) -> Self {
        self.pending_op_ttl_ns = ttl_ns;
        self
    }

    /// Registers a local `#[widget_action]` handler for [`WidgetDomain`] `D`.
    pub fn action<D: WidgetDomain>(mut self, desc: WidgetActionDescriptor<D::Op>) -> Self {
        let spec = desc.spec;
        let decode_fn = desc.decode_and_invoke;
        let handler: Box<DispatchFn> = Box::new(move |store, req, now_ns, _ttl_ns| {
            let op = decode_fn(&req.payload, req.toggle_value)?;
            let op_bytes = op
                .encode_to_vec()
                .map_err(|e| DispatchError::Codec(e.to_string()))?;
            store
                .append_op(OutboxOpKind::Apply { op_bytes }, now_ns)
                .map_err(|e| DispatchError::Outbox(e.to_string()))?;
            if spec.flags & WIDGET_ACTION_OPENS_APP != 0 && !spec.route.is_empty() {
                Ok(WidgetActionResult::OpenApp {
                    route: spec.route.to_owned(),
                })
            } else {
                Ok(WidgetActionResult::Completed {
                    reload_kind: Some(spec.reload_kind.to_owned()),
                })
            }
        });
        self.entries.push(RouterEntry {
            action_id: spec.action_id,
            spec,
            handler,
        });
        self
    }

    /// Registers an async `#[widget_rpc]` handler producing [`WidgetActionResult::PerformHttp`].
    pub fn rpc<I>(mut self, desc: WidgetRpcDescriptor<I>) -> Self
    where
        I: IntoRpcIntent,
        CborCodec: RpcCodec<<I::Proc as Procedure>::Args>,
    {
        let spec = desc.spec;
        let prefix = desc.http_prefix;
        let decode_fn = desc.decode_and_invoke;
        let handler: Box<DispatchFn> = Box::new(move |store, req, now_ns, ttl_ns| {
            let intent = decode_fn(&req.payload, req.toggle_value)?.into_rpc_intent();
            let mut body = Vec::new();
            CborCodec::default()
                .encode_into(&intent.args, &mut body)
                .map_err(|e| DispatchError::Codec(e.to_string()))?;

            let op_id = if let Some(optimistic_op) = intent.optimistic {
                let op_bytes = optimistic_op
                    .encode_to_vec()
                    .map_err(|e| DispatchError::Codec(e.to_string()))?;
                let expires_at_ns = now_ns.saturating_add(ttl_ns);
                store
                    .append_op(
                        OutboxOpKind::PendingApply {
                            expires_at_ns,
                            op_bytes,
                        },
                        now_ns,
                    )
                    .map_err(|e| DispatchError::Outbox(e.to_string()))?
            } else {
                store
                    .next_op_id(now_ns)
                    .map_err(|e| DispatchError::Outbox(e.to_string()))?
            };

            let trimmed_prefix = prefix.trim_end_matches('/');
            let path = format!("{trimmed_prefix}/{}", <I::Proc as Procedure>::NAME);

            Ok(WidgetActionResult::PerformHttp {
                op_id,
                reload_kind: spec.reload_kind.to_owned(),
                method: "POST".to_owned(),
                path,
                content_type: CborCodec::CONTENT_TYPE.to_owned(),
                body,
                reload_optimistic: intent.reload_optimistic,
            })
        });
        self.entries.push(RouterEntry {
            action_id: spec.action_id,
            spec,
            handler,
        });
        self
    }

    /// Sorts entries by `action_id`, rejecting duplicate action IDs.
    pub fn build(mut self) -> Result<WidgetActionRouter, DispatchError> {
        self.entries.sort_unstable_by_key(|e| e.action_id);
        for pair in self.entries.windows(2) {
            if pair[0].action_id == pair[1].action_id {
                return Err(DispatchError::DuplicateActionId {
                    action_id: pair[1].action_id.0,
                    name: pair[1].spec.name,
                });
            }
        }
        Ok(WidgetActionRouter {
            entries: self.entries.into_boxed_slice(),
            pending_op_ttl_ns: self.pending_op_ttl_ns,
        })
    }
}

/// Immutable, zero-lock, sorted-slice `u64` widget action router.
pub struct WidgetActionRouter {
    entries: Box<[RouterEntry]>,
    pending_op_ttl_ns: u64,
}

impl Default for WidgetActionRouter {
    fn default() -> Self {
        Self {
            entries: Box::new([]),
            pending_op_ttl_ns: DEFAULT_PENDING_OP_TTL_NS,
        }
    }
}

impl WidgetActionRouter {
    #[inline]
    pub fn builder() -> WidgetActionRouterBuilder {
        WidgetActionRouterBuilder::new()
    }

    #[inline]
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    #[inline]
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// O(log N), 0-allocation lookup of a registered action's static spec by `action_id`.
    #[inline]
    pub fn lookup_spec(&self, action_id: u64) -> Option<&WidgetActionSpec> {
        let idx = self
            .entries
            .binary_search_by_key(&WidgetActionId(action_id), |e| e.action_id)
            .ok()?;
        Some(&self.entries[idx].spec)
    }

    /// Dispatches `req` against `container_dir`.
    ///
    /// Strictly validates `schema_hash` before decoding `req.payload`, returning
    /// `Err(DispatchError::SchemaMismatch { .. })` on mismatch.
    pub fn dispatch(
        &self,
        container_dir: &Path,
        req: &WidgetActionRequest,
    ) -> Result<WidgetActionResult, DispatchError> {
        let idx = self
            .entries
            .binary_search_by_key(&req.action_id, |e| e.action_id)
            .map_err(|_| DispatchError::UnknownAction(req.action_id.0))?;
        let entry = &self.entries[idx];
        if entry.spec.schema_hash != req.schema_hash {
            return Err(DispatchError::SchemaMismatch {
                action_id: req.action_id.0,
                expected: entry.spec.schema_hash,
                actual: req.schema_hash,
            });
        }
        let now_ns = if req.now_ns == 0 {
            current_wall_ns()
        } else {
            req.now_ns
        };
        let store = WidgetOutboxStore::new(container_dir);
        (entry.handler)(&store, req, now_ns, self.pending_op_ttl_ns)
    }

    /// Settles an OS-native HTTP call returned by [`WidgetActionResult::PerformHttp`]:
    /// commits on `2xx` + `HttpCompletionErrorKind::None`, or appends `RollbackOp` on any error.
    pub fn complete_http_action(
        &self,
        container_dir: &Path,
        completion: &HttpActionCompletion,
        now_ns: u64,
    ) -> Result<WidgetActionResult, DispatchError> {
        let wall_ns = if now_ns == 0 {
            current_wall_ns()
        } else {
            now_ns
        };
        let store = WidgetOutboxStore::new(container_dir);
        let has_pending = store
            .has_pending_op(completion.op_id)
            .map_err(|e| DispatchError::Outbox(e.to_string()))?;
        if has_pending {
            let ok = completion.err_kind == HttpCompletionErrorKind::None
                && (200..300).contains(&completion.http_status);
            let kind = if ok {
                OutboxOpKind::CommitPending {
                    target_op_id: completion.op_id,
                }
            } else {
                OutboxOpKind::RollbackOp {
                    target_op_id: completion.op_id,
                }
            };
            store
                .append_op(kind, wall_ns)
                .map_err(|e| DispatchError::Outbox(e.to_string()))?;
        }

        let reload_kind = if completion.reload_kind.is_empty() {
            None
        } else {
            Some(completion.reload_kind.clone())
        };
        Ok(WidgetActionResult::Completed { reload_kind })
    }
}
