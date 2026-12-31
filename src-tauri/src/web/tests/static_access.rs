use super::*;
use futures_util::FutureExt;
use reqwest::{Client, Response as Reply};
use std::path::{Path, PathBuf};

const KEY: &str = "bb5a01e3-68cf-45a8-b627-89f0aaf36920";

struct Site {
    port: u16,
    client: Client,
}

impl Site {
    fn url(&self, path: &str) -> String {
        format!("http://127.0.0.1:{}{path}", self.port)
    }

    fn get(&self, path: &str) -> reqwest::RequestBuilder {
        self.client.get(self.url(path))
    }
}

async fn serve<T, F: Future<Output = T>>(
    dist: Option<PathBuf>,
    check: impl FnOnce(Site) -> F,
) -> T {
    let stop = CancellationToken::new();
    let admission = Arc::new(WebSocketAdmission::new(stop.clone()));
    assert!(admission.open(&crate::shutdown::ShutdownSignal::new()));
    let manager = SessionManager::new();
    manager
        .create_session(
            "sh".into(),
            vec![],
            ".".into(),
            None,
            None,
            vec![],
            false,
            crate::pty::backend::SessionBackendKind::LocalProcess,
        )
        .await
        .unwrap();
    let router = build_router(
        Arc::new(WebAccessToken::new(KEY.into())),
        Arc::new(tokio::sync::RwLock::new(manager)),
        Arc::new(EchoPage),
        WsBroadcaster::new(),
        admission,
        stop.clone(),
        dist,
    );
    let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0))
        .await
        .unwrap();
    let site = Site {
        port: listener.local_addr().unwrap().port(),
        client: Client::builder()
            .no_proxy()
            .redirect(reqwest::redirect::Policy::none())
            .timeout(Duration::from_secs(5))
            .build()
            .unwrap(),
    };
    let shutdown = stop.clone();
    let mut server = tokio::spawn(async move {
        axum::serve(listener, router)
            .with_graceful_shutdown(shutdown.cancelled_owned())
            .await
    });
    let run = std::panic::AssertUnwindSafe(async { check(site).await }).catch_unwind();
    let result = tokio::time::timeout(Duration::from_secs(60), run).await;
    stop.cancel();
    match tokio::time::timeout(Duration::from_secs(5), &mut server).await {
        Ok(join) => join.unwrap().unwrap(),
        Err(_) => {
            server.abort();
            let _ = server.await;
            panic!("server shutdown timed out");
        }
    }
    result
        .unwrap()
        .unwrap_or_else(|panic| std::panic::resume_unwind(panic))
}

fn dist(temp: &Path) -> PathBuf {
    let real = Path::new(env!("CARGO_MANIFEST_DIR")).join("../dist");
    if real.join("index.html").is_file() {
        return real;
    }
    let html = r#"<script src="/app.js"></script><link rel="stylesheet" href="/app.css">"#;
    std::fs::write(temp.join("index.html"), html).unwrap();
    std::fs::write(temp.join("app.js"), "void 0").unwrap();
    std::fs::write(temp.join("app.css"), "body{}").unwrap();
    temp.to_owned()
}

fn assets(html: &str) -> Vec<&str> {
    let paths: Vec<_> = html
        .split('"')
        .filter(|p| p.starts_with('/') && (p.ends_with(".js") || p.ends_with(".css")))
        .collect();
    for ext in [".js", ".css"] {
        assert!(paths.iter().any(|p| p.ends_with(ext)));
    }
    paths
}

fn policy(reply: &Reply, status: u16) {
    assert_eq!(reply.status(), status);
    assert_eq!(reply.headers()["cache-control"], "private, no-store");
    assert_eq!(reply.headers()["referrer-policy"], "no-referrer");
}

async fn denied(request: reqwest::RequestBuilder) {
    let reply = request.send().await.unwrap();
    assert_eq!(reply.status(), 404);
    assert_eq!(reply.headers()["cache-control"], "private, no-store");
    for name in reply.headers().keys() {
        assert!(matches!(
            name.as_str(),
            "date" | "cache-control" | "content-length"
        ));
    }
    assert!(reply.bytes().await.unwrap().is_empty());
}

