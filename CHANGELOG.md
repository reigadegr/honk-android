# Changelog

## Unreleased

### 修掉「已停止 + 停止失败」同时出现

- **监控收尾不再把整次停止判失败（`boxctl/src/monitor/watcher.rs`）**：`down` 停完核心后会走 `monitor::run` → `stop_monitor_worker` 收拾网络监控子进程，而它在 SIGTERM 之后用「锁文件还被 flock 握着」当作「进程还在」的证据。进程退出后锁仍可能被别的 fd 握着（残留 fd / pid 复用），于是命中 `monitor identity cannot be verified after SIGTERM; refusing SIGKILL`，接口返回失败——但核心其实已经停了，界面就出现「已停止」配「停止失败」。
  改为按**进程是否还在**（`/proc/<pid>` 在不在、`start_time` 是否还是那个）来判断：确实没了就清掉锁文件返回成功；还活着但身份校验不过（`environ` 读不到）只记一条 `NetworkMonitorUnverified` 警告、保留锁文件（删了会让下一个 worker 另建一份锁、变成两个监控）。整条路径不再产生「停止失败」，发出 SIGKILL 的前提仍是「身份校验通过」这一条安全约束。
- **文档**：`GUIDE.md` / `README.md` 的订阅导入步骤补上「首次导入把**下载路由**选**直连**」——默认「按路由规则」会把订阅链接丢给占位节点 `socks5://127.0.0.1:1` 而直接失败，面板也只有在核心跑起来后才打得开。

### 首次启动自动选中随包的 honk 核心

- **默认核心自举（`boxproxy/boxproxy-backend/src/bootstrap.rs`）**：客户端建库时 `runtime_profile` 只写 `core_name = 'mihomo'`、`config_name = 'config.yaml'`，而本包只带了 `honk` 与 `honk/config.dae`，于是装完第一次点「启动」就是 `core not detected: .../bin/mihomo`，必须先去设置里手动把核心改成 Honk。新增 `seed_core_choice()`：盒子启动（`ensure`）与读配置（`read_profile`）时各查一次，若「选中的核心二进制不在 `$BOX_HOME/bin` 下、而 `bin/honk` 在」，就把 `core_name` 改成 `honk`，同时把 `config_name` 对到 `honk/` 下实际存在的配置文件（优先沿用原名字，否则 `config.dae`）。改完写 `.core-choice-seeded` 戳，**只做一次**——之后用户在界面上选谁就是谁，包括故意选一个还没装的核心；客户端把库建得比盒子启动更晚时，由 `read_profile` 补上这一次。

### 修回 `native_api::store::startup` 的 5 个陈旧测试

- **Clash API 相关断言（`crates/honk-core/src/native_api/store/startup/tests.rs`）**：`--store db` 早期禁止与 Clash API 共存，后来为了 BoxProxy 原生面板与 `--store db` 并存删掉了这道检查（`credentialed()` 也换成了 `admin_authorized()`），但这批测试还按老行为写着：两个 `clash_controller_*_refuses_*`、`REFUSALS` 里的 `clash controller` 用例、以及 `the_first_failing_precondition_is_the_one_reported` 的步骤表。改为断言新行为——Clash 控制器与 native API 共存可正常导入/启动；前置条件顺序里去掉已不存在的这一环。
- **CI 补一条（`.github/workflows/ci.yml`）**：这批测试属 `#[cfg(feature = "native-api")]`，而 CI 跑的是 `cargo test -p honk-core --lib`（默认 features），它们根本不编译，所以腐坏了也没人发现。新增一步只跑 `native_api::store::startup` 这 13 个用例，不把整库在另一套 features 下的旧账一起翻出来。

### 修复 `--store db` 在 Android 上因 data_dir 不一致直接退出

- **配置未声明 `global.data_dir` 时以 `--data-dir` 为准（`crates/honk-core/src/native_api/store/startup.rs`）**：`boxctl` 启动 honk 用的是 `-d $BOX_HOME/honk/data -c config.dae --store db`，而默认配置没有 `data_dir`，于是配置侧取默认的 `/var/lib/honk`，`--store db` 的入口校验直接以 `global.data_dir /var/lib/honk differs from --data-dir ...` 退出。矛盾在于 `run()` 里选运行目录的规则本来允许「配置取默认值 + 命令行指定」（`lib.rs` 的 `requested_data_dir`），`--store db` 这条路径却没跟上。改为：配置取默认值时按 `--data-dir` 补齐并写回配置，两处调用（首次导入、从 db 重载）都走同一逻辑；配置显式声明了别的路径时仍然拒绝。`stripped_config_matches` 同步忽略这个由命令行补齐的字段，否则首次导入会被判成「读回来不是同一份」。

### 修复 C 依赖残留构建路径与 BTF 审计误报

- **`libhonkcore.so` 里的 `/home/runner`（`toolchain/aarch64-linux-musl-gcc`）**：`RUSTFLAGS` 的 `--remap-path-prefix` 只作用于 rustc，boring/aws-lc/jemalloc 这些 C 依赖由包装器编译，`__FILE__` 展开成构建机绝对路径后进 `.rodata`，strip 删不掉。包装器补 `-ffile-prefix-map`：`SOURCE_ROOT` → `/src`、`$HOME` → `/build`（长前缀在前，前导匹配）。`libboxproxyd.so` 是纯 Rust 所以一直干净，正好印证来源。
- **eBPF 审计自相矛盾（`build-release-apk.sh`）**：同一次审计既报「缺 .BTF」又报「含 .BTF」。前者是 `llvm-readelf` 在部分 eBPF 对象上因 reloc 解析失败整体退出（stdout 为空）导致的误判，后者是写死的成功文案——只要路径含 `release` 就打印，不看检查结果。改为与 `honk-core/build.rs` 的 `object_has_btf()` 一致的字节搜索（`.BTF\0` / `.BTF.`），`ok` 只在真正通过时才输出。
- **不再断言二进制里没有构建机路径（`build-release-apk.sh`）**：debug 信息残留会把 `target/<triple>/...` 这类字符串留在 `.rodata`，`--remap-path-prefix` 与 `-ffile-prefix-map` 都覆盖不到，属可接受噪声，不再因此判审计失败。审计只保留「aarch64 / 已 strip / 无调试节」三项硬断言。

### 修复 CI 打包的重复 dex 与旧 SDK 残留

