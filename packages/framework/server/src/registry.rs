//! Sorted-slice `RpcRegistry` (`Box<[(ProcId, Entry)]>`), by-value `Cx<S, U>`, and dynamic
//! `TagCollector` for zero-allocation lookup and startup collision detection.

use core::future::Future;
use std::sync::{Arc, Mutex};

use bytes::Bytes;
use http::HeaderMap;
use nativeview_rpc::{
    Action, BoxFuture, CacheTag, CborCodec, CodecError, DomainStatus, Effect, EffectKind,
    FieldErrors, FormDecode, FormPairs, MaybeSend, MaybeSync, ProcId, Procedure, QueryCachePolicy,
    RpcCodec, RpcStatus, TagSink, assert_valid_procedure_name,
};

/// Dynamic invalidation collector carried inside [`Cx`] for [`nativeview_rpc::Action`] procedures.
///
/// Queries receive [`TagCollector::noop`] (`None`, 0 heap allocations); actions receive a single
/// `Arc<Mutex<TagSink>>` (1 heap allocation for up to 8 tags).
#[derive(Debug, Clone, Default)]
pub(crate) struct TagCollector {
    inner: Option<Arc<Mutex<TagSink>>>,
}

impl TagCollector {
    #[inline]
    pub(crate) const fn noop() -> Self {
        Self { inner: None }
    }

    #[inline]
    pub(crate) fn active() -> Self {
        Self {
            inner: Some(Arc::new(Mutex::new(TagSink::new()))),
        }
    }

    /// Records a cache tag to be emitted in the response `Nv-Invalidate` header.
    #[inline]
    pub(crate) fn invalidate(&self, tag: impl CacheTag) {
        if let Some(lock) = &self.inner {
            let mut guard = lock.lock().unwrap_or_else(|e| e.into_inner());
            guard.push(tag);
        }
    }

    /// Records multiple cache tags for invalidation.
    #[inline]
    pub(crate) fn invalidate_many<T: CacheTag>(&self, tags: impl IntoIterator<Item = T>) {
        if let Some(lock) = &self.inner {
            let mut guard = lock.lock().unwrap_or_else(|e| e.into_inner());
            guard.extend_tags(tags);
        }
    }

    /// Latches wildcard (`*`) invalidation so clients invalidate all cached queries.
    #[inline]
    pub(crate) fn mark_all(&self) {
        if let Some(lock) = &self.inner {
            let mut guard = lock.lock().unwrap_or_else(|e| e.into_inner());
            guard.mark_all();
        }
    }

    /// Drains recorded dynamic tags into `sink`.
    pub(crate) fn drain_into(&self, sink: &mut TagSink) {
        if let Some(lock) = &self.inner {
            let guard = lock.lock().unwrap_or_else(|e| e.into_inner());
            if guard.is_overflow_all() {
                sink.mark_all();
                return;
            }
            for &tag in guard.as_slice() {
                sink.push(tag);
            }
        }
    }
}

/// By-value handler context passed into every registered procedure handler.
///
/// Avoids HRTB `for<'r> AsyncFn` lifetime traps so handler futures cleanly satisfy `Send + 'static`
/// on native multi-threaded servers (`axum` / `hyper`) and `?Send` on `wasm32-wasip2`.
#[derive(Debug, Clone)]
pub struct Cx<S, U = ()> {
    /// Cloned shared application state configured on [`crate::Server`].
    pub state: S,
    /// Authenticated caller principal resolved by [`crate::AuthResolver`].
    pub principal: U,
    /// Sanitized request HTTP headers (`Cookie` stripped when Bearer auth bypassed CSRF).
    pub headers: HeaderMap,
    tags: TagCollector,
    pub(crate) response: crate::ResponseControl,
}

impl<S, U> Cx<S, U> {
    #[inline]
    pub(crate) fn new(state: S, principal: U, headers: HeaderMap, tags: TagCollector) -> Self {
        Self {
            state,
            principal,
            headers,
            tags,
            response: crate::ResponseControl::new(Default::default()),
        }
    }

