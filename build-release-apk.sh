#!/usr/bin/env bash
# build-release-apk.sh - 一条命令产出「全 release」的 BoxProxy-honk APK
#
# 这个 APK 里嵌了 5 个 ELF，来自三条互不相干的构建链。任何一条漏成 debug 都不会报错，
# 只会让包变大、启动变慢，并在 /proc/<pid>/maps 里留下可读的符号表：
#
#   lib/arm64-v8a/libhonkcore.so      ./build.sh            cargo --release + LTO + strip
#   lib/arm64-v8a/libboxproxyd.so     boxproxy --release
#   assets/boxctl/arm64-v8a/boxctl    boxproxy --release
#   assets/boxctl/arm64-v8a/boxbpf    boxproxy --release
#   honk-ebpf.o（内嵌进 honk-core）    build.rs 自动用 nightly --release 编
#
# 比「编成 debug」更难发现的是「复用了旧产物」：apktool 打包时原样拷贝 $WORK/lib 下
# 已有的 .so，前一次构建留下的二进制会安静地进包。所以本脚本在打包之后把 APK 里的
# ELF 抽出来，跟刚编出来的逐字节比对，任何一处对不上就让构建失败。
#
# 用法：
#   ./build-release-apk.sh               全量构建 -> 审计 -> 签名
#   ./build-release-apk.sh --clean       先删掉可能被复用的旧产物再构建
#   ./build-release-apk.sh --audit-only  只审计 boxproxy/dist 下已有的 APK
#   ./build-release-apk.sh --fix         缺 rustup 目标/工具链时自动安装
set -euo pipefail

ROOT="$(cd "$(dirname "$0")" && pwd)"
BP="$ROOT/boxproxy"
SRC="$ROOT/src"
DIST="$BP/dist"
MANIFEST="$DIST/build-manifest.txt"

CLEAN=0
AUDIT_ONLY=0
FIX=0

usage() {
    cat <<'EOF'
用法：./build-release-apk.sh [选项]

  （无参数）      全量构建 -> 审计 -> 签名
  --clean         先删掉可能被复用的旧产物再构建
  --audit-only    只审计 boxproxy/dist 下已有的 APK，不重新构建
  --fix           缺 rustup 目标/工具链时自动安装
  -h, --help      显示本帮助

环境变量：
  APKTOOL_JAR          apktool.jar 路径（不设则自动查找）
  ANDROID_BUILD_TOOLS  build-tools 目录（不设则自动查找）
  OUTPUT_APK           输出 APK 路径
  KEYSTORE_PATH        自定义签名密钥库（配合 KEY_ALIAS / KEY_PASS）
EOF
}

while [ "$#" -gt 0 ]; do
    case "$1" in
        --clean) CLEAN=1 ;;
        --audit-only) AUDIT_ONLY=1 ;;
        --fix) FIX=1 ;;
        -h|--help) usage; exit 0 ;;
        *) echo "未知参数: $1（--help 查看用法）" >&2; exit 2 ;;
    esac
    shift
done

if [ -t 1 ]; then
    C_OK=$'\033[32m'; C_BAD=$'\033[31m'; C_WARN=$'\033[33m'; C_OFF=$'\033[0m'
else
    C_OK=; C_BAD=; C_WARN=; C_OFF=
fi

FAIL=0
step() { printf '\n=== %s ===\n' "$*"; }
ok()   { printf '  %sok%s    %s\n'   "$C_OK"   "$C_OFF" "$*"; }
bad()  { printf '  %sFAIL%s  %s\n'   "$C_BAD"  "$C_OFF" "$*"; FAIL=$((FAIL + 1)); }
warn() { printf '  %swarn%s  %s\n'   "$C_WARN" "$C_OFF" "$*"; }
info() { printf '        %s\n' "$*"; }

die() { printf '\n%s\n' "$*" >&2; exit 1; }

# ---------------------------------------------------------------- 产物路径

HONK_CORE="$SRC/target/aarch64-unknown-linux-musl/release/honk-core"
BP_REL="$BP/target/aarch64-unknown-linux-musl/release"
EBPF_OBJ="$SRC/crates/honk-ebpf/target/bpfel-unknown-none/release/honk-ebpf"
EBPF_FALLBACK="$SRC/target/honk-core.o"
APK="${OUTPUT_APK:-$DIST/BoxProxy-honk-arm64.apk}"

# ---------------------------------------------------------------- 环境解析

