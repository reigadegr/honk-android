# Honk for Android 人类使用与部署完全指南

这份指南面向普通玩家与进阶用户，手把手带你把 **honk（基于 Linux eBPF 的新一代透明代理核心）** + **BoxProxy** + **Doona 原生面板** 部署到一台已 Root 的 Android ARM64 手机上。全程仅在 `/data` 目录操作，**不会刷写任何系统分区或镜像**。

---

## 一、开始前确认你的手机是否满足条件

满足以下 3 个条件即可使用：

1. **架构**：ARM64（绝大多数近几年的安卓手机均为 `aarch64`）。
2. **内核版本**：Android GKI **Linux 6.1 及以上**（可在手机终端或电脑执行 `adb shell uname -r` 查看，例如 `6.1.x-android14-...` / `6.6.x-android15-...`）。
3. **Root 权限**：已安装 KernelSU / Magisk / APatch，且可正常授予 Root 权限。

> 电脑端仅需安装 `adb` 并打开手机「开发者选项 → USB 调试」即可。

---

## 二、你只需要准备一样东西

APK 里已经打包了全部必备组件（`honk` 核心、`boxctl`、`boxbpf`、默认 `config.dae`）。
安装后第一次打开会自动落到应用自己的数据目录 `/data/user/0/com.boxproxy.honk/files/box/`，
**不需要 adb 推文件、不需要手写配置**。

你只需要：

1. **一个订阅链接**（或几条节点链接）。Clash YAML 订阅可以，base64 编码的
   `vmess://` / `vless://` / `ss://` / `trojan://` / `hysteria2://` / `tuic://` / `anytls://`
   链接列表也可以 —— honk 两种都能解析。
2. （仅进阶）想用 7 源融合精细分流时，才需要地理数据；那份模板会自己下载，不用手动放文件。

---

## 三、分步安装教程

### 第 1 步：安装 APK 并授权 Root

```bash
adb install apk/BoxProxy-honk-arm64.apk
```

安装完成后：

1. 在手机桌面上找到并**打开一次 `BoxProxy Honk`**；
2. 在 KernelSU / Magisk / APatch 弹出 Root 授权提示时点击**允许**；
3. 等待应用初始化（此时会自动生成 `files/box/` 沙盒目录、数据库，并把随包核心与默认配置就位）。

想确认自举成功，看 `adb logcat -s BoxProxyHonk` 或应用内日志，应出现：

```
[bootstrap] installed bundled core -> /data/user/0/com.boxproxy.honk/files/box/bin/honk
[bootstrap] wrote default config -> /data/user/0/com.boxproxy.honk/files/box/honk/config.dae
```

> 只装一次，之后每次启动这两行都不会再出现（不会重复覆盖你改过的配置、也不会覆盖
> 应用「更新核心」升级过的二进制）。

### 第 2 步：选择核心并启动

1. 打开 `BoxProxy Honk`，进入底部 **设置 → 基础代理配置**：
   - **代理核心**：已经自动是 **`Honk`**（自举时把客户端默认的 `mihomo` 换掉了——那个二进制
     本包没带；只换这一次，之后你在界面里改成别的核心不会被覆盖）
   - **代理模式**：选择 **`eBPF`**
   - **配置文件**：应已是 **`config.dae`**（自举时一并对好的，若显示别的请手动选它）
2. 返回底部 **首页**，点击 **启动**。
3. 等待 2~3 秒，首页应显示：
   - 状态：**运行中**
   - 核心与模式：**`Honk · eBPF`**
   - 配置：**`config.dae`**
   - 下方自动刷新延迟、WAN IP、实时网速与内存占用。

> 这一步用的是随包默认配置：里面只有一个占位节点，所以此时还上不了网，但核心已经在跑、
> 面板已经能打开。下一步导入订阅即可。

### 第 3 步：导入订阅（就是普通代理软件那套）

1. 首页点 **WebUI**（或底部 **面板**），打开内嵌的 Doona 面板（`http://127.0.0.1:9527/ui/`，免密直连）。
   > 面板是 honk 核心自己提供的，**核心没跑起来时打不开** —— 先按第 2 步点「启动」。
