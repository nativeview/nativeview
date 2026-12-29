#![allow(dead_code)]
//! Shared test fixtures for `nativeview-query-view` integration tests.

use core::future::poll_fn;
use core::task::{Poll, Waker};
use std::sync::{Arc, Mutex};

use bytes::Bytes;
use nativeview_backend_web::WebBackend;
use nativeview_rpc::{
    procedures, BoxFuture, CborCodec, DomainStatus, FieldErrors, FormDecode, FormPairs, Procedure,
    RawCall, RawReply, ReplyKind, RpcCodec, RpcStatus, Tag64, Transport, TransportError,
};
use nativeview_view::ReactiveSurface;

#[derive(Clone, Debug, PartialEq, Eq, minicbor::Encode, minicbor::Decode)]
#[cbor(map)]
pub struct Item {
    #[n(0)]
    pub id: u64,
    #[n(1)]
    pub name: String,
}

#[derive(Clone, Debug, PartialEq, Eq, minicbor::Encode, minicbor::Decode)]
#[cbor(map)]
pub struct CreateItemArgs {
    #[n(0)]
    pub title: String,
}

impl FormDecode for CreateItemArgs {
    fn from_form(pairs: &FormPairs) -> Result<Self, FieldErrors> {
        let mut errs = FieldErrors::new();
        let title = pairs.get("title").unwrap_or("").trim().to_owned();
        if title.is_empty() {
            errs.push("title", "Title is required");
        }
        if !errs.is_empty() {
            return Err(errs);
        }
        Ok(Self { title })
    }
}

#[derive(Clone, Debug, PartialEq, Eq, minicbor::Encode, minicbor::Decode)]
pub enum ItemErr {
    #[n(0)]
    Denied,
    #[n(1)]
    Validation(#[n(0)] FieldErrors),
}

impl DomainStatus for ItemErr {
    fn rpc_status(&self) -> RpcStatus {
        match self {
            Self::Denied => RpcStatus::PermissionDenied,
            Self::Validation(_) => RpcStatus::InvalidArgument,
        }
    }

    fn field_errors(&self) -> Option<&FieldErrors> {
        match self {
            Self::Validation(fe) => Some(fe),
            _ => None,
        }
    }
}

procedures! {
    pub query GetItem = "test.v1.Items/Get" (u64) -> Item, ItemErr,
        tags |id, sink| {
            sink.push(Tag64::keyed("item", *id));
        };
    pub action CreateItem = "test.v1.Items/Create" (CreateItemArgs) -> Item, ItemErr,
        invalidates |_args, sink| {
            sink.push(Tag64::keyed("item", 1u64));
        };
}

pub fn new_web_backend() -> WebBackend {
    let mut web = WebBackend::new();
    nativeview_web_html_web::register_web_html_systems(web.table_registry_mut());
    web
}

pub fn pump_settled(surface: &mut ReactiveSurface, frame: &mut u64) {
    let noop = Waker::noop();
    for _ in 0..32 {
        let work = surface.poll_work(noop);
        *frame += 1;
        let _ = surface.reconcile(nativeview_abi::FrameId(*frame));
        if !work && !surface.has_dirty_work() {
            break;
        }
    }
}

#[derive(Clone, Default)]
pub struct ControlledTransport {
    pub state: Arc<Mutex<ControlledState>>,
}

#[derive(Default)]
pub struct ControlledState {
    pub defer: bool,
    pub calls: usize,
    pub fail_ids: Vec<u64>,
    pub fail_once_ids: Vec<u64>,
    pub fail_protocol_count: usize,
    pub reject_title: Option<String>,
    pub reject_field: Option<String>,
    pub version: usize,
    pub wakers: Vec<Waker>,
}

impl ControlledTransport {
    pub fn new(defer: bool) -> Self {
        let t = Self::default();
        t.state.lock().expect("lock").defer = defer;
        t
    }