# apksigner / zipalign 在 build-tools 里，取版本号最大的那个。
# 审计模式也要用它验签，所以放在 main 之前无条件解析。
discover_build_tools() {
    if [ -z "${ANDROID_BUILD_TOOLS:-}" ]; then
        local sdk
        for sdk in "${ANDROID_SDK_ROOT:-}" "${ANDROID_HOME:-}" \
                   "$HOME/Android/Sdk" "/opt/android-sdk" "$HOME/Library/Android/sdk"; do
            [ -n "$sdk" ] && [ -d "$sdk/build-tools" ] || continue
            ANDROID_BUILD_TOOLS="$sdk/build-tools/$(ls -1 "$sdk/build-tools" | sort -V | tail -1)"
            break
        done
    fi
    if [ -n "${ANDROID_BUILD_TOOLS:-}" ]; then
        export ANDROID_BUILD_TOOLS
        case ":$PATH:" in
            *":$ANDROID_BUILD_TOOLS:"*) ;;
            *) export PATH="$ANDROID_BUILD_TOOLS:$PATH" ;;
        esac
    fi
    return 0
}

resolve_env() {
    step "环境检查"

    export JAVA_HOME="${JAVA_HOME:-/usr/lib/jvm/java-21-openjdk-amd64}"
    [ -x "$JAVA_HOME/bin/java" ] || die "找不到 JDK：$JAVA_HOME/bin/java（设 JAVA_HOME 指定）"

    # apktool 不是系统包，优先环境变量，再按历史约定位置与常见安装点找
    if [ -z "${APKTOOL_JAR:-}" ]; then
        for cand in \
            "$HOME/.config/craft-anything/engines/apktool/apktool.jar" \
            "$HOME/.local/share/apktool/apktool.jar" \
            "/usr/local/share/apktool/apktool.jar" \
            "/usr/share/apktool/apktool.jar"; do
            if [ -f "$cand" ]; then APKTOOL_JAR="$cand"; break; fi
        done
    fi
    if [ ! -f "${APKTOOL_JAR:-}" ]; then
        die "找不到 apktool.jar。装一个或指定路径：
  export APKTOOL_JAR=/path/to/apktool.jar
  下载：https://github.com/iBotPeaches/Apktool/releases"
    fi
    export APKTOOL_JAR
    ok "apktool  $APKTOOL_JAR"

    discover_build_tools
    if [ -z "${ANDROID_BUILD_TOOLS:-}" ] || [ ! -x "$ANDROID_BUILD_TOOLS/apksigner" ]; then
        die "找不到 Android build-tools（需要 apksigner 与 zipalign）。
  export ANDROID_BUILD_TOOLS=/path/to/Sdk/build-tools/36.0.0"
    fi
    ok "build-tools  $ANDROID_BUILD_TOOLS"

    export PATH="$JAVA_HOME/bin:$ANDROID_BUILD_TOOLS:$ROOT/toolchain:$HOME/.cargo/bin:$PATH"

    [ -x "$ROOT/toolchain/zig-link" ] || die "缺 $ROOT/toolchain/zig-link（aarch64-musl 链接器包装）"
    [ -f "$BP/upstream-apk/base.apk" ] || die "缺上游 APK：$BP/upstream-apk/base.apk
  从设备取：adb shell pm path com.boxproxy.honk && adb pull <path> $BP/upstream-apk/base.apk"

    # build.sh 里写死的路径，缺了会在链接阶段（几十分钟后）才炸，先查掉
    local ar="${AR_aarch64_unknown_linux_musl:-/usr/bin/llvm-ar-18}"
    if [ ! -x "$ar" ]; then
        die "缺 aarch64 用的 llvm-ar：$ar
  sudo apt install llvm-18            # 提供 /usr/bin/llvm-ar-18
  或指定已有版本：export AR_aarch64_unknown_linux_musl=\$(command -v llvm-ar)"
    fi
    if [ ! -d "${ZIG_LIB:-/usr/lib/zig0.16/lib}" ]; then
        die "缺 zig 头文件目录 ${ZIG_LIB:-/usr/lib/zig0.16/lib}
  boring-sys 的 bindgen 从这里取 aarch64-linux-musl 头文件（见 build.sh 的 MUSL_INC）。
  装 zig 0.16，或把 ZIG_LIB 指到已有 zig 的 lib 目录：
  export ZIG_LIB=/path/to/zig/lib"
    fi
    command -v zig >/dev/null 2>&1 \
        || die "PATH 里没有 zig（toolchain/aarch64-linux-musl-gcc 用它冒充 musl 交叉编译器）"
    command -v cmake >/dev/null 2>&1 || die "缺 cmake（boring-sys 构建依赖）"
    ok "构建依赖  $ar / zig / cmake"

    # honk-core 走 src/rust-toolchain.toml 的固定版本，目标没装会白跑半小时
    local honk_tc
    honk_tc="$(sed -n 's/^channel = "\(.*\)"/\1/p' "$SRC/rust-toolchain.toml")"
    [ -n "$honk_tc" ] || die "读不出 $SRC/rust-toolchain.toml 的 channel"
    if ! rustup target list --installed --toolchain "$honk_tc" 2>/dev/null \
            | grep -qx aarch64-unknown-linux-musl; then
        if [ "$FIX" = 1 ]; then
            info "--fix：安装 $honk_tc 的 aarch64-unknown-linux-musl 目标"
            rustup target add --toolchain "$honk_tc" aarch64-unknown-linux-musl
        else
            die "工具链 $honk_tc 缺 aarch64-unknown-linux-musl 目标：
  rustup target add --toolchain $honk_tc aarch64-unknown-linux-musl
  或加 --fix 让本脚本代劳"
        fi
    fi
    ok "honk-core 工具链  $honk_tc + aarch64-unknown-linux-musl"

    # eBPF 对象由 build.rs 用 crate 自己钉的 nightly 编；只有存在可复用对象时才不必装
    local ebpf_tc
    ebpf_tc="$(sed -n 's/^channel = "\(.*\)"/\1/p' "$SRC/crates/honk-ebpf/rust-toolchain.toml")"
    [ -n "$ebpf_tc" ] || die "读不出 honk-ebpf/rust-toolchain.toml 的 channel"
    if ! rustup toolchain list 2>/dev/null | grep -q "^$ebpf_tc-"; then
        if [ -f "$EBPF_OBJ" ]; then
            warn "未安装 $ebpf_tc，将复用已有 eBPF 对象（源改动后 build.rs 会拒绝并失败）"
        elif [ "$FIX" = 1 ]; then
            info "--fix：安装 $ebpf_tc + rust-src/llvm-tools"
            rustup toolchain install "$ebpf_tc" --profile minimal -c rust-src -c llvm-tools
        else
            die "缺 eBPF 工具链 $ebpf_tc（build.rs 会自动调用它编 honk-ebpf.o）：
  rustup toolchain install $ebpf_tc --profile minimal -c rust-src -c llvm-tools
  或加 --fix 让本脚本代劳"
        fi
    fi
    command -v bpf-linker >/dev/null 2>&1 \
        || die "缺 bpf-linker：cargo install bpf-linker"
    ok "eBPF 工具链  $ebpf_tc + bpf-linker"
}

