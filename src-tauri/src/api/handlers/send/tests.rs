use super::*;

#[test]
fn issue_3081_archive_failure_preserves_durable_queue_and_response() {
    let temp = tempfile::tempdir().unwrap();
    let room = temp.path().join(".ac/wg-1-team");
    let replica = room.join("__agent_a");
    let messaging = room.join("messaging");
    std::fs::create_dir_all(&replica).unwrap();
    std::fs::create_dir_all(&messaging).unwrap();
    std::fs::write(temp.path().join(".ac/message-archive"), b"blocked").unwrap();
    let name = "20261017-000000-wg1-a-to-wg1-b-snapshot.md";
    std::fs::write(messaging.join(name), b"\xef\xbb\xbfhello\r\n").unwrap();
    let req: SendRequest = serde_json::from_value(serde_json::json!({
        "apiVersion":"1", "opId":"archive-op", "to":"proj:wg-1-team/b", "message":{"send":name}
    }))
    .unwrap();
    let payload = extract_payload(replica.to_str().unwrap(), &req).unwrap();
    assert!(payload
        .archive_warning
        .as_ref()
        .unwrap()
        .contains("Message archive warning"));
    assert_eq!(payload.body.as_bytes(), b"\xef\xbb\xbfhello\r\n");
    let store =
        crate::api::message_store::MessageStore::open(temp.path().join("queue.sqlite")).unwrap();
    let result = store
        .enqueue(EnqueueRequest {
            sender_fqn: "proj:wg-1-team/a".into(),
            target_fqn: req.to.clone(),
            op_id: req.op_id.clone(),
            content_type: DEFAULT_CONTENT_TYPE.into(),
            body: payload.body,
            source_plane: payload.source_plane,
            source_ref: payload.source_ref,
        })
        .unwrap();
    let (status, response) = queued_response(
        &result.op_id,
        &result.target_fqn,
        &result.message_id,
        payload.archive_warning,
    );
    assert_eq!(status, StatusCode::ACCEPTED);
    assert_eq!(response.status, "queued");
    assert_eq!(response.op_id, req.op_id);
    assert_eq!(response.to, req.to);
    assert!(!response.message_id.is_empty());
    assert!(response.detail.unwrap().contains("Message archive warning"));
}

#[test]
fn issue_3081_inline_and_enqueue_errors_keep_their_contract() {
    let req: SendRequest = serde_json::from_str(
        r#"{"apiVersion":"1","opId":"inline","to":"proj/a","message":{"inline":"body"}}"#,
    )
    .unwrap();
    let payload = extract_payload("unused", &req).unwrap();
    assert!(payload.archive_warning.is_none());
    assert!(
        queued_response("inline", "proj/a", "id", payload.archive_warning)
            .1
            .detail
            .is_none()
    );
    let error = store_error_with_archive_warning(
        MessageStoreError::BodyTooLarge,
        Some("Message archive warning: conflict"),
    );
    assert_eq!(error.status(), StatusCode::PAYLOAD_TOO_LARGE);
    match error {
        ApiError::PayloadTooLarge(detail) => {
            assert!(detail.contains("inline cap"));
            assert!(detail.contains("archive warning"));
        }
        other => panic!("unexpected error: {other:?}"),
    }
}

#[test]
fn extract_payload_accepts_inline() {
    let req: SendRequest = serde_json::from_str(
        r#"{"apiVersion":"1","opId":"o","to":"proj/agent","message":{"inline":"hello"}}"#,
    )
    .unwrap();

    let payload = extract_payload("unused", &req).unwrap();

    assert_eq!(payload.body, "hello");
    assert_eq!(payload.source_plane, "api_inline");
    assert_eq!(payload.source_ref, None);
}

#[test]
fn extract_payload_rejects_both_send_and_inline() {
    let req: SendRequest =
        serde_json::from_str(include_str!("tests/fixtures/send-and-inline.json")).unwrap();

    let err = extract_payload("unused", &req).unwrap_err();

    assert_eq!(err.status(), StatusCode::BAD_REQUEST);
}