fn cookie(reply: &Reply) -> String {
    let raw = reply.headers()["set-cookie"].to_str().unwrap();
    assert!(!raw.contains(KEY));
    let pair = raw
        .strip_suffix("; Path=/; HttpOnly; SameSite=Strict")
        .unwrap();
    let (name, value) = pair.split_once('=').unwrap();
    let suffix = name.strip_prefix("sid_").unwrap();
    assert_eq!(suffix.len(), 32);
    for id in [suffix, value] {
        assert_eq!(uuid::Uuid::parse_str(id).unwrap().get_version_num(), 4);
    }
    pair.into()
}

async fn resources(site: &Site, root: &Path, html: &str, sid: &str) {
    for path in assets(html) {
        let reply = site.get(path).header("cookie", sid).send().await.unwrap();
        policy(&reply, 200);
        assert!(!reply.headers().contains_key("set-cookie"));
        let mime = reply.headers()["content-type"].to_str().unwrap();
        if path.ends_with(".js") {
            assert!(mime.contains("javascript"));
        } else {
            assert!(mime.starts_with("text/css"));
        }
        let expected = std::fs::read(root.join(&path[1..])).unwrap();
        assert!(!expected.is_empty());
        assert!(reply.bytes().await.unwrap().as_ref() == expected);
    }
}

async fn window(site: &Site, root: &Path, name: &str, embedded: bool) -> String {
    let clean = format!("/?window={name}&other=1");
    let official = format!("{clean}&remoteToken={KEY}");
    let reply = site.get(&official).send().await.unwrap();
    policy(&reply, 200);
    assert!(reply.headers()["content-type"]
        .to_str()
        .unwrap()
        .starts_with("text/html"));
    let mut sid = cookie(&reply);
    let modified = reply.headers().get("last-modified").cloned();
    let html = reply.text().await.unwrap();
    assert!(html == std::fs::read_to_string(root.join("index.html")).unwrap());
    resources(site, root, &html, &sid).await;
    if !embedded {
        let date = modified.unwrap();
        let reply = site
            .get(&official)
            .header("if-modified-since", date.clone())
            .send()
            .await
            .unwrap();
        policy(&reply, 304);
        sid = cookie(&reply);
        assert!(reply.bytes().await.unwrap().is_empty());
        resources(site, root, &html, &sid).await;
        denied(site.get(&clean).header("if-modified-since", date)).await;
    }
    for path in [&clean, &official] {
        let reply = site.get(path).header("cookie", &sid).send().await.unwrap();
        policy(&reply, 200);
        assert_eq!(
            reply.headers().contains_key("set-cookie"),
            path == &official
        );
        assert!(reply.text().await.unwrap() == html);
    }
    denied(
        site.get(&format!("{clean}&remoteToken=wrong"))
            .header("cookie", &sid),
    )
    .await;
    sid
}

#[tokio::test]
async fn official_links_reload_and_rotate() {
    let temp = tempfile::tempdir().unwrap();
    let root = dist(temp.path());
    let embedded = cfg!(has_embedded_dist) && crate::config::profile::BUILD_PROFILE != "dev";
    let files = &root;
    let old = serve(Some(root.clone()), |site| async move {
        let spa = site
            .get(&format!("/unlisted-view?remoteToken={KEY}"))
            .send()
            .await
            .unwrap();
        policy(&spa, if embedded { 200 } else { 404 });
        let (a, b) = tokio::join!(
            window(&site, files, "browser", embedded),
            window(&site, files, "questions", embedded)
        );
        assert!(a == b);
        policy(
            &site.get("/").header("cookie", &a).send().await.unwrap(),
            200,
        );
        a
    })
    .await;
    serve(Some(root.clone()), |site| async move {
        denied(site.get("/").header("cookie", &old)).await;
        let fresh = site
            .get(&format!("/?remoteToken={KEY}"))
            .header("cookie", old)
            .send()
            .await
            .unwrap();
        policy(&fresh, 200);
        cookie(&fresh);
    })
    .await;
    if !embedded {
        serve(None, |site| async move {
            denied(site.get("/")).await;
            let reply = site
                .get(&format!("/?remoteToken={KEY}"))
                .send()
                .await
                .unwrap();
            policy(&reply, 404);
            assert!(!reply.headers().contains_key("set-cookie"));
        })
        .await;
    }
}

