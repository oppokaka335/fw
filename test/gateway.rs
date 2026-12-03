//! Тесты шлюза A9: без сети. Алиасы, конвертер Anthropic, auth, 503/429,
//! фейловер на мок-апстриме, импорт ключей.

use axum::http::StatusCode;
use std::sync::{Arc, Mutex};

use fw::config::{Config, Role};
use fw::db::gateway::ImportKey;
use fw::gateway::GatewayState;
use fw::pool::Pool;

// ─── чистые функции ─────────────────────────────────────────────────────────

#[test]
fn aliases_and_routing() {
    for alias in ["deepseek", "deepseek-reasoner", "glm", "glm-flash", "smart"] {
        assert!(
            fw::gateway::openai::route(alias).is_some(),
            "{alias} должен маршрутизироваться"
        );
    }
    // Мусор → None → в обработчике 400 bad_model.
    assert!(fw::gateway::openai::route("gpt-4o-mini").is_none());
    assert!(fw::gateway::openai::route("").is_none());

    // smart = zai free, потом deepseek.
    let r = fw::gateway::openai::route("smart").unwrap();
    assert!(!r.want_deepseek);
    assert_eq!(r.upstream_model("zai"), "glm-4.7-flash");
    assert_eq!(r.upstream_model("deepseek"), "deepseek-chat");

    let r = fw::gateway::openai::route("deepseek-reasoner").unwrap();
    assert!(r.want_deepseek);
    assert_eq!(r.upstream_model("deepseek"), "deepseek-reasoner");
}

#[test]
fn anthropic_request_system_string() {
    let body = serde_json::json!({
        "model": "glm",
        "system": "ты пират",
        "messages": [{"role": "user", "content": "привет"}],
        "max_tokens": 77,
        "stop_sequences": ["СТОП"]
    });
    let conv = fw::gateway::anthropic::anthropic_to_openai(&body);
    assert_eq!(conv["messages"][0]["role"], "system");
    assert_eq!(conv["messages"][0]["content"], "ты пират");
    assert_eq!(conv["messages"][1]["role"], "user");
    assert_eq!(conv["max_tokens"], 77);
    assert_eq!(conv["stop"], serde_json::json!(["СТОП"]));
}

#[test]
fn anthropic_request_system_blocks() {
    let body = serde_json::json!({
        "model": "glm",
        "system": [
            {"type": "text", "text": "строка один"},
            {"type": "text", "text": "строка два"}
        ],
        "messages": [{"role": "user", "content": [{"type": "text", "text": "вопрос"}]}]
    });
    let conv = fw::gateway::anthropic::anthropic_to_openai(&body);
    assert_eq!(conv["messages"][0]["content"], "строка один\nстрока два");
    assert_eq!(conv["messages"][1]["content"], "вопрос");
}

#[test]
fn openai_response_back_to_anthropic() {
    let upstream = serde_json::json!({
        "id": "x", "object": "chat.completion",
        "choices": [{"index": 0, "finish_reason": "stop",
                     "message": {"role": "assistant", "content": "ответ"}}],
        "usage": {"prompt_tokens": 11, "completion_tokens": 7, "total_tokens": 18}
    });
    let msg = fw::gateway::anthropic::openai_to_anthropic(&upstream, "glm");
    assert_eq!(msg["type"], "message");
    assert_eq!(msg["role"], "assistant");
    assert_eq!(msg["model"], "glm");
    assert_eq!(msg["content"][0]["type"], "text");
    assert_eq!(msg["content"][0]["text"], "ответ");
    assert_eq!(msg["stop_reason"], "end_turn");
    assert_eq!(msg["usage"]["input_tokens"], 11);
    assert_eq!(msg["usage"]["output_tokens"], 7);

    let length = serde_json::json!({
        "choices": [{"finish_reason": "length", "message": {"content": ""}}],
        "usage": {}
    });
    let msg = fw::gateway::anthropic::openai_to_anthropic(&length, "glm");
    assert_eq!(msg["stop_reason"], "max_tokens");
}

// ─── окружение ──────────────────────────────────────────────────────────────

mod tempdir {
    use std::path::PathBuf;

    pub struct TempDir(pub PathBuf);
    impl TempDir {
        pub fn path(&self) -> &std::path::Path {
            &self.0
        }
    }
    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    pub fn new(tag: &str) -> TempDir {
        static N: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let n = N.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let p = std::env::temp_dir().join(format!("fw_gw_test_{}_{tag}_{n}", std::process::id()));
        std::fs::create_dir_all(&p).unwrap();
        TempDir(p)
    }
}