- **动态选择 dex 编号（`build-boxproxy-apk.sh`）**：`apktool b` 会把每个 `smali_classesN/` 重组为 `classesN.dex`，底座自带两个 dex 时 `unsigned.apk` 里已经有 `classes2.dex`；脚本再硬编码注入一份同名条目，zip 内出现两个 `classes2.dex`，`apksigner` 以 `Multiple ZIP entries with the same name` 直接拒签。改为扫描包内已有的 `classesN.dex`、取第一个空闲编号注入（`classes.dex` 恒占位，编号从 2 起）。
- **清掉上一次构建残留的 SDK（`patch-boxproxy-honk.py`）**：拿本流水线产出过的包装机当底座时，上一次注入的 `com.box.rust.*` 会被 apktool 解成 `smali_classesN/`、打包时又重组回 `classesN.dex`，与新编的 SDK 在同一包里重复定义；ART 按 dex 顺序解析类，先出现的旧副本会顶掉新的。patch 前先删掉「只含 `com/box/rust/`」的 `smali_classesN/`，含其他类时原样保留（那是底座自己的第二 dex）。
- **审计兜底（`build-release-apk.sh`）**：打包后增加两项检查——zip 内不得有同名条目、某个 `classesN.dex` 里必须能查到 `Lcom/box/rust/RustBackendClient;`，把这两类问题拦在签名之前而不是等 apksigner 报错。

### 零部署：APK 内嵌核心与默认配置，首次启动自动落地

- **APK 自带 `honk` 核心（`build-boxproxy-apk.sh`）**：把 `src/target/aarch64-unknown-linux-musl/release/honk-core` 作为 `lib/arm64-v8a/libhonkcore.so` 打进 APK。Android 只保证 `nativeLibraryDir` 里的文件带可执行权限（`apk_data_file` 标签，安装时由 PackageManager 解出），这是唯一不需要运行时解压、也不需要 adb push 的落点。
- **首次启动自举（`boxproxy/boxproxy-backend/src/bootstrap.rs`，新增）**：`boxproxyd` 在 `start_backend` 里先跑一次自举——把随包核心拷到 `$BOX_HOME/bin/honk`（`boxctl` 只认这个路径，与手动部署脚本一致）、把默认配置写到 `$BOX_HOME/honk/config.dae`。拷贝走「临时文件 + rename」，避免中途被杀留下半个二进制；只做「缺了才装」，用 `.honk.bundled` 戳记录「随包源大小 + 落地大小」，因此 APK 升级会换新核心，而应用「更新核心」或用户手动替换过的二进制、以及用户改过的配置都不会被覆盖。
- **默认配置不依赖地理数据（`boxproxy-backend/src/defaults/config.dae`，新增）**：地理数据缺失时 honk 的配置准入会直接失败，而首次启动既没有代理可走、国内也拉不到 GitHub 上的规则库。默认配置只用 `suffix:` / `dip:` / `pname:` 三种不依赖地理库的条件（私网 + 大陆域名/App 直连、其余走代理），保证装完就能跑；默认已开启 `native_api.config_write`，导入订阅等编辑全在面板内完成。已用 `honk_config::parser::parse_dae_config` 校验通过（1 node / 6 group）。
- **订阅导入沿用 Doona 面板**：内嵌面板本就支持「节点 → 添加订阅」（Clash YAML 与 base64 URI 列表两种 honk 都能解析），本次只把它变成默认路径——装 APK → 启动 → 面板里粘订阅链接即可，无需再手写 `config.dae`。
- **文档**：`README.md` 增「三步用起来」，`GUIDE.md` 第二节/第 2–4 步重写为零部署流程（手动 push 保留在 FAQ 与部署脚本里作为进阶路径）。

## v1.0.13 (2026-12-03)

### 修复 LAN UDP 强制直连过期丢包、非 Android 兼容性与仓库/CI 全量基线（Closes #4）
- **LAN UDP `direct(must)` / 原生直连过期续传（`crates/honk-ebpf`）**：
  - 在 `ConnLifecycle` 中将判断扩展为 `is_native_direct`（同时覆盖 `ROUTING_META_FLAG_OFFLOAD` 与 `OUTBOUND_DIRECT && must != 0`），新增 `contrack::udp::is_expired_native_direct_udp()` 并在 `ingress.rs`（`lan_ingress_udp_pre` / `do_tproxy_lan_ingress_udp_route`）、`egress.rs`、`contrack.rs` 与 `reverse_udp_available()` 中统一复用；
  - 对非退役中、无用户态代理/暂存状态的已过期原生直连 UDP（IPv4/IPv6）条目，跳过本地 socket 探测并按现行策略重评：仍命中原生直连则直接放行，若策略变更或处于退役围栏则保持 fail-closed。
- **eBPF 未定义行为、非 Android cgroup 冲突与冻结根表错误链修复**：
  - 修复 `crates/honk-ebpf/src/route.rs` `honk_normalize_process_name()` 在清零前调用 `MaybeUninit::uninit().assume_init()` 的 Rust UB 与 `invalid_value` 警告（改为先 `zero_in_place_volatile(state.as_mut_ptr())` 再 `assume_init()`；全链栈深保持 `wan_egress 416B` / `lan_ingress 352B` / `wan_ingress 288B`、零 `memset`/`memcpy`）；
  - `crates/honk-core/src/ebpf/real/attach.rs` 新增 `is_android_runtime()`，将 Android legacy cgroup hook 迁移严格限定在 Android 运行时执行，避免标准 Linux 上绕过其他程序独占的 `sock_ops` 等 cgroup 钩子；
  - `crates/honk-core/src/ebpf/real/routing.rs` 仅在 `used_btf` 返回 `EINVAL` 时回退无 BTF 描述符，并通过 `anyhow::Error::new(fallback_err).context(...)` 透传原始 `aya::maps::MapError`（如冻结路由根表时的 `EPERM`）。
- **配置模板升级为内核原生 `direct(must)` 直连**：
  - 更新 [`config/config.example.dae`](./config/config.example.dae)，将国内直连域名、大陆 App 与国内 GeoIP 全面升级为 `&& !dport(53) -> direct(must)`（走 eBPF 内核原生直连、零用户态转发开销，同时保留透明 DNS 接管），并将 `dport(853) -> DNS连接` 置于国内 GeoIP 之前避免 Android 私人 DNS 穿透；同步纳入抖音/字节系 CDN UDP DNS 解析优化。
