//! Container API handler for terminal snapshots: `post` admits ingress, checks headers,
//! authenticates the requester and returns the rendered snapshot as JSON.
//! Failures are audited through `TerminalSnapshotAuditGuard` and mapped by `error_response`.
//! Snapshot capture itself lives in `crate::pty::terminal_snapshot`, not here.

use std::net::SocketAddr;
use std::sync::Arc;

use axum::body::{to_bytes, Body};
use axum::extract::{ConnectInfo, OriginalUri, State};
use axum::http::{header, HeaderMap, HeaderName, Request, StatusCode};
use axum::response::Response;
use terminal_snapshot_renderer::{
    decode_bounded, to_ascii_json, TerminalSnapshotReasonCode, MAX_REQUEST_BYTES,
};

use crate::api::auth::{FreshRegistryError, SCOPE_TERMINAL_SNAPSHOT};
use crate::api::identity::{BoundContainerCoordinatorError, InitialApiCredentialProof};
use crate::api::schema::{TerminalSnapshotApiError, TerminalSnapshotApiRequest};
use crate::api::state::ApiState;
use crate::pty::terminal_snapshot::{
    TerminalSnapshotAuditGuard, TerminalSnapshotRequesterSelector, TerminalSnapshotServiceContext,
    TerminalSnapshotServiceRequest, TerminalSnapshotSourcePlane,
};

pub async fn post(
    State(state): State<ApiState>,
    ConnectInfo(address): ConnectInfo<SocketAddr>,
    OriginalUri(uri): OriginalUri,
    request: Request<Body>,
) -> Response {
    let audit =
        TerminalSnapshotAuditGuard::pre_admission(TerminalSnapshotSourcePlane::ContainerApi);
    let response = crate::logging::catch_payload_future(post_inner(
        state,
        address,
        uri,
        request,
        audit.clone(),
    ))
    .await;
    match response {
        Ok(Ok(response)) => response,
        Ok(Err(reason)) => {
            audit.finalize_failure(reason);
            error_response(reason)
        }
        Err(_) => {
            log::error!("[terminal-snapshot] stage=api_task code=internal");
            audit.finalize_failure(TerminalSnapshotReasonCode::Internal);
            error_response(TerminalSnapshotReasonCode::Internal)
        }
    }
}

async fn post_inner(
    state: ApiState,
    address: SocketAddr,
    uri: axum::http::Uri,
    request: Request<Body>,
    audit: TerminalSnapshotAuditGuard,
) -> Result<Response, TerminalSnapshotReasonCode> {
    let snapshot_state = state
        .resources
        .snapshot_state()
        .ok_or(TerminalSnapshotReasonCode::ServiceUnavailable)?;
    let ingress = snapshot_state.try_admit_ingress(format!("api:{}", address.ip()))?;
    if uri.query().is_some() {
        return Err(TerminalSnapshotReasonCode::InvalidRequest);
    }
    let (parts, body) = request.into_parts();
    validate_request_headers(&parts.headers)?;
    let authority = authenticate_requester(&state, address, &parts.headers).await?;

    let context = service_context(&state)?;
    let admission = snapshot_state
        .pre_admit_requester(
            &context,
            TerminalSnapshotRequesterSelector::ApiSession(authority.session_id),
            TerminalSnapshotSourcePlane::ContainerApi,
            None,
            audit.clone(),
        )
        .await?;
    let deadline = admission.deadline();
    drop(ingress);

    let service_request = decode_service_request(&parts.headers, body, deadline).await?;
    let prepared = snapshot_state
        .prepare_with_admission(admission, service_request)
        .await?;
    let (payload, finalization) = prepared.into_parts();
    let response_bytes = finalization.build_api_response(payload).await?;
    #[cfg(test)]
    snapshot_state.run_api_after_response_bytes_hook().await;
    let disclosure = finalization.revalidate_api().await?;
    #[cfg(test)]
    snapshot_state.run_api_final_handoff_hook().await;

    // Every source-plane byte and awaited authority check is complete. The
    // fresh registry guard, synchronous runtime proof, immutable response
    // construction, and audit finalization are the sole final handoff.
    let remaining = disclosure.remaining()?;
    let final_guard = match tokio::time::timeout(
        remaining,
        state.store.load_active_binding_fresh_offloaded(
            authority.client_id.clone(),
            authority.credential_generation.clone(),
            SCOPE_TERMINAL_SNAPSHOT,
        ),
    )
    .await
    {
        Err(_) => {
            disclosure.finalize_failure(TerminalSnapshotReasonCode::SnapshotTimeout);
            return Err(TerminalSnapshotReasonCode::SnapshotTimeout);
        }
        Ok(Ok(Some(guard))) => guard,
        Ok(Ok(None)) => {
            disclosure.finalize_failure(TerminalSnapshotReasonCode::AuthorityChanged);
            return Err(TerminalSnapshotReasonCode::AuthorityChanged);
        }
        Ok(Err(_)) => {
            disclosure.finalize_failure(TerminalSnapshotReasonCode::ServiceUnavailable);
            return Err(TerminalSnapshotReasonCode::ServiceUnavailable);
        }
    };
    if let Err(reason) = disclosure.ensure_handoff() {
        let response = error_response(reason);
        drop(final_guard);
        disclosure.finalize_failure(reason);
        return Ok(response);
    }
    let authorized = crate::api::identity::verify_final_bound_container_coordinator(
        &state,
        &authority,
        &final_guard,
    );
    let response = if authorized {
        json_response(StatusCode::OK, response_bytes)
    } else {
        error_response(TerminalSnapshotReasonCode::AuthorityChanged)
    };
    drop(final_guard);
    if authorized {
        #[cfg(test)]
        snapshot_state.record_api_success_handoff();
        disclosure.finalize_success();
    } else {
        disclosure.finalize_failure(TerminalSnapshotReasonCode::AuthorityChanged);
    }
    Ok(response)
}