# ---------------------------------------------------------------- 清理

clean_artifacts() {
    step "清理可能被复用的旧产物"
    local p
    for p in "$HONK_CORE" "$BP_REL/boxctl" "$BP_REL/boxbpf" "$BP_REL/boxproxyd" \
             "$EBPF_OBJ" "$EBPF_OBJ.toolchain" "$EBPF_FALLBACK"; do
        if [ -e "$p" ]; then rm -f "$p"; info "rm $p"; fi
    done
    rm -rf "$BP/build/apktool-work" "$BP/build/unsigned.apk" "$BP/build/aligned.apk"
    info "rm $BP/build/apktool-work（apktool 会从这里原样复用 .so）"
}

# ---------------------------------------------------------------- 构建

build_all() {
    step "1/3 编译 honk-core（release，含 webui 与 eBPF 对象）"
    "$ROOT/build.sh"
    [ -f "$HONK_CORE" ] || die "build.sh 结束但没产出 $HONK_CORE"

    step "2/3 编译 boxproxy 原生组件并打包签名"
    "$ROOT/build-boxproxy-apk.sh"
    [ -f "$APK" ] || die "打包结束但没产出 $APK"
}

# ---------------------------------------------------------------- 审计

READELF="$(command -v llvm-readelf || command -v readelf || true)"
[ -n "$READELF" ] || die "需要 llvm-readelf 或 readelf 来审计 ELF"

