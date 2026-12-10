//! 首次启动自举：把随 APK 打包的核心与默认配置落到应用数据目录。
//!
//! 为什么需要这一步：Android 上唯一「安装即落地、且带可执行权限」的位置是
//! `lib/<abi>/`——PackageManager 会把它解到 `nativeLibraryDir`，SELinux 标签是
//! `apk_data_file`，可以直接 exec。而 `boxctl` 只认 `$BOX_HOME/bin/<core>` 这个
//! 路径（`Config::bin_path`），手动部署脚本也是往那里拷。两边对齐的办法就是
//! 启动时从 `nativeLibraryDir` 拷一次。
//!
//! 打包约定见 `build-boxproxy-apk.sh`：
//!
//! | APK 内路径 | 落地位置 |
//! |---|---|
//! | `lib/arm64-v8a/libhonkcore.so` | `$BOX_HOME/bin/honk` |
//! | （内嵌字符串） | `$BOX_HOME/honk/config.dae` |
//!
//! 只做「缺了才装」：应用自带的「更新核心」会把新版本写进同一个 `bin/honk`，
//! 每次启动无条件覆盖会把用户升级过的核心打回 APK 里的旧版本。

use std::path::Path;

/// 随包核心在 `nativeLibraryDir` 里的文件名。必须以 `lib*.so` 命名，否则
/// PackageManager 不会解压（`extractNativeLibs` 走的是 `lib/` 目录的白名单规则）。
const BUNDLED_CORE: &str = "libhonkcore.so";

/// 落地后的核心名，同时也是 `$BOX_HOME` 下的配置目录名（`Config::core_dir`）。
const CORE_NAME: &str = "honk";

/// 首次启动写入的默认配置。
///
/// 刻意**不依赖** `geosite.dat` / `geoip.dat`：地理数据缺失时 honk 的准入会直接
/// 失败，而首次启动时既没有代理可走、国内也拉不到 GitHub 上的规则库。所以默认
/// 配置只用 `suffix:` / `dip:` / `pname:` 三种不依赖地理库的条件，保证「装完就能
/// 跑，导入订阅就能用」。想要 7 源融合精细分流，换成 `config/config.example.dae`。
const DEFAULT_CONFIG: &str = include_str!("defaults/config.dae");

/// 记录「当前 `bin/honk` 是由哪一版随包核心装出来的」，两个字段：
/// 随包源文件大小 + 落地文件大小。
///
/// 有它才能同时满足三件事：
/// 1. APK 升级、随包核心变大 → 换成新核心；
/// 2. 应用「更新核心」或用户手动替换过 `bin/honk` → 不覆盖（落地文件大小与记录不符）；
/// 3. 用户改过 `config.dae` → 不覆盖。
const STAMP: &str = ".honk.bundled";

/// 随包默认配置的文件名，`config_name` 里必须写它，`boxctl` 才能找到。
const DEFAULT_CONFIG_NAME: &str = "config.dae";

/// 记录「默认核心已经定过一次」，见 [`seed_core_choice`]。
const SEED_MARK: &str = ".core-choice-seeded";

pub fn ensure(home: &Path) {
    if let Some(dir) = self_dir() {
        install_core(home, &dir);
    }
    install_config(home);
    seed_core_choice(home);
}

/// `libboxproxyd.so` 所在目录，也就是 `nativeLibraryDir`。
fn self_dir() -> Option<std::path::PathBuf> {
    let exe = std::env::current_exe().ok()?;
    exe.parent().map(Path::to_path_buf)
}

