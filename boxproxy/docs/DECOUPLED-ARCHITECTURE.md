# BoxProxy Honk 前后端分离架构（纯 Rust 应用托管后端）

## 1. 架构定位

在保持官方 BoxProxy `v274`（`com.boxproxy.honk`）原有 **Jetpack Compose / Miuix KMP / Material 3 / Vico / Sora / 快捷磁贴 / 常驻通知服务** 100% 视觉与交互零改动的前提下，将重业务逻辑、命令执行、配置解析、规则集提取、订阅处理、Clash API 反向代理、6 表 SQLite 历史统计、文件与日志检索以及 ZIP 备份恢复全面下沉至纯 Rust 四 Crate 后端工作区：

```text
[BoxProxy Honk 原生 UI (classes.dex, 零 UI 改动)]
        │  9 处非 UI 窄口挂钩
        ▼
[前端接入 SDK (classesN.dex: com.box.rust.RustBackendClient)]
        │  Loopback HTTP/WS (127.0.0.1:<随机端口>, 会话级 CSPRNG Bearer Token)
        │  仅单一应用托管子进程模式（已彻底撤销外置独立守护与 backend.json）
        ▼
[<nativeLibraryDir>/libboxproxyd.so (静态 ARM64 musl ELF, W^X 合规)]
  ├── boxproxyd         子进程入口、BOXPROXYD_READY 握手与 SIGTERM 优雅退出
  ├── boxproxy-backend  Axum 控制面 (/api/v1/*)、Clash HTTP+WS 反代、5s 增量采样器、clashapi-history.sock
  ├── boxctl            内核生命周期管理、SQLite v274/history 6 表、iptables/eBPF 规则与配置同步
  └── boxbpf-rs         纯 Rust eBPF xt_bpf socket-filter 编译、加载与固定工具（替代 C 版 boxbpf）
```

## 2. 应用托管生命周期（无外置守护）

- `AppApplication.onCreate()` 异步触发 `RustBackendClient.ensureStarted(ctx)`，直接从 `<nativeLibraryDir>/libboxproxyd.so` 启动托管子进程：
  `libboxproxyd.so --home /data/user/0/com.boxproxy.honk/files/box --listen 127.0.0.1:0 --mode embedded-daemon --print-ready`
- `libboxproxyd.so` 绑定随机回环端口并生成 48 位十六进制 CSPRNG Bearer Token，通过 stdout 打印单行 `BOXPROXYD_READY http://127.0.0.1:<port> <token>` 完成内存握手；磁盘**不写入** `backend.json`，亦不附带独立 `assets/boxctl/arm64-v8a/boxproxyd`。
- 位于 `lib/arm64-v8a/libboxproxyd.so` 且以 4KB 页对齐（`zipalign -f -p 4`）无压缩打包，完全符合 Android 10–17 W^X（`apk_data_file`）执行策略。
- 发生传输异常时，`RustBackendClient` 自动重置连接并无缝拉起新子进程重试一次。

## 2.1 首次启动自举（零部署）

APK 里除了 `libboxproxyd.so`，还带 `lib/arm64-v8a/libhonkcore.so`（即 `honk-core`）。`start_backend`
在 `BackendState::new` 之前调用 `bootstrap::ensure(home)`：

| APK 内路径 | 落地位置 | 时机 |
| --- | --- | --- |
| `lib/arm64-v8a/libhonkcore.so` | `$BOX_HOME/bin/honk`（`0755`） | 缺失、或戳记录显示随包核心已换代 |
| 内嵌字符串（`defaults/config.dae`） | `$BOX_HOME/honk/config.dae` | 仅缺失时 |

- 为什么放 `lib/`：Android 只保证 `nativeLibraryDir` 内的文件带可执行权限（`apk_data_file`），
  且由 PackageManager 在安装时解出，不需要运行时解压 APK。
- 为什么拷到 `bin/` 而不是直接 exec `nativeLibraryDir` 里的那份：`boxctl` 的 `Config::bin_path`
  只认 `$BOX_HOME/bin/<core>`，手动部署脚本、`list_cores` 的「已安装」判定、应用「更新核心」
  写回的位置也都是它。对齐这个路径，运行时行为与手动部署完全一致。
- 为什么只「缺了才装」：应用自带的核心更新会把新版本写进同一个 `bin/honk`，无条件覆盖会把
  用户升级过的核心打回 APK 里的旧版本。`.honk.bundled` 戳同时记录随包源大小与落地文件大小，
  只有「落地文件仍是我们写的那一份」且「随包版本变了」时才重装。
- 默认配置刻意不引用 `geosite:` / `geoip:`：地理数据缺失会让配置准入直接失败。详见
  `boxproxy-backend/src/defaults/config.dae` 头部注释。

## 3. 9 处非 UI Smali 窄口挂钩

| # | 原始方法 | 接管目标 | 后端端点 |
| --- | --- | --- | --- |
| 1 | `AppApplication.onCreate` | 预热纯 Rust 托管后端 | `libboxproxyd.so` 握手 |
| 2 | `t76.v` (`x76.f` / libsu) | 全部 34 处 Root / `boxctl` 命令执行 | `POST /api/v1/exec` |
| 3 | `kv0.v` (`x76.i`, `l != 0`) | Root 可用性探测（保留 `:pswitch_0`） | `GET /api/v1/health` |
| 4 | `mt0.g` (`:cond_1` 默认分支) | Clash API 端点发现与透明 HTTP+WS 代理（含 `.dae` `clash_api` 块解析） | `GET /api/v1/clash/endpoint` + `/*` |
| 5 | `na6.e` | YAML / JSON / JSONC 配置解析与递归 `<<` 展开 | `POST /api/v1/config/parse` |
| 6 | `na6.c` | Mihomo / Meow `rule-providers` 提取 | `POST /api/v1/rules/providers/parse` |
| 7 | `na6.d` | Sing-box `rule_set` 提取 | `POST /api/v1/rules/providers/parse` |
| 8 | `e52.r` | `Subscription-Userinfo` 流量头解析 | `POST /api/v1/subscription/userinfo` |
| 9 | `lf0.t` | 流式文件 SHA-256 校验（含沙盒外安全回退） | `POST /api/v1/files/sha256` |

## 4. 构建方式

```bash
# 仅交叉编译 boxctl / boxbpf / boxproxyd 静态 ARM64 ELF
./build-boxctl.sh

# 完整构建并签名发行版 com.boxproxy.honk APK（默认与 v1.0.1-v1.0.11 同证书可免卸载覆盖安装）
UPSTREAM_APK=/path/to/com.boxproxy.honk-v274.apk ./build-boxproxy-apk.sh
```
