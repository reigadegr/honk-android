#!/usr/bin/env bash
# build-boxproxy-apk.sh - 一键构建并签名发行版 BoxProxy-honk-arm64.apk (com.boxproxy.honk)
# 架构：原版 BoxProxy Honk v274 薄 UI 壳层（零 UI 改动）+ classesN.dex SDK + 应用托管纯 Rust 后端 (libboxproxyd.so) + 纯 Rust boxctl/boxbpf
set -euo pipefail

ROOT="$(cd "$(dirname "$0")" && pwd)"
BP="$ROOT/boxproxy"
TOOL="$ROOT/toolchain"

UPSTREAM_APK="${UPSTREAM_APK:-$BP/upstream-apk/base.apk}"
APKTOOL_JAR="${APKTOOL_JAR:-$HOME/.config/craft-anything/engines/apktool/apktool.jar}"
R8_JAR="$BP/build/tools/r8.jar"
R8_URL="https://dl.google.com/dl/android/maven2/com/android/tools/r8/8.7.18/r8-8.7.18.jar"
UBER_SIGNER_JAR="$BP/build/tools/uber-apk-signer.jar"
UBER_SIGNER_URL="https://github.com/patrickfav/uber-apk-signer/releases/download/v1.3.0/uber-apk-signer-1.3.0.jar"

export JAVA_HOME="${JAVA_HOME:-/usr/lib/jvm/java-21-openjdk-amd64}"
export PATH="$JAVA_HOME/bin:$TOOL:$HOME/.cargo/bin:$PATH"

if [ ! -f "$UPSTREAM_APK" ]; then
    echo "ERROR: Upstream com.boxproxy.honk APK not found at $UPSTREAM_APK" >&2
    echo "Pull from device: adb shell pm path com.boxproxy.honk && adb pull <path> $UPSTREAM_APK" >&2
    exit 1
fi
if [ ! -f "$APKTOOL_JAR" ]; then
    echo "ERROR: Apktool JAR not found at $APKTOOL_JAR" >&2
    exit 1
fi
if [ ! -x "$TOOL/zig-link" ]; then
    echo "ERROR: ARM64 musl toolchain wrapper not found at $TOOL" >&2
    exit 1
fi

echo "=== [1/5] Cross-compiling pure-Rust ARM64 backend (boxbpf, boxctl, boxproxyd) ==="
export CC_aarch64_unknown_linux_musl="$TOOL/aarch64-linux-musl-gcc"
export CXX_aarch64_unknown_linux_musl="$TOOL/aarch64-linux-musl-g++"
export AR_aarch64_unknown_linux_musl="${AR_aarch64_unknown_linux_musl:-/usr/bin/llvm-ar-18}"
export CARGO_TARGET_AARCH64_UNKNOWN_LINUX_MUSL_LINKER="$TOOL/zig-link"
export RUSTFLAGS="--remap-path-prefix=$HOME=/build --remap-path-prefix=$ROOT=/src"
# C 依赖（libsqlite3-sys 等）经包装器编译，靠它把 __FILE__ 里的绝对路径替换掉
export SOURCE_ROOT="$ROOT"

(
    cd "$BP"
    cargo +1.99.1 build --release \
        --target aarch64-unknown-linux-musl \
        -p boxbpf-rs -p boxctl -p boxproxyd
)

REL_DIR="$BP/target/aarch64-unknown-linux-musl/release"
for bin in boxbpf boxctl boxproxyd; do
    if [ ! -f "$REL_DIR/$bin" ]; then
        echo "ERROR: Missing compiled ARM64 binary: $REL_DIR/$bin" >&2
        exit 1
    fi
    ls -lh "$REL_DIR/$bin"
    file "$REL_DIR/$bin"
done

echo "=== [2/5] Compiling decoupled frontend RustBackendClient SDK -> sdk dex ==="
mkdir -p "$BP/build/tools" "$BP/build/sdk-stubs" "$BP/build/sdk-classes" "$BP/build/sdk-dex"
if [ ! -f "$R8_JAR" ]; then
    curl -fsSL "$R8_URL" -o "$R8_JAR"