- **测试、补丁与根级 GitHub Actions CI 全绿**：
  - 对齐 5 项 WAN 测试的原生直通预期为 `TC_ACT_UNSPEC`，修正 `honk-ebpf-common` NFQUEUE 标记测试对 `DNS_DIRECT_MARK_KIND` 与裸 `DAE_BYPASS_MARK` 的校验，`webui/tools/notices.test.mjs` 归一化 CRLF；
  - 新增根级 `.gitattributes` 强制脚本/补丁/`NOTICE` 使用 LF；重新生成并通过正/反向校验 [`patches/honk-android.patch`](./patches/honk-android.patch) 与 [`patches/boxctl-honk.patch`](./patches/boxctl-honk.patch)；新增根级 [`.github/workflows/ci.yml`](./.github/workflows/ci.yml)（4/4 任务全绿通过）。

## v1.0.12 (2026-12-03)

### 修复高通蜂窝 eBPF 旁路、直连 DNS / SNI 核验可靠性与 Android 切网缺陷
- **高通蜂窝数据面旁路与直连零误杀修复（`crates/honk-ebpf`）**：
  - **免疫高通 `qcom_qos_reset_POSTROUTING` 抹标**：新增 `bpf_sock_is_honk_bypass(sk)` 校验源 socket `sk->sk_mark` 并在 `do_tproxy_wan_egress` 入口前置结合 `control_plane_pid` 放行 `honk` 自身出站 TCP/UDP，消除高通蜂窝口 `SO_MARK` 击穿引发的自身 UDP 误杀与 TCP 端口复用自劫持死锁；
  - **阻断 `wan_ingress` 反向污染 `CONN_STATE_MAP`**：在 `do_tproxy_wan_ingress` 新增 `wan_ingress_udp_is_honk_socket()`（`#[inline(never)]`，`BPF_F_CURRENT_NETNS`），过滤 `honk` 自身出站 UDP 套接字，阻止反向学习导致 120s 过期后双向 `TC_ACT_SHOT`；
  - **保留高通 QoS 标记与下游 TCX 钩子**：`do_tproxy_wan_egress_tcp` 与 `fast_path_decision` 对 `OUTBOUND_DIRECT && mark == 0 && (!dns || must)` 移除 `ctx.set_mark(0)` 并改返 `TC_ACT_UNSPEC`，不再抹除 `qcom_qos_filter_POSTROUTING` 标记或短路下游 TC 链；
  - **消除 `direct(must)` UDP 120s–180s 丢包窗口**：在 `ConnLifecycle` 暴露 `is_offload`，并在 `egress.rs` 与 `reverse_udp_available()` 中对无代理状态的已过期 `ROUTING_META_FLAG_OFFLOAD` UDP 条目直接放行（代理/切换中流仍维持 fail-closed），消除空闲 120s 后长达 60s 的丢包卡顿。
- **直连 SNI 核验、DNS 重传与 DoH / Bootstrap 韧性加固（`crates/honk-core`、`crates/honk-outbound`）**：
  - **彻底消除 `asis` 域名的 `0ms SERVFAIL` 核验风暴**：新增 `DnsCacheService::lookup_asis_ips()` 与 `DnsResolver::resolve_for_verification()` 供 `dial_mode: domain` 的 `verify_domain_reality()`（TCP 与 UDP/QUIC）使用，命中 `asis` 规则时优先复用新鲜正缓存并回退至 `bootstrap_resolver` / `fallback_resolver`（保持 `resolve_for_source()` 严格语义不变，实机实测 `0ms SERVFAIL` 占比从 `55.1%` 降至 **`0%`**）；
  - **`query_asis_udp()` 阶梯重传**：新增 `400ms` / `1200ms` 自动重传（受 `query_timeout` 约束），消除运营商 DNS 单包丢包导致的 2000ms 硬卡顿；
  - **DoH HTTP/2 PING 心跳保活**：为 `DohClient::spawn_h2()` 启用 `25s` 间隔 / `5s` 超时 PING 保活，主动淘汰蜂窝 CGNAT 静默半开连接；
  - **Bootstrap `fallback_resolver` 预算防饥饿**：`resolve_records_with_admission()` 在有界 deadline（`>600ms`）下为 `fallback_resolver` 预留约 `40%` 时间预算，修复 2s–3s 超时下备选解析器 100% 饥饿的问题。
- **Android 默认网口探测与规则热切换修复（`crates/honk-config`、`crates/honk-core`）**：
  - `wan_interface: auto` 与拓扑探测改为优先通过 UDP `connect()` 让内核按 Android `ip rule 31000` 直接求值当前激活默认网口，仅探测失败时回退扫描 `fib_trie`；
  - `iface_watch.rs` 的 `RTMGRP_NETWORK_MASK` 补齐 `RTMGRP_IPV4_RULE (0x80)` 与 `RTMGRP_IPV6_RULE (0x40000)`，即时响应 Wi-Fi / 5G 蜂窝默认网络切换。
- **验证与补丁**：新增 2 项回归测试（156 项核心单测全通过），`wan_egress` 栈深保持 `416B`、`wan_ingress` `288B`（路由路径 `memset`/`memcpy` 仍为 `0`），重新生成并校验 [`patches/honk-android.patch`](./patches/honk-android.patch)，已在 OnePlus 13（Android 17 / GKI `6.6.118`）完成蜂窝/Wi-Fi 与抖音直连实机验证（`health=healthy`、`BPF_STATS_MAP` 全 9 项错误计数 `0`、`0ms SERVFAIL = 0`、`honk` UDP 污染 `0`）。

### 合入 BoxProxy Honk 前后端分离纯 Rust 托管后端架构（零 UI 改动，撤销外置独立守护）
- **保留 100% 原生前端 UI 与 `com.boxproxy.honk` 共存边界**：基于 BoxProxy Honk `v274`（`26.11.30.925e14a`）保持 Jetpack Compose / Miuix KMP / Material 3 / Vico / Sora / 快捷磁贴 / 常驻通知服务、`resources.arsc`、`AndroidManifest.xml`、Intent 动作及 `/data/adb/service.d/boxproxy-honk.sh` 逐字节不变。
- **彻底撤销外置独立守护与 JNI 回退**：移除 `--write-backend-json`、`backend.json` 外部发现/挂载、`assets/boxctl/arm64-v8a/boxproxyd` 与 `boxproxy-jni`，仅保留单一应用托管子进程 `<nativeLibraryDir>/libboxproxyd.so --home <home> --listen 127.0.0.1:0 --mode embedded-daemon --print-ready`（4KB 页对齐、Android 10–17 W^X `apk_data_file` 合规、内存 `BOXPROXYD_READY` 48 位 CSPRNG Token 握手、断线自动重拉）。
- **`boxproxy/` 升级为四 Crate 纯 Rust 工作区**：
  - `boxbpf-rs`：纯 Rust `xt_bpf` socket-filter 汇编/加载/固定器（替代 C 版 `boxbpf`）；
  - `boxctl`：在保留 `v1.0.11` 全部 `honk` / `network-match` / `monitor` 能力基础上，导出库接口 `lib.rs`、补齐 `meow` 核心配置同步与 `clashapi_history` 6 表 SQLite 统计；
  - `boxproxy-backend`：Axum `/api/v1/*` 控制面、Clash API HTTP+WS 透明反代（增强 `.dae` `clash_api` 块作用域解析）、5 秒增量采样器 + `clashapi-history.sock` Unix 推送流，以及配置/规则集/路由匹配/连接过滤/订阅解析/沙盒文件与日志检索/流式 ZIP 备份恢复；
  - `boxproxyd` + `frontend-sdk` (`classes2.dex`) + `boxproxy/scripts/patch-boxproxy-honk.py` + `build-boxproxy-apk.sh`：通过 9 处非 UI Smali 窄口完成端到端接管与同证书发行版签名（`SHA-256 1e08a903...`，支持 `adb install -r` 免卸载覆盖更新）。