#[test]
fn extract_payload_rejects_oversize_inline_with_413() {
    let req = SendRequest {
        api_version: crate::api::schema::API_VERSION.to_string(),
        op_id: "o".to_string(),
        to: "proj/agent".to_string(),
        message: crate::api::schema::SendMessage {
            send: None,
            inline: Some("x".repeat(INLINE_BODY_MAX_BYTES + 1)),
            content_type: None,
        },
    };

    let err = extract_payload("unused", &req).unwrap_err();

    assert_eq!(err.status(), StatusCode::PAYLOAD_TOO_LARGE);
}

const VALID_TOKEN: &str = "send-valid-test-token";
const WRONG_SCOPE_TOKEN: &str = "peers-only-test-token";

struct NoopBackend;

impl crate::pty::backend::PtyBackend for NoopBackend {
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }

    fn spawn(
        &self,
        _: crate::pty::backend::BackendSpawnSpec,
    ) -> futures::future::BoxFuture<'_, Result<(), crate::errors::AppError>> {
        Box::pin(async { Ok(()) })
    }

    fn write(
        &self,
        _: &crate::pty::input_route::BackendWriteAuthority,
        _: uuid::Uuid,
        _: &[u8],
    ) -> Result<(), crate::errors::AppError> {
        Ok(())
    }

    fn resize(&self, _: uuid::Uuid, _: u16, _: u16) -> Result<(), crate::errors::AppError> {
        Ok(())
    }

    fn kill(&self, _: uuid::Uuid) -> Result<(), crate::errors::AppError> {
        Ok(())
    }

    fn has_session(&self, _: uuid::Uuid) -> bool {
        false
    }

    fn get_screen_snapshot(&self, _: uuid::Uuid) -> Option<crate::pty::output::PtyScreenSnapshot> {
        None
    }

    fn get_pty_size(&self, _: uuid::Uuid) -> Option<(u16, u16)> {
        None
    }

    fn get_screen_rows(&self, _: uuid::Uuid) -> crate::pty::context_scrape::ScreenRowsRead {
        crate::pty::context_scrape::ScreenRowsRead::SessionOver
    }

    fn register_response_watcher(&self, _: uuid::Uuid, _: String, _: std::path::PathBuf) {}

    fn terminate_job_for_session(&self, _: uuid::Uuid) -> bool {
        false
    }

    fn kill_all_jobs(&self) -> (usize, usize) {
        (0, 0)
    }
}

struct FakeApiResources {
    settings: crate::config::settings::SettingsState,
}

impl crate::api::actuation::ApiSendSettings for FakeApiResources {
    fn api_send_settings(&self) -> crate::config::settings::SettingsState {
        self.settings.clone()
    }
}

impl crate::session::warnings::SessionWarningEvents for FakeApiResources {
    fn session_warning(&self, _: crate::session::warnings::SessionWarning) {}
}

impl crate::api::state::ApiRequestResources for FakeApiResources {
    fn required_settings(&self) -> crate::config::settings::SettingsState {
        self.settings.clone()
    }

    fn try_settings(&self) -> Option<crate::config::settings::SettingsState> {
        Some(self.settings.clone())
    }

    fn snapshot_state(
        &self,
    ) -> Option<std::sync::Arc<crate::pty::terminal_snapshot::TerminalSnapshotState>> {
        None
    }

    fn restore_flag(&self) -> Option<std::sync::Arc<crate::app_state::RestoreInProgress>> {
        None
    }

    fn purge_guard(&self) -> Option<std::sync::Arc<crate::session::purge_guard::PurgeGuard>> {
        None
    }
}

struct SendTestFixture {
    _temp: tempfile::TempDir,
    state: ApiState,
}