async fn matrix(site: &Site, path: &str, sid: &str, upgrade: bool) {
    let (key, other) = match path {
        "/ws" | "/api/sessions" => ("token", "remoteToken"),
        _ => ("remoteToken", "token"),
    };
    let encoded = key.replace('e', "%65");
    for method in [Method::GET, Method::HEAD, Method::POST, Method::OPTIONS] {
        let request = |query: &str| {
            let url = site.url(&format!("{path}{query}"));
            let req = site.client.request(method.clone(), url);
            if upgrade {
                req.header("connection", "upgrade")
                    .header("upgrade", "websocket")
                    .header("sec-websocket-key", "dGhlIHNhbXBsZSBub25jZQ==")
                    .header("sec-websocket-version", "13")
            } else {
                req
            }
        };
        for query in [
            String::new(),
            format!("?{key}="),
            format!("?{key}=bad"),
            format!("?{other}={KEY}"),
            format!("?{key}=bad&{key}={KEY}"),
            format!("?{key}={KEY}&{key}=bad"),
            format!("?{encoded}={KEY}&{key}={KEY}"),
        ] {
            denied(request(&query)).await;
        }
        denied(request("").header("referer", site.url(&format!("/?remoteToken={KEY}")))).await;
        denied(request("").header("range", "bytes=0-9")).await;
        denied(request("").header("if-none-match", "*")).await;
        denied(request("").header("cookie", "sid_bad=wrong")).await;
        denied(request("").header("cookie", sid).header("cookie", sid)).await;
        denied(request("").header("cookie", format!("{sid}; {sid}"))).await;
        if key == "token" || method == Method::POST || method == Method::OPTIONS {
            denied(request("").header("cookie", sid)).await;
        }
    }
}

#[tokio::test]
async fn uniform_rejection_before_routing() {
    let temp = tempfile::tempdir().unwrap();
    let root = dist(temp.path());
    let html = std::fs::read_to_string(root.join("index.html")).unwrap();
    serve(Some(root), |site| async move {
        let link = site.url(&format!("/?remoteToken={KEY}"));
        let sid = cookie(&site.client.get(&link).send().await.unwrap());
        let head = site.client.head(&link).send().await.unwrap();
        policy(&head, 200);
        assert!(!head.headers().contains_key("set-cookie"));
        let head = site
            .client
            .head(site.url("/"))
            .header("cookie", &sid)
            .send()
            .await
            .unwrap();
        policy(&head, 200);
        assert!(!head.headers().contains_key("set-cookie"));
        for path in [
            "/",
            "/index.html",
            "/favicon.ico",
            "/missing.bin",
            "/spa/route",
            "/%2e%2e%2findex.html",
            "/ws",
            "/ws/",
            "/api/sessions",
            "/api/sessions/",
        ]
        .into_iter()
        .chain(assets(&html))
        {
            matrix(&site, path, &sid, false).await;
        }
        matrix(&site, "/ws", &sid, true).await;
    })
    .await;
}

#[tokio::test]
async fn explicit_token_allows_socket_and_filtered_public_sessions() {
    serve(None, |site| async move {
        let mut socket = ws_connect(site.port, Some(KEY)).await;
        ws_send_text(&mut socket, r#"{"id":1,"cmd":"echo"}"#).await;
        let frame = ws_read_json(&mut socket).await;
        assert_eq!(frame["payload"]["data"], json!({"id":1,"result":"echo"}));
        for (status, count) in [("active", 1), ("idle", 0)] {
            let path = format!("/api/sessions?status={status}&token={KEY}");
            let reply = site.get(&path).send().await.unwrap();
            policy(&reply, 200);
            assert!(!reply.headers().contains_key("set-cookie"));
            assert_eq!(reply.headers()["content-type"], "application/json");
            let body = reply.text().await.unwrap();
            assert!(!body.contains(KEY));
            let rows: Vec<Value> = serde_json::from_str(&body).unwrap();
            assert_eq!(rows.len(), count);
            assert!(rows.iter().all(|row| row.get("token").is_none()));
        }
    })
    .await;
}
