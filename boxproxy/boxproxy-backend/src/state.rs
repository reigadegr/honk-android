//! Unified state, configuration, and Bearer Token auth for `boxproxy-backend`.

use axum::{
    extract::{Request, State},
    http::{header, StatusCode},
    middleware::Next,
    response::Response,
};
use rusqlite::{Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use std::sync::Arc;
use tokio::sync::RwLock;

#[derive(Debug, Clone)]
pub struct BackendConfig {
    pub home: PathBuf,
    pub bind_addr: std::net::SocketAddr,
    pub token: String,
    pub mode: String, // "embedded-daemon"
}

impl BackendConfig {
    pub fn generate_token() -> String {
        let mut buf = [0u8; 24];
        let _ = getrandom::fill(&mut buf);
        let mut hex = String::with_capacity(48);
        for b in buf {
            use std::fmt::Write;
            let _ = write!(&mut hex, "{b:02x}");
        }
        hex
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct CustomClashOverride {
    pub enabled: bool,
    pub host: String,
    pub port: u16,
    pub secret: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RuntimeProfileDto {
    pub core_name: String,
    pub mode: String,
    pub proxy_mode: String,
    pub config_name: String,
    pub auto_sync_config: bool,
    pub ipv6_mode: String,
    pub boot_auto_start: bool,
}

impl Default for RuntimeProfileDto {
    fn default() -> Self {
        Self {
            core_name: "mihomo".into(),
            mode: "tun".into(),
            proxy_mode: "core".into(),
            config_name: "config.yaml".into(),
            auto_sync_config: true,
            ipv6_mode: "enable".into(),
            boot_auto_start: false,
        }
    }
}

pub struct BackendState {
    pub home: PathBuf,
    pub token: String,
    pub mode: String,
    pub listen_port: RwLock<u16>,
    pub http_client: reqwest::Client,
    pub custom_clash: RwLock<Option<CustomClashOverride>>,
}

impl BackendState {
    pub fn new(cfg: &BackendConfig) -> Result<Arc<Self>, String> {
        std::fs::create_dir_all(&cfg.home)
            .map_err(|e| format!("create home {} failed: {e}", cfg.home.display()))?;
        std::fs::create_dir_all(cfg.home.join("bin")).ok();
        std::fs::create_dir_all(cfg.home.join("run/state/runtime")).ok();
        let _ = boxctl::clashapi_history::init_tables(&cfg.home.join("box.db"));
        // 客户端建库时默认把核心写成 mihomo，而本包只带 honk：在这里先定一次，
        // 免得首页已经显示 mihomo、用户点启动才发现核心不存在。
        crate::bootstrap::seed_core_choice(&cfg.home);

        let http_client = reqwest::Client::builder()
            .no_proxy()
            .connect_timeout(std::time::Duration::from_secs(5))
            .timeout(std::time::Duration::from_secs(30))
            .build()
            .map_err(|e| format!("build reqwest client failed: {e}"))?;

        Ok(Arc::new(Self {
            home: cfg.home.clone(),
            token: cfg.token.clone(),
            mode: cfg.mode.clone(),
            listen_port: RwLock::new(cfg.bind_addr.port()),
            http_client,
            custom_clash: RwLock::new(None),
        }))
    }

    pub fn db_path(&self) -> PathBuf {
        self.home.join("box.db")
    }

    pub fn history_sock_path(&self) -> PathBuf {
        self.home.join("run/state/runtime/clashapi-history.sock")
    }

    pub fn read_profile(&self) -> RuntimeProfileDto {
        // 库是客户端建的，可能晚于盒子启动：读之前再补一次默认核心的定夺。
        crate::bootstrap::seed_core_choice(&self.home);
        let path = self.db_path();
        let Ok(conn) = Connection::open(&path) else {
            return RuntimeProfileDto::default();
        };
        let _ = conn.pragma_update(None, "busy_timeout", 3000);
        conn.query_row(
            "SELECT core_name, mode, proxy_mode, config_name, auto_sync_config, ipv6_mode, boot_auto_start
             FROM runtime_profile WHERE id = 1",
            [],
            |r| {
                Ok(RuntimeProfileDto {
                    core_name: r.get::<_, String>(0).unwrap_or_else(|_| "mihomo".into()),
                    mode: r.get::<_, String>(1).unwrap_or_else(|_| "tun".into()),
                    proxy_mode: r.get::<_, String>(2).unwrap_or_else(|_| "core".into()),
                    config_name: r.get::<_, String>(3).unwrap_or_default(),
                    auto_sync_config: r.get::<_, i64>(4).unwrap_or(1) != 0,
                    ipv6_mode: r.get::<_, String>(5).unwrap_or_else(|_| "enable".into()),
                    boot_auto_start: r.get::<_, i64>(6).unwrap_or(0) != 0,
                })
            },
        )
        .optional()
        .ok()
        .flatten()
        .unwrap_or_default()
    }

    pub fn read_running_pid(&self) -> Option<u32> {
        let pid_file = self.home.join("run/box.pid");
        let raw = std::fs::read_to_string(pid_file).ok()?;
        let pid: u32 = raw.trim().parse().ok()?;
        if pid == 0 {
            return None;
        }
        if std::path::Path::new(&format!("/proc/{pid}")).exists() {
            Some(pid)
        } else {
            None
        }
    }
}

pub fn check_token(expected: &str, req: &Request) -> bool {
    if expected.is_empty() {
        return true;
    }
    if let Some(auth) = req.headers().get(header::AUTHORIZATION) {
        if let Ok(s) = auth.to_str() {
            if let Some(tok) = s.strip_prefix("Bearer ").or_else(|| s.strip_prefix("bearer ")) {
                if tok.trim() == expected {
                    return true;
                }
            }
        }
    }
    if let Some(q) = req.uri().query() {
        for pair in q.split('&') {
            if let Some((k, v)) = pair.split_once('=') {
                if (k == "token" || k == "secret") && v == expected {
                    return true;
                }
            }
        }
    }
    false
}

pub async fn bearer_auth_middleware(
    State(state): State<Arc<BackendState>>,
    req: Request,
    next: Next,
) -> Result<Response, StatusCode> {
    if req.uri().path() == "/api/v1/health" {
        return Ok(next.run(req).await);
    }
    if check_token(&state.token, &req) {
        Ok(next.run(req).await)
    } else {
        Err(StatusCode::UNAUTHORIZED)
    }
}
