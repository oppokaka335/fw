//! Точка входа: конфиг, логи, БД с миграциями, роли hunter/gateway.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use fw::{config, db, gateway, sources, web};
use sources::Collector;

fn panic_hook() {
    std::panic::set_hook(Box::new(|info| {
        tracing::error!("ПАНИКА: {info}");
    }));
}

async fn shutdown_signal() {
    let _ = tokio::signal::ctrl_c().await;
    tracing::info!("Получен Ctrl+C — корректная остановка");
}

fn init_tracing(level: &str) {
    use tracing_subscriber::EnvFilter;
    let filter = EnvFilter::try_new(level).unwrap_or_else(|_| EnvFilter::new("info"));
    tracing_subscriber::fmt().with_env_filter(filter).init();
}

fn open_db(path: &str) -> anyhow::Result<rusqlite::Connection> {
    if let Some(dir) = std::path::Path::new(path).parent() {
        std::fs::create_dir_all(dir)?;
    }
    let conn = rusqlite::Connection::open(path)?;
    conn.pragma_update(None, "journal_mode", "WAL")?;
    conn.pragma_update(None, "synchronous", "NORMAL")?;
    conn.execute_batch(db::SCHEMA_SQL)?;
    let n: i64 = conn.query_row(
        "SELECT count(*) FROM sqlite_master WHERE type='table'",
        [],
        |r| r.get(0),
    )?;
    let tables: Vec<String> = {
        let mut st =
            conn.prepare("SELECT name FROM sqlite_master WHERE type='table' ORDER BY name")?;
        let rows = st.query_map([], |r| r.get::<_, String>(0))?;
        rows.collect::<Result<Vec<_>, _>>()?
    };
    tracing::info!(
        "База {path}: применена схема, таблицы ({n}): {}",
        tables.join(", ")
    );
    Ok(conn)
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    panic_hook();
    dotenvy::dotenv().ok();

    let cfg = config::Config::from_env()?;
    init_tracing(&cfg.log_level);
    tracing::info!(
        "роль: {} (hunter={}, gateway={})",
        cfg.role.0,
        cfg.role.is_hunter_enabled(),
        cfg.role.is_gateway_enabled()
    );
    if !cfg.telegram_bot_token.is_empty() && !cfg.telegram_chat_id.is_empty() {
        fw::notify::fire(
            &cfg,
            format!(
                "fw запущен: роль {}, панель :{}, шлюз :{}",
                cfg.role.0, cfg.port, cfg.gateway_port
            ),
        );
    }

    let db_conn = open_db(cfg.db_path())?;
    db::sources::seed(&db_conn);
    let db: Arc<Mutex<rusqlite::Connection>> = Arc::new(Mutex::new(db_conn));

    let stop = Arc::new(AtomicBool::new(false));

    // PaaS-режим: один публичный порт 0.0.0.0:PORT, merged-роутер шлюз+панель.
    if cfg.public_bind {
        let gw_state = gateway::GatewayState {
            cfg: Arc::new(cfg.clone()),
            db: Arc::clone(&db),
            pool: Arc::new(fw::pool::Pool::new()),
            http: reqwest::Client::builder()
                .connect_timeout(std::time::Duration::from_secs(5))
                .timeout(std::time::Duration::from_secs(120))
                .build()?,
        };
        gateway::reload_pool(&gw_state);

        let app = if cfg.role.is_hunter_enabled() {
            // gateway + панель одним роутером.
            let registry: HashMap<&'static str, Arc<dyn Collector>> =
                sources::registry().into_iter().collect();
            let panel = web::router(web::WebState {
                admin_token: cfg.admin_token.clone(),
                cfg: Arc::new(cfg.clone()),
                db: Arc::clone(&db),
                registry: Arc::new(registry),
                running: Arc::new(AtomicBool::new(false)),
                busy: Arc::new(AtomicBool::new(false)),
                last_report: Arc::new(Mutex::new(None)),
            });
            gateway::router(gw_state.clone()).merge(panel)
        } else {
            gateway::router(gw_state.clone())
        };

        let addr = format!("0.0.0.0:{}", cfg.port);
        let listener = tokio::net::TcpListener::bind(&addr).await?;
        tracing::info!(
            "единый публичный порт http://{addr} (PUBLIC_BIND): /v1 — по GATEWAY_TOKEN, \
             панель и /admin/import на том же порту"
        );
        tokio::spawn(gateway::sweep_loop(gw_state, Arc::clone(&stop)));

        axum::serve(listener, app.into_make_service())
            .with_graceful_shutdown(shutdown_signal())
            .await
            .map_err(|e| anyhow::anyhow!("HTTP-сервер упал: {e}"))?;
        stop.store(true, Ordering::Relaxed);
        tracing::info!("Остановлено корректно");
        return Ok(());
    }

    // Обычный режим: шлюз на 0.0.0.0:GATEWAY_PORT, панель на 127.0.0.1:PORT.
    // Шлюз (роли gateway/all): пул из БД, слушатель 0.0.0.0:GATEWAY_PORT, свип.
    if cfg.role.is_gateway_enabled() {
        let gw_state = gateway::GatewayState {
            cfg: Arc::new(cfg.clone()),
            db: Arc::clone(&db),
            pool: Arc::new(fw::pool::Pool::new()),
            http: reqwest::Client::builder()
                .connect_timeout(std::time::Duration::from_secs(5))
                .timeout(std::time::Duration::from_secs(120))
                .build()?,
        };
        gateway::reload_pool(&gw_state);
        let gw_addr = format!("0.0.0.0:{}", cfg.gateway_port);
        let gw_listener = tokio::net::TcpListener::bind(&gw_addr).await?;
        tracing::info!("шлюз публичный на http://{gw_addr} (v1 API; панель только loopback)");
        let app = gateway::router(gw_state.clone());
        tokio::spawn(async move {
            if let Err(e) = axum::serve(gw_listener, app.into_make_service()).await {
                tracing::error!("шлюз упал: {e}");
            }
        });
        // Свип пула — только в режимах gateway/all (SPEC §8).
        tokio::spawn(gateway::sweep_loop(gw_state, Arc::clone(&stop)));
    } else {
        tracing::info!("роль hunter: шлюзовой слушатель не поднимается");
    }

    // Панель/хантер (роли all/hunter): цикл источников и панель на loopback.
    if cfg.role.is_hunter_enabled() {
        let registry: HashMap<&'static str, Arc<dyn Collector>> =
            sources::registry().into_iter().collect();

        let web_state = web::WebState {
            admin_token: cfg.admin_token.clone(),
            cfg: Arc::new(cfg.clone()),
            db: Arc::clone(&db),
            registry: Arc::new(registry),
            running: Arc::new(AtomicBool::new(false)),
            busy: Arc::new(AtomicBool::new(false)),
            last_report: Arc::new(Mutex::new(None)),
        };
        if cfg.auto_start {
            web::cycle::start_loop(&web_state);
        }

        let app = web::router(web_state);

        let addr = format!("127.0.0.1:{}", cfg.port);
        let listener = tokio::net::TcpListener::bind(&addr).await?;
        tracing::info!("панель fw запущена на http://{addr} (только loopback)");

        let server = axum::serve(listener, app.into_make_service())
            .with_graceful_shutdown(shutdown_signal());

        match server.await {
            Ok(()) => {}
            Err(e) => return Err(anyhow::anyhow!("HTTP-сервер упал: {e}")),
        }
    } else {
        // Роль gateway: живём до Ctrl+C.
        shutdown_signal().await;
    }

    stop.store(true, Ordering::Relaxed);
    tracing::info!("Остановлено корректно");
    Ok(())
}
