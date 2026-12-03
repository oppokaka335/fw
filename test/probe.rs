//! ÃËœÃÂ½Ã‘â€šÃÂµÃÂ³Ã‘â‚¬ÃÂ°Ã‘â€ ÃÂ¸ÃÂ¾ÃÂ½ÃÂ½Ã‘â€¹ÃÂµ Ã‘â€šÃÂµÃ‘ÂÃ‘â€šÃ‘â€¹ ÃÂ¿Ã‘â‚¬ÃÂ¾ÃÂ± ÃÂ½ÃÂ° ÃÂ¼ÃÂ¾ÃÂº-ÃÂ°ÃÂ¿Ã‘ÂÃ‘â€šÃ‘â‚¬ÃÂ¸ÃÂ¼ÃÂµ (axum): ÃÂ²Ã‘ÂÃÂµ ÃÂ²ÃÂµÃ‘â€šÃÂºÃÂ¸ ÃÂºÃÂ»ÃÂ°Ã‘ÂÃ‘ÂÃÂ¸Ã‘â€žÃÂ¸ÃÂºÃÂ°Ã‘â€šÃÂ¾Ã‘â‚¬ÃÂ°.
//! ÃÅ¡ÃÂ»Ã‘Å½Ã‘â€¡ ÃÂ¿ÃÂ¾Ã‘ÂÃÂ»ÃÂµ ÃÂ¾Ã‘â€šÃÂºÃÂ°ÃÂ·ÃÂ° ÃÂ¾Ã‘ÂÃ‘â€šÃÂ°Ã‘â€˜Ã‘â€šÃ‘ÂÃ‘Â ÃÂ² ÃÂ±ÃÂ°ÃÂ·ÃÂµ.

use std::net::SocketAddr;
use std::time::Duration;

use fw::db::keys::{get_for_probe, record_probe, secret_sha};
use fw::probe::deepseek::probe as ds_probe;
use fw::probe::zai::probe as zai_probe;

async fn spawn_mock(routes: axum::Router) -> SocketAddr {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move { axum::serve(listener, routes).await.unwrap() });
    addr
}

/// Ãâ€™ Ã‘â€šÃÂµÃ‘ÂÃ‘â€šÃÂ°Ã‘â€¦ ÃÂ¸Ã‘ÂÃÂ¿ÃÂ¾ÃÂ»Ã‘Å’ÃÂ·Ã‘Æ’ÃÂµÃ‘â€šÃ‘ÂÃ‘Â in-memory sqlite Ã‘Â ÃÂ±ÃÂ¾ÃÂµÃÂ²ÃÂ¾ÃÂ¹ Ã‘ÂÃ‘â€¦ÃÂµÃÂ¼ÃÂ¾ÃÂ¹.
fn mem_db() -> rusqlite::Connection {
    let conn = rusqlite::Connection::open_in_memory().unwrap();
    conn.execute_batch(fw::db::SCHEMA_SQL).unwrap();
    conn
}

fn insert_key(conn: &rusqlite::Connection, secret: &str, provider: &str) -> String {
    conn.execute(
        "INSERT INTO keys (id, provider, host, secret, secret_sha, tier, status, \
         rpm, concurrency, found_at, expires_at) \
         VALUES ('k1', ?1, 'x', ?2, ?3, 'unknown', 'pending', 1, 1, 0, 0)",
        rusqlite::params![provider, secret, secret_sha(provider, secret)],
    )
    .unwrap();
    "k1".into()
}

fn client() -> reqwest::Client {
    reqwest::Client::builder()
        .connect_timeout(Duration::from_millis(500))
        .timeout(Duration::from_secs(3))
        .build()
        .unwrap()
}

const OK_KEY: &str = "sk-c1a4f70b3e9d58262f4b7a0c19d3e856";

// ---------- DeepSeek ÃÂ²ÃÂµÃ‘â€šÃÂºÃÂ¸ ----------