fn install_core(home: &Path, lib_dir: &Path) {
    let src = lib_dir.join(BUNDLED_CORE);
    let Ok(meta) = std::fs::metadata(&src) else {
        // 不是从 APK 启动的（例如开发机直接跑 boxproxyd），没有随包核心可装。
        return;
    };
    if !meta.is_file() || meta.len() == 0 {
        return;
    }

    let bin_dir = home.join("bin");
    let dst = bin_dir.join(CORE_NAME);
    let stamp = bin_dir.join(STAMP);
    let src_size = meta.len();
    let dst_size = std::fs::metadata(&dst).ok().map(|m| m.len());

    match (dst_size, read_stamp(&stamp)) {
        // 没装过 → 装。
        (None, _) => {}
        // 装过，且落地文件仍是上次我们写下的那一份、随包版本也没变 → 不动。
        (Some(d), Some((s, ds))) if d == ds && s == src_size => return,
        // 装过，但落地文件被换过（应用「更新核心」/ 用户手动替换）→ 让给它。
        // 随包版本即使更新了也不覆盖：那个二进制才是用户当前在用的版本。
        (Some(d), Some((_, ds))) if d != ds => return,
        // 装过、文件没被换过、但随包核心变了（APK 升级）→ 换成新核心。
        (Some(_), Some(_)) => {}
        // 有文件但没戳（老版本或手动部署）→ 尊重现状。
        (Some(_), None) => return,
    }

    if let Err(e) = std::fs::create_dir_all(&bin_dir) {
        eprintln!("[bootstrap] create {} failed: {e}", bin_dir.display());
        return;
    }

    // 先写临时文件再 rename：拷贝途中被系统杀掉（应用切后台、低内存）会留下半个
    // 二进制，而 `bin/honk` 这个路径随时可能被启动——写一半的文件 exec 会失败。
    let tmp = bin_dir.join(format!("{CORE_NAME}.new"));
    match std::fs::copy(&src, &tmp) {
        Ok(written) => {
            if let Err(e) = set_executable(&tmp) {
                eprintln!("[bootstrap] chmod {} failed: {e}", tmp.display());
            }
            if let Err(e) = std::fs::rename(&tmp, &dst) {
                eprintln!("[bootstrap] rename to {} failed: {e}", dst.display());
                let _ = std::fs::remove_file(&tmp);
                return;
            }
            let _ = std::fs::write(&stamp, format!("{src_size} {written}"));
            eprintln!(
                "[bootstrap] installed bundled core -> {} ({} bytes)",
                dst.display(),
                written
            );
        }
        Err(e) => eprintln!("[bootstrap] copy {} failed: {e}", src.display()),
    }
}

/// 读戳文件，返回 `(随包源大小, 落地大小)`。格式坏了就当没有戳。
fn read_stamp(path: &Path) -> Option<(u64, u64)> {
    let text = std::fs::read_to_string(path).ok()?;
    let mut it = text.split_whitespace();
    let src = it.next()?.parse().ok()?;
    let dst = it.next()?.parse().ok()?;
    Some((src, dst))
}

fn install_config(home: &Path) {
    let dir = home.join(CORE_NAME);
    let path = dir.join("config.dae");
    if path.exists() {
        return;
    }
    if let Err(e) = std::fs::create_dir_all(dir.join("data")) {
        eprintln!("[bootstrap] create {} failed: {e}", dir.display());
        return;
    }
    match std::fs::write(&path, DEFAULT_CONFIG) {
        Ok(()) => eprintln!("[bootstrap] wrote default config -> {}", path.display()),
        Err(e) => eprintln!("[bootstrap] write {} failed: {e}", path.display()),
    }
}