fi
rm -rf "$BP/build/sdk-stubs"/* "$BP/build/sdk-classes"/* "$BP/build/sdk-dex"/*
javac --release 8 -Xlint:-options -d "$BP/build/sdk-stubs" $(find "$BP/frontend-sdk/stubs" -name "*.java")
javac --release 8 -Xlint:-options -cp "$BP/build/sdk-stubs" -d "$BP/build/sdk-classes" "$BP"/frontend-sdk/src/com/box/rust/*.java
java -cp "$R8_JAR" com.android.tools.r8.D8 \
    --min-api 29 \
    --output "$BP/build/sdk-dex" \
    "$BP"/build/sdk-classes/com/box/rust/*.class
ls -lh "$BP/build/sdk-dex/classes.dex"

echo "=== [3/5] Decoding upstream com.boxproxy.honk APK, applying 9 non-UI Smali hooks & injecting Rust binaries ==="
WORK="$BP/build/apktool-work"
rm -rf "$WORK"
java -jar "$APKTOOL_JAR" d -f -o "$WORK" "$UPSTREAM_APK"

python3 "$BP/scripts/patch-boxproxy-honk.py" "$WORK"

# Replace bundled boxctl/boxbpf with pure-Rust static builds (no external standalone boxproxyd asset)
mkdir -p "$WORK/assets/boxctl/arm64-v8a" "$WORK/lib/arm64-v8a"
cp -f "$REL_DIR/boxctl" "$WORK/assets/boxctl/arm64-v8a/boxctl"
cp -f "$REL_DIR/boxbpf" "$WORK/assets/boxctl/arm64-v8a/boxbpf"
rm -f "$WORK/assets/boxctl/arm64-v8a/boxproxyd"

# Bundle honk-core inside lib/arm64-v8a as libhonkcore.so.
#
# 为什么必须放 lib/ 而不是 assets/：Android 只保证 nativeLibraryDir 里的文件带
# 可执行权限（apk_data_file 标签），/data/data 下新建的文件在 W^X 收紧的机型上
# 不一定能 exec。PackageManager 会在安装时把它解出来，不需要任何运行时解压。
# boxproxyd 启动时再把它拷到 $BOX_HOME/bin/honk（boxctl 只认这个路径），见
# boxproxy/boxproxy-backend/src/bootstrap.rs。
HONK_CORE="$ROOT/src/target/aarch64-unknown-linux-musl/release/honk-core"
if [ ! -f "$HONK_CORE" ]; then
    echo "ERROR: honk-core not found at $HONK_CORE" >&2
    echo "Run ./build.sh first to build the honk core." >&2
    exit 1
fi
cp -f "$HONK_CORE" "$WORK/lib/arm64-v8a/libhonkcore.so"
ls -lh "$WORK/lib/arm64-v8a/libhonkcore.so"
file "$WORK/lib/arm64-v8a/libhonkcore.so"

# Place static ARM64 boxproxyd at lib/arm64-v8a/libboxproxyd.so so Android extracts it
# into nativeLibraryDir with apk_data_file execute permission (Android 10-17 W^X compliant).
cp -f "$REL_DIR/boxproxyd" "$WORK/lib/arm64-v8a/libboxproxyd.so"

echo "=== [4/5] Rebuilding APK, injecting SDK dex, page-aligning & release-signing ==="
UNSIGNED="$BP/build/unsigned.apk"
ALIGNED="$BP/build/aligned.apk"
mkdir -p "$BP/dist"
FINAL_APK="${OUTPUT_APK:-$BP/dist/BoxProxy-honk-arm64.apk}"

rm -f "$UNSIGNED" "$ALIGNED" "$FINAL_APK" "${FINAL_APK}.idsig"
java -jar "$APKTOOL_JAR" b -o "$UNSIGNED" "$WORK"

# Inject the D8-built SDK as the next free classesN.dex.
#
# apktool re-assembles every smali_classesN/ directory into classesN.dex when
# building, so a base APK that already ships two dex files comes out of
# `apktool b` with classes.dex + classes2.dex. Writing the SDK to a hardcoded
# "classes2.dex" then leaves two ZIP entries with the same name: Android
# silently loads only one of them, and apksigner rejects the package outright
# ("Multiple ZIP entries with the same name"). Pick the next free index instead,
# and keep it STORED (uncompressed dex loads without a copy).
python3 - "$UNSIGNED" "$BP/build/sdk-dex/classes.dex" <<'PYEOF'
import sys, zipfile

apk_path, dex_path = sys.argv[1], sys.argv[2]

with zipfile.ZipFile(apk_path) as zf:
    existing = set(zf.namelist())

if "classes.dex" not in existing:
    sys.exit(f"not a valid APK: {apk_path} has no classes.dex")

n = 2                                   # classes1.dex is not a thing
while f"classes{n}.dex" in existing:
    n += 1
target = f"classes{n}.dex"

with zipfile.ZipFile(apk_path, "a", compression=zipfile.ZIP_STORED) as zf:
    zf.write(dex_path, target)

print(f"[pack] Injected {target} (ZIP_STORED) into {apk_path}")
PYEOF

# Align .so to 4KB page boundaries (-p 4) for Android 10-17 mmap & exec compliance
zipalign -f -p 4 "$UNSIGNED" "$ALIGNED"

if [ -n "${KEYSTORE_PATH:-}" ]; then
    echo "[sign] Signing release APK with custom keystore: $KEYSTORE_PATH"
    apksigner sign \
        --ks "$KEYSTORE_PATH" \
        --ks-key-alias "${KEY_ALIAS:?KEY_ALIAS required when KEYSTORE_PATH is set}" \
        --ks-pass "pass:${KEY_PASS:?KEY_PASS required when KEYSTORE_PATH is set}" \
        --key-pass "pass:${KEY_PASS}" \
        --v1-signing-enabled true \
        --v2-signing-enabled true \
        --v3-signing-enabled true \
        --out "$FINAL_APK" \
        "$ALIGNED"
else
    echo "[sign] Signing release APK with uber-apk-signer (matches honk-android v1.0.1-v1.0.11 cert 1e08a903...)"
    if [ ! -f "$UBER_SIGNER_JAR" ]; then
        curl -fsSL "$UBER_SIGNER_URL" -o "$UBER_SIGNER_JAR"
    fi
    cp -f "$ALIGNED" "$FINAL_APK"
    java -jar "$UBER_SIGNER_JAR" \
        --apks "$FINAL_APK" \
        --allowResign \
        --overwrite \
        --skipZipAlign
    rm -f "${FINAL_APK}.idsig"
fi

apksigner verify --verbose --print-certs "$FINAL_APK"

echo "=== [5/5] Build Complete ==="
ls -lh "$FINAL_APK"
sha256sum "$FINAL_APK"