    /// Override the HTTP status before the handler returns.
    pub fn set_status(&self, status: http::StatusCode) -> Result<(), &'static str> {
        self.response.set_status(status)
    }
    /// Set a response header. The transport controls framing.
    pub fn set_header(
        &self,
        name: http::HeaderName,
        value: http::HeaderValue,
    ) -> Result<(), &'static str> {
        self.response.set_header(name, value)
    }
    /// Append a response header without overwriting earlier or pre-existing values.
    pub fn append_header(
        &self,
        name: http::HeaderName,
        value: http::HeaderValue,
    ) -> Result<(), &'static str> {
        self.response.append_header(name, value)
    }
    /// Parse and set a response header from strings, rejecting invalid names, reserved framing
    /// fields, and CRLF injection.
    pub fn set_header_str(&self, name: &str, value: &str) -> Result<(), &'static str> {
        self.response.set_header_str(name, value)
    }
    /// Parse and append a response header from strings, rejecting invalid names, reserved framing
    /// fields, and CRLF injection.
    pub fn append_header_str(&self, name: &str, value: &str) -> Result<(), &'static str> {
        self.response.append_header_str(name, value)
    }
    /// Append a complete `Set-Cookie` header.
    pub fn set_cookie(&self, value: http::HeaderValue) -> Result<(), &'static str> {
        self.response.set_cookie(value)
    }
    /// Parse and append a `Set-Cookie` header from a string, rejecting CRLF injection.
    pub fn append_cookie(&self, cookie: &str) -> Result<(), &'static str> {
        self.response.append_cookie(cookie)
    }

    /// Marks `tag` as invalidated in this action's `Nv-Invalidate` response header.
    #[inline]
    pub fn invalidate(&self, tag: impl CacheTag) {
        self.tags.invalidate(tag);
    }

    /// Marks every tag in `tags` as invalidated in this action's `Nv-Invalidate` response header.
    #[inline]
    pub fn invalidate_many<T: CacheTag>(&self, tags: impl IntoIterator<Item = T>) {
        self.tags.invalidate_many(tags);
    }

    /// Emits wildcard `Nv-Invalidate: *`, instructing clients to invalidate all cached queries.
    #[inline]
    pub fn invalidate_all(&self) {
        self.tags.mark_all();
    }
}

/// Read-only metadata describing a registered procedure returned by [`RpcRegistry::lookup`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ProcMeta {
    /// Stable 64-bit procedure identifier (`P::ID`).
    pub id: ProcId,
    /// Stable procedure wire name (`P::NAME`).
    pub name: &'static str,
    /// Read-only (`Query`) vs mutating (`Action`) effect classification.
    pub effect: Effect,
    /// `true` when registered with [`RpcRegistryBuilder::register_with_form`].
    pub supports_form: bool,
    /// HTTP cache policy applied to `200 OK` responses (`NoStore` for `Action`).
    pub cache_policy: QueryCachePolicy,
}

/// Outcome of invoking a type-erased binary RPC handler.
#[derive(Debug)]
pub(crate) enum RpcHandlerOutcome {
    Ok { body: Bytes, invalidated: TagSink },
    DomainErr { status: RpcStatus, body: Bytes },
    BadInput(CodecError),
    EncodeFailure(CodecError),
}

/// Outcome of invoking a type-erased HTML form action handler.
#[derive(Debug)]
pub(crate) enum FormHandlerOutcome {
    Ok {
        invalidated: TagSink,
    },
    FormDecodeErr {
        errors: FieldErrors,
        form: FormPairs,
    },
    DomainErr {
        status: RpcStatus,
        body: Bytes,
    },
    EncodeFailure(CodecError),
}

#[cfg(not(target_arch = "wasm32"))]
type ErasedRpcFn<S, U> =
    Box<dyn Fn(Cx<S, U>, Bytes) -> BoxFuture<'static, RpcHandlerOutcome> + Send + Sync + 'static>;

#[cfg(target_arch = "wasm32")]
type ErasedRpcFn<S, U> =
    Box<dyn Fn(Cx<S, U>, Bytes) -> BoxFuture<'static, RpcHandlerOutcome> + 'static>;

#[cfg(not(target_arch = "wasm32"))]
type ErasedFormFn<S, U> = Box<
    dyn Fn(Cx<S, U>, FormPairs) -> BoxFuture<'static, FormHandlerOutcome> + Send + Sync + 'static,
>;

#[cfg(target_arch = "wasm32")]
type ErasedFormFn<S, U> =
    Box<dyn Fn(Cx<S, U>, FormPairs) -> BoxFuture<'static, FormHandlerOutcome> + 'static>;

pub(crate) struct RegistryEntry<S, U> {
    pub(crate) id: ProcId,
    pub(crate) name: &'static str,
    pub(crate) effect: Effect,
    pub(crate) cache_policy: QueryCachePolicy,
    rpc: ErasedRpcFn<S, U>,
    form: Option<ErasedFormFn<S, U>>,
}