/// 把「首次启动用哪个核心」从客户端的 `mihomo` 默认值改成随包的 `honk`。
///
/// 客户端建库时 `runtime_profile` 只写 `core_name = 'mihomo'`、`config_name =
/// 'config.yaml'`，而这个包里只有 `honk` 和 `honk/config.dae`：不换的话第一次点
/// 「启动」就是 `core not detected: .../bin/mihomo`，用户必须先去设置里手动选一次。
///
/// 只做一次（写 [`SEED_MARK`]），且只在「选中的核心没落地、随包 honk 在」时做：
/// 之后用户在界面上选谁就是谁，包括故意选一个还没装的核心。
///
/// 调用点有两处：`ensure`（盒子启动，多数情况）和 `read_profile`（客户端把库建得
/// 比盒子启动更晚时补一次）。
pub(crate) fn seed_core_choice(home: &Path) {
    let mark = home.join(SEED_MARK);
    if mark.exists() {
        return;
    }
    let bin = home.join("bin");
    if !bin.join(CORE_NAME).is_file() {
        return;
    }
    let db = home.join("box.db");
    if !db.is_file() {
        return;
    }
    let Ok(conn) = rusqlite::Connection::open(&db) else {
        return;
    };
    let _ = conn.pragma_update(None, "busy_timeout", 3000);
    // 表或行还不存在 = 客户端还没建库，留到下次再看。
    let Ok((selected, config_name)) = conn.query_row(
        "SELECT core_name, config_name FROM runtime_profile WHERE id = 1",
        [],
        |row| Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?)),
    ) else {
        return;
    };
    if plain_name(&selected) && bin.join(&selected).is_file() {
        let _ = std::fs::write(&mark, format!("kept {selected}\n"));
        return;
    }
    // 换核心的同时把配置名对到实际存在的那个文件上，否则换完仍然找不到配置。
    let selected_config = match config_name.trim() {
        name if plain_name(name) && home.join(CORE_NAME).join(name).is_file() => name.to_string(),
        _ if home.join(CORE_NAME).join(DEFAULT_CONFIG_NAME).is_file() => {
            DEFAULT_CONFIG_NAME.to_string()
        }
        _ => config_name.clone(),
    };
    let updated = conn.execute(
        "UPDATE runtime_profile SET core_name = ?1, config_name = ?2 WHERE id = 1",
        rusqlite::params![CORE_NAME, selected_config],
    );
    match updated {
        Ok(_) => {
            let _ = std::fs::write(&mark, format!("{selected} -> {CORE_NAME}\n"));
            eprintln!(
                "[bootstrap] core '{selected}' is not installed; using bundled '{CORE_NAME}' with '{selected_config}'"
            );
        }
        // 库被客户端占着写锁：不写戳，下次启动再试。
        Err(e) => eprintln!("[bootstrap] seed core choice failed: {e}"),
    }
}

/// 核心名会拼进路径，拒绝任何带目录分隔的名字。
fn plain_name(name: &str) -> bool {
    !name.is_empty() && !name.contains(['/', '\\']) && name != "." && name != ".."
}

#[cfg(unix)]
fn set_executable(path: &Path) -> std::io::Result<()> {
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755))
}