    pub fn release(&self) {
        let wakers = {
            let mut g = self.state.lock().expect("lock");
            g.defer = false;
            core::mem::take(&mut g.wakers)
        };
        for w in wakers {
            w.wake();
        }
    }

    pub fn call_count(&self) -> usize {
        self.state.lock().expect("lock").calls
    }
}

impl Transport for ControlledTransport {
    fn call_raw<'a>(&'a self, req: RawCall) -> BoxFuture<'a, Result<RawReply, TransportError>> {
        let state = Arc::clone(&self.state);
        Box::pin(async move {
            poll_fn(|cx| {
                let mut g = state.lock().expect("lock");
                if g.defer {
                    g.wakers.push(cx.waker().clone());
                    Poll::Pending
                } else {
                    Poll::Ready(())
                }
            })
            .await;

            if req.name == CreateItem::NAME {
                let args: CreateItemArgs =
                    CborCodec::default().decode_bounded(&req.body).expect("decode");
                let mut g = state.lock().expect("lock");
                g.calls += 1;
                if g.reject_title.as_deref() == Some(args.title.as_str()) {
                    let mut fe = FieldErrors::new();
                    fe.push(g.reject_field.as_deref().unwrap_or("title"), "Title already taken");
                    let mut body = Vec::new();
                    CborCodec::default()
                        .encode_into(&ItemErr::Validation(fe), &mut body)
                        .expect("encode");
                    return Ok(RawReply {
                        http_status: 422,
                        kind: ReplyKind::Domain,
                        invalidated_tags: Vec::new(),
                        invalidate_all: false,
                        body: Bytes::from(body),
                    });
                }
                g.version += 1;
                let mut body = Vec::new();
                CborCodec::default()
                    .encode_into(
                        &Item {
                            id: 1,
                            name: args.title,
                        },
                        &mut body,
                    )
                    .expect("encode");
                return Ok(RawReply {
                    http_status: 200,
                    kind: ReplyKind::Ok,
                    invalidated_tags: vec![Tag64::keyed("item", 1u64)],
                    invalidate_all: false,
                    body: Bytes::from(body),
                });
            }

            assert_eq!(req.name, GetItem::NAME);
            let id: u64 = CborCodec::default().decode_bounded(&req.body).expect("decode");
            let mut g = state.lock().expect("lock");
            g.calls += 1;
            if g.fail_protocol_count > 0 {
                g.fail_protocol_count -= 1;
                return Err(TransportError::network("transient network glitch"));
            }
            if let Some(pos) = g.fail_once_ids.iter().position(|&x| x == id) {
                g.fail_once_ids.swap_remove(pos);
                let mut body = Vec::new();
                CborCodec::default()
                    .encode_into(&ItemErr::Denied, &mut body)
                    .expect("encode");
                return Ok(RawReply {
                    http_status: 403,
                    kind: ReplyKind::Domain,
                    invalidated_tags: Vec::new(),
                    invalidate_all: false,
                    body: Bytes::from(body),
                });
            }
            if g.fail_ids.contains(&id) {
                let mut body = Vec::new();
                CborCodec::default()
                    .encode_into(&ItemErr::Denied, &mut body)
                    .expect("encode");
                return Ok(RawReply {
                    http_status: 403,
                    kind: ReplyKind::Domain,
                    invalidated_tags: Vec::new(),
                    invalidate_all: false,
                    body: Bytes::from(body),
                });
            }
            let ver = g.version;
            let mut body = Vec::new();
            CborCodec::default()
                .encode_into(
                    &Item {
                        id,
                        name: format!("Item#{id}v{ver}"),
                    },
                    &mut body,
                )
                .expect("encode");
            Ok(RawReply {
                http_status: 200,
                kind: ReplyKind::Ok,
                invalidated_tags: Vec::new(),
                invalidate_all: false,
                body: Bytes::from(body),
            })
        })
    }
}
