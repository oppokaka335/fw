//! Запуск headless Chrome через tokio::process (без новых крейтов).
//!
//! Chrome нужен потому, что grep.app отдаёт API-ответы только браузерному
//! TLS-стеку: curl/reqwest получают 429, `--headless=new --dump-dom` — 200.

use tokio::sync::Semaphore;

/// Путь к Chrome: env CHROME_PATH, иначе стандартное расположение ОС.
pub fn chrome_path() -> String {
    if let Ok(p) = std::env::var("CHROME_PATH") {
        if !p.trim().is_empty() {
            return p;
        }
    }
    if cfg!(windows) {
        r"C:\Program Files\Google\Chrome\Application\chrome.exe".to_string()
    } else {
        // Linux (VDS): google-chrome из .deb; ищется через PATH.
        "google-chrome".to_string()
    }
}

/// stdout обрезать до 4 МБ.
const MAX_STDOUT: usize = 4 * 1024 * 1024;
/// Таймаут всего запуска.
const TIMEOUT: std::time::Duration = std::time::Duration::from_secs(30);

/// Одновременно не больше одного Chrome (OnceLock, т.к. Semaphore::new не const).
fn chrome_sem() -> &'static Semaphore {
    static SEM: once_cell::sync::OnceCell<Semaphore> = once_cell::sync::OnceCell::new();
    SEM.get_or_init(|| Semaphore::new(1))
}

fn temp_profile_dir() -> std::path::PathBuf {
    let uniq = format!(
        "fw_chrome_{}",
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_millis())
            .unwrap_or(0)
    );
    std::env::temp_dir().join(uniq)
}

fn remove_dir_best_effort(p: &std::path::Path) {
    let _ = std::fs::remove_dir_all(p);
}

/// Результат dump-dom: (html-страница, байт учтено).
pub struct DomPage {
    pub html: String,
    pub bytes: u64,
}

/// Один запуск Chrome: загрузить url, вернуть DOM. Одна повторная попытка,
/// kill по таймауту, профиль удаляется всегда (даже при ошибке).
pub async fn dump_dom(url: &str) -> Result<DomPage, anyhow::Error> {
    let _permit = chrome_sem().acquire().await.expect("семафор chrome");
    match run_once(url).await {
        Ok(page) => Ok(page),
        Err(e) => {
            tracing::warn!("chrome: первая попытка не удалась ({e:#}), повтор");
            run_once(url).await
        }
    }
}

async fn run_once(url: &str) -> Result<DomPage, anyhow::Error> {
    let profile = temp_profile_dir();
    std::fs::create_dir_all(&profile)?;

    let result = run_chrome(url, &profile).await;

    // Профиль удаляется ВСЕГДА, иначе засорит диск.
    remove_dir_best_effort(&profile);
    result
}

async fn run_chrome(url: &str, profile: &std::path::Path) -> Result<DomPage, anyhow::Error> {
    use tokio::io::AsyncReadExt;

    let mut cmd = tokio::process::Command::new(chrome_path());
    cmd.args([
        "--headless=new",
        "--no-sandbox",
        "--disable-gpu",
        "--disable-dev-shm-usage",
        "--no-first-run",
        "--disable-extensions",
        "--disable-images",
    ])
    .arg(format!("--user-data-dir={}", profile.display()))
    .arg("--virtual-time-budget=15000")
    .arg("--dump-dom")
    .arg(url)
    .stdout(std::process::Stdio::piped())
    .stderr(std::process::Stdio::null());

    let started = std::time::Instant::now();
    let mut child = cmd
        .spawn()
        .map_err(|e| anyhow::anyhow!("chrome spawn: {e}"))?;
    let Some(mut stdout) = child.stdout.take() else {
        let _ = child.kill().await;
        anyhow::bail!("chrome: stdout недоступен");
    };

    // Читаем stdout с ограничением объёма и ждём процесс с таймаутом.
    let mut buf: Vec<u8> = Vec::with_capacity(64 * 1024);
    let mut chunk = [0u8; 16 * 1024];
    let read_task = tokio::select! {
        r = async {
            loop {
                let n = stdout.read(&mut chunk).await?;
                if n == 0 { break; }
                if buf.len() < MAX_STDOUT {
                    let take = n.min(MAX_STDOUT - buf.len());
                    buf.extend_from_slice(&chunk[..take]);
                }
            }
            Ok::<(), std::io::Error>(())
        } => r.map_err(|e| anyhow::anyhow!("chrome stdout: {e}")),
        _ = tokio::time::sleep(TIMEOUT) => {
            let _ = child.kill().await;
            anyhow::bail!("chrome: таймаут {} c", TIMEOUT.as_secs());
        }
    };
    read_task?;

    let status = child.wait().await?;
    let bytes = buf.len() as u64;
    tracing::info!(
        "chrome GET {url} → {bytes}b за {} мс (exit {status})",
        started.elapsed().as_millis()
    );

    if !status.success() && buf.is_empty() {
        anyhow::bail!("chrome exit {status}, пустой вывод");
    }
    Ok(DomPage {
        html: String::from_utf8_lossy(&buf).into_owned(),
        bytes,
    })
}