2. 左侧 **节点** → 「节点来源」卡片右上角工具条里的 **添加订阅**，填 **订阅网址**，保存。
   - **下载路由**：第一次导入时改成 **直连**。默认是「按路由规则」，而这一刻还没有可用节点，
     订阅链接会被丢给占位节点 `socks5://127.0.0.1:1`，直接失败。
   - **自动更新**：填个 24 小时之类即可，之后面板会按这个间隔重新拉取。
3. 面板会把 `subscription { ... }` 写进 `config.dae` 并触发 honk 热重载，节点列表随即出现
   （默认配置里那行 `'placeholder'` 占位节点可以直接在面板里删掉）。
4. 回到「代理」页选出口，或保持 **智能策略 / ALL** 自动选路 —— 手机就能上网了。

订阅若带 `Subscription-Userinfo` 响应头，面板的「订阅额度」会一起显示。
之后加节点、改规则、切策略组、更新订阅全在面板里完成，不需要再碰命令行。

### 第 4 步（可选）：换成 7 源融合精细分流

随包默认配置刻意**不依赖**地理数据，只做「私网 + 大陆域名/App 直连、其余走代理」——
因为地理数据缺失时 honk 的配置准入会直接失败，而首次启动时既没有代理可走、国内也拉不到
GitHub 上的规则库。

想要大陆域名/IP 全量直连、广告拦截、WebRTC 防泄漏、地区自动优选组：

1. 把仓库里的 `config/config.example.dae` 覆盖到 `files/box/honk/config.dae`
   （面板里也能直接编辑粘贴）；
2. 该模板带 `assets.geodata`，会按 cron 自动下载并校验 `geosite.dat` / `geoip.dat`；
   也可以先在面板 **设置 → 地理数据** 里手动更新一次；
3. 面板里重载配置。

### 第 5 步（可选）：开启开机自启动

`BoxProxy Honk` 已完整对接独立开机自启脚本 **`/data/adb/service.d/boxproxy-honk.sh`**（与官方原版 `/data/adb/service.d/boxproxy-box.sh` 完全隔离，支持 Magisk / KernelSU / APatch）：

1. 在 `BoxProxy Honk` 底部进入 **设置**，打开 **开机自启** 开关（或部署脚本追加 `--boot-autostart`）。
2. 应用会自动写入 `/data/adb/service.d/boxproxy-honk.sh`（权限 `0755`，`root:root`，Logcat 标签 `BoxProxyHonkBoot`）。
3. 手机重启并解锁屏幕后，脚本会自动等待开机动画结束及 `/data/user/0/com.boxproxy.honk/files/box/` 就绪，再调用 `boxctl --db "$db" boot` 拉起 `honk-core`；`honk-core` 会自动升级根 cgroup BPF 钩子为 `multi` 并通过 `iface_watch` 在网络就绪后自动挂接 WAN 网卡。
4. 排查自启日志可查看 `/data/user/0/com.boxproxy.honk/files/box/run/boot.log` 或 `adb logcat -d -s BoxProxyHonkBoot`。

> **提示**：如已开启 `BoxProxy Honk` 的开机自启，请关闭官方原版 `BoxProxy` 内的「开机自启」（移除 `/data/adb/service.d/boxproxy-box.sh`），避免两个透明代理在开机时同时拉起产生冲突。

---

## 四、使用双面板：BoxProxy 内置面板 + 原生 Doona 全功能面板

本方案同时为你保留了两套面板，互不冲突：

1. **BoxProxy 底部「面板」标签页**（走 `127.0.0.1:9090` Clash API）：
   - 原生 Android 界面，适合日常快速切节点、看策略组、查连接和规则。
