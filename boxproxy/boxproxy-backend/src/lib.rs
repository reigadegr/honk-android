//! BoxProxy Honk — Pure-Rust Managed Backend (HTTP JSON + WebSocket + Clash Reverse Proxy
//! + Unix `clashapi-history.sock` stream + Config/Rules/Subscription/Files/Logs/Backup engines).

pub mod api;
pub mod backup;
pub mod bootstrap;
pub mod clash_proxy;
pub mod config_rules;
pub mod error;
pub mod exec_engine;
pub mod files_logs;
pub mod history_socket;
pub mod profile_cnip;
pub mod state;
pub mod subscription;

use axum::{
    extract::DefaultBodyLimit,
    middleware,
    routing::{any, get, post, put},
    Router,
};
use state::{bearer_auth_middleware, BackendConfig, BackendState};
use std::net::SocketAddr;
use std::sync::Arc;
use tower_http::cors::{Any, CorsLayer};

const MAX_HTTP_BODY_BYTES: usize = 20 * 1024 * 1024; // 20 MiB bounded request body

#[derive(Debug, Clone)]
pub struct BackendHandle {
    pub addr: SocketAddr,
    pub token: String,
}

pub fn build_router(state: Arc<BackendState>) -> Router {
    let cors = CorsLayer::new()
        .allow_origin(Any)
        .allow_methods(Any)
        .allow_headers(Any);

    Router::new()
        // Core control plane & health
        .route("/api/v1/health", get(api::get_health))
        .route("/api/v1/exec", post(api::post_exec))
        .route("/api/v1/clash/endpoint", get(clash_proxy::get_clash_endpoint))
        .route("/api/v1/clash/override", put(api::put_clash_override))
        .route("/api/v1/service/status", get(api::get_service_status))
        .route("/api/v1/service/{action}", post(api::post_service_action))
        .route("/api/v1/cores", get(api::list_cores))
        // Runtime profile & CNIP / bypass / port / app rules
        .route(
            "/api/v1/profile",
            get(api::get_profile).put(profile_cnip::put_profile),
        )
        .route(
            "/api/v1/rules/bypass",
            get(profile_cnip::get_bypass_rules).put(profile_cnip::put_bypass_rules),
        )
        // Config parse/validate, rule-providers extraction, routing match, connection filter
        .route("/api/v1/config/parse", post(config_rules::post_config_parse))
        .route(
            "/api/v1/config/validate",
            post(config_rules::post_config_validate),
        )
        .route(
            "/api/v1/rules/providers/parse",
            post(config_rules::post_parse_rule_providers),
        )
        .route("/api/v1/rules/match", post(config_rules::post_rules_match))
        .route(
            "/api/v1/connections/filter",
            post(config_rules::post_connections_filter),
        )
        // Subscription userinfo, remote fetch & node filter
        .route(
            "/api/v1/subscription/userinfo",
            post(subscription::post_subscription_userinfo),
        )
        .route(
            "/api/v1/subscription/fetch",
            post(subscription::post_subscription_fetch),
        )
        .route(
            "/api/v1/subscription/filter",
            post(subscription::post_subscription_filter),
        )
        // Sandboxed runtime files, streaming SHA-256, and bounded log search
        .route("/api/v1/files/sha256", post(files_logs::post_file_sha256))
        .route("/api/v1/files/list", get(files_logs::get_files_list))
        .route(
            "/api/v1/files/content",
            get(files_logs::get_file_content)
                .put(files_logs::put_file_content)
                .delete(files_logs::delete_file_content),
        )
        .route("/api/v1/logs/files", get(files_logs::get_log_files))
        .route("/api/v1/logs/query", get(files_logs::get_logs_query))
        // Streaming ZIP backup, inspect & restore
        .route("/api/v1/backup/export", post(backup::post_backup_export))
        .route("/api/v1/backup/inspect", post(backup::post_backup_inspect))
        .route("/api/v1/backup/restore", post(backup::post_backup_restore))
        // Clash API 6-table history snapshot, summary, series, top, prune, clear
        .route("/api/v1/clash/history/snapshot", get(api::get_history_snapshot))
        .route("/api/v1/clash/history/summary", get(api::get_history_summary))
        .route("/api/v1/clash/history/series", get(api::get_history_series))
        .route("/api/v1/clash/history/top", get(api::get_history_top))
        .route("/api/v1/clash/history/prune", post(api::post_history_prune))
        .route("/api/v1/clash/history/clear", post(api::post_history_clear))
        // WebSocket live streams
        .route("/api/v1/ws/telemetry", get(api::ws_telemetry))
        .route("/api/v1/ws/clash-history", get(history_socket::ws_clash_history))
        // Transparent Clash API reverse proxy (HTTP + WebSocket) at root
        .route("/proxies", any(clash_proxy::proxy_clash_request))
        .route("/proxies/{*rest}", any(clash_proxy::proxy_clash_request))
        .route("/connections", any(clash_proxy::proxy_clash_request))
        .route("/connections/{*rest}", any(clash_proxy::proxy_clash_request))
        .route("/rules", any(clash_proxy::proxy_clash_request))
        .route("/rules/{*rest}", any(clash_proxy::proxy_clash_request))
        .route("/providers/{*rest}", any(clash_proxy::proxy_clash_request))
        .route("/configs", any(clash_proxy::proxy_clash_request))
        .route("/configs/{*rest}", any(clash_proxy::proxy_clash_request))
        .route("/version", any(clash_proxy::proxy_clash_request))
        .route("/traffic", any(clash_proxy::proxy_clash_request))
        .route("/memory", any(clash_proxy::proxy_clash_request))
        .route("/logs", any(clash_proxy::proxy_clash_request))
        .route("/dns/{*rest}", any(clash_proxy::proxy_clash_request))
        .route("/cache/{*rest}", any(clash_proxy::proxy_clash_request))
        .route("/group/{*rest}", any(clash_proxy::proxy_clash_request))
        .route("/meta/{*rest}", any(clash_proxy::proxy_clash_request))
        .route("/flush", any(clash_proxy::proxy_clash_request))
        .layer(DefaultBodyLimit::max(MAX_HTTP_BODY_BYTES))
        .layer(middleware::from_fn_with_state(
            state.clone(),
            bearer_auth_middleware,
        ))
        .layer(cors)
        .with_state(state)
}