async fn authenticate_requester(
    state: &ApiState,
    address: SocketAddr,
    headers: &HeaderMap,
) -> Result<crate::api::identity::VerifiedBoundContainerCoordinator, TerminalSnapshotReasonCode> {
    state
        .lockout
        .check(address.ip())
        .map_err(|_| TerminalSnapshotReasonCode::RateLimited)?;
    let bearer = match crate::api::handlers::bearer_token_strict(headers) {
        Ok(token) => token,
        Err(_) => {
            state
                .lockout
                .record_failure(address.ip())
                .map_err(|_| TerminalSnapshotReasonCode::ServiceUnavailable)?;
            return Err(TerminalSnapshotReasonCode::RequesterUnavailable);
        }
    };
    let fresh = match state
        .store
        .authenticate_privileged_fresh_offloaded(bearer)
        .await
    {
        Ok(Some(guard)) => guard,
        Ok(None) => {
            state
                .lockout
                .record_failure(address.ip())
                .map_err(|_| TerminalSnapshotReasonCode::ServiceUnavailable)?;
            return Err(TerminalSnapshotReasonCode::RequesterUnavailable);
        }
        Err(FreshRegistryError::Contended | FreshRegistryError::Internal) => {
            return Err(TerminalSnapshotReasonCode::ServiceUnavailable)
        }
    };
    state
        .lockout
        .record_success(address.ip())
        .map_err(|_| TerminalSnapshotReasonCode::ServiceUnavailable)?;
    if !fresh.client.has_scope(SCOPE_TERMINAL_SNAPSHOT)
        || fresh.client.bound_session_id.is_none()
        || fresh.client.credential_generation.is_none()
    {
        return Err(TerminalSnapshotReasonCode::NotAuthorized);
    }
    let proof =
        InitialApiCredentialProof::from_fresh_guard(fresh).map_err(map_bound_authority_error)?;
    crate::api::identity::verify_live_bound_container_coordinator(state, proof)
        .await
        .map_err(map_bound_authority_error)
}

fn service_context(
    state: &ApiState,
) -> Result<TerminalSnapshotServiceContext, TerminalSnapshotReasonCode> {
    let settings = state
        .resources
        .try_settings()
        .ok_or(TerminalSnapshotReasonCode::ServiceUnavailable)?;
    let restore = state
        .resources
        .restore_flag()
        .ok_or(TerminalSnapshotReasonCode::ServiceUnavailable)?;
    let purge = state
        .resources
        .purge_guard()
        .ok_or(TerminalSnapshotReasonCode::ServiceUnavailable)?;
    Ok(TerminalSnapshotServiceContext {
        session_manager: Arc::clone(&state.session_mgr),
        pty_manager: Arc::clone(&state.pty_mgr),
        settings,
        restore,
        purge,
    })
}

async fn decode_service_request(
    headers: &HeaderMap,
    body: Body,
    deadline: std::time::Instant,
) -> Result<TerminalSnapshotServiceRequest, TerminalSnapshotReasonCode> {
    let claimed_length = parse_content_length(headers)?;
    let bytes = collect_request_body(body, deadline).await?;
    if claimed_length.is_some_and(|length| length != bytes.len()) {
        return Err(TerminalSnapshotReasonCode::InvalidRequest);
    }
    let request: TerminalSnapshotApiRequest = decode_bounded(&bytes, MAX_REQUEST_BYTES)
        .map_err(|_| TerminalSnapshotReasonCode::InvalidRequest)?;
    request
        .validate()
        .map_err(|_| TerminalSnapshotReasonCode::InvalidRequest)?;
    Ok(TerminalSnapshotServiceRequest {
        request_id: terminal_snapshot_renderer::validate_uuid(&request.request_id, Some(4))
            .map_err(|_| TerminalSnapshotReasonCode::InvalidRequest)?,
        target: request.to,
        format: request.format,
        source_plane: TerminalSnapshotSourcePlane::ContainerApi,
        host_authorization_deadline: None,
    })
}