# 单条 release 断言：aarch64 静态二进制应当是「已 strip、无调试节、无本机路径」
audit_elf() {
    local path="$1" label="$2"
    if [ ! -s "$path" ]; then bad "$label 不存在：$path"; return; fi

    local before=$FAIL f size
    f="$("$READELF" -h "$path" 2>/dev/null | grep -E 'Class:|Machine:' | tr -s ' ' | tr '\n' ' ')"
    size="$(stat -c %s "$path")"

    if ! printf '%s' "$f" | grep -qE 'AArch64|aarch64'; then
        bad "$label 不是 aarch64 ELF：$f"
    fi

    local secs
    secs="$("$READELF" -S -W "$path" 2>/dev/null || true)"
    if printf '%s' "$secs" | grep -qE '\.debug_(info|line|str|abbrev)'; then
        bad "$label 带调试节（debug 构建）：$(printf '%s' "$secs" | grep -oE '\.debug_[a-z]+' | sort -u | tr '\n' ' ')"
    fi
    if printf '%s' "$secs" | grep -q '\.symtab'; then
        bad "$label 保留 .symtab（未 strip）"
    fi
    if grep -qaF -- "$HOME" "$path"; then
        bad "$label 含本机路径 $HOME（remap 没覆盖到）"
        info "     首次命中附近：$(python3 - "$path" "$HOME" <<'PY'
import sys
data = open(sys.argv[1], "rb").read()
i = data.find(sys.argv[2].encode())
print(repr(data[max(0, i - 32):i + 64]) if i >= 0 else "?")
PY
)"
    fi
    if [ "$size" -gt 67108864 ]; then
        warn "$label 体积 $(numfmt --to=iec "$size")，release 构建通常远小于此"
    fi

    if [ "$FAIL" -eq "$before" ]; then
        ok "$label  $(numfmt --to=iec "$size")  $(sha256sum "$path" | cut -c1-16)…"
    else
        info "     $label  $(numfmt --to=iec "$size")"
    fi
}