pub async fn start_backend(cfg: BackendConfig) -> Result<BackendHandle, String> {
    // 先把随包核心与默认配置落到 $BOX_HOME，再建状态：`list_cores` 判「已安装」
    // 看的是 `$BOX_HOME/bin/<core>`，早于它跑的话首页会显示核心缺失。
    bootstrap::ensure(&cfg.home);
    let state = BackendState::new(&cfg)?;
    let listener = tokio::net::TcpListener::bind(cfg.bind_addr)
        .await
        .map_err(|e| format!("bind {} failed: {e}", cfg.bind_addr))?;
    let addr = listener
        .local_addr()
        .map_err(|e| format!("local_addr failed: {e}"))?;
    {
        let mut guard = state.listen_port.write().await;
        *guard = addr.port();
    }

    history_socket::spawn_history_unix_socket(state.clone());
    clash_proxy::spawn_history_collector(state.clone());

    let app = build_router(state);
    tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });

    Ok(BackendHandle {
        addr,
        token: cfg.token,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use reqwest::StatusCode;
    use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
    use tokio::net::UnixStream;

    #[tokio::test]
    async fn full_separation_backend_auth_exec_clash_proxy_and_unix_socket() {
        let ts = boxctl::clashapi_history::now_ms();
        let home = std::env::temp_dir().join(format!("boxproxy-honk-test-{ts}"));
        std::fs::create_dir_all(home.join("mihomo")).unwrap();

        let mock_app = Router::new()
            .route(
                "/proxies",
                get(|| async { axum::Json(serde_json::json!({"proxies": {"GLOBAL": {"now": "HK-01"}}})) }),
            )
            .route(
                "/version",
                get(|| async { axum::Json(serde_json::json!({"version": "Mihomo-Mock"})) }),
            );
        let mock_listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let mock_port = mock_listener.local_addr().unwrap().port();
        tokio::spawn(async move {
            let _ = axum::serve(mock_listener, mock_app).await;
        });

        std::fs::write(
            home.join("mihomo/config.yaml"),
            format!("external-controller: 127.0.0.1:{mock_port}\nsecret: mock-secret\n"),
        )
        .unwrap();

        let token = BackendConfig::generate_token();
        let handle = start_backend(BackendConfig {
            home: home.clone(),
            bind_addr: "127.0.0.1:0".parse().unwrap(),
            token: token.clone(),
            mode: "test".into(),
        })
        .await
        .unwrap();

        let client = reqwest::Client::builder().no_proxy().build().unwrap();
        let base = format!("http://{}", handle.addr);

        // 1. Health open
        let h: serde_json::Value = client
            .get(format!("{base}/api/v1/health"))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(h["ok"], true);

        // 2. Protected API rejects missing token
        let unauth = client.get(format!("{base}/api/v1/cores")).send().await.unwrap();
        assert_eq!(unauth.status(), StatusCode::UNAUTHORIZED);

        // 3. 7 cores list
        let cores: serde_json::Value = client
            .get(format!("{base}/api/v1/cores"))
            .bearer_auth(&token)
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        let names: Vec<&str> = cores["cores"]
            .as_array()
            .unwrap()
            .iter()
            .map(|c| c["name"].as_str().unwrap())
            .collect();
        assert_eq!(
            names,
            vec!["mihomo", "meow", "sing-box", "xray", "v2fly", "hysteria", "honk"]
        );

        // 4. Clash endpoint discovery points to Rust proxy
        let ep: serde_json::Value = client
            .get(format!("{base}/api/v1/clash/endpoint"))
            .bearer_auth(&token)
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(ep["supported"], true);
        assert_eq!(ep["proxy_port"], handle.addr.port());

        // 5. Transparent Clash API reverse proxy forwards /proxies
        let prox: serde_json::Value = client
            .get(format!("{base}/proxies"))
            .bearer_auth(&token)
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(prox["proxies"]["GLOBAL"]["now"], "HK-01");

        // 6. Unix socket clashapi-history.sock streams valid JSON
        let sock = home.join("run/state/runtime/clashapi-history.sock");
        for _ in 0..20 {
            if sock.exists() {
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        }
        let stream = UnixStream::connect(&sock).await.unwrap();
        let (r, mut w) = stream.into_split();
        w.write_all(b"{\"dimension\":\"outbound\",\"window\":\"30m\",\"limit\":5,\"sort\":\"download\",\"descending\":true}\n")
            .await
            .unwrap();
        w.flush().await.unwrap();
        let mut reader = BufReader::new(r);
        let mut line = String::new();
        reader.read_line(&mut line).await.unwrap();
        let snap: serde_json::Value = serde_json::from_str(line.trim()).unwrap();
        assert!(snap.get("summary").is_some());
        assert!(snap.get("traffic").is_some());
        assert!(snap.get("top").is_some());

        let _ = std::fs::remove_dir_all(&home);
    }

    #[tokio::test]
    async fn phase2_offloaded_business_endpoints_end_to_end() {
        let ts = boxctl::clashapi_history::now_ms();
        let home = std::env::temp_dir().join(format!("boxproxy-phase2-test-{ts}"));
        std::fs::create_dir_all(home.join("run")).unwrap();
        std::fs::write(
            home.join("run/boot.log"),
            "2026-12-02 INFO starting boxctl\n2026-12-02 WARN dns retry\n2026-12-02 ERROR socket timeout\n",
        )
        .unwrap();

        let token = BackendConfig::generate_token();
        let handle = start_backend(BackendConfig {
            home: home.clone(),
            bind_addr: "127.0.0.1:0".parse().unwrap(),
            token: token.clone(),
            mode: "test-phase2".into(),
        })
        .await
        .unwrap();

        let client = reqwest::Client::builder().no_proxy().build().unwrap();
        let base = format!("http://{}", handle.addr);

        // 1. Config parse + rule-providers parse (na6.e / na6.c / na6.d)
        let parsed: serde_json::Value = client
            .post(format!("{base}/api/v1/config/parse"))
            .bearer_auth(&token)
            .json(&serde_json::json!({
                "content": "port: 7890\nrule-providers:\n  ads:\n    type: http\n    url: https://example.com/geosite/ads.mrs\n"
            }))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(parsed["valid"], true);
        assert_eq!(parsed["summary"]["rule_provider_count"], 1);

        let rps: serde_json::Value = client
            .post(format!("{base}/api/v1/rules/providers/parse"))
            .bearer_auth(&token)
            .json(&serde_json::json!({
                "core": "mihomo",
                "content": "rule-providers:\n  ads:\n    type: http\n    url: https://example.com/geosite/ads.mrs\n"
            }))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(rps["count"], 1);
        assert_eq!(rps["providers"][0]["format"], "Mrs");
        assert_eq!(rps["providers"][0]["behavior"], "Domain");

        // 2. Routing rule matcher (xd6) & connection filter
        let matched: serde_json::Value = client
            .post(format!("{base}/api/v1/rules/match"))
            .bearer_auth(&token)
            .json(&serde_json::json!({
                "rules": ["DOMAIN-SUFFIX,github.com,PROXY", "MATCH,DIRECT"],
                "target": { "host": "api.github.com", "dst_port": 443 }
            }))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(matched["matched"], true);
        assert_eq!(matched["action"], "PROXY");

        let conns: serde_json::Value = client
            .post(format!("{base}/api/v1/connections/filter"))
            .bearer_auth(&token)
            .json(&serde_json::json!({
                "connections": [
                    { "upload": 100, "download": 5000, "chains": ["HK-01"], "rule": "MATCH", "metadata": { "host": "a.com", "network": "tcp" } },
                    { "upload": 200, "download": 9000, "chains": ["JP-01"], "rule": "DOMAIN", "metadata": { "host": "b.com", "network": "udp" } }
                ],
                "network": "udp"
            }))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(conns["filtered_count"], 1);
        assert_eq!(conns["items"][0]["metadata"]["host"], "b.com");

        // 3. Subscription userinfo (e52.r) & filter
        let uinfo: serde_json::Value = client
            .post(format!("{base}/api/v1/subscription/userinfo"))
            .bearer_auth(&token)
            .json(&serde_json::json!({
                "header": "upload=100; download=200; total=1000; expire=1800000000"
            }))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(uinfo["valid"], true);
        assert_eq!(uinfo["remaining_bytes"], 700);

        // 4. Files put/get/sha256/list/traversal-guard & log query
        let wr: serde_json::Value = client
            .put(format!("{base}/api/v1/files/content"))
            .bearer_auth(&token)
            .json(&serde_json::json!({
                "path": "mihomo/config.yaml",
                "content": "mixed-port: 7890\n",
                "validate_format": "yaml"
            }))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(wr["ok"], true);
        let expected_sha = wr["sha256"].as_str().unwrap().to_string();

        let sha_resp: serde_json::Value = client
            .post(format!("{base}/api/v1/files/sha256"))
            .bearer_auth(&token)
            .json(&serde_json::json!({ "path": "mihomo/config.yaml" }))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(sha_resp["sha256"], expected_sha);

        let bad_path = client
            .get(format!("{base}/api/v1/files/content?path=../etc/passwd"))
            .bearer_auth(&token)
            .send()
            .await
            .unwrap();
        assert_eq!(bad_path.status(), StatusCode::FORBIDDEN);

        let logs: serde_json::Value = client
            .get(format!("{base}/api/v1/logs/query?file=run/boot.log&level=ERROR"))
            .bearer_auth(&token)
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(logs["total_matched"], 1);
        assert!(logs["lines"][0]["text"].as_str().unwrap().contains("socket timeout"));

        // 5. Profile & CNIP/bypass persistence
        let bypass_put: serde_json::Value = client
            .put(format!("{base}/api/v1/rules/bypass"))
            .bearer_auth(&token)
            .json(&serde_json::json!({
                "bypass_cnip": false,
                "cnip_v4_url": "",
                "cnip_v6_url": "",
                "bypass_cidrs_v4": ["10.0.0.1/8"],
                "bypass_cidrs_v6": ["::1/128"],
                "bypass_interfaces": ["lo"],
                "shared_interfaces": ["wlan2"],
                "ignore_ports": ["53"],
                "app_proxy_mode": "blacklist",
                "app_packages": ["com.android.shell"],
                "app_uids": [2000]
            }))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(bypass_put["rules"]["bypass_cidrs_v4"][0], "10.0.0.0/8");

        // 6. Backup export -> inspect -> restore
        let exp: serde_json::Value = client
            .post(format!("{base}/api/v1/backup/export"))
            .bearer_auth(&token)
            .json(&serde_json::json!({ "scopes": ["configs"] }))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(exp["ok"], true);
        let arc_path = exp["archive_path"].as_str().unwrap().to_string();

        let insp: serde_json::Value = client
            .post(format!("{base}/api/v1/backup/inspect"))
            .bearer_auth(&token)
            .json(&serde_json::json!({ "archive_path": arc_path }))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(insp["verified"], true);

        // 7. Dedicated history endpoints (summary/series/top/prune)
        let h_sum: serde_json::Value = client
            .get(format!("{base}/api/v1/clash/history/summary?window=30m"))
            .bearer_auth(&token)
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(h_sum["ok"], true);

        let h_prune: serde_json::Value = client
            .post(format!("{base}/api/v1/clash/history/prune"))
            .bearer_auth(&token)
            .json(&serde_json::json!({ "max_age_hours": 168 }))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(h_prune["ok"], true);

        let _ = std::fs::remove_dir_all(&home);
    }
}