#[cfg(not(unix))]
fn set_executable(_path: &Path) -> std::io::Result<()> {
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp(name: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("boxproxy-bootstrap-{name}"));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn installs_core_and_config_once() {
        let lib = tmp("lib");
        let home = tmp("home");
        std::fs::write(lib.join(BUNDLED_CORE), b"fake-core").unwrap();

        install_core(&home, &lib);
        install_config(&home);
        let core = home.join("bin/honk");
        assert_eq!(std::fs::read(&core).unwrap(), b"fake-core");
        assert!(home.join("honk/config.dae").is_file());

        // 应用「更新核心」写进来的新文件不该被随包版本覆盖。
        std::fs::write(&core, b"user-updated").unwrap();
        install_core(&home, &lib);
        assert_eq!(std::fs::read(&core).unwrap(), b"user-updated");

        // 用户改过的配置也不该被覆盖。
        std::fs::write(home.join("honk/config.dae"), "node {}\n").unwrap();
        install_config(&home);
        assert_eq!(
            std::fs::read_to_string(home.join("honk/config.dae")).unwrap(),
            "node {}\n"
        );
    }

    #[test]
    fn reinstalls_when_bundled_core_changes() {
        let lib = tmp("lib2");
        let home = tmp("home2");
        std::fs::write(lib.join(BUNDLED_CORE), b"v1").unwrap();
        install_core(&home, &lib);
        assert_eq!(std::fs::read(home.join("bin/honk")).unwrap(), b"v1");

        std::fs::write(lib.join(BUNDLED_CORE), b"v2-longer").unwrap();
        install_core(&home, &lib);
        assert_eq!(std::fs::read(home.join("bin/honk")).unwrap(), b"v2-longer");
    }

    #[test]
    fn no_lib_dir_is_a_no_op() {
        let home = tmp("home3");
        install_core(&home, &tmp("empty-lib"));
        assert!(!home.join("bin/honk").exists());
        // 配置仍然要写：没有随包核心时（开发机直跑）也不该缺配置。
        install_config(&home);
        assert!(home.join("honk/config.dae").is_file());
    }

    #[test]
    fn default_config_is_geo_free() {
        // 默认配置一旦引用 geosite/geoip，首次启动（没有地理数据）就会准入失败。
        assert!(!DEFAULT_CONFIG.contains("geosite:"));
        assert!(!DEFAULT_CONFIG.contains("geoip:"));
    }

    /// 客户端建库时的样子：`mihomo` + `config.yaml`。
    fn seed_db(home: &Path, core: &str, config: &str) {
        let conn = rusqlite::Connection::open(home.join("box.db")).unwrap();
        conn.execute_batch(
            "CREATE TABLE IF NOT EXISTS runtime_profile (
                 id INTEGER PRIMARY KEY CHECK(id = 1),
                 core_name TEXT NOT NULL,
                 config_name TEXT NOT NULL
             );
             DELETE FROM runtime_profile;
             INSERT INTO runtime_profile (id, core_name, config_name) VALUES (1, 'mihomo', 'config.yaml');",
        )
        .unwrap();
        conn.execute(
            "UPDATE runtime_profile SET core_name = ?1, config_name = ?2 WHERE id = 1",
            rusqlite::params![core, config],
        )
        .unwrap();
    }

    fn seed_row(home: &Path) -> (String, String) {
        let conn = rusqlite::Connection::open(home.join("box.db")).unwrap();
        conn.query_row(
            "SELECT core_name, config_name FROM runtime_profile WHERE id = 1",
            [],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .unwrap()
    }

    #[test]
    fn switches_the_client_default_to_the_bundled_core() {
        let lib = tmp("seed-lib");
        let home = tmp("seed-home");
        std::fs::write(lib.join(BUNDLED_CORE), b"fake-core").unwrap();
        install_core(&home, &lib);
        install_config(&home);
        assert!(!home.join("bin/mihomo").exists());

        // 客户端还没建库：什么都不做，也不写戳，下次启动再看。
        seed_core_choice(&home);
        assert!(!home.join(SEED_MARK).exists());

        std::fs::create_dir_all(home.join("mihomo")).unwrap();
        std::fs::write(home.join("mihomo/config.yaml"), "# mihomo\n").unwrap();
        seed_db(&home, "mihomo", "config.yaml");
        seed_core_choice(&home);
        assert_eq!(seed_row(&home), ("honk".into(), DEFAULT_CONFIG_NAME.into()));
        assert!(home.join(SEED_MARK).is_file());

        // 戳一旦写下，用户后来的选择就不再被改。
        seed_db(&home, "mihomo", "config.yaml");
        seed_core_choice(&home);
        assert_eq!(seed_row(&home), ("mihomo".into(), "config.yaml".into()));
    }

    #[test]
    fn keeps_a_core_that_is_actually_installed() {
        let lib = tmp("seed-lib2");
        let home = tmp("seed-home2");
        std::fs::write(lib.join(BUNDLED_CORE), b"fake-core").unwrap();
        install_core(&home, &lib);
        std::fs::create_dir_all(home.join("bin")).unwrap();
        std::fs::write(home.join("bin/mihomo"), b"mihomo").unwrap();
        seed_db(&home, "mihomo", "config.yaml");

        seed_core_choice(&home);
        assert_eq!(seed_row(&home), ("mihomo".into(), "config.yaml".into()));
        assert!(home.join(SEED_MARK).is_file());
    }

    #[test]
    fn keeps_a_config_that_exists_under_the_bundled_core() {
        let lib = tmp("seed-lib3");
        let home = tmp("seed-home3");
        std::fs::write(lib.join(BUNDLED_CORE), b"fake-core").unwrap();
        install_core(&home, &lib);
        std::fs::create_dir_all(home.join("honk")).unwrap();
        std::fs::write(home.join("honk/config.yaml"), "# imported\n").unwrap();
        seed_db(&home, "mihomo", "config.yaml");

        seed_core_choice(&home);
        // 核心换掉，但配置名保留——客户端确实在 honk 目录下放了这份 yaml。
        assert_eq!(seed_row(&home), ("honk".into(), "config.yaml".into()));
    }
}