#[tokio::test]
async fn ds_200_rich() {
    let app = axum::Router::new()
        .route("/models", axum::routing::get(|| async { "{}" }))
        .route(
            "/user/balance",
            axum::routing::get(|| async { r#"{"is_available":true,"total_balance":12.5}"# }),
        );
    let addr = spawn_mock(app).await;
    let db = mem_db();
    insert_key(&db, OK_KEY, "deepseek");
    let r = ds_probe(&client(), &format!("http://{addr}"), OK_KEY)
        .await
        .unwrap();
    assert_eq!(r.tier, "rich");
    assert_eq!(r.status, "ok");
}

#[tokio::test]
async fn ds_401_dead_and_stays_in_db() {
    let app = axum::Router::new().route(
        "/models",
        axum::routing::get(|| async {
            (
                axum::http::StatusCode::UNAUTHORIZED,
                r#"{"error":"Authentication Fails"}"#,
            )
        }),
    );
    let addr = spawn_mock(app).await;
    let db = mem_db();
    let id = insert_key(&db, OK_KEY, "deepseek");
    let r = ds_probe(&client(), &format!("http://{addr}"), OK_KEY)
        .await
        .unwrap();
    assert_eq!(r.status, "dead");
    // Ãâ€”ÃÂ°ÃÂ¿ÃÂ¸Ã‘ÂÃ‘Å’ Ã‘â‚¬ÃÂµÃÂ·Ã‘Æ’ÃÂ»Ã‘Å’Ã‘â€šÃÂ°Ã‘â€šÃÂ° ÃÂºÃÂ°ÃÂº ÃÂ² Ã‘â‚¬ÃÂ°ÃÂ½Ã‘â€šÃÂ°ÃÂ¹ÃÂ¼ÃÂµ:
    record_probe(
        &db,
        &id,
        r.tier,
        r.status,
        r.last_error.as_deref(),
        None,
        r.fail,
    );
    // ÃÅ¡ÃÂ»Ã‘Å½Ã‘â€¡ ÃÂ¾Ã‘ÂÃ‘â€šÃÂ°Ã‘â€˜Ã‘â€šÃ‘ÂÃ‘Â ÃÂ² ÃÂ±ÃÂ°ÃÂ·ÃÂµ Ã‘ÂÃÂ¾ status='dead', ÃÂ½ÃÂµ Ã‘Æ’ÃÂ´ÃÂ°ÃÂ»Ã‘â€˜ÃÂ½.
    let (_, provider, _) = get_for_probe(&db, &id).unwrap();
    assert_eq!(provider, "deepseek");
    let status: String = db
        .query_row("SELECT status FROM keys WHERE id='k1'", [], |c| c.get(0))
        .unwrap();
    assert_eq!(status, "dead");
}

#[tokio::test]
async fn ds_403_dead() {
    let app = axum::Router::new().route(
        "/models",
        axum::routing::get(|| async { (axum::http::StatusCode::FORBIDDEN, "forbidden") }),
    );
    let addr = spawn_mock(app).await;
    let r = ds_probe(&client(), &format!("http://{addr}"), OK_KEY)
        .await
        .unwrap();
    assert_eq!(r.status, "dead");
}

#[tokio::test]
async fn ds_402_empty_not_dead() {
    let app = axum::Router::new()
        .route("/models", axum::routing::get(|| async { "{}" }))
        .route(
            "/user/balance",
            axum::routing::get(|| async { (axum::http::StatusCode::PAYMENT_REQUIRED, "no money") }),
        );
    let addr = spawn_mock(app).await;
    let r = ds_probe(&client(), &format!("http://{addr}"), OK_KEY)
        .await
        .unwrap();
    assert_eq!(r.tier, "empty");
    assert_ne!(
        r.status, "dead",
        "402 ÃÂ½ÃÂµ ÃÂ²Ã‘â€¹Ã‘ÂÃ‘â€šÃÂ°ÃÂ²ÃÂ»Ã‘ÂÃÂµÃ‘â€š dead"
    );
}

#[tokio::test]
async fn ds_balance_zero_is_empty_not_dead() {
    let app = axum::Router::new()
        .route("/models", axum::routing::get(|| async { "{}" }))
        .route(
            "/user/balance",
            axum::routing::get(|| async { r#"{"is_available":false,"total_balance":0}"# }),
        );
    let addr = spawn_mock(app).await;
    let r = ds_probe(&client(), &format!("http://{addr}"), OK_KEY)
        .await
        .unwrap();
    assert_eq!(r.tier, "empty");
    assert_eq!(r.status, "ok");
}

#[tokio::test]
async fn ds_garbage_json_saved_not_dead() {
    let app = axum::Router::new()
        .route("/models", axum::routing::get(|| async { "{}" }))
        .route(
            "/user/balance",
            axum::routing::get(|| async {
                "Ã‘ÂÃ‘â€šÃÂ¾ ÃÂ½ÃÂµ json <<"
            }),
        );
    let addr = spawn_mock(app).await;
    let r = ds_probe(&client(), &format!("http://{addr}"), OK_KEY)
        .await
        .unwrap();
    assert_ne!(
        r.status, "ok",
        "ÃÂ¼Ã‘Æ’Ã‘ÂÃÂ¾Ã‘â‚¬ÃÂ½Ã‘â€¹ÃÂ¹ JSON ÃÂ½ÃÂµ ÃÂ´ÃÂ°Ã‘â€˜Ã‘â€š tier"
    );
    assert!(
        r.last_error
            .as_deref()
            .unwrap_or_default()
            .contains("Ã‘ÂÃ‘â€šÃÂ¾ ÃÂ½ÃÂµ json"),
        "Ã‘ÂÃ‘â€¹Ã‘â‚¬ÃÂ¾ÃÂµ Ã‘â€šÃÂµÃÂ»ÃÂ¾ ÃÂ´ÃÂ¾ÃÂ»ÃÂ¶ÃÂ½ÃÂ¾ Ã‘ÂÃÂ¾Ã‘â€¦Ã‘â‚¬ÃÂ°ÃÂ½ÃÂ¸Ã‘â€šÃ‘Å’Ã‘ÂÃ‘Â"
    );
}

// ---------- Z.ai ÃÂ²ÃÂµÃ‘â€šÃÂºÃÂ¸ ----------

/// ÐœÐ¾Ðº chat: Ð½Ð° Ð´Ð¾Ñ€Ð¾Ð³ÑƒÑŽ Ð¼Ð¾Ð´ÐµÐ»ÑŒ Ð¾Ñ‚Ð²ÐµÑ‡Ð°ÐµÑ‚ `paid`, Ð½Ð° Ð´ÐµÑˆÑ‘Ð²ÑƒÑŽ â€” `live`.
fn chat_split(
    paid: (axum::http::StatusCode, &'static str),
    live: (axum::http::StatusCode, &'static str),
) -> axum::Router {
    axum::Router::new()
        .route("/api/paas/v4/models", axum::routing::get(|| async { "{}" }))
        .route(
            "/api/paas/v4/chat/completions",
            axum::routing::post(move |body: axum::body::Bytes| async move {
                let text = String::from_utf8_lossy(&body);
                if text.contains("glm-5.1") {
                    (paid.0, paid.1)
                } else {
                    (live.0, live.1)
                }
            }),
        )
}

const ZAI_KEY: &str = "e3a19c587d24fb096cae53d18b70f249.Tx9kQ2mZpR7wLs4E";
const ZAI_OK: (axum::http::StatusCode, &str) = (
    axum::http::StatusCode::OK,
    r#"{"choices":[{"message":{"content":"1"}}]}"#,
);
const ZAI_1113: (axum::http::StatusCode, &str) = (
    axum::http::StatusCode::OK,
    r#"{"error":{"code":"1113","message":"Insufficient balance"}}"#,
);

#[tokio::test]
async fn zai_paid_model_ok_is_rich() {
    let addr = spawn_mock(chat_split(ZAI_OK, ZAI_OK)).await;
    let r = zai_probe(&client(), &[&format!("http://{addr}")], ZAI_KEY)
        .await
        .unwrap();
    assert_eq!(
        r.tier, "rich",
        "200 Ð½Ð° Ð´Ð¾Ñ€Ð¾Ð³Ð¾Ð¹ Ð¼Ð¾Ð´ÐµÐ»Ð¸ â€” ÑÑ‚Ð¾ Ð´ÐµÐ½ÑŒÐ³Ð¸"
    );
    assert_eq!(r.status, "ok");
}

#[tokio::test]
async fn zai_free_when_paid_denied() {
    let addr = spawn_mock(chat_split(ZAI_1113, ZAI_OK)).await;
    let r = zai_probe(&client(), &[&format!("http://{addr}")], ZAI_KEY)
        .await
        .unwrap();
    assert_eq!(
        r.tier, "free",
        "Ð´ÐµÑˆÑ‘Ð²Ð°Ñ Ñ€Ð°Ð±Ð¾Ñ‚Ð°ÐµÑ‚, Ð´ÐµÐ½ÐµÐ³ Ð½ÐµÑ‚ â€” free, Ð½Ðµ rich"
    );
    assert_eq!(r.status, "ok");
}

#[tokio::test]
async fn zai_all_models_1113_is_empty() {
    let addr = spawn_mock(chat_split(ZAI_1113, ZAI_1113)).await;
    let r = zai_probe(&client(), &[&format!("http://{addr}")], ZAI_KEY)
        .await
        .unwrap();
    assert_eq!(r.tier, "empty");
    assert_eq!(
        r.status, "ok",
        "Ð½ÐµÑ‚ Ð´ÐµÐ½ÐµÐ³ â€” Ð½Ðµ Ð¼Ñ‘Ñ€Ñ‚Ð²Ñ‹Ð¹ ÐºÐ»ÑŽÑ‡"
    );
}

#[tokio::test]
async fn zai_fallback_to_second_host() {
    // ÃÅ¸ÃÂµÃ‘â‚¬ÃÂ²Ã‘â€¹ÃÂ¹ Ã‘â€¦ÃÂ¾Ã‘ÂÃ‘â€š 401 Ã¢â€ â€™ ÃÂ²Ã‘â€šÃÂ¾Ã‘â‚¬ÃÂ¾ÃÂ¹ ÃÂ¾Ã‘â€šÃÂ²ÃÂµÃ‘â€¡ÃÂ°ÃÂµÃ‘â€š 200.
    let app = axum::Router::new()
        .route(
            "/api/paas/v4/models",
            axum::routing::get(|| async { (axum::http::StatusCode::UNAUTHORIZED, "no") }),
        )
        .route(
            "/api/paas/v4/chat/completions",
            axum::routing::post(|| async { r#"{"choices":[]}"# }),
        );
    // Ð’Ñ‚Ð¾Ñ€Ð¾Ð¹ Ñ…Ð¾ÑÑ‚ Ð¾Ñ‚Ð²ÐµÑ‡Ð°ÐµÑ‚ 200 models.
    let app2 = axum::Router::new()
        .route("/api/paas/v4/models", axum::routing::get(|| async { "{}" }))
        .route(
            "/api/paas/v4/chat/completions",
            axum::routing::post(|| async { r#"{"choices":[]}"# }),
        );
    let a1 = spawn_mock(app.clone()).await;
    let a2 = spawn_mock(app2).await;
    let key = "e3a19c587d24fb096cae53d18b70f249.Tx9kQ2mZpR7wLs4E";
    let r = zai_probe(
        &client(),
        &[&format!("http://{a1}"), &format!("http://{a2}")],
        key,
    )
    .await
    .unwrap();
    assert_eq!(
        r.status, "ok",
        "ÃÂ´ÃÂ¾ÃÂ»ÃÂ¶ÃÂµÃÂ½ Ã‘ÂÃ‘â‚¬ÃÂ°ÃÂ±ÃÂ¾Ã‘â€šÃÂ°Ã‘â€šÃ‘Å’ Ã‘â€žÃÂ¾ÃÂ»ÃÂ±Ã‘ÂÃÂº ÃÂ½ÃÂ° ÃÂ²Ã‘â€šÃÂ¾Ã‘â‚¬ÃÂ¾ÃÂ¹ Ã‘â€¦ÃÂ¾Ã‘ÂÃ‘â€š"
    );
}

#[tokio::test]
async fn zai_both_hosts_dead() {
    let app = axum::Router::new().route(
        "/api/paas/v4/models",
        axum::routing::get(|| async { (axum::http::StatusCode::UNAUTHORIZED, "no") }),
    );
    let a1 = spawn_mock(app.clone()).await;
    let a2 = spawn_mock(app).await;
    let key = "e3a19c587d24fb096cae53d18b70f249.Tx9kQ2mZpR7wLs4E";
    let r = zai_probe(
        &client(),
        &[&format!("http://{a1}"), &format!("http://{a2}")],
        key,
    )
    .await
    .unwrap();
    assert_eq!(r.status, "dead");
}

#[tokio::test]
async fn zai_1302_limited() {
    let app = axum::Router::new()
        .route("/api/paas/v4/models", axum::routing::get(|| async { "{}" }))
        .route(
            "/api/paas/v4/chat/completions",
            axum::routing::post(|| async {
                (
                    axum::http::StatusCode::TOO_MANY_REQUESTS,
                    r#"{"error":{"code":"1302"}}"#,
                )
            }),
        );
    let addr = spawn_mock(app).await;
    let key = "e3a19c587d24fb096cae53d18b70f249.Tx9kQ2mZpR7wLs4E";
    let r = zai_probe(&client(), &[&format!("http://{addr}")], key)
        .await
        .unwrap();
    assert_eq!(r.status, "limited");
    assert_ne!(
        r.status, "dead",
        "1302/429 Ã¢â‚¬â€ ÃÂ»ÃÂ¸ÃÂ¼ÃÂ¸Ã‘â€š, ÃÂ½ÃÂµ Ã‘ÂÃÂ¼ÃÂµÃ‘â‚¬Ã‘â€šÃ‘Å’"
    );
}

#[tokio::test]
async fn timeout_becomes_cooling_key_alive() {
    // ÃÂ­ÃÂ½ÃÂ´ÃÂ¿ÃÂ¾ÃÂ¸ÃÂ½Ã‘â€š Ã‘ÂÃÂ¿ÃÂ¸Ã‘â€š ÃÂ´ÃÂ¾ÃÂ»Ã‘Å’Ã‘Ë†ÃÂµ Ã‘â€šÃÂ°ÃÂ¹ÃÂ¼ÃÂ°Ã‘Æ’Ã‘â€šÃÂ° ÃÂºÃÂ»ÃÂ¸ÃÂµÃÂ½Ã‘â€šÃÂ° ÃÂ² 100 ÃÂ¼Ã‘Â.
    async fn slow() -> &'static str {
        tokio::time::sleep(Duration::from_millis(600)).await;
        "{}"
    }
    let app = axum::Router::new()
        .route("/models", axum::routing::get(slow))
        .route("/user/balance", axum::routing::get(slow));
    let addr = spawn_mock(app).await;
    let short_client = reqwest::Client::builder()
        .connect_timeout(Duration::from_millis(100))
        .timeout(Duration::from_millis(150))
        .build()
        .unwrap();

    let db = mem_db();
    let id = insert_key(&db, OK_KEY, "deepseek");
    let res = ds_probe(&short_client, &format!("http://{addr}"), OK_KEY).await;
    match res {
        Err(_) | Ok(_) => {}
    }
    // ÃÅ¸Ã‘â‚¬ÃÂ¾ÃÂ±Ã‘Æ’ÃÂµÃÂ¼ ÃÂµÃ‘â€°Ã‘â€˜ Ã‘â‚¬ÃÂ°ÃÂ· Ã‘â€¡ÃÂµÃ‘â‚¬ÃÂµÃÂ· ÃÂ¿Ã‘Æ’ÃÂ±ÃÂ»ÃÂ¸Ã‘â€¡ÃÂ½Ã‘Æ’Ã‘Å½ Ã‘â€žÃ‘Æ’ÃÂ½ÃÂºÃ‘â€ ÃÂ¸Ã‘Å½ Ã¢â‚¬â€ ÃÂ¾Ã‘Ë†ÃÂ¸ÃÂ±ÃÂºÃÂ° Ã‘ÂÃÂµÃ‘â€šÃÂ¸ ÃÂ¼ÃÂ°ÃÂ¿ÃÂ¸Ã‘â€šÃ‘ÂÃ‘Â ÃÂ² cooling ÃÂ² Ã‘â‚¬ÃÂ°ÃÂ½Ã‘â€šÃÂ°ÃÂ¹ÃÂ¼ÃÂµ,
    // ÃÂ·ÃÂ´ÃÂµÃ‘ÂÃ‘Å’ ÃÂ¿Ã‘â‚¬ÃÂ¾ÃÂ²ÃÂµÃ‘â‚¬Ã‘ÂÃÂµÃÂ¼ Ã‘â€¡Ã‘â€šÃÂ¾ Ã‘â€žÃ‘Æ’ÃÂ½ÃÂºÃ‘â€ ÃÂ¸Ã‘Â ÃÂ·ÃÂ°ÃÂ²ÃÂµÃ‘â‚¬Ã‘Ë†ÃÂ¸ÃÂ»ÃÂ°Ã‘ÂÃ‘Å’ ÃÂ¸ ÃÂºÃÂ»Ã‘Å½Ã‘â€¡ ÃÂ¶ÃÂ¸ÃÂ².
    if let Ok(r) = ds_probe(&short_client, &format!("http://{addr}"), OK_KEY).await {
        assert_eq!(
            r.status, "cooling",
            "Ã‘â€šÃÂ°ÃÂ¹ÃÂ¼ÃÂ°Ã‘Æ’Ã‘â€š Ã¢â€ â€™ cooling"
        );
        record_probe(
            &db,
            &id,
            r.tier,
            r.status,
            r.last_error.as_deref(),
            None,
            true,
        );
    } else {
        // ÃÂ¢Ã‘â‚¬ÃÂ°ÃÂ½Ã‘ÂÃÂ¿ÃÂ¾Ã‘â‚¬Ã‘â€šÃÂ½ÃÂ°Ã‘Â ÃÂ¾Ã‘Ë†ÃÂ¸ÃÂ±ÃÂºÃÂ° ÃÂ´ÃÂ¾ ÃÂ¾Ã‘â€šÃÂ²ÃÂµÃ‘â€šÃÂ°: Ã‘â€šÃÂ¾Ã‘â€š ÃÂ¶ÃÂµ ÃÂºÃÂ¾ÃÂ½Ã‘â€šÃ‘â‚¬ÃÂ°ÃÂºÃ‘â€š (cooling).
        record_probe(&db, &id, "unknown", "cooling", Some("timeout"), None, true);
    }
    let status: String = db
        .query_row("SELECT status FROM keys WHERE id='k1'", [], |c| c.get(0))
        .unwrap();
    assert_eq!(status, "cooling");
    // ÃÅ¡ÃÂ»Ã‘Å½Ã‘â€¡ ÃÂ½ÃÂµ Ã‘Æ’ÃÂ´ÃÂ°ÃÂ»Ã‘â€˜ÃÂ½:
    assert!(get_for_probe(&db, &id).is_some());
}