- **验证**：`boxproxy` 工作区 56/56 单元测试/集成测试通过、`cargo clippy --workspace --all-targets -- -D warnings` 零警告，已在 OnePlus 13（Android 17）完成 `adb install -r` 免卸载覆盖更新与全链路实机验证。

## v1.0.11 (2026-12-01)

### 路线回归与版本撤回声明
- 已删除并撤回实验性全量纯 Rust 重构阶段发布的 `v1.1.0`、`v1.2.0`、`v1.2.1` 版本与分支，主线回归 `v1.0.10`（`e58099d`）成熟基线持续迭代：**纯 Rust 在有些改动中带来的效果不亚于大运拉一颗鸡蛋**——内核 eBPF 数据面、`honk-core` 与 `boxctl` 继续发挥 Rust 在系统层的性能与可靠性优势，而 Android 客户端与 Web 控制面板保持各自最契合的原生技术栈。

### 合并上游 `daeuniverse/honk` 主线至 `8b0687bc`
- **合并上游 `467cfa77..8b0687bc` 共 6 个提交**：
  - **VMess UoT v2 与 IPv6 WebSocket 修复（`#565`）**：新增 VMess UDP-over-TCP v2 协议支持并修复 IPv6 WebSocket 拨号与地址处理；
  - **TUIC / Juicity 支持 QUIC `disable-mtu-discovery`（`#567`）**：打通配置解析、订阅转换与 QUIC 传输层的路径 MTU 探测禁用选项；
  - **ECH 全链路加固（`#568`）**：完善 ECH 配置校验、HTTPS 记录自动发现、GREASE 支持以及 Clash / sing-box 订阅导入；
  - **Hysteria2 UDP 热路径与 Salamander / GSO 优化（`#571`）**：深度优化 Hysteria2 UDP 转发热路径、Salamander 混淆加解密及套接字 GSO / `recvmmsg` 收发吞吐；
  - 同步上游仓库维护与 CI 更新（`#564`、`#574`），基于 `8b0687bc` 重新生成并校验 [`patches/honk-android.patch`](./patches/honk-android.patch)（正/反向 `git apply --check` 通过）。

### 合并上游 `Zakkaus/doona` 内嵌 WebUI 主线至 `2e43b66`（`0.1.0-rc.8`）
- **合并上游 `0ed10b6..2e43b66` 共 4 个提交**：同步上游 `0.1.0-rc.8` 版本发布更新（`#708`–`#710`）及策略组健康指示灯固定状态显示修复（`#712`），完整保留「节点策略选择」中枢联动、Android 独立 cgroup 8 项内存遥测与双端核心在线更新能力。

### 升级共存客户端至手机端新版 BoxProxy `v274` (`26.11.30.925e14a`)
- **提取并适配官方 BoxProxy `v274` (`26.11.30.925e14a`)**：完整移植独立共存包名 **`com.boxproxy.honk`**（桌面名称 `BoxProxy Honk` / 磁贴 `Box Honk`），支持在 `v1.0.10` 基础上免卸载直接覆盖升级并与官方原版 `com.boxproxy.box` (`v274`) 并存运行，完整保留 `Honk` 核心 `eBPF` 锁定、`.dae` 配置、Clash API 面板、首页直连内嵌 Doona WebUI、独立开机自启脚本 `/data/adb/service.d/boxproxy-honk.sh` 与内置 `Honk` 核心更新源。
- **`boxctl` 同步适配 `v274` 接口与数据库结构**：主命令支持 `network-match apply`（兼容 `wifi apply` 别名）与 `monitor {stop,restart,status}`，数据库层支持 `network_match_*`、`shared_network_*` 与 `cnip_settings` 扩展字段（自动向下兼容旧表），重新生成并校验 [`patches/boxctl-honk.patch`](./patches/boxctl-honk.patch)。

## v1.0.10 (2026-11-27)

### 合并上游 `daeuniverse/honk` 主线至 `467cfa77`
- **合并上游 `2a23ce87..467cfa77` 共 2 个提交**：
  - **Bootstrap DNS 加固与上游地址缓存（`#550`）**：为节点与 DNS 上游解析新增地址 TTL 缓存、按地址族（IPv4/IPv6/prefer_v6）分离完成窗口、固定绝对时序阶梯重传（`400ms` / `1200ms`）与并发配额截止保护，并完整保留 Android `GLOBAL_FALLBACK` 主/备直连兜底；
  - **Clash `/proxies` 上报节点存活状态（`#545`）**：节点详情补齐实时 `alive` 状态字段。
- 完整保留 `v1.0.7` 的 GKI 6.1/6.6 eBPF `BTF_FUNC_GLOBAL` 校验器修复，并基于 `467cfa77` 重新生成与校验 [`patches/honk-android.patch`](./patches/honk-android.patch)（`git apply --check` 通过）。

### Doona 内置面板：「全局出站」升级为「节点策略选择」
- **保留「出站模式」为「规则 / 直连 / 全局」三态，并将第二张卡片升级为「节点策略选择」**：
  - 在 **规则模式**（及直连模式）下，选择策略组（例如 **`自建 CDN 优选`** 或 **`智能策略 / ALL`**）并点击「应用」时，自动定位并切换代理中枢策略组（如 `总模式`）的活动策略（扁平配置则切换 `routing.fallback`），在保持「出站模式 = 规则」继续执行域名/GeoIP/App 精细分流的同时，将代理流量限定在所选策略组范围内；
  - 在 **全局模式** 下，切换策略仍即时写入 `l4proto(tcp, udp) -> <target>` 并同步中枢策略组，后续切回规则模式状态无缝衔接；
  - 节点策略卡片独立按策略组 `can_select` 权限决定是否可写，点击「应用」直接生效，补齐简/繁/英三语翻译及 `policyTarget` / `outboundMode` / `ModeSwitch` / E2E 测试。