impl SendTestFixture {
    fn new(lockout: crate::api::auth::FailedAuthLockout) -> Self {
        use std::sync::{Arc, Mutex};

        let temp = tempfile::tempdir().unwrap();
        let bound_root = temp.path().join("proj/.ac/room-1-team/__agent_sender");
        std::fs::create_dir_all(&bound_root).unwrap();
        let registry_path = temp.path().join(crate::api::auth::REGISTRY_FILENAME);
        let root_str = bound_root.to_str().unwrap().to_string();

        crate::api::auth::mint(
            &registry_path,
            crate::api::auth::MintRequest {
                client_id: "send-client".to_string(),
                secret: VALID_TOKEN.to_string(),
                label: "test-send".to_string(),
                bound_root: root_str.clone(),
                bound_fqn: "proj:room-1-team/sender".to_string(),
                scopes: vec![SCOPE_SEND.to_string()],
                issued_at: "2026-01-01T00:00:00Z".to_string(),
                expires_at: None,
                bound_session_id: None,
                credential_generation: None,
            },
        )
        .unwrap();

        crate::api::auth::mint(
            &registry_path,
            crate::api::auth::MintRequest {
                client_id: "peers-client".to_string(),
                secret: WRONG_SCOPE_TOKEN.to_string(),
                label: "test-peers".to_string(),
                bound_root: root_str,
                bound_fqn: "proj:room-1-team/sender".to_string(),
                scopes: vec![crate::api::auth::SCOPE_LIST_PEERS.to_string()],
                issued_at: "2026-01-01T00:00:00Z".to_string(),
                expires_at: None,
                bound_session_id: None,
                credential_generation: None,
            },
        )
        .unwrap();

        let state = ApiState {
            window_screenshot_limiter: Arc::new(crate::api::state::WindowScreenshotLimiter::new()),
            store: Arc::new(crate::api::auth::ApiClientStore::new(registry_path)),
            message_store: Arc::new(
                crate::api::message_store::MessageStore::open(temp.path().join("queue.sqlite"))
                    .unwrap(),
            ),
            lockout: Arc::new(lockout),
            resources: Arc::new(FakeApiResources {
                settings: crate::config::settings::new_settings_state(
                    crate::config::settings::AppSettings::default(),
                ),
            }),
            session_mgr: Arc::new(tokio::sync::RwLock::new(
                crate::session::manager::SessionManager::new(),
            )),
            pty_mgr: Arc::new(Mutex::new(crate::pty::manager::PtyManager::new_for_test(
                Arc::new(NoopBackend),
            ))),
        };
        Self { _temp: temp, state }
    }
}

struct MountedRouter {
    addr: SocketAddr,
    task: tokio::task::JoinHandle<()>,
}

impl Drop for MountedRouter {
    fn drop(&mut self) {
        self.task.abort();
    }
}

async fn mount_router(state: ApiState) -> MountedRouter {
    let listener = tokio::net::TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, 0))
        .await
        .unwrap();
    let addr = listener.local_addr().unwrap();
    let router = crate::api::build_router(state);
    let task = tokio::spawn(async move {
        let _ = axum::serve(
            listener,
            router.into_make_service_with_connect_info::<SocketAddr>(),
        )
        .await;
    });
    MountedRouter { addr, task }
}

fn auth_headers(token: Option<&str>) -> HeaderMap {
    let mut headers = HeaderMap::new();
    if let Some(token) = token {
        headers.insert(
            axum::http::header::AUTHORIZATION,
            format!("Bearer {token}").parse().unwrap(),
        );
    }
    headers
}

fn tracking_body(
    chunks: Vec<Result<axum::body::Bytes, std::io::Error>>,
) -> (Body, std::sync::Arc<std::sync::atomic::AtomicUsize>) {
    use std::collections::VecDeque;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Arc;

    let polls = Arc::new(AtomicUsize::new(0));
    let polls_clone = Arc::clone(&polls);
    let mut queue: VecDeque<_> = chunks.into_iter().collect();
    let stream = futures_util::stream::poll_fn(move |_cx| {
        polls_clone.fetch_add(1, Ordering::SeqCst);
        std::task::Poll::Ready(queue.pop_front())
    });
    (Body::from_stream(stream), polls)
}

async fn read_response_json(response: Response) -> (StatusCode, serde_json::Value) {
    let status = response.status();
    let bytes = axum::body::to_bytes(response.into_body(), 16 * 1024)
        .await
        .unwrap();
    let json: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
    (status, json)
}