audit_ebpf() {
    local path="$1"
    if [ ! -f "$path" ]; then
        if [ -f "$EBPF_FALLBACK" ]; then
            warn "eBPF 对象只存在于 $EBPF_FALLBACK，来路无法验证（build.rs 的兜底路径）"
        else
            warn "eBPF 对象未留存，无法单独审计（已内嵌进 honk-core）"
        fi
        return
    fi

    # debuginfo=2 是 bpf-linker 生成 .BTF 的原料，不能要求无调试节；
    # 这里只保证「是 release 路径产出」+「有 BTF」（aya 加载的硬性前提）。
    #
    # 检测走字节搜索而不是 readelf：section 名逐字存在 section header string
    # table 里，`.BTF\0` / `.BTF.` 足以判定，判定方式与 honk-core/build.rs 的
    # object_has_btf() 保持一致。llvm-readelf 碰上部分 eBPF 对象会因 reloc
    # 解析失败整体退出（stdout 为空），把有 BTF 的对象误报成「缺 .BTF」。
    local before=$FAIL
    if ! python3 -c '
import sys
data = open(sys.argv[1], "rb").read()
sys.exit(0 if (b".BTF\0" in data or b".BTF." in data) else 1)
' "$path"; then
        bad "eBPF 对象缺 .BTF 段，aya 会拒绝加载"
    fi

    case "$path" in
        */release/*)
            if [ "$FAIL" -eq "$before" ]; then
                ok "eBPF 对象  $(numfmt --to=iec "$(stat -c %s "$path")")  含 .BTF"
            fi
            ;;
        *) bad "eBPF 对象不在 release 路径下：$path" ;;
    esac
}

apk_member() {  # apk_member <apk> <member> <out>
    python3 - "$1" "$2" "$3" <<'PY'
import sys, zipfile
apk, member, out = sys.argv[1:4]
with zipfile.ZipFile(apk) as zf:
    try:
        data = zf.read(member)
    except KeyError:
        sys.exit(1)
open(out, "wb").write(data)
PY
}

audit_apk() {
    local apk="$1"
    step "3/3 审计 $apk"
    [ -f "$apk" ] || die "APK 不存在：$apk"

    local tmp
    tmp="$(mktemp -d)"

    # 0) 结构：不能有同名 ZIP 条目（apksigner 会直接拒签），SDK 类必须真的进了
    #    某个 dex。这两条都曾经踩过——apktool 重建时会把它自己的 classes2.dex
    #    写进去，脚本再注入一份同名的，签名阶段才炸，报错里还看不出是哪一步。
    local dup
    dup="$(python3 - "$apk" <<'PY'
import sys, zipfile, collections
with zipfile.ZipFile(sys.argv[1]) as zf:
    names = zf.namelist()
print(" ".join(n for n, c in collections.Counter(names).items() if c > 1))
PY
)"
    if [ -n "$dup" ]; then
        bad "APK 里有重复 ZIP 条目（apksigner 会拒签）：$dup"
    else
        ok "ZIP 条目唯一"
    fi

    local sdk_dex
    sdk_dex="$(python3 - "$apk" <<'PY'
import sys, zipfile
needle = b"Lcom/box/rust/RustBackendClient;"
with zipfile.ZipFile(sys.argv[1]) as zf:
    hits = [n for n in zf.namelist()
            if n.startswith("classes") and n.endswith(".dex")
            and needle in zf.read(n)]
print(" ".join(hits))
PY
)"
    if [ -n "$sdk_dex" ]; then
        ok "SDK 类在 $sdk_dex"
    else
        bad "SDK 类缺失：APK 里找不到 Lcom/box/rust/RustBackendClient;（9 处 smali 挂钩会 NoClassDefFoundError）"
    fi

    # 1) APK 里的 ELF 自身必须是 release 形态
    local member name
    for member in lib/arm64-v8a/libhonkcore.so lib/arm64-v8a/libboxproxyd.so \
                  assets/boxctl/arm64-v8a/boxctl assets/boxctl/arm64-v8a/boxbpf; do
        name="$(basename "$member")"
        if apk_member "$apk" "$member" "$tmp/$name"; then
            audit_elf "$tmp/$name" "apk:$member"
        else
            bad "APK 内缺 $member"
        fi
    done

    # 2) 再跟本次构建产物逐字节比对，抓「复用了旧 .so」
    local pair src_in_apk built
    for pair in "lib/arm64-v8a/libhonkcore.so:$HONK_CORE" \
                "lib/arm64-v8a/libboxproxyd.so:$BP_REL/boxproxyd" \
                "assets/boxctl/arm64-v8a/boxctl:$BP_REL/boxctl" \
                "assets/boxctl/arm64-v8a/boxbpf:$BP_REL/boxbpf"; do
        src_in_apk="${pair%%:*}"
        built="${pair##*:}"
        name="$(basename "$src_in_apk")"
        if [ ! -f "$built" ]; then
            if [ "$AUDIT_ONLY" = 1 ]; then
                warn "$name 无本地产物可比对（--audit-only 跳过一致性检查）"
            else
                bad "$name 的构建产物缺失：$built"
            fi
            continue
        fi
        if [ "$(sha256sum < "$tmp/$name" | cut -d' ' -f1)" = "$(sha256sum < "$built" | cut -d' ' -f1)" ]; then
            ok "$name 与构建产物一致"
        else
            bad "$name 与 $built 不一致（APK 里是旧产物）"
        fi
    done

    audit_ebpf "$EBPF_OBJ"

    # 3) 签名
    if command -v apksigner >/dev/null 2>&1; then
        if apksigner verify "$apk" >/dev/null 2>&1; then
            ok "签名校验通过"
        else
            bad "签名校验失败"
        fi
    else
        warn "PATH 里没有 apksigner，跳过签名校验"
    fi

    rm -rf "$tmp"

    if [ "$FAIL" -ne 0 ]; then
        printf '\n%s审计未通过：%d 项问题%s\n' "$C_BAD" "$FAIL" "$C_OFF" >&2
        return 1
    fi
}

# ---------------------------------------------------------------- 清单

write_manifest() {
    step "写构建清单"
    mkdir -p "$DIST"
    {
        echo "# BoxProxy-honk 全 release 构建清单"
        echo "时间     $(date -Iseconds)"
        echo "提交     $(git -C "$ROOT" describe --tags --always --dirty 2>/dev/null || echo unknown)"
        echo "APK      $APK"
        echo "大小     $(numfmt --to=iec "$(stat -c %s "$APK")")"
        echo "sha256   $(sha256sum "$APK" | cut -d' ' -f1)"
        echo
        printf '%-42s %10s  %s\n' "内嵌 ELF" "大小" "sha256"
        local p
        for p in "$HONK_CORE" "$BP_REL/boxproxyd" "$BP_REL/boxctl" "$BP_REL/boxbpf" "$EBPF_OBJ"; do
            if [ -f "$p" ]; then
                printf '%-42s %10s  %s\n' "${p#"$ROOT"/}" \
                    "$(numfmt --to=iec "$(stat -c %s "$p")")" "$(sha256sum "$p" | cut -d' ' -f1)"
            fi
        done
        echo
        echo "审计     PASS（无调试节 / 已 strip / 与 APK 内嵌一致）"
    } > "$MANIFEST"
    ok "$MANIFEST"
}

# ---------------------------------------------------------------- main

discover_build_tools

if [ "$AUDIT_ONLY" = 0 ]; then
    resolve_env
    if [ "$CLEAN" = 1 ]; then clean_artifacts; fi
    build_all
fi

audit_apk "$APK"

if [ "$AUDIT_ONLY" = 1 ]; then
    echo
    echo "审计通过：$APK"
    exit 0
fi

write_manifest

echo
echo "================ 全 release 构建完成 ================"
ls -lh "$APK"
sha256sum "$APK"