impl<S, U> RegistryEntry<S, U> {
    #[inline]
    pub(crate) fn meta(&self) -> ProcMeta {
        ProcMeta {
            id: self.id,
            name: self.name,
            effect: self.effect,
            supports_form: self.form.is_some(),
            cache_policy: self.cache_policy,
        }
    }

    #[inline]
    pub(crate) fn call_rpc(
        &self,
        cx: Cx<S, U>,
        body: Bytes,
    ) -> BoxFuture<'static, RpcHandlerOutcome> {
        (self.rpc)(cx, body)
    }

    #[inline]
    pub(crate) fn supports_form(&self) -> bool {
        self.form.is_some()
    }

    #[inline]
    pub(crate) fn call_form(
        &self,
        cx: Cx<S, U>,
        form: FormPairs,
    ) -> Option<BoxFuture<'static, FormHandlerOutcome>> {
        self.form.as_ref().map(|f| (f)(cx, form))
    }
}

/// Immutable sorted-slice procedure table supporting zero-allocation lookup by path.
///
/// # Examples
///
/// ```rust
/// use nativeview_rpc::{procedures, Procedure};
/// use nativeview_server::{Cx, RpcRegistry};
///
/// procedures! {
///     query Ping = "demo.v1.Health/Ping" (u32) -> u32, ();
/// }
///
/// let mut builder = RpcRegistry::<(), ()>::builder();
/// builder.register::<Ping, _, _>(|_cx: Cx<(), ()>, n: u32| async move { Ok(n + 1) });
/// let registry = builder.build();
/// assert_eq!(registry.lookup(Ping::NAME).map(|m| m.id), Some(Ping::ID));
/// ```
pub struct RpcRegistry<S, U = (), C = CborCodec> {
    entries: Box<[(ProcId, RegistryEntry<S, U>)]>,
    codec: C,
}

impl<S, U> RpcRegistry<S, U, CborCodec>
where
    S: Clone + MaybeSend + MaybeSync + 'static,
    U: Clone + MaybeSend + MaybeSync + 'static,
{
    /// Starts an [`RpcRegistryBuilder`] using the default [`CborCodec`].
    pub fn builder() -> RpcRegistryBuilder<S, U, CborCodec> {
        RpcRegistryBuilder::with_codec(CborCodec::default())
    }
}

impl<S, U, C> RpcRegistry<S, U, C> {
    /// Returns the payload codec configured for this registry.
    #[inline]
    pub fn codec(&self) -> &C {
        &self.codec
    }

    /// Returns the number of registered procedures.
    #[inline]
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// Returns `true` if no procedures have been registered.
    #[inline]
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// Zero-allocation sorted-slice binary search by procedure wire name (`"issues.v1.Issues/List"`).
    ///
    /// Verifies exact string equality after matching [`ProcId`] so hash collisions can never
    /// misroute a request.
    #[inline]
    pub fn lookup(&self, proc_name: &str) -> Option<ProcMeta> {
        let idx = self.lookup_index(proc_name)?;
        Some(self.entries[idx].1.meta())
    }

    /// Zero-allocation sorted-slice binary search by compile-time [`ProcId`].
    #[inline]
    pub fn lookup_by_id(&self, id: ProcId) -> Option<ProcMeta> {
        let idx = self.lookup_index_by_id(id)?;
        Some(self.entries[idx].1.meta())
    }

    #[inline]
    pub(crate) fn lookup_index_by_id(&self, id: ProcId) -> Option<usize> {
        self.entries.binary_search_by_key(&id, |(k, _)| *k).ok()
    }

    #[inline]
    pub(crate) fn lookup_index(&self, proc_name: &str) -> Option<usize> {
        let idx = self.lookup_index_by_id(ProcId::of(proc_name))?;
        if self.entries[idx].1.name == proc_name {
            Some(idx)
        } else {
            None
        }
    }

    #[inline]
    pub(crate) fn entry_at(&self, idx: usize) -> &RegistryEntry<S, U> {
        &self.entries[idx].1
    }

    #[inline]
    pub(crate) fn entry_get(&self, idx: usize) -> Option<&RegistryEntry<S, U>> {
        self.entries.get(idx).map(|(_, entry)| entry)
    }
}