async fn post_headers_only(
    addr: SocketAddr,
    token: Option<&str>,
    content_length: usize,
) -> (u16, String) {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    let mut stream = tokio::net::TcpStream::connect(addr).await.unwrap();
    let auth_line = token
        .map(|t| format!("Authorization: Bearer {t}\r\n"))
        .unwrap_or_default();
    let head = format!(
        "POST /api/v1/send HTTP/1.1\r\n\
         Host: {addr}\r\n\
         {auth_line}\
         Content-Type: application/json\r\n\
         Content-Length: {content_length}\r\n\
         Connection: close\r\n\r\n"
    );
    stream.write_all(head.as_bytes()).await.unwrap();
    let mut raw = Vec::new();
    let mut bounded = stream.take(16 * 1024);
    tokio::time::timeout(
        std::time::Duration::from_secs(5),
        bounded.read_to_end(&mut raw),
    )
    .await
    .expect("server must respond without waiting for body bytes")
    .unwrap();
    let split = raw
        .windows(4)
        .position(|window| window == b"\r\n\r\n")
        .expect("valid HTTP response head");
    let head_text = std::str::from_utf8(&raw[..split]).unwrap();
    let status_code: u16 = head_text
        .lines()
        .next()
        .unwrap()
        .split_whitespace()
        .nth(1)
        .unwrap()
        .parse()
        .unwrap();
    let body = std::str::from_utf8(&raw[split + 4..]).unwrap().to_string();
    (status_code, body)
}

fn peer_addr() -> ConnectInfo<SocketAddr> {
    ConnectInfo(SocketAddr::new(
        std::net::IpAddr::V4(std::net::Ipv4Addr::LOCALHOST),
        4242,
    ))
}

#[tokio::test]
async fn unauthenticated_invalid_json_returns_401_without_reading_body() {
    use std::sync::atomic::Ordering;

    let fixture = SendTestFixture::new(crate::api::auth::FailedAuthLockout::default());

    for token in [None, Some("invalid-token")] {
        let (body, polls) =
            tracking_body(vec![Ok(axum::body::Bytes::from_static(b"{not-valid-json"))]);
        let resp = handle(
            State(fixture.state.clone()),
            peer_addr(),
            auth_headers(token),
            body,
        )
        .await;
        let (status, json) = read_response_json(resp).await;
        assert_eq!(status, StatusCode::UNAUTHORIZED);
        assert_eq!(json["error"], "unauthorized");
        assert_eq!(
            polls.load(Ordering::SeqCst),
            0,
            "unauthenticated request must not poll body stream"
        );
    }
}

#[tokio::test]
async fn unauthenticated_oversized_body_returns_401_without_reading_body() {
    use std::sync::atomic::Ordering;

    let fixture = SendTestFixture::new(crate::api::auth::FailedAuthLockout::default());

    for token in [None, Some("invalid-token")] {
        let (body, polls) = tracking_body(vec![Ok(axum::body::Bytes::from(vec![
            b'x';
            MAX_BODY_BYTES
                + 1
        ]))]);
        let resp = handle(
            State(fixture.state.clone()),
            peer_addr(),
            auth_headers(token),
            body,
        )
        .await;
        let (status, json) = read_response_json(resp).await;
        assert_eq!(status, StatusCode::UNAUTHORIZED);
        assert_eq!(json["error"], "unauthorized");
        assert_eq!(polls.load(Ordering::SeqCst), 0);
    }

    // Verify through the full router (with DefaultBodyLimit layer), using a
    // Content-Length above both MAX_BODY_BYTES and the router limit, without
    // sending any body bytes.
    let router = mount_router(fixture.state.clone()).await;
    let oversized = crate::phone::types::PTY_INPUT_HOST_ENVELOPE_MAX_BYTES + 1024;
    for token in [None, Some("invalid-token")] {
        let (status, body) = post_headers_only(router.addr, token, oversized).await;
        assert_eq!(status, StatusCode::UNAUTHORIZED.as_u16());
        assert!(body.contains("\"error\":\"unauthorized\""), "body={body}");
    }
}

