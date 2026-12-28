//! Progressive 0-JS HTML `<form method="post">` preflight and execution methods on [`Server`].

use bytes::Bytes;
use http::header::COOKIE;
use http::{HeaderMap, Method, Request};
use nativeview_rpc::{CONTENT_TYPE_FORM_URLENCODED, FormPairs, MaybeSend, MaybeSync, RpcStatus};

use crate::auth::AuthResolver;
use crate::cache::has_early_data_header;
use crate::config::FormRoute;
use crate::prepared::{PreparedKind, PreparedRequest};
use crate::registry::{Cx, FormHandlerOutcome, TagCollector};
use crate::response::{FormOutcome, PreflightError};
use crate::server::Server;

impl<S, U, A, C> Server<S, U, A, C>
where
    S: Clone + MaybeSend + MaybeSync + 'static,
    U: Clone + MaybeSend + MaybeSync + 'static,
    A: AuthResolver<S, U>,
    C: Clone + MaybeSend + MaybeSync + 'static,
{
    pub(crate) async fn preflight_form_route(
        &self,
        parts: &mut http::request::Parts,
        route: &FormRoute,
    ) -> Result<(usize, U, HeaderMap), PreflightError> {
        if parts.method != Method::POST {
            return Err(PreflightError::method_not_allowed(
                "form action requires HTTP POST",
                false,
                false,
            ));
        }
        if has_early_data_header(&parts.headers) {
            return Err(PreflightError::too_early(
                "0-RTT Early-Data is not permitted on form submissions",
            ));
        }
        let verdict = self
            .inner
            .csrf
            .check_request(parts, CONTENT_TYPE_FORM_URLENCODED)
            .await
            .map_err(|rej| PreflightError::protocol(rej.status, rej.reason))?;
        if verdict.bypassed_via_bearer {
            parts.headers.remove(COOKIE);
        }

        let Some(entry_idx) = self.inner.registry.lookup_index(route.proc_name()) else {
            return Err(PreflightError::protocol(
                RpcStatus::NotFound,
                "unknown form action procedure",
            ));
        };
        if !self.inner.registry.entry_at(entry_idx).supports_form() {
            return Err(PreflightError::protocol(
                RpcStatus::UnsupportedMediaType,
                "procedure does not accept HTML form submissions",
            ));
        }

        let principal = self.resolve_principal(&parts.headers).await?;
        Ok((entry_idx, principal, core::mem::take(&mut parts.headers)))
    }

    pub(crate) async fn preflight_form_parts(
        &self,
        parts: &mut http::request::Parts,
        route_idx: usize,
        route: &FormRoute,
    ) -> Result<PreparedRequest<U>, PreflightError> {
        let (entry_idx, principal, headers) = self.preflight_form_route(parts, route).await?;
        Ok(PreparedRequest {
            server_id: self.inner.server_id,
            kind: PreparedKind::Form {
                entry_idx,
                route_idx,
                principal,
                headers,
            },
        })
    }

    #[inline]
    fn form_protocol_err(&self, status: RpcStatus, message: &str) -> FormOutcome {
        FormOutcome::ProtocolError(Box::new(self.protocol_error_response(status, message)))
    }

    /// Executes a [`PreparedRequest`] previously validated by [`Self::preflight_request`] for a
    /// registered [`FormRoute`], returning the typed [`FormOutcome`].
    pub async fn execute_prepared_form(
        &self,
        prepared: PreparedRequest<U>,
        body: Bytes,
    ) -> FormOutcome {
        if prepared.server_id != self.inner.server_id {
            return self.form_protocol_err(
                RpcStatus::Internal,
                "PreparedRequest does not belong to this Server instance",
            );
        }
        if body.len() > self.inner.config.max_body_bytes {
            return self.form_protocol_err(
                RpcStatus::PayloadTooLarge,
                "form body exceeds configured max_body_bytes",
            );
        }
        let PreparedKind::Form {
            entry_idx,
            route_idx,
            principal,
            headers,
        } = prepared.kind
        else {
            return self
                .form_protocol_err(RpcStatus::Internal, "PreparedRequest is not a FormRoute");
        };
        self.execute_prepared_form_fields(entry_idx, route_idx, principal, headers, body)
            .await
    }

    pub(crate) async fn execute_prepared_form_fields(
        &self,
        entry_idx: usize,
        route_idx: usize,
        principal: U,
        headers: HeaderMap,
        body: Bytes,
    ) -> FormOutcome {
        let Some(route) = self.inner.config.form_routes.get(route_idx) else {
            return self
                .form_protocol_err(RpcStatus::Internal, "invalid prepared form route index");
        };
        self.execute_form_entry(
            entry_idx,
            principal,
            headers,
            body,
            route.success_redirect(),
        )
        .await
    }

    /// Executes a progressive 0-JS HTML `<form method="post">` submission for a validated
    /// [`FormRoute`] and returns a typed [`FormOutcome`] (preserving submitted [`FormPairs`] +
    /// [`nativeview_rpc::FieldErrors`] for SSR HTML re-rendering).
    pub async fn execute_form_action(&self, route: &FormRoute, req: Request<Bytes>) -> FormOutcome {
        let (mut parts, body) = req.into_parts();
        let (entry_idx, principal, headers) =
            match self.preflight_form_route(&mut parts, route).await {
                Ok(v) => v,
                Err(err) => {
                    return FormOutcome::ProtocolError(Box::new(err.into_response_with_sanitizer(
                        self.inner.config.error_sanitizer.as_ref(),
                    )));
                }
            };
        if body.len() > self.inner.config.max_body_bytes {
            return self.form_protocol_err(
                RpcStatus::PayloadTooLarge,
                "form body exceeds configured max_body_bytes",
            );
        }
        self.execute_form_entry(
            entry_idx,
            principal,
            headers,
            body,
            route.success_redirect(),
        )
        .await
    }

    async fn execute_form_entry(
        &self,
        entry_idx: usize,
        principal: U,
        headers: HeaderMap,
        body: Bytes,
        success_redirect: &str,
    ) -> FormOutcome {
        let Ok(body_str) = core::str::from_utf8(&body) else {
            return self
                .form_protocol_err(RpcStatus::InvalidArgument, "form body is not valid UTF-8");
        };
        let form =
            match FormPairs::from_urlencoded_limited(body_str, self.inner.config.max_form_fields) {
                Ok(f) => f,
                Err(msg) => return self.form_protocol_err(RpcStatus::PayloadTooLarge, msg),
            };
        let Some(entry) = self.inner.registry.entry_get(entry_idx) else {
            return self
                .form_protocol_err(RpcStatus::Internal, "invalid prepared form entry index");
        };
        let cx = Cx::new(
            self.inner.state.clone(),
            principal,
            headers,
            TagCollector::active(),
        );
        let response = cx.response.clone();
        let Some(fut) = entry.call_form(cx, form) else {
            return self.form_protocol_err(
                RpcStatus::UnsupportedMediaType,
                "procedure does not accept HTML form submissions",
            );
        };
        match fut.await {
            FormHandlerOutcome::Ok { invalidated } => {
                self.fire_invalidation_hook(&invalidated);
                FormOutcome::Redirect {
                    location: success_redirect.to_owned(),
                    edits: response.finish(),
                    invalidated,
                }
            }
            FormHandlerOutcome::FormDecodeErr { errors, form } => {
                FormOutcome::ValidationFailed { errors, form }
            }
            FormHandlerOutcome::DomainErr { status, body } => FormOutcome::DomainError {
                status,
                body,
                edits: response.finish(),
            },
            FormHandlerOutcome::EncodeFailure(err) => {
                self.form_protocol_err(RpcStatus::Internal, &err.to_string())
            }
        }
    }
}