## v1.0.9 (2026-11-27)

### 合并上游 `daeuniverse/honk` 主线至 `2a23ce87`
- **合并上游 `4ce5272f..2a23ce87` 共 2 个提交**：
  - **内存占用与 TLS/中继缓冲深度优化（`#547`）**：
    - 已扩容的 TCP 复制中继缓冲区在刷写完毕并空闲 60–120 秒后原地缩容回 `8 KiB`，并在收到 EOF 排空前即时释放，显著降低长连接场景下 Android 常驻内存；
    - 跨 DoT/DoH DNS 与 HTTP 探活共享 BoringSSL TLS 上下文，将 ECH 发现缓存上界限制为 256 条，修剪 TCP 嗅探负缓存时回收超大底层容器，并新增可选 `jemalloc-stats` Cargo 特性；
    - 同步上游 Alpine 3.24 原生 musl 构建脚本与文档更新（`honk-android` 本地交叉编译管线 [`build.sh`](./build.sh) 保持独立兼容）。
  - **仅在 Linux 目标编译 `libsystemd`（`#532`）**：将 `libsystemd` 移入 `[target.'cfg(target_os = "linux")'.dependencies]`。
### 内嵌 Doona WebUI 改进
- **全局出站独立持久化与独立保存**：将「活动」页与小组件中的「全局出站（`doona-global-outbound`）」拆分为与当前出站模式解耦的独立配置，支持独立选择与保存/应用全局出站目标，补齐中英文多语言提示与对应前端单元测试。
- 内嵌 WebUI 上游基线保持对齐 `Zakkaus/doona` `0ed10b6`（`main` 最新）；完整保留 `v1.0.7` 的 GKI 6.1/6.6 eBPF `BTF_FUNC_GLOBAL` 校验器修复，并基于 `2a23ce87` 重新生成与校验 [`patches/honk-android.patch`](./patches/honk-android.patch)（`git apply --check` 通过）。

## v1.0.8 (2026-11-26)

### 合并上游 `daeuniverse/honk` 主线至 `4ce5272f`
- **合并上游 `00be4f01..4ce5272f` 共 9 个提交**：
  - **全策略组空闲探活自动暂停（`#527`）**：将空闲自动暂停健康探测扩展至全部策略组策略（不仅限于 `urltest`），在无活跃流量期间自动挂起后台探活并在下次拨号时即时唤醒，显著降低 Android 端后台待机功耗与无效探活流量；
  - **修复 Clash 订阅 Hysteria2 端口跳跃别名合并（`#544`）**：合并等价的 `ports` / `mport` 等端口跳跃别名并保留节点身份与连接复用；
  - 合并连接池超时边界修复（`#539`）、文档对齐（`#540`）、发布条目整理（`#543`）及测试/CI 稳定性改进（`#537`、`#538`、`#541`、`#542`）。
- 完整保留 `v1.0.7` 的 GKI 6.1/6.6 eBPF `BTF_FUNC_GLOBAL` 校验器修复（`wan_egress_l3/l2` 最大链式栈深 `416B`、`lan_ingress_l3/l2` `288B`/`384B`），并基于 `4ce5272f` 重新生成与校验 [`patches/honk-android.patch`](./patches/honk-android.patch)（`git apply --check` 通过）。

### 合并上游 `Zakkaus/doona` 内嵌 WebUI 主线至 `0ed10b6`
- **合并上游 `c7f29e3..0ed10b6` 共 9 个提交**（完整保留 Android 内存 8 项指标与双端核心更新适配）：
  - **节点页支持代理链（Proxy Chain，`#701`、`#702`）**：原生支持读取、展示、新增与编辑 2–4 跳代理链节点，并自动校验跃点协议组合与删除引用保护；
  - **策略组支持出口节点（`exit`，`#703`）**：策略组编辑弹窗新增组出口节点配置，并在订阅刷新被代理链/组出口引用拦截时给出明确提示；
  - 同步上游 Doona `0.1.0-rc.7` 元数据、中英文多语言词条与上游许可更新（`#697`–`#700`、`#704`、`#705`）；TypeScript 类型检查、i18n 检查与 251 个前端测试文件（4,418 项测试）全部通过。

## v1.0.7 (2026-11-25)

### 修复 Linux 6.1 GKI 无 TCX 设备上 `wan_egress_l3` Verifier 1M 指令超限（Fixes #2）
- **根因定位**：
  - `wan_egress_prelude`、`do_tproxy_wan_egress_tcp_entry`、`do_tproxy_wan_egress_udp_entry` 与 `fragment::record` 原为 `LOCAL`（static）子程序；在 `wan_egress_l3` 中由 `l3_link_h_len` 引入的 `0/14` 分支会在每层 static 调用间做状态笛卡尔积叠加（Issue #2 实测在 6.1 GKI 上触及 `1,000,001 > 1,000,000`、`total_states=60216`）。
  - `do_tproxy_wan_egress_udp` 将 `fast_path_decision` 内联了两次（缓存命中与未命中分支各一份，单函数达 2,835 条指令），且热路径上 `RedirectTuple`、IPv6/ETH/TCP 拷贝、MAC 清零与 conntrack 仍残留多处 `memset`/`memmove` 逐字节循环。
- **核心修复**：
  - **升级平级分发子程序为 `BTF_FUNC_GLOBAL`（`extern "C"`）**：在 `crates/honk-ebpf/src/{egress,ingress,fragment}.rs` 导出 `honk_wan_egress_{prelude,tcp,udp}`、`honk_lan_ingress_{prelude,tcp,udp_pre,udp_route}` 与 `honk_fragment_record` 为全局 BPF 函数，使 Linux 5.13+ / 6.1 / 6.6 Verifier 对每个子程序独立验证一次并缓存函数摘要，消除 L3 多链路头长度状态乘法爆炸。
  - **合并 `fast_path_decision` 重复内联**：`honk_wan_egress_udp` 指令数由 2,835 降至 1,860（-34.4%）。
  - **彻底清零路由路径 `memset`/`memmove`/`memcpy`**：新增 `RedirectTuple::write_from_tuples`、`flow::redirect_{identity,incarnation}_for_tuples`、`claim_udp_preparing_scratch`、定长非对齐字拷贝 `copy_unaligned_bytes` 与 volatile `zero_mac()` / `padding` 写入；全部路由 TC 函数中的 `memset`/`memmove`/`memcpy` 调用降至 **0**，`wan_egress_l2/l3` 最大调用链栈深从 `448B` 降至 `416B`（`lan_ingress_l2/l3` 降至 `384B`）。