#[tokio::test]
async fn wrong_scope_token_returns_403_without_reading_body() {
    use std::sync::atomic::Ordering;

    let fixture = SendTestFixture::new(crate::api::auth::FailedAuthLockout::default());
    let (body, polls) = tracking_body(vec![Ok(axum::body::Bytes::from_static(b"{not-valid-json"))]);

    let resp = handle(
        State(fixture.state.clone()),
        peer_addr(),
        auth_headers(Some(WRONG_SCOPE_TOKEN)),
        body,
    )
    .await;
    let (status, json) = read_response_json(resp).await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    assert_eq!(json["error"], "forbidden");
    assert_eq!(polls.load(Ordering::SeqCst), 0);
}

#[tokio::test]
async fn repeated_bad_token_with_bad_or_oversized_body_triggers_lockout() {
    use std::sync::atomic::Ordering;
    use std::time::Duration;

    let lockout = crate::api::auth::FailedAuthLockout::new(
        3,
        Duration::from_secs(10),
        Duration::from_secs(60),
    );
    let fixture = SendTestFixture::new(lockout);
    let router = mount_router(fixture.state.clone()).await;
    let client = reqwest::Client::builder()
        .no_proxy()
        .timeout(Duration::from_secs(5))
        .build()
        .unwrap();
    let url = format!("http://{}/api/v1/send", router.addr);

    // 1: invalid token + invalid JSON -> 401
    let r1 = client
        .post(&url)
        .bearer_auth("wrong-token")
        .body("{not-json")
        .send()
        .await
        .unwrap();
    assert_eq!(r1.status(), StatusCode::UNAUTHORIZED);

    // 2: missing token + invalid JSON -> 401
    let r2 = client.post(&url).body("{still-bad").send().await.unwrap();
    assert_eq!(r2.status(), StatusCode::UNAUTHORIZED);

    // 3: invalid token + oversized Content-Length (> router limit) -> 401 (hits threshold 3)
    let oversized = crate::phone::types::PTY_INPUT_HOST_ENVELOPE_MAX_BYTES + 1024;
    let (s3, b3) = post_headers_only(router.addr, Some("wrong-token"), oversized).await;
    assert_eq!(s3, StatusCode::UNAUTHORIZED.as_u16());
    assert!(b3.contains("\"error\":\"unauthorized\""), "body={b3}");

    // 4: subsequent request from same IP is locked out -> 429
    let r4 = client
        .post(&url)
        .bearer_auth("wrong-token")
        .body("{not-json")
        .send()
        .await
        .unwrap();
    assert_eq!(r4.status(), StatusCode::TOO_MANY_REQUESTS);
    let j4: serde_json::Value = r4.json().await.unwrap();
    assert_eq!(j4["error"], "rate_limited");

    // Locked-out source must also never poll the body stream.
    let (body, polls) = tracking_body(vec![Ok(axum::body::Bytes::from_static(b"{}"))]);
    let resp = handle(
        State(fixture.state.clone()),
        peer_addr(),
        auth_headers(Some(VALID_TOKEN)),
        body,
    )
    .await;
    let (status, json) = read_response_json(resp).await;
    assert_eq!(status, StatusCode::TOO_MANY_REQUESTS);
    assert_eq!(json["error"], "rate_limited");
    assert_eq!(polls.load(Ordering::SeqCst), 0);
}

#[tokio::test]
async fn authenticated_invalid_json_and_unknown_field_return_400() {
    let fixture = SendTestFixture::new(crate::api::auth::FailedAuthLockout::default());
    let router = mount_router(fixture.state.clone()).await;
    let client = reqwest::Client::builder()
        .no_proxy()
        .timeout(std::time::Duration::from_secs(5))
        .build()
        .unwrap();
    let url = format!("http://{}/api/v1/send", router.addr);

    let bad_json = client
        .post(&url)
        .bearer_auth(VALID_TOKEN)
        .body("{not-json")
        .send()
        .await
        .unwrap();
    assert_eq!(bad_json.status(), StatusCode::BAD_REQUEST);
    let bad_json_body: serde_json::Value = bad_json.json().await.unwrap();
    assert_eq!(bad_json_body["error"], "bad_request");

    let unknown_payload = serde_json::json!({
        "apiVersion": "1",
        "opId": "op-1",
        "to": "proj:room-1/b",
        "from": "spoof",
        "message": { "inline": "hi" }
    })
    .to_string();
    let unknown_field = client
        .post(&url)
        .bearer_auth(VALID_TOKEN)
        .body(unknown_payload)
        .send()
        .await
        .unwrap();
    assert_eq!(unknown_field.status(), StatusCode::BAD_REQUEST);
    let unknown_body: serde_json::Value = unknown_field.json().await.unwrap();
    assert_eq!(unknown_body["error"], "bad_request");
}

