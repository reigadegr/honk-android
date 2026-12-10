# Honk for Android (`honk-android`)

将基于 Linux eBPF 的新一代透明代理核心 **[daeuniverse/honk](https://github.com/daeuniverse/honk)** 完整移植至 **Android ARM64（GKI Linux 6.1+ / 6.6+）** 平台，并深度集成 **[boxproxy/boxproxy](https://github.com/boxproxy/boxproxy)** 客户端与内嵌 **[Zakkaus/doona](https://github.com/Zakkaus/doona)** 原生面板。

> **免刷机、零环境变量、单二进制开箱即用**：全程仅在 `/data` 用户空间与内核 eBPF 子系统运行，无需刷写任何系统/boot 分区镜像。

---

## 核心特性

| 模块 | 状态与说明 |
| --- | --- |
| **Android GKI 6.1+ / 6.6+ eBPF 数据面** | 全部 8 个 L2/L3 TC 分类器 + 6 个根 cgroup 程序 + `daens` `sk_lookup` + `freplace` 路由扩展通过 GKI 6.1+ / 6.6+ Verifier；6.6+ 保持原生 TCX，6.1–6.5 自动回退 Netlink `clsact`/`cls_bpf` 并支持 BTF map-in-map 路由描述符（详见 [`ANDROID-DATAPATH.md`](./ANDROID-DATAPATH.md)） |
| **Android 网络栈自适配** | 启动时自动将根 cgroup legacy BPF 钩子无损升级为 `BPF_F_ALLOW_MULTI`；`DAE_BYPASS_MARK=0x10000000` 叠加 `sk->sk_mark` 旁路与 `TC_ACT_UNSPEC` 直连放行，免疫高通蜂窝 `qcom_qos_reset_POSTROUTING` 抹标并保留 QoS 标记；`wan_interface: auto` 优先经 UDP `connect()` 求值 Android `ip rule` 并监听 `RTMGRP_IPV4/IPV6_RULE` 动态跟踪 5G 蜂窝 / Wi-Fi 切换 |
| **完整 UDP / QUIC 透明代理 & 内核追踪** | 支持完整 UDP / HTTP3 (QUIC) 透明转发、节点评分 QUIC 探测，并新增 ARM64 `kprobe`/`kretprobe` 内核 UDP 接收跟踪回退（解决 GKI 6.1+ / 6.6+ `fentry` `ENOTSUPP` 问题） |
| **数据路径实时健康校验** | 通过 `BPF_PROG_QUERY` 与 Netlink `cls_bpf` 实时核查 cgroup、`daens` `sk_lookup` 与 TC 链，Doona 面板数据路径完整显示 **`活动 / 已附加 / 健康`** |
| **与官方原版 BoxProxy 完美共存** | 独立包名 **`com.boxproxy.honk`**（桌面名称 **`BoxProxy Honk`**，快捷磁贴 **`Box Honk`**，独立自启脚本 `/data/adb/service.d/boxproxy-honk.sh` 与独立沙盒目录 `/data/user/0/com.boxproxy.honk/files/box`），**无需卸载官方原版 `com.boxproxy.box`** |
| **前后端分离纯 Rust 托管后端** | 在保持原版 BoxProxy `v274` Jetpack Compose / Miuix UI 零改动的前提下，通过 9 处非 UI 窄口与 `classesN.dex` SDK 对接应用托管子进程 `libboxproxyd.so`（静态 ARM64 musl，4KB 页对齐、W^X 合规、无外置守护与 `backend.json`），全面接管 Root 命令执行、Clash HTTP+WS 反代、6 表历史采样、配置/规则集/订阅解析、沙盒文件/日志与流式 ZIP 备份（详见 [`boxproxy/docs/DECOUPLED-ARCHITECTURE.md`](./boxproxy/docs/DECOUPLED-ARCHITECTURE.md)） |
| **双面板无缝协同** | 同时启用本机 `Clash API`（`127.0.0.1:9090`，驱动 BoxProxy 原生「面板」页）与内嵌 **Doona 原生面板**（`0.1.0-rc.8` / `2e43b66`，`http://127.0.0.1:9527/ui/`，BoxProxy 首页点击「WebUI」免密直连；支持配置读写、`--store db` 修订历史、规则模式下「节点策略选择」联动总策略组、代理链与组出口节点编辑、全部 8 项内存与独立 cgroup 遥测指标、地理数据更新及 **核心在线检测更新与热重启**） |
| **双端核心在线更新** | 内核 Native API `/api/v1/x-honk/core/update`（Doona **设置 → 核心更新**）与 `BoxProxy Honk` **工具 → 更新核心** 均原生对接 `Wcoom/honk-android` GitHub Releases，支持 SHA-256 与 ELF64 校验后原子替换并分离自重启 |
| **DNS 双栈容错与规范兼容** | 修复 DNS 响应 QNAME 大小写敏感校验缺陷（RFC 1035/4343）；`asis` 域名支持正缓存复用与 `bootstrap`/`fallback` 核验消除 `0ms SERVFAIL`、`400ms`/`1200ms` 阶梯 UDP 重传、DoH HTTP/2 PING（25s/5s）保活与 Bootstrap 40% `fallback_resolver` 预算预留 |
| **USB 共享网络免劫持** | 内核 `wan_egress_l3` 自动放行 `rndis0`/`ncm0`/`usb0` 转发包，默认配置放行 `dnsmasq`，开启 USB 热点不劫持宿主电脑流量 |

---

## 快速安装（正式版 Release）

请前往 **[GitHub Releases](https://github.com/Wcoom/honk-android/releases/latest)** 下载正式版预编译成品：

- **零部署**：APK 已内嵌 `honk` 核心、`boxctl`、`boxbpf` 与默认 `config.dae`，安装后首次启动自动落到应用数据目录，**不需要 adb push、不需要手写配置**
- **人类零基础图文级分步教程**：请阅读 **[`GUIDE.md`](./GUIDE.md)**
- **AI 助手全自动部署 Skill**：请将 **[`skill/honk-android/SKILL.md`](./skill/honk-android/SKILL.md)** 提供给 Antigravity / Claude Code / Cursor / Codex / Gemini CLI，即可自动完成环境体检、配置迁移、推送安装与全链路验证。

### 三步用起来

```bash
adb install apk/BoxProxy-honk-arm64.apk
```

1. 打开 `BoxProxy Honk` 并允许 Root —— 首次启动会自动完成自举（核心装到 `files/box/bin/honk`，
   默认配置写到 `files/box/honk/config.dae`，日志里有两行 `[bootstrap]` 可确认）。
2. 首次启动已自动把代理核心设为 `Honk`、配置文件设为 `config.dae`（客户端默认写的 `mihomo`
   指向一个本包没带的二进制，自举时会换掉，只换这一次）；确认代理模式为 `eBPF` → 首页 **启动**。
   *想换核心（含已手动装好的 mihomo 等）随时在 设置 → 代理核心 里改，自举不会覆盖你的选择。*
3. 首页 **WebUI**（或底部 **面板**）打开内嵌 Doona 面板 → **节点 → 添加订阅** → 粘贴订阅链接 → 保存。
   *首次导入把「下载路由」选 **直连** —— 此时还没有可用节点，按路由规则会落到占位节点上直接失败。*
   honk 会热重载，节点随即出现；之后就是普通代理软件那套用法。

随包默认配置**不依赖** `geosite.dat` / `geoip.dat`：只做「私网 + 大陆域名/App 直连、
其余走代理」，保证装完就能跑。想要 7 源融合精细分流（大陆域名/IP 全量直连、广告拦截、
WebRTC 防泄漏、地区自动优选组），把 `config/config.example.dae` 覆盖上去即可，
该模板自带地理数据自动下载与校验。

### Release 资产说明

| 文件 | 说明 |
| --- | --- |
| `honk-android-release-v1.0.13-arm64.tar.gz` | 完整正式版一体包（含二进制、重构纯 Rust 托管后端共存版 APK、原生 `direct(must)` 配置模板、指南、AI Skill、补丁与校验和） |
| `honk-android-arm64` | 静态链接 `aarch64-unknown-linux-musl` 的 `honk-core`（支持 GKI 6.1+ / 6.6+，基于上游 `8b0687bc`，含高通蜂窝 `sk->sk_mark` 旁路与直连 `TC_ACT_UNSPEC` 修复、WAN/LAN 原生 `direct(must)` UDP 过期续传、`MaybeUninit` UB 与非 Android cgroup 门控修复、`asis` SNI 核验去 `0ms SERVFAIL`、DoH H2 PING 保活、Android `ip rule` 切网监听、独立 cgroup 内存遥测、核心在线更新与 Doona `2e43b66` 前端） |
| `boxctl-android-arm64` | 纯 Rust 静态编译 `boxctl`（适配 `honk` / `meow` 核心、`ebpf` 模式、`network-match` 策略、`boot` 自启、独立 `/honk` cgroup、`clashapi_history` 6 表统计与 `com.boxproxy.honk` 共存目录） |
| `BoxProxy-honk-arm64.apk` | 基于官方新版 BoxProxy (`26.11.30.925e14a` / `v274`) 前后端分离纯 Rust 托管后端版（零 UI 改动，内嵌 `libboxproxyd.so` + `classesN.dex` + 纯 Rust `boxctl`/`boxbpf`），独立包名 **`com.boxproxy.honk`**（`BoxProxy Honk`），同签名证书支持 `adb install -r` 免卸载覆盖升级并与官方原版共存 |
| `config.example.dae` | 脱敏后的 Android 全功能 7 源融合分流配置模板（国内域名/App/IP 全面采用 `direct(must) && !dport(53)` 内核原生直连，前置 `dport(853)` 防私人 DNS 穿透，含去广告、WebRTC 防泄漏、抖音 CDN UDP DNS 优化及 `Wcoom/honk-rules-dat` 云端自动拉取） |
| `SHA256SUMS.txt` | 所有发布产物的 SHA-256 校验值 |

---

## 从源码交叉编译

### 环境依赖（Linux x86_64 宿主）

- Rust 工具链 `1.100.0` + target `aarch64-unknown-linux-musl`（eBPF 重编需 `nightly` + `rust-src` + `bpf-linker`）
- `zig`（默认读取 `/usr/lib/zig0.16/lib` 头文件，可通过环境变量 `ZIG_LIB` 覆盖）
- `cmake`、`llvm-ar-18`、`curl`

### 0. 一条命令出「全 release」APK（推荐）

```bash
./build-release-apk.sh --clean   # 构建 -> 审计 -> 签名
```

包内 5 个 ELF（`libhonkcore.so`、`libboxproxyd.so`、`boxctl`、`boxbpf`、内嵌的
`honk-ebpf.o`）来自三条互不相干的构建链。脚本在打包后把 APK 里的 ELF 抽出来，
断言「是 aarch64、已 strip、无调试节」，再跟刚编出来的产物逐字节比对——
apktool 会原样复用 `$WORK/lib` 下已有的 `.so`，**复用了旧产物比编成 debug 更难发现**。
缺工具链时加 `--fix` 自动装；只想复核已有包用 `--audit-only`。

> 不想在本机装 zig / llvm / apktool：`.github/workflows/release-apk.yml` 是同一条流水线的
> 云端版本，只能手动触发（Actions → Release APK → Run workflow），需要填底座 APK 的下载地址。
> 它与 `ci.yml` 完全解耦，push / PR 都不会触发。

### 1. 一键编译 `honk-core`（含内嵌 Doona 原生面板）

```bash
# 自动编译内置 webui/（标准版 + Lite）并静态链接 honk-core；如需改用远端预构建资源可设 FETCH_DOONA=1
./build.sh
# 产物：src/target/aarch64-unknown-linux-musl/release/honk-core
```

### 2. 一键编译 `boxproxy` 纯 Rust 后端组件（`boxctl` / `boxbpf` / `boxproxyd`）

```bash
./build-boxctl.sh
# 产物：boxproxy/target/aarch64-unknown-linux-musl/release/{boxctl,boxbpf,boxproxyd}
```

### 3. 一键构建并签名发行版 `BoxProxy-honk-arm64.apk`

```bash
# 先编出 honk 核心（第 1 步），脚本会把它作为 lib/arm64-v8a/libhonkcore.so 打进 APK
# 基于 com.boxproxy.honk v274 底座注入纯 Rust 后端与 classesN.dex（默认沿用 v1.0.1-v1.0.11 同签名证书，支持 adb install -r 覆盖升级）
UPSTREAM_APK=/path/to/BoxProxy-honk-v274.apk ./build-boxproxy-apk.sh
# 产物：boxproxy/dist/BoxProxy-honk-arm64.apk
```

> 核心为什么放在 `lib/arm64-v8a/` 而不是 `assets/`：Android 只保证 `nativeLibraryDir`
> 里的文件带可执行权限（`apk_data_file` 标签），安装时由 PackageManager 解出，
> 不需要运行时解压。`boxproxyd` 启动时再把它拷到 `$BOX_HOME/bin/honk`（`boxctl`
> 只认这个路径），见 `boxproxy/boxproxy-backend/src/bootstrap.rs`。只做「缺了才装」：
> 应用自带的「更新核心」写进来的新版本不会被随包版本覆盖回去。

### 4. 重新编译 eBPF 对象（仅修改 `src/crates/honk-ebpf` 时需要）

```bash
cd src/crates/honk-ebpf
env -u RUSTFLAGS CARGO_TARGET_DIR="$PWD/target" \
  cargo +nightly build --release -Zbuild-std=core --target bpfel-unknown-none
cp target/bpfel-unknown-none/release/honk-ebpf ../../target/honk-core.o
```

---

## 仓库目录结构

```text
honk-android/
├── src/                  honk 完整源码（同步上游 main 8b0687bc）+ Android 全功能适配
├── webui/                嵌入式 Doona 原生前端（同步上游 Zakkaus/doona 2e43b66 + 内存/更新扩展）
├── boxproxy/             boxproxy 纯 Rust 后端工作区（boxbpf-rs / boxctl / boxproxy-backend / boxproxyd + frontend-sdk + Smali 挂钩脚本）
├── toolchain/            zig + rust-lld 的 aarch64-linux-musl 交叉编译包装器
├── lib/                  静态链接所需的 aarch64 libc++ / libc++abi / compiler_rt 归档
├── config/               脱敏后的 Android 推荐配置模板（config.example.dae）
├── patches/              相对上游基线导出的独立补丁文件（honk-android.patch / boxctl-honk.patch）
├── skill/honk-android/   标准化 AI Agent 自动部署与排障 Skill（含一键部署脚本）
├── build.sh              一键交叉编译 honk-core
├── build-boxctl.sh       一键交叉编译 boxctl / boxbpf / boxproxyd
├── build-boxproxy-apk.sh 一键构建并签名发行版 BoxProxy-honk-arm64.apk
├── build-release-apk.sh  一条命令全 release 构建，并审计 APK 内嵌的每个 ELF
├── vtest.sh              手机端快速验证 eBPF Verifier 辅助脚本
├── stackmap.py           静态分析 eBPF 调用链栈深与指令数工具
├── setup-cgroup.sh       手工升级根 cgroup legacy BPF 钩子备用脚本（已内置进 honk-core）
├── GUIDE.md              人类使用与部署完全指南
├── ANDROID-DATAPATH.md   Android GKI 6.6 eBPF Verifier 卡点根因与解法分析
├── PATCHES.md            对上游 honk 的改动技术清单
├── PROGRESS.md           完整研发、压测与验证记录
└── CHANGELOG.md          版本发布日志
```

---

## 致谢与开源协议

- 上游透明代理核心：[daeuniverse/honk](https://github.com/daeuniverse/honk)
- 原生 Web 控制面板：[Zakkaus/doona](https://github.com/Zakkaus/doona)
- Android 客户端与控制框架：[boxproxy/boxproxy](https://github.com/boxproxy/boxproxy)

本项目遵循上游 **[GNU General Public License v3.0 (GPL-3.0)](./LICENSE)** 开源协议。