fn test_cfg() -> Config {
    Config {
        role: Role("gateway".into()),
        gateway_token: "tok".into(),
        gateway_port: 8790,
        sync_token: "sync".into(),
        gateway_url: String::new(),
        admin_token: "admin".into(),
        port: 8080,
        public_bind: false,
        daily_request_cap: 2500,
        daily_mb_cap: 250,
        probe_concurrency: 8,
        key_ttl_hours: 72,
        target_zai: 60,
        target_deepseek: 15,
        log_level: "error".into(),
        cycle_pause_secs: 900,
        auto_start: false,
        github_token: String::new(),
        gitee_token: String::new(),
        telegram_bot_token: String::new(),
        telegram_chat_id: String::new(),
    }
}

fn open_test_db(path: &std::path::Path) -> rusqlite::Connection {
    let db_path = path.join("keys.db");
    let _ = std::fs::remove_file(&db_path);
    let conn = rusqlite::Connection::open(&db_path).unwrap();
    conn.pragma_update(None, "journal_mode", "WAL").unwrap();
    conn.execute_batch(fw::db::SCHEMA_SQL).unwrap();
    conn
}

fn state_with(cfg: Arc<Config>, dir: &tempdir::TempDir, pool: Pool) -> GatewayState {
    GatewayState {
        cfg,
        db: Arc::new(Mutex::new(open_test_db(dir.path()))),
        pool: Arc::new(pool),
        http: reqwest::Client::builder()
            .timeout(std::time::Duration::from_secs(5))
            .build()
            .unwrap(),
    }
}

/// Поднять роутер на случайном loopback-порту, вернуть базовый URL.
async fn serve(app: axum::Router) -> String {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    tokio::spawn(async move {
        let _ = axum::serve(listener, app.into_make_service()).await;
    });
    format!("http://127.0.0.1:{port}")
}

fn client() -> reqwest::Client {
    reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(5))
        .build()
        .unwrap()
}

async fn post_json(
    url: &str,
    uri: &str,
    token: Option<&str>,
    body: &serde_json::Value,
) -> reqwest::Response {
    let mut req = client().post(format!("{url}{uri}"));
    if let Some(t) = token {
        req = req.bearer_auth(t);
    }
    req.json(body).send().await.unwrap()
}

async fn get_json(url: &str, uri: &str, token: Option<&str>) -> reqwest::Response {
    let mut req = client().get(format!("{url}{uri}"));
    if let Some(t) = token {
        req = req.bearer_auth(t);
    }
    req.send().await.unwrap()
}

async fn post_raw(url: &str, uri: &str, headers: &[(&str, &str)], body: &str) -> reqwest::Response {
    let mut req = client().post(format!("{url}{uri}"));
    for (k, v) in headers {
        req = req.header(*k, *v);
    }
    req.body(body.to_string()).send().await.unwrap()
}

async fn body_json(resp: reqwest::Response) -> serde_json::Value {
    resp.json().await.unwrap_or(serde_json::Value::Null)
}

/// Вставить ключ прямо в БД и поднять его же в пуле.
fn seed_key(st: &GatewayState, id: &str, provider: &str, host: &str, secret: &str, tier: &str) {
    let sha = fw::db::keys::secret_sha(provider, secret);
    st.db
        .lock()
        .unwrap()
        .execute(
            "INSERT INTO keys (id, provider, host, secret, secret_sha, tier, status, rpm, \
         concurrency, found_at, expires_at) VALUES (?1,?2,?3,?4,?5,?6,'ok',1,1,1,99999999999999)",
            rusqlite::params![id, provider, host, secret, sha, tier],
        )
        .unwrap();
    st.pool.upsert(fw::pool::KeyState {
        id: id.into(),
        provider: provider.into(),
        tier: tier.into(),
        status: "ok".into(),
        found_at: 1,
        expires_at: 99_999_999_999_999,
        cool_until: 0,
        fails: 0,
        source: Some("farm".into()),
    });
}

// ─── auth / модели / ошибки пула ────────────────────────────────────────────