/// Builder for [`RpcRegistry`]. Panics in [`Self::build`] if any two registered procedures share
/// a [`ProcId`] or wire name.
pub struct RpcRegistryBuilder<S, U = (), C = CborCodec> {
    entries: Vec<(ProcId, RegistryEntry<S, U>)>,
    codec: C,
}

impl<S, U, C> RpcRegistryBuilder<S, U, C>
where
    S: Clone + MaybeSend + MaybeSync + 'static,
    U: Clone + MaybeSend + MaybeSync + 'static,
    C: Clone + MaybeSend + MaybeSync + 'static,
{
    /// Creates a new builder encoding and decoding procedure payloads with `codec`.
    pub fn with_codec(codec: C) -> Self {
        Self {
            entries: Vec::new(),
            codec,
        }
    }

    /// Registers a procedure handler accepting codec-encoded binary RPC bodies.
    pub fn register<P, F, Fut>(&mut self, handler: F) -> &mut Self
    where
        P: Procedure,
        C: RpcCodec<P::Args> + RpcCodec<P::Output> + RpcCodec<P::Error>,
        F: Fn(Cx<S, U>, P::Args) -> Fut + MaybeSend + MaybeSync + 'static,
        Fut: Future<Output = Result<P::Output, P::Error>> + MaybeSend + 'static,
    {
        const {
            assert_valid_procedure_name(P::NAME);
            assert!(
                P::ID.raw() == ProcId::of(P::NAME).raw(),
                "Procedure::ID must match ProcId::of(Procedure::NAME)"
            );
        }
        let handler = Arc::new(handler);
        let rpc = erase_rpc::<P, S, U, C, F, Fut>(Arc::clone(&handler), self.codec.clone());
        let cache_policy = match P::Effect::EFFECT {
            Effect::Query => QueryCachePolicy::PrivateRevalidate,
            Effect::Action => QueryCachePolicy::NoStore,
        };
        self.entries.push((
            P::ID,
            RegistryEntry {
                id: P::ID,
                name: P::NAME,
                effect: P::Effect::EFFECT,
                cache_policy,
                rpc,
                form: None,
            },
        ));
        self
    }

    /// Overrides the [`QueryCachePolicy`] of the most recently registered [`nativeview_rpc::Query`]
    /// procedure.
    ///
    /// Panics if called before any [`Self::register`] call or if the last registered procedure is
    /// an [`Action`] (actions always emit `Cache-Control: no-store`).
    pub fn with_cache_policy(&mut self, policy: QueryCachePolicy) -> &mut Self {
        let (_, entry) = self
            .entries
            .last_mut()
            .expect("with_cache_policy must follow register::<P, _, _>(...)");
        assert_eq!(
            entry.effect,
            Effect::Query,
            "with_cache_policy can only be configured on Query procedures, not Action `{}`",
            entry.name
        );
        entry.cache_policy = policy;
        self
    }

    /// Registers an [`Action`] procedure handler accepting BOTH binary RPC bodies AND progressive
    /// 0-JS `application/x-www-form-urlencoded` submissions via [`FormDecode`].
    pub fn register_with_form<P, F, Fut>(&mut self, handler: F) -> &mut Self
    where
        P: Procedure<Effect = Action>,
        P::Args: FormDecode,
        C: RpcCodec<P::Args> + RpcCodec<P::Output> + RpcCodec<P::Error>,
        F: Fn(Cx<S, U>, P::Args) -> Fut + MaybeSend + MaybeSync + 'static,
        Fut: Future<Output = Result<P::Output, P::Error>> + MaybeSend + 'static,
    {
        const {
            assert_valid_procedure_name(P::NAME);
            assert!(
                P::ID.raw() == ProcId::of(P::NAME).raw(),
                "Procedure::ID must match ProcId::of(Procedure::NAME)"
            );
        }
        let handler = Arc::new(handler);
        let rpc = erase_rpc::<P, S, U, C, F, Fut>(Arc::clone(&handler), self.codec.clone());
        let form = erase_form::<P, S, U, C, F, Fut>(handler, self.codec.clone());
        self.entries.push((
            P::ID,
            RegistryEntry {
                id: P::ID,
                name: P::NAME,
                effect: P::Effect::EFFECT,
                cache_policy: QueryCachePolicy::NoStore,
                rpc,
                form: Some(form),
            },
        ));
        self
    }

    /// Sorts the procedure table by [`ProcId`] and panics on any duplicate ID or wire name.
    pub fn build(mut self) -> RpcRegistry<S, U, C> {
        self.entries.sort_by_key(|(id, _)| *id);
        for pair in self.entries.windows(2) {
            assert_ne!(
                pair[0].0,
                pair[1].0,
                "duplicate ProcId {:016x} for procedures `{}` and `{}`",
                pair[0].0.raw(),
                pair[0].1.name,
                pair[1].1.name
            );
        }
        RpcRegistry {
            entries: self.entries.into_boxed_slice(),
            codec: self.codec,
        }
    }
}