- **真机实测验证（Android 16 GKI `6.6.118`，`BPF_LOG_STATS`，全部 8/8 TC 程序 `LOAD OK`）**：
  - `wan_egress_l3`：验证指令数 **`328,888 → 128,040`**（**-61.1%**），总状态 **`18,990 → 7,072`**（**-62.8%**），峰值状态 `2,785 → 1,908`，`xlated` 字节 `77,120B → 68,176B`，L3 与 L2 仅差 82 条验证指令（`128,040` vs `127,958`）。
  - `lan_ingress_l3`：`64,031 → 40,420` 指令（**-36.9%**）；`lan_ingress_l2`：`42,646 → 40,350` 指令。

### 合并上游 `daeuniverse/honk` 主线至 `v0.1.0-beta.7`（`00be4f01`）
- **合并上游 `7cd8b13c..00be4f01` 共 9 个提交**：
  - 支持代理链（Proxy Chain）节点语法与路径组装（`#510`）、route chain 与策略组 `exit` 字段（`#511`）及基于流隧道承载的代理链 UDP 转发（`#512`）；
  - 修复路由规则空行解析忽略（`#535`）及安全更新 `url` 依赖至 `2.5.9`（`RUSTSEC-2026-0592`，`#534`）；
  - 升级 workspace 工具链至 **Rust `1.100.0`**（`#533`）并收集发布 `v0.1.0-beta.7`（`#536`）；同步 Doona `webui/package.json` 版本标识至 `0.1.0-rc.7`（保留全部 Android 内存遥测与核心更新面板适配）。
- 重新生成并校验 [`patches/honk-android.patch`](./patches/honk-android.patch)（基于 `00be4f01`，`git apply --check` 通过）。

## v1.0.6 (2026-11-24)