async fn collect_request_body(
    body: Body,
    deadline: std::time::Instant,
) -> Result<axum::body::Bytes, TerminalSnapshotReasonCode> {
    let remaining = deadline
        .checked_duration_since(std::time::Instant::now())
        .ok_or(TerminalSnapshotReasonCode::SnapshotTimeout)?;
    tokio::time::timeout(remaining, to_bytes(body, MAX_REQUEST_BYTES))
        .await
        .map_err(|_| TerminalSnapshotReasonCode::SnapshotTimeout)?
        .map_err(|_| TerminalSnapshotReasonCode::InvalidRequest)
}

fn map_bound_authority_error(error: BoundContainerCoordinatorError) -> TerminalSnapshotReasonCode {
    match error {
        BoundContainerCoordinatorError::Unbound
        | BoundContainerCoordinatorError::NotCoordinator => {
            TerminalSnapshotReasonCode::NotAuthorized
        }
        BoundContainerCoordinatorError::Stale | BoundContainerCoordinatorError::BindingMismatch => {
            TerminalSnapshotReasonCode::RequesterUnavailable
        }
        BoundContainerCoordinatorError::Internal => TerminalSnapshotReasonCode::ServiceUnavailable,
    }
}

fn exactly_one_header(
    headers: &HeaderMap,
    name: HeaderName,
) -> Result<Option<&str>, TerminalSnapshotReasonCode> {
    let values: Vec<_> = headers.get_all(name).iter().collect();
    match values.as_slice() {
        [] => Ok(None),
        [value] => value
            .to_str()
            .map(Some)
            .map_err(|_| TerminalSnapshotReasonCode::InvalidRequest),
        _ => Err(TerminalSnapshotReasonCode::InvalidRequest),
    }
}

fn validate_request_headers(headers: &HeaderMap) -> Result<(), TerminalSnapshotReasonCode> {
    exactly_one_header(headers, header::AUTHORIZATION)?
        .ok_or(TerminalSnapshotReasonCode::RequesterUnavailable)?;
    let content_type = exactly_one_header(headers, header::CONTENT_TYPE)?
        .ok_or(TerminalSnapshotReasonCode::InvalidRequest)?;
    let mut content_type_parts = content_type.split(';');
    let media_type = content_type_parts.next().unwrap_or("").trim();
    let parameter = content_type_parts.next().map(str::trim);
    if !media_type.eq_ignore_ascii_case("application/json")
        || content_type_parts.next().is_some()
        || parameter.is_some_and(|value| !value.eq_ignore_ascii_case("charset=utf-8"))
    {
        return Err(TerminalSnapshotReasonCode::InvalidRequest);
    }
    if let Some(encoding) = exactly_one_header(headers, header::CONTENT_ENCODING)? {
        if !encoding.eq_ignore_ascii_case("identity") {
            return Err(TerminalSnapshotReasonCode::InvalidRequest);
        }
    }
    exactly_one_header(headers, header::CONTENT_LENGTH)?;
    Ok(())
}

fn parse_content_length(headers: &HeaderMap) -> Result<Option<usize>, TerminalSnapshotReasonCode> {
    exactly_one_header(headers, header::CONTENT_LENGTH)?
        .map(|value| {
            value
                .parse::<usize>()
                .ok()
                .filter(|length| *length <= MAX_REQUEST_BYTES)
                .ok_or(TerminalSnapshotReasonCode::InvalidRequest)
        })
        .transpose()
}

fn error_response(reason: TerminalSnapshotReasonCode) -> Response {
    let status = reason
        .http_status()
        .and_then(|status| StatusCode::from_u16(status).ok())
        .unwrap_or(StatusCode::INTERNAL_SERVER_ERROR);
    let envelope = TerminalSnapshotApiError::new(reason);
    let bytes = to_ascii_json(&envelope, terminal_snapshot_renderer::MAX_ERROR_BYTES)
        .unwrap_or_else(|_| {
            b"{\"apiVersion\":\"1\",\"error\":\"internal\",\
                \"detail\":\"An internal terminal snapshot invariant failed.\"}"
                .to_vec()
        });
    json_response(status, bytes)
}

fn json_response(status: StatusCode, bytes: Vec<u8>) -> Response {
    let mut response = Response::new(Body::from(bytes));
    *response.status_mut() = status;
    let headers = response.headers_mut();
    headers.insert(
        header::CONTENT_TYPE,
        header::HeaderValue::from_static("application/json; charset=utf-8"),
    );
    headers.insert(
        header::CACHE_CONTROL,
        header::HeaderValue::from_static("no-store"),
    );
    headers.insert(header::PRAGMA, header::HeaderValue::from_static("no-cache"));
    response
}

#[cfg(test)]
mod tests;