fn erase_rpc<P, S, U, C, F, Fut>(handler: Arc<F>, codec: C) -> ErasedRpcFn<S, U>
where
    P: Procedure,
    S: Clone + MaybeSend + MaybeSync + 'static,
    U: Clone + MaybeSend + MaybeSync + 'static,
    C: RpcCodec<P::Args> + RpcCodec<P::Output> + RpcCodec<P::Error>,
    F: Fn(Cx<S, U>, P::Args) -> Fut + MaybeSend + MaybeSync + 'static,
    Fut: Future<Output = Result<P::Output, P::Error>> + MaybeSend + 'static,
{
    Box::new(move |cx: Cx<S, U>, raw_body: Bytes| {
        let handler = Arc::clone(&handler);
        let codec = codec.clone();
        Box::pin(async move {
            let args: P::Args = match codec.decode_bounded(&raw_body) {
                Ok(a) => a,
                Err(err) => return RpcHandlerOutcome::BadInput(err),
            };
            let mut static_invalidates = TagSink::new();
            if !P::Effect::IS_QUERY {
                P::invalidates(&args, &mut static_invalidates);
            }
            let dynamic_tags = cx.tags.clone();

            match (handler)(cx, args).await {
                Ok(output) => {
                    dynamic_tags.drain_into(&mut static_invalidates);
                    let mut buf = Vec::with_capacity(64);
                    match codec.encode_into(&output, &mut buf) {
                        Ok(()) => RpcHandlerOutcome::Ok {
                            body: Bytes::from(buf),
                            invalidated: static_invalidates,
                        },
                        Err(err) => RpcHandlerOutcome::EncodeFailure(err),
                    }
                }
                Err(domain_err) => {
                    let status = domain_err.rpc_status();
                    let mut buf = Vec::with_capacity(64);
                    match codec.encode_into(&domain_err, &mut buf) {
                        Ok(()) => RpcHandlerOutcome::DomainErr {
                            status,
                            body: Bytes::from(buf),
                        },
                        Err(err) => RpcHandlerOutcome::EncodeFailure(err),
                    }
                }
            }
        })
    })
}

fn erase_form<P, S, U, C, F, Fut>(handler: Arc<F>, codec: C) -> ErasedFormFn<S, U>
where
    P: Procedure<Effect = Action>,
    P::Args: FormDecode,
    S: Clone + MaybeSend + MaybeSync + 'static,
    U: Clone + MaybeSend + MaybeSync + 'static,
    C: RpcCodec<P::Args> + RpcCodec<P::Output> + RpcCodec<P::Error>,
    F: Fn(Cx<S, U>, P::Args) -> Fut + MaybeSend + MaybeSync + 'static,
    Fut: Future<Output = Result<P::Output, P::Error>> + MaybeSend + 'static,
{
    Box::new(move |cx: Cx<S, U>, form: FormPairs| {
        let handler = Arc::clone(&handler);
        let codec = codec.clone();
        Box::pin(async move {
            let args = match P::Args::from_form(&form) {
                Ok(a) => a,
                Err(errors) => return FormHandlerOutcome::FormDecodeErr { errors, form },
            };
            let mut static_invalidates = TagSink::new();
            P::invalidates(&args, &mut static_invalidates);
            let dynamic_tags = cx.tags.clone();

            match (handler)(cx, args).await {
                Ok(_output) => {
                    dynamic_tags.drain_into(&mut static_invalidates);
                    FormHandlerOutcome::Ok {
                        invalidated: static_invalidates,
                    }
                }
                Err(domain_err) => {
                    let status = domain_err.rpc_status();
                    let mut buf = Vec::with_capacity(64);
                    match codec.encode_into(&domain_err, &mut buf) {
                        Ok(()) => FormHandlerOutcome::DomainErr {
                            status,
                            body: Bytes::from(buf),
                        },
                        Err(err) => FormHandlerOutcome::EncodeFailure(err),
                    }
                }
            }
        })
    })
}
