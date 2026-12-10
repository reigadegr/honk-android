use super::*;

pub(super) fn monitor_worker_requested() -> bool {
    env::var_os(MONITOR_WORKER_ENV).is_some()
}

pub(super) fn monitor_worker(config: &Config, runner: &Runner) -> Result<()> {
    let Some(_lock) = acquire_monitor_lock(config)? else {
        return Ok(());
    };

    if !monitor_required(config, runner) {
        return Ok(());
    }

    loop {
        match run_ip_monitor_once(config, runner) {
            Ok(()) => {}
            Err(err) => {
                let live_config = load_live_config(config);
                logger::warn_key(
                    &live_config,
                    LogKey::NetworkMonitorRetrying,
                    &[arg("error", err)],
                )
            }
        }
        let live_config = load_live_config(config);
        if !monitor_required(&live_config, runner) {
            return Ok(());
        }
        thread::sleep(Duration::from_secs(2));
    }
}

pub(super) fn monitor_required(config: &Config, runner: &Runner) -> bool {
    if config.wifi_network_control_enabled {
        return true;
    }

    service::is_running(config, runner) && config.network_mode != crate::config::NetworkMode::Tun
}

pub(super) fn monitor_worker_running(config: &Config) -> bool {
    let path = monitor_lock_path(config);
    if let Some(identity) = read_monitor_identity(&path) {
        if monitor_identity_matches(&identity) {
            return true;
        }
    }

    if monitor_lock_is_held(&path) {
        return true;
    }
    let _ = fs::remove_file(path);
    false
}

pub(super) fn stop_monitor_worker(config: &Config, runner: &Runner) -> Result<()> {
    let path = monitor_lock_path(config);
    let Some(identity) = read_monitor_identity(&path) else {
        if monitor_lock_is_held(&path) {
            return Err("monitor lock identity is missing or invalid; refusing to signal an unverified process".to_string());
        }
        let _ = fs::remove_file(path);
        return Ok(());
    };

    // 记录里的进程已经对不上（`/proc` 读不到，或 start_time 变了 = pid 被复用）。
    // 绝不给一个校验不过的 pid 发信号；但也不该拦着停止——服务已经停了，那个残留
    // 进程阻塞在 netlink 事件上、无事可做，下一次网络事件就会重读 `monitor_required`
    // 自己退出。
    if !monitor_identity_matches(&identity) {
        settle(config, &path, &identity);
        return Ok(());
    }

    logger::info_key(config, LogKey::NetworkMonitorStopped, &[]);
    signal_monitor_process_group(runner, identity.pid, SIGTERM);
    if wait_until_stopped(&identity) {
        settle(config, &path, &identity);
        return Ok(());
    }

    // 2 秒后身份已经校验不了（进程换人了 / `/proc` 读不到）：同样不冒险 SIGKILL。
    if !monitor_identity_matches(&identity) {
        settle(config, &path, &identity);
        return Ok(());
    }
    signal_monitor_process_group(runner, identity.pid, SIGKILL);
    if wait_until_stopped(&identity) {
        settle(config, &path, &identity);
        return Ok(());
    }

    Err("monitor remains alive after SIGKILL; retaining lock".to_string())
}

/// 等到记录里的进程不再是那个进程（SIGTERM/SIGKILL 生效，或 pid 被复用）。
fn wait_until_stopped(identity: &MonitorIdentity) -> bool {
    for _ in 0..20 {
        if !monitor_identity_matches(identity) {
            return true;
        }
        thread::sleep(Duration::from_millis(100));
    }
    false
}

/// 收尾：记录里的进程确实没了才删锁文件。
///
/// 进程还在、只是校验不过（`/proc/<pid>/environ` 读不到）时留着文件、记一条日志：
/// 这时删掉文件，下一个 worker 会另建一份锁，两个监控会同时改防火墙。
///
/// 返回 `()` 而不是 `Result` 是刻意的：服务已经停了，监控收尾失败不该让整次
/// 「停止」变成失败——那正是「已停止 + 停止失败」同时出现的由来。
fn settle(config: &Config, path: &std::path::Path, identity: &MonitorIdentity) {
    if recorded_process_alive(identity) {
        logger::warn_key(
            config,
            LogKey::NetworkMonitorUnverified,
            &[arg(
                "error",
                "process is alive but its identity cannot be verified",
            )],
        );
        return;
    }
    let _ = fs::remove_file(path);
}

fn signal_monitor_process_group(runner: &Runner, pid: u32, sig: i32) {
    #[cfg(unix)]
    {
        if let Ok(pid_num) = i32::try_from(pid) {
            runner.signal(-pid_num, sig);
            runner.signal(pid_num, sig);
        }
    }
    #[cfg(not(unix))]
    {
        if let Ok(pid_num) = i32::try_from(pid) {
            runner.signal(pid_num, sig);
        }
    }
}

pub(super) fn spawn_monitor_worker(config: &Config) -> Result<()> {
    let exe = env::current_exe().unwrap_or_else(|_| config.paths.bin.join("boxctl"));
    let token = generate_monitor_token()?;
    let mut command = Command::new(exe);
    command
        .arg("--db")
        .arg(config.paths.db.as_os_str())
        .arg("monitor")
        .env(MONITOR_WORKER_ENV, "1")
        .env(MONITOR_TOKEN_ENV, token)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());

    #[cfg(unix)]
    unsafe {
        command.pre_exec(|| {
            nix::unistd::setsid()
                .map(|_| ())
                .map_err(std::io::Error::from)
        });
    }

    command
        .spawn()
        .map_err(|err| format!("start network monitor failed: {err}"))?;
    Ok(())
}

pub(super) fn handle_network_change(
    live_config: &Config,
    runner: &Runner,
    iface_cache: &mut Option<String>,
) -> Result<()> {
    let observation = current_observation_cached(runner, iface_cache);
    let state_changed = !wifi_state_matches(live_config, &observation);

    if state_changed {
        let result = apply_network_control_policy(live_config, runner, observation)?;
        if result.handled {
            save_wifi_state(live_config, &result.observation)?;
        }
    }

    if let Err(err) = refresh_local_ip_rules_if_running(live_config, runner) {
        logger::warn_key(
            live_config,
            LogKey::LocalIpLoopUpdateFailed,
            &[arg("error", err)],
        );
    }
    Ok(())
}

pub(super) fn load_live_config(config: &Config) -> Config {
    Config::load(config.paths.clone(), ConfigOverrides::default()).unwrap_or_else(|err| {
        logger::warn_key(
            config,
            LogKey::RuntimeConfigReadFailed,
            &[arg("error", err)],
        );
        config.clone()
    })
}