#[tokio::test]
async fn authenticated_oversized_and_boundary_bodies_preserve_contract() {
    use std::sync::atomic::Ordering;

    let fixture = SendTestFixture::new(crate::api::auth::FailedAuthLockout::default());
    let router = mount_router(fixture.state.clone()).await;
    let router_over = crate::phone::types::PTY_INPUT_HOST_ENVELOPE_MAX_BYTES + 1024;

    // Content-Length above MAX_BODY_BYTES (and also above router limit) -> 413
    for len in [MAX_BODY_BYTES + 1, router_over] {
        let (status, body) = post_headers_only(router.addr, Some(VALID_TOKEN), len).await;
        assert_eq!(status, StatusCode::PAYLOAD_TOO_LARGE.as_u16());
        assert!(
            body.contains("\"error\":\"payload_too_large\""),
            "body={body}"
        );
        assert!(body.contains("request body too large"), "body={body}");
    }

    // Chunked/streaming body (unknown size_hint) stops once MAX_BODY_BYTES is exceeded.
    let chunk = axum::body::Bytes::from(vec![b'a'; 100 * 1024]);
    let (stream_body, polls) = tracking_body(vec![
        Ok(chunk.clone()),
        Ok(chunk.clone()),
        Ok(chunk.clone()),
        Ok(chunk),
    ]);
    let resp = handle(
        State(fixture.state.clone()),
        peer_addr(),
        auth_headers(Some(VALID_TOKEN)),
        stream_body,
    )
    .await;
    let (status, json) = read_response_json(resp).await;
    assert_eq!(status, StatusCode::PAYLOAD_TOO_LARGE);
    assert_eq!(json["error"], "payload_too_large");
    assert_eq!(
        polls.load(Ordering::SeqCst),
        3,
        "stream must stop as soon as MAX_BODY_BYTES is exceeded"
    );

    // Stream I/O failure maps to 400 (not 413).
    let (err_body, _) = tracking_body(vec![Err(std::io::Error::other("broken stream"))]);
    let err_resp = handle(
        State(fixture.state.clone()),
        peer_addr(),
        auth_headers(Some(VALID_TOKEN)),
        err_body,
    )
    .await;
    let (err_status, err_json) = read_response_json(err_resp).await;
    assert_eq!(err_status, StatusCode::BAD_REQUEST);
    assert_eq!(err_json["error"], "bad_request");

    // Exact MAX_BODY_BYTES valid JSON passes body read + JSON parse and reaches routing.
    let root_target = crate::config::root_agent::ROOT_AGENT_SENDER;
    let prefix = serde_json::json!({
        "apiVersion": "1",
        "opId": "op-max",
        "to": root_target,
        "message": { "inline": "ok" }
    })
    .to_string();
    let pad_len = MAX_BODY_BYTES - prefix.len();
    let mut exact = prefix.into_bytes();
    exact.extend(std::iter::repeat_n(b' ', pad_len));
    assert_eq!(exact.len(), MAX_BODY_BYTES);
    let exact_resp = handle(
        State(fixture.state.clone()),
        peer_addr(),
        auth_headers(Some(VALID_TOKEN)),
        Body::from(exact),
    )
    .await;
    let (exact_status, exact_json) = read_response_json(exact_resp).await;
    assert_eq!(exact_status, StatusCode::FORBIDDEN);
    assert_eq!(exact_json["error"], "forbidden");
}
