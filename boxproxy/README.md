# boxproxy

Native components for running the **box** proxy on Android: a Rust control CLI
and an eBPF traffic matcher. They are built for `aarch64-linux-android` and ship
inside the box app / Magisk module.

## Components

The Cargo workspace (`Cargo.toml`) provides the pure-Rust managed backend and native runtime components for **`com.boxproxy.honk`** (see [`docs/DECOUPLED-ARCHITECTURE.md`](./docs/DECOUPLED-ARCHITECTURE.md)):

### boxproxyd & boxproxy-backend

App-managed pure-Rust backend child process packaged as `lib/arm64-v8a/libboxproxyd.so` (Android 10–17 W^X `apk_data_file` compliant; zero external standalone daemon or `backend.json`). It communicates with the thin UI shell (`com.boxproxy.honk`, `classesN.dex` `frontend-sdk/`) over an ephemeral loopback port secured by a per-session CSPRNG Bearer token (`BOXPROXYD_READY` handshake), providing:

- `/api/v1/exec` & `/api/v1/health` (root shell execution & availability check)
- `/api/v1/clash/endpoint` + transparent HTTP/WebSocket Clash API reverse proxy (including `.dae` `clash_api` block parsing)
- 5-second incremental background sampler & Unix `clashapi-history.sock` stream backed by v274 6-table SQLite history
- Config/YAML/JSONC parsing, rule-provider extraction, rule matching, connection filtering, subscription parsing/filtering, sandboxed file/SHA-256/log search, and streaming ZIP backup/restore

### boxbpf-rs (replaces C `boxbpf`)

Pure-Rust eBPF `xt_bpf` socket-filter assembler, loader, and pinner targeting `aarch64-unknown-linux-musl`. Legacy upstream C source remains under `boxbpf/` for reference.

### boxctl

A Rust command-line tool that drives the proxy on the device. It manages the
iptables / eBPF routing rules, the core configuration, the SQLite rules
database, Wi-Fi monitoring, and the service lifecycle.

`boxctl` evolved from the shell scripts of the original
[boxproxy/box](https://github.com/boxproxy/box) project — the same logic,
reworked in Rust for speed, atomic batched iptables updates, and a single
self-contained binary with no shell dependencies.

```sh
cd boxctl
cargo build --release --target aarch64-linux-android
```

(Set the Android NDK linker via `CARGO_TARGET_AARCH64_LINUX_ANDROID_LINKER` and
the matching `CC_/CXX_/AR_aarch64_linux_android` toolchain variables.)

### boxbpf

A small C tool that assembles, loads, and pins eBPF **socket-filter** programs
for `xt_bpf` (`iptables -m bpf --object-pinned`). The pinned programs match
traffic by CIDR (v4/v6), UID, and a force-proxy direction flag driven by a
runtime-config map.

The programs are hand-assembled `bpf_insn` arrays loaded through the `bpf()`
syscall, with a direct-packet-access → `skb_load_bytes` → `BPF_LD_ABS` read-mode
fallback so they keep working across the kernels Android devices actually ship.
The matcher design references the eBPF approach in
[Asterisk4Magisk/AsteriskNG](https://github.com/Asterisk4Magisk/AsteriskNG).

```sh
cd boxbpf
make           # or: clang -O2 -fPIE -pie main.c loader.c config.c -o boxbpf
```

## Releases

Run **Publish Runtime Tools** from the GitHub Actions tab to create a release.
Provide a semantic version and select the tools to build. Each release contains
the selected `arm64-v8a` binaries, `SHA256SUMS`, and `BUILD_INFO` with the
source commit and build target.

## License

This project is licensed under the **GNU General Public License v3.0**
(GPL-3.0-or-later). See [LICENSE](LICENSE).

## Credits and Referenced Projects

boxproxy builds upon and credits the following projects:

- **[boxproxy/box](https://github.com/boxproxy/box)** — the original shell-based
  box proxy; `boxctl` is a Rust evolution of its control logic.
- **[Asterisk4Magisk/AsteriskNG](https://github.com/Asterisk4Magisk/AsteriskNG)**
  — referenced for the eBPF `xt_bpf` socket-filter matcher approach used by
  `boxbpf`.