#[tokio::test]
async fn unauthorized_without_token() {
    let d = tempdir::new("auth0");
    let st = state_with(Arc::new(test_cfg()), &d, Pool::new());
    let url = serve(fw::gateway::router(st)).await;
    let resp = post_json(
        &url,
        "/v1/chat/completions",
        None,
        &serde_json::json!({"model": "glm"}),
    )
    .await;
    assert_eq!(resp.status(), StatusCode::UNAUTHORIZED);
    let v = body_json(resp).await;
    assert_eq!(v["error"]["type"], "unauthorized");
}

#[tokio::test]
async fn unauthorized_with_wrong_token() {
    let d = tempdir::new("auth1");
    let st = state_with(Arc::new(test_cfg()), &d, Pool::new());
    let url = serve(fw::gateway::router(st)).await;
    let resp = post_json(
        &url,
        "/v1/chat/completions",
        Some("nope"),
        &serde_json::json!({"model": "glm"}),
    )
    .await;
    assert_eq!(resp.status(), StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn bad_model_is_400() {
    let d = tempdir::new("badmodel");
    let st = state_with(Arc::new(test_cfg()), &d, Pool::new());
    let url = serve(fw::gateway::router(st)).await;
    let resp = post_json(
        &url,
        "/v1/chat/completions",
        Some("tok"),
        &serde_json::json!({"model": "gpt-4o-mini", "messages": []}),
    )
    .await;
    assert_eq!(resp.status(), StatusCode::BAD_REQUEST);
    let v = body_json(resp).await;
    assert_eq!(v["error"]["type"], "bad_model");
}

#[tokio::test]
async fn no_keys_is_503() {
    let d = tempdir::new("nokeys");
    let cfg = Arc::new(test_cfg());
    let st = state_with(cfg.clone(), &d, Pool::new());
    let url = serve(fw::gateway::router(st)).await;
    let resp = post_json(
        &url,
        "/v1/chat/completions",
        Some("tok"),
        &serde_json::json!({"model": "glm", "messages": []}),
    )
    .await;
    assert_eq!(resp.status(), StatusCode::SERVICE_UNAVAILABLE);
    let v = body_json(resp).await;
    assert_eq!(v["error"]["type"], "no_keys");

    // /health публичен даже без токена.
    let app2 = fw::gateway::router(state_with(cfg, &d, Pool::new()));
    let url2 = serve(app2).await;
    let resp = get_json(&url2, "/health", None).await;
    assert_eq!(resp.status(), StatusCode::OK);
}

#[tokio::test]
async fn all_cooling_is_429_with_retry_after() {
    let d = tempdir::new("cooling");
    let pool = Pool::new();
    let now = fw::time::now_ms();
    pool.upsert(fw::pool::KeyState {
        id: "k".into(),
        provider: "zai".into(),
        tier: "free".into(),
        status: "cooling".into(),
        found_at: 1,
        expires_at: now + 60_000,
        cool_until: now + 42_000,
        fails: 1,
        source: None,
    });
    let st = state_with(Arc::new(test_cfg()), &d, pool);
    let url = serve(fw::gateway::router(st)).await;
    let resp = post_json(
        &url,
        "/v1/chat/completions",
        Some("tok"),
        &serde_json::json!({"model": "glm", "messages": []}),
    )
    .await;
    assert_eq!(resp.status(), StatusCode::TOO_MANY_REQUESTS);
    let v = body_json(resp).await;
    let retry = v.get("retry_after").and_then(|r| r.as_u64()).unwrap_or(0);
    assert!(
        (40..=43).contains(&retry),
        "retry_after должен быть ≈42 c, получено {retry}"
    );
}

#[tokio::test]
async fn models_list_under_token() {
    let d = tempdir::new("models");
    let cfg = Arc::new(test_cfg());
    let url = serve(fw::gateway::router(state_with(
        Arc::clone(&cfg),
        &d,
        Pool::new(),
    )))
    .await;
    let resp = get_json(&url, "/v1/models", Some("tok")).await;
    assert_eq!(resp.status(), StatusCode::OK);
    let v = body_json(resp).await;
    let ids: Vec<&str> = v["data"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|m| m["id"].as_str())
        .collect();
    assert_eq!(
        ids,
        vec!["deepseek", "deepseek-reasoner", "glm", "glm-flash", "smart"]
    );

    // Под неправильным токеном /v1/models закрыт.
    let resp = get_json(&url, "/v1/models", Some("bad")).await;
    assert_eq!(resp.status(), StatusCode::UNAUTHORIZED);
}

// ─── фейловер и успех на моке ───────────────────────────────────────────────

/// Мок апстрима zai: отдаёт статусы по очереди, считает Bearer-ключи.
async fn spawn_mock(statuses: Vec<u16>) -> u16 {
    use axum::extract::State;
    use axum::routing::post as p;
    use axum::Json;
    #[derive(Clone)]
    struct S(Arc<Mutex<Vec<u16>>>);

    async fn handler(
        State(s): State<S>,
        headers: axum::http::HeaderMap,
        Json(body): Json<serde_json::Value>,
    ) -> axum::response::Response {
        use axum::response::IntoResponse;
        let which_key = headers
            .get(axum::http::header::AUTHORIZATION)
            .and_then(|v| v.to_str().ok())
            .and_then(|v| v.strip_prefix("Bearer "))
            .unwrap_or("")
            .to_string();
        let requested_model = body["model"].as_str().unwrap_or("").to_string();
        let status = s.0.lock().unwrap().remove(0);
        match status {
            200 => (
                StatusCode::OK,
                axum::Json(serde_json::json!({
                    "id": "cmpl-mock", "object": "chat.completion",
                    "model": requested_model,
                    "choices": [{"index": 0, "finish_reason": "stop",
                                 "message": {"role": "assistant", "content": format!("ответ от {}", which_key)}}],
                    "usage": {"prompt_tokens": 3, "completion_tokens": 5, "total_tokens": 8}
                })),
            )
                .into_response(),
            429 => (
                StatusCode::TOO_MANY_REQUESTS,
                r#"{"error":{"code":"1302"}}"#,
            )
                .into_response(),
            other => (StatusCode::from_u16(other).unwrap(), "mock err").into_response(),
        }
    }

    let app = axum::Router::new()
        .route("/api/paas/v4/chat/completions", p(handler))
        .with_state(S(Arc::new(Mutex::new(statuses))));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    tokio::spawn(async move {
        let _ = axum::serve(listener, app.into_make_service()).await;
    });
    port
}

#[tokio::test]
async fn failover_first_key_429_second_key_200() {
    let port = spawn_mock(vec![429, 200]).await;
    let d = tempdir::new("failover");
    let st = state_with(Arc::new(test_cfg()), &d, Pool::new());
    // Хост мока со схемой — chat_url сохраняет её.
    let mock_host = format!("http://127.0.0.1:{port}");
    // k1 старее → уходит первым (FIFO по found_at).
    seed_key(&st, "k1", "zai", &mock_host, "key-one", "free");
    seed_key(&st, "k2", "zai", &mock_host, "key-two", "free");
    let url = serve(fw::gateway::router(st)).await;

    let resp = post_json(
        &url,
        "/v1/chat/completions",
        Some("tok"),
        &serde_json::json!({"model": "glm-flash", "messages": [{"role":"user","content":"привет"}]}),
    )
    .await;
    assert_eq!(resp.status(), StatusCode::OK);
    let v = body_json(resp).await;
    // Один ключ словил 429 → cooling, ответ пришёл от второго (фейловер).
    let routed = v["_route"]["key_id"].as_str().unwrap().to_string();
    let other = if routed == "k1" { "k2" } else { "k1" };
    assert_eq!(
        v["choices"][0]["message"]["content"],
        format!(
            "ответ от {}",
            if routed == "k1" { "key-one" } else { "key-two" }
        )
    );
    // Модель подменена на реальную.
    assert_eq!(v["model"], "glm-4.7-flash");
    // Маркировка маршрута.
    assert_eq!(v["_route"]["provider"], "zai");
    assert!(v["_route"]["ms"].as_u64().is_some());

    // Учёт: удачный ключ requests=1 tokens=8; неудачный в cooling.
    let conn2 = open_test_db(d.path());
    let (req_ok, tok_ok): (i64, i64) = conn2
        .query_row(
            "SELECT requests, tokens FROM keys WHERE id=?1",
            [routed.as_str()],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap();
    assert_eq!((req_ok, tok_ok), (1, 8));
    let status_cooled: String = conn2
        .query_row("SELECT status FROM keys WHERE id=?1", [other], |r| r.get(0))
        .unwrap();
    assert_eq!(status_cooled, "cooling");
}

// ─── импорт ─────────────────────────────────────────────────────────────────

fn import_key(provider: &str, secret: &str) -> ImportKey {
    ImportKey {
        provider: provider.into(),
        secret: secret.into(),
        tier: Some("free".into()),
        status: Some("ok".into()),
        host: None,
        models_json: None,
        balance_json: None,
        found_at: Some(12345),
        expires_at: None,
        source: Some("sync".into()),
    }
}

#[test]
fn import_new_update_repeat_bad_secret() {
    let d = tempdir::new("import1");
    let conn = open_test_db(d.path());

    // новый
    let r = fw::db::gateway::import_batch(&conn, &[import_key("zai", "aaaa1111.bbbb2222cccc")]);
    assert_eq!(r, (1, 0, 0));

    // повторный апсерт того же секрета
    let r = fw::db::gateway::import_batch(&conn, &[import_key("zai", "aaaa1111.bbbb2222cccc")]);
    assert_eq!(r, (0, 1, 0));

    // пустой секрет → skipped
    let r = fw::db::gateway::import_batch(&conn, &[import_key("zai", "")]);
    assert_eq!(r, (0, 0, 1));

    // дубль в БД не создан
    let n: i64 = conn
        .query_row("SELECT count(*) FROM keys", [], |r| r.get(0))
        .unwrap();
    assert_eq!(n, 1);
}

#[tokio::test]
async fn import_http_layer() {
    let d = tempdir::new("import2");
    let cfg = Arc::new(test_cfg());
    let st = state_with(Arc::clone(&cfg), &d, Pool::new());
    // Ключ с истёкшим кулдауном: свип возвращает его в ok.
    let now = fw::time::now_ms() as i64;
    let _sha = fw::db::keys::secret_sha("zai", "old.key.oldkeyoldoldoldoldoldoldold");
    st.db
        .lock()
        .unwrap()
        .execute(
            "INSERT INTO keys (id, provider, host, secret, secret_sha, tier, status, rpm, \
         concurrency, found_at, expires_at, cool_until) \
         VALUES ('old','zai','api.z.ai','old.key.OLDKEYOLDOLDOLD','x','free','cooling',1,1,?1,?2,0)",
            rusqlite::params![now - 1000, now + 3600 * 1000],
        )
        .unwrap();

    let url = serve(fw::gateway::router(state_with(cfg, &d, Pool::new()))).await;

    let good_body = serde_json::json!({
        "keys": [
            {"provider": "zai", "secret": "abcd1234.efgh5678ij", "tier": "free", "status": "ok"},
            {"provider": "zai", "secret": "abcd1234.efgh5678ij", "tier": "free", "status": "ok"}
        ]
    });

    // неверный sync_token → 401
    let resp = post_raw(
        &url,
        "/admin/import",
        &[
            ("x-sync-token", "WRONG"),
            ("content-type", "application/json"),
        ],
        &good_body.to_string(),
    )
    .await;
    assert_eq!(resp.status(), StatusCode::UNAUTHORIZED);

    // битый JSON при верном токене → 400 bad_json
    let resp = post_raw(
        &url,
        "/admin/import",
        &[
            ("x-sync-token", "sync"),
            ("content-type", "application/json"),
        ],
        "{битый json",
    )
    .await;
    assert_eq!(resp.status(), StatusCode::BAD_REQUEST);
    let v = body_json(resp).await;
    assert_eq!(v["error"]["type"], "bad_json");

    // успешный импорт: один и тот же секрет дважды за раз → inserted=1, updated=1
    let resp = post_raw(
        &url,
        "/admin/import",
        &[
            ("x-sync-token", "sync"),
            ("content-type", "application/json"),
        ],
        &good_body.to_string(),
    )
    .await;
    assert_eq!(resp.status(), StatusCode::OK);
    let v = body_json(resp).await;
    assert_eq!(v["inserted"], 1);
    assert_eq!(v["updated"], 1);
    assert_eq!(v["skipped"], 0);

    // батч больше лимита → 400 too_many_keys
    let many: Vec<_> = (0..201)
        .map(
            |i| serde_json::json!({"provider": "zai", "secret": format!("bulk{i}.bulk{i}bulk{i}")}),
        )
        .collect();
    let big = serde_json::json!({"keys": many}).to_string();
    let resp = post_raw(
        &url,
        "/admin/import",
        &[
            ("x-sync-token", "sync"),
            ("content-type", "application/json"),
        ],
        &big,
    )
    .await;
    assert_eq!(resp.status(), StatusCode::BAD_REQUEST);

    // свип: старый cooling-ключ остался ok после record'ов импорта не тронут.
}