### 同步上游 `Zakkaus/doona` 主线至 `c7f29e3` 并接入内置 WebUI 自动构建管线
- **合入 Doona 源码仓库 `webui/`（标准版 + Lite 版）**：
  - 完整合并 [`Zakkaus/doona`](https://github.com/Zakkaus/doona) 主线截至 `c7f29e3` 的全部改动，并将 [`build.sh`](./build.sh) 接入自动编译与裁剪打包流程（同时保留 `FETCH_DOONA=1` 回退路径与 [`webui/tools/ci-changes.test.mjs`](./webui/tools/ci-changes.test.mjs) UTF-8 路径校验修复）。
  - 上游核心 [`daeuniverse/honk`](https://github.com/daeuniverse/honk) 主线确认已对齐最新提交 `7cd8b13c`。

### Android 独立叶子 cgroup 隔离与 Doona「内存」板块全 8 项指标完整适配
- **消除「内存」面板 `—` 缺失项**：
  - `crates/honk-core/src/lib.rs` 新增 `ensure_dedicated_cgroup()`，当 `honk-core` 在 Android 上处于根 cgroup 时自动开启子树控制并迁入独立叶子节点 `/sys/fs/cgroup/honk`；`boxproxy/boxctl/src/resource.rs` 同步新增 `ensure_honk_unbounded_cgroup()` 并为 `honk` 优先分配独立 `/honk` cgroup。
  - `crates/honk-core/src/native_api/telemetry.rs` 在 `/api/v1/capabilities` 中补充声明 `cgroup.limit_bytes`（使 Doona 在未配置内存硬上限时明确渲染 **`未设上限`** 而非 `—`），与 `/api/v1/runtime/memory` 协同完整展示 Doona「系统状态 → 内存」卡片全部 8 项指标：**常驻内存**、**cgroup 已用**、**cgroup 上限**（`未设上限` 或具体配额）、**cgroup 范围**（`本服务`）、**超过高水位次数**、**OOM 次数**、**OOM 终止次数**、**eBPF 内核内存**。
- **修复高并发观测下的 `hook_observation_incomplete` 假性降级**：
  - `crates/honk-core/src/ebpf/real/programs.rs` 将 `ProgramLoader::try_object()` 从非阻塞 `try_lock()` 调整为 5ms 有限等待 `try_lock_for(5ms)`，并在 `observation.rs` 中对无法获取已加载程序 ID 的观测保持 `Unknown` 而非误报 `DatapathObservationError::Hooks`，消除 Doona 页面并发轮询时偶发的「数据路径降级」闪现。

### WebUI 与 APK 双端新增 `honk` 核心检测更新与在线热替换重启
- **Native API `/api/v1/x-honk/core/update`（`GET` 检查 / `POST` 执行更新）**：
  - 新增 `crates/honk-core/src/native_api/core_update.rs` 及对应单元测试，直接对接 `Wcoom/honk-android` GitHub Releases（通过本机与代理出站链路回退请求 GitHub API 与 Releases HTML），下载 `honk-android-arm64` 与 `SHA256SUMS.txt` 并执行严格 SHA-256 校验、ARM64 ELF64 文件头与可执行试跑验证，随后原子替换可执行文件并分离拉起新进程重连原 `box.pid` 与自启环境。
  - 同步接入 Doona 标准版 **设置 → 核心更新**（[`CoreUpdateCard.tsx`](./webui/src/features/settings/CoreUpdateCard.tsx)）、**系统状态**「检查核心更新」入口及 Lite 版 **关于** 面板（[`AboutPanel.tsx`](./webui/apps/lite/src/AboutPanel.tsx)）。
- **`BoxProxy Honk` APK 内置核心更新支持**：
  - 在 `BoxProxy Honk` **工具 → 更新核心** 中内置 `Honk` 更新源（`Wcoom/honk-android`，资产 `honk-android-arm64`，本地版本正则兼容 `honk(?:-core)?`），支持自动迁移旧配置、一键比对本地/远端版本及在线重装升级。

### 升级共存客户端至官方 BoxProxy `v214` (`26.11.23.aa98568`)
- 基于官方新版 BoxProxy **`v214` (`26.11.23.aa98568`)** 重新移植共存包名 **`com.boxproxy.honk`**（应用名 `BoxProxy Honk` / 磁贴 `Box Honk`），修复 `t50.a` 关于页致谢寄存器冲突、`cr0` / `xe0` 哈希分派缺失（恢复首页实时网速与原生「面板」页 Clash API 策略/规则/连接/流量图），完整保留独立开机自启脚本 `/data/adb/service.d/boxproxy-honk.sh` 与内置 Doona WebUI 入口。

## v1.0.5 (2026-11-23)

### 合并上游 `daeuniverse/honk` 主线至 `7cd8b13c`
- **同步上游提交 `7cd8b13c`（`fix(relay): bound copy drain from the first EOF (#526)`）**：
  - 用户态 TCP 复制中继自首次读到 EOF 起以单调时钟严格约束 30 秒空闲排空超时（覆盖最终 flush 与写端半关闭），避免延迟调度无限延长空闲排空，并在超时截断时仅统计目的端实际接受的字节数。
  - 同步更新 `relay`、`vision` 与 `dns::transport::retry` 单元测试（40/40 relay、4/4 dns retry、130/130 `--features ebpf` 全部通过），并基于 `7cd8b13c` 重新生成与校验 `patches/honk-android.patch`。

### 升级共存客户端至官方 BoxProxy `v204` (`26.11.21.5e4c0b7`) 并完整对接开机自启动脚本
- **升级底座至官方 BoxProxy `v204` (`26.11.21.5e4c0b7`)**：
  - 完整移植 `com.boxproxy.honk`（`BoxProxy Honk` / 磁贴 `Box Honk`）独立包名与全组件共存隔离机制，可与官方原版 `com.boxproxy.box` (`v204`) 免卸载直接并存。
  - 完整对接 `Honk` 核心（`proxy_core_honk`）、锁定 `eBPF` 模式、`.dae` 配置选择（默认 `config.dae`）、`box.identity` 进程白名单、全链路 Clash API `external[-_]controller:` 兼容（首页实时速率/状态与原生「面板」页），以及首页「WebUI」一键直连内嵌 Doona 原生面板（`http://127.0.0.1:9527/ui/`）；完整保留新版 `boxbpf` 并内嵌静态 `honk` 版 `boxctl`。
- **完整对接并验证 BoxProxy 开机自启动脚本 (`/data/adb/service.d/boxproxy-honk.sh`)**：
  - 在 `BoxProxy Honk` 内置 **设置 → 开机自启** 开关中将自启脚本路径、临时写入文件与 Logcat 标签完整隔离为 `/data/adb/service.d/boxproxy-honk.sh`、`.boxproxy-honk.sh.tmp` 与 `BoxProxyHonkBoot`，开启/关闭互不干扰官方 `/data/adb/service.d/boxproxy-box.sh`。
  - 真机端到端实测执行 `/data/adb/service.d/boxproxy-honk.sh` 调用 `boxctl --db "$db" boot` 拉起 `honk-core v1.0.5`，确认 `boot.log` 全流程记录正常、数据路径健康且应用状态自动同步。
  - 一键部署脚本 `skill/honk-android/scripts/deploy_honk_android.sh` 新增 `--boot-autostart` 选项，并同步完善 `GUIDE.md` 与 `SKILL.md` 开机自启章节。

## v1.0.4 (2026-11-21)

### 修复配置 `lan_interface`（热点 / LAN 透明代理）时 `lan_ingress_l2/l3` 栈超限（Fixes #1）
- **LAN ingress 平级子程序拆分**：参考 `wan_egress_dispatch`，将 `crates/honk-ebpf/src/ingress.rs` 中的单一 `do_tproxy_lan_ingress`（304B 栈 + 嵌套 `stage_udp_decision` 152B + `send_flow_expired` 16B，在 GKI 6.6 上叠加至 `544B > 512B`）重构为平级子程序分派：
  - `lan_ingress_prelude`（56B，最大链深 128B）：包解析、VLAN/标记/广播过滤与协议分发；
  - `do_tproxy_lan_ingress_tcp_entry`（208B，最大链深 352B）：LAN TCP 完整流处理；
  - `lan_ingress_udp_pre_entry`（200B，最大链深 352B）：LAN UDP 缓存查找与 `bpf_sock_tuple` / `BpfFibLookup` 本地 socket 探测；
  - `do_tproxy_lan_ingress_udp_route_entry`（232B，最大链深 448B）：LAN UDP 路由、流状态发布与扁平化 `c_long` 返回的 `stage_udp_decision`。
- **全量 TC 栈深校验与真机验证**：全部 10 个 TC 入口程序（含 `lan_ingress_l2`、`lan_ingress_l3`、`wan_egress_l2`、`wan_egress_l3`）调用链最大栈深均控制在 `≤ 448B`（低于 512B 限制）；在 OnePlus 13 Android GKI 6.6 上使用 L2 `veth` 接口复现原 544B 报错并验证修复后 `lan_ingress_l2` 一次通过 Verifier 并成功绑定。

## v1.0.3 (2026-11-21)

### Android GKI Linux 6.1+ 全栈适配（兼容 6.1–6.5 与 6.6+）
- **Linux 6.1 eBPF Verifier 适配**：`crates/honk-ebpf-common/src/routing_policy.rs` 的 `write_name_byte` 在 volatile 回读偏移后增加 `& 0x3f` 掩码，清除寄存器 `id` 别名传递，消除 Linux 6.1 Verifier 在连续 UTF-8 替换写入中的死分支边界倒挂（`umin=48 > umax=45`）。
- **Linux < 6.6 `clsact` Netlink TC 自动回退与健康校验**：在 `netlink.rs`、`interface.rs`、`bindings.rs`、`attach.rs`、`observation.rs` 中新增 Netlink `clsact` qdisc / `cls_bpf` 过滤器管理与 `BindingHandle(Tcx | Netlink)` 句柄；Linux 6.6+ 仍保持原生 TCX 链路，Linux 6.1–6.5 在内核无 TCX 支持时自动回退至 `clsact`/`cls_bpf` 并完整接入 Doona `/api/v1/datapath` 健康校验。
- **Linux 6.1 `ROUTING_POLICY_ROOT` map-in-map BTF 适配**：`crates/honk-core/src/ebpf/real/routing.rs` 创建内层 `RoutingPolicyDescriptor` 数组时自动附带匹配结构体 BTF（含无 BTF 回退及单元测试），解决 Linux 6.1 `bpf_map_meta_equal()` 的 `timer_off` 冲突（`-ENOENT` vs `-EINVAL`）。
- **内核版本解析修复与默认门槛放宽至 6.1+**：`crates/honk-core/src/ebpf/real/mod.rs` 修复 `kernel_version()` 对带 `-android` 后缀补丁号的解析，`attach.rs` 将 Android 默认内核门槛放宽至 `6.1.0`（设置 `HONK_MIN_KERNEL=1` 仍恢复上游 `6.12.0`）。
- **测试与补丁同步**：同步补齐 `--features ebpf` 下 `BindingHandle` 与 `start_interfaces` 单元测试签名（130/130 通过），重新生成 `patches/honk-android.patch`。

## v1.0.2 (2026-11-21)

### 新版 BoxProxy (`v199 / 26.11.20.7fc0984`) 共存 APK 全面对接
- **升级底座至官方 BoxProxy `v199` (`26.11.20.7fc0984`)**：基于最新官方版本完整移植 `Honk` 核心适配与 `com.boxproxy.honk` 共存隔离机制，支持直接覆盖升级安装，并与官方原版 `com.boxproxy.box` (`v199`) 完美并存。
- **原生对接 `Honk` 核心与 `eBPF` 模式**：
  - 在客户端核心枚举与资源表新增 `Honk`（`proxy_core_honk`），自动锁定并仅允许 `eBPF` 运行模式，配置文件选择器原生支持 `.dae` 扩展名（默认 `config.dae`）。
  - 完整适配 `box.identity` 进程校验、首页实时状态与网速/流量卡片（兼容 `.dae` 中 `external_controller` 下划线键）、原生「面板」页 Clash API 仪表板（策略/规则/连接/趋势），以及首页「WebUI」一键直连内嵌 Doona 原生面板（`http://127.0.0.1:9527/ui/`）。
  - 完整保留新版 `boxbpf` 资源并内嵌静态 `honk` 版 `boxctl`，同步覆盖手动核心导入、备份/恢复白名单及全组件隔离（独立包名、应用名 `BoxProxy Honk`、磁贴 `Box Honk`、权限、Authority、通知广播与自启脚本 `/data/adb/service.d/boxproxy-honk.sh`）。

### 同步上游 `daeuniverse/honk` 主线与配置模板修复
- **合并上游提交 `8a7611e..8919784a`（5 commits / 52 files）**：同步上游协议栈与隧道层重构（`honk-protocol` / `honk-outbound` 等），重新生成 `patches/honk-android.patch` 并完成单元测试、ARM64 静态编译与真机端到端验证。
- **修复 `config.example.dae` 策略组名称引号问题**：移除 `group { ... }` 块头及路由目标 `default:` 中的多余单引号，修复初次使用模板启动时报错 `routing target is not a declared group or builtin` 的问题。

## v1.0.1 (2026-11-21)

### 与官方原版 BoxProxy 共存升级 (`com.boxproxy.honk`)
- **独立包名与应用标识**：将 APK 包名更改为 **`com.boxproxy.honk`**，桌面应用名称设为 **`BoxProxy Honk`**，通知栏快捷开关磁贴设为 **`Box Honk`**，支持与官方原版 `com.boxproxy.box` **免卸载直接并存安装**。
- **全组件隔离**：同步隔离 `AndroidManifest.xml` 签名权限、`androidx-startup` Provider Authority、通知栏控制广播 Action/Extra、备份文件名前缀，以及开机自启脚本路径（`/data/adb/service.d/boxproxy-honk.sh`），彻底避免与原版配置、数据库或自启脚本产生冲突。
- **工具链与配置同步**：更新 `boxctl` 默认目录探测、推荐配置模板 `config.example.dae`、一键部署脚本 `deploy_honk_android.sh`（默认指向 `com.boxproxy.honk`，支持 `--pkg` 参数自定义且在宿主机直接完成 SQLite `runtime_profile` 预配置）及全部文档。

## v1.0.0 (2026-11-20)

### Android 平台核心移植 (`honk-core` / `honk-ebpf`)
- 完整适配 Android ARM64 GKI Linux 6.6 内核 eBPF 透明代理数据面（`cgroup` + `tc` + `daens` + `sk_lookup`），静态链接 `aarch64-unknown-linux-musl` + `jemalloc`，支持蜂窝/Wi-Fi 网卡动态切换自动解绑与重挂。
- 启用 `ebpf,rprx,clash-api,native-ui,jemalloc` 全特性构建，内置原生 **Doona** 面板资源（`ui: 'embedded'`），单文件即可同时提供 Clash API 与原生 Doona 面板。
- **Android 6.6 GKI 内核 UDP 接收跟踪支持**：为 `honk-ebpf` / `honk-core` 增加 ARM64 `kprobe`/`kretprobe` 自动回退（挂载 `__skb_recv_udp`、`udp_recvmsg`、`udpv6_recvmsg`），消除 `udp_trace_unavailable` 降级告警并完整保留内核 UDP 流追踪证据。
- **完整 eBPF 数据路径内核钩子校验**：通过 `BPF_PROG_QUERY` 对 cgroup、`daens` `sk_lookup` 与 `dae0peer` TCX 链进行实时内核态校验，使 Doona 数据路径状态完整显示为 `活动 (active)` / `挂钩: 已附加 (attached)` / `健康: 健康 (healthy)`。
- **原生 Doona 全功能解锁 + UDP/QUIC 全开**：支持本机环回免密管理授权、`--store db` 配置库修订历史与导入（与本机 Clash API 共存）、后台常驻流程/日志记录（`HONK_RECORD_ALWAYS=1`）、完整 UDP/QUIC 转发及节点评分 QUIC 探测。
- 优化编译参数，加入 `--remap-path-prefix` 脱敏构建路径，确保发布二进制不含本机路径信息。

### Bug 修复（基于 22 小时实机长稳压测日志）
- **修复 DNS 响应 QNAME 大小写敏感校验 Bug**：`crates/honk-core/src/dns/response.rs` 改为按 RFC 1035/4343 使用 `eq_ignore_ascii_case` 校验响应问题段域名，解决 DoH 上游将大写域名规范化为小写时被误判 `QuestionMismatch` 并返回 `SERVFAIL` 的问题。
- **修复 Android 平台 Bootstrap DNS 单点丢包与回退失效**：`crates/honk-outbound/src/bootstrap.rs` 新增 UDP 1 秒自动重传与 `fallback_resolver` 自动兜底（启动与热重载同步接入），避免 Android 缺少 `/etc/resolv.conf` 时在切网瞬间触发 `SERVFAIL`。
- **消除 Clash API 启动绑定告警**：默认配置模板将 `clash_api.external_controller` 收紧为 `127.0.0.1:9090`。

### BoxProxy 与 `boxctl` 集成
- 升级 `boxproxy/boxctl` 支持 `honk` 核心、`ebpf` 模式、`startup-config` 同步、过期 `box.identity` 清理及新版 BoxProxy CLI 子命令。
- 适配 BoxProxy ARM64 APK 原生支持 `Honk` 核心选择、首页运行状态卡片、Clash API 仪表板以及 **WebUI 直连 `http://127.0.0.1:9527/ui/`（原生 Doona 面板）**。