2. **BoxProxy 首页「WebUI（Web 界面）」卡片**（直连 `http://127.0.0.1:9527/ui/`）：
   - 直接打开 **`honk` 官方原生 Doona 面板**（已内嵌在 `honk` 二进制内，免密码直接进入）。
   - **全功能已解锁**：支持 **TCP / UDP 分别选节点**、QUIC 评分探测、在线编辑配置/节点/策略组/路由规则、配置导入与修订历史回滚（`honk.db`）、地理数据一键更新、常驻后台连接与内核 UDP 追踪观测、eBPF 数据路径健康度实时监控（`运行中 / 已挂载 / 健康`）、独立 cgroup 全 8 项内存遥测指标，以及在 **设置 → 核心更新** 一键在线检查并升级 `honk-core`。

---

## 五、常见问题排查（FAQ）

### 1. 启动失败怎么办？怎么看日志？
在电脑执行以下命令查看 `honk` 最近日志与配置检查结果：
```bash
adb shell su <<'EOF'
BOX=/data/user/0/com.boxproxy.honk/files/box
"$BOX/bin/honk" -t -d "$BOX/honk/data" -c "$BOX/honk/config.dae"
tail -n 40 "$BOX/run/honk.log"
EOF
```
常见原因：
- `geoip.dat` 或 `geosite.dat` 缺失或路径不对（须位于 `$BOX/honk/data/`）。
- `config.dae` 语法错误（注意：`group { ... }` 中的**策略组名不要加单引号**，如 `Proxy { ... }` 而非 `'Proxy' { ... }`，否则 `routing` 会报 `routing target is not a declared group or builtin`；`node { ... }` 中含空格或特殊字符的节点名才加单引号）。
- 手机内核低于 Linux 6.1 或未开启 eBPF。

### 2. 在 Doona 面板里修改了节点或规则后，为什么直接改 `config.dae` 没变化？
启用全功能模式后，`honk` 默认使用 SQLite 配置库（`$BOX/honk/data/honk.db`）以支持在线编辑与修订历史回滚。首次启动时会自动导入 `config.dae`；之后既可直接在 Doona 面板中可视化编辑或点击「导入」重新导入配置文件，也可在停止服务后删除 `honk.db` 让下次启动重新从 `config.dae` 导入。

### 3. 为什么应用分流规则里的 `pname(...)` 对长包名不生效？
Linux 内核任务名 / `argv[0]` basename 截取上限为 **15 字节**。写 `pname(...)` 规则时，若包名超过 15 个字符，请只取前 15 个字符（例如 `com.instagram.android` 写成 `pname('com.instagram.a')`）。

### 4. 开启 USB 共享网络给电脑后，电脑会被代理吗？
**不会**。`honk` 仅挂接广域网接口（如 `rmnet_data*` / `wlan0`），内核 eBPF 自动放行所有来自 `rndis0`/`ncm0`/`usb0` 的转发流量，且配置模板默认放行了 `dnsmasq`，确保电脑端网络完全独立不受劫持。

### 5. 如何更新或彻底卸载？
- **WebUI 一键在线更新核心（推荐）**：进入 Doona 原生面板的 **设置 → 核心更新**（或在 **活动 → 系统状态** 点击「检查核心更新」），即可向 `Wcoom/honk-android` GitHub Releases 检查新版并自动下载 `honk-android-arm64`，经 SHA-256 与 ELF64 校验后原子替换二进制并自动分离重启。
- **BoxProxy Honk 客户端内更新核心**：进入 `BoxProxy Honk` 底部 **工具 → 更新核心**，在 **Honk** 卡片点击 **检查更新** 即可对比本地与远端版本并直接下载升级。
- **手动替换核心**：停止服务 → 替换 `$BOX/bin/honk`（保持 `0755` 权限）→ 启动服务即可，无需重新配置。
- **彻底卸载**：先在 BoxProxy 首页点击「停止」清理 eBPF 钩子，再正常卸载 BoxProxy 应用即可（无需重启或恢复镜像）。

---

> **给 AI 助手用户的提示**：如果你正在使用 Claude Code / Antigravity / Cursor / Codex / Gemini CLI 等 AI 编程助手，可直接把本目录中的 `skill/honk-android/SKILL.md` 加载为 Skill，让 AI 自动完成环境检查、配置转换、推送部署与全链路验证。
