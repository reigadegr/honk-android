#!/usr/bin/env python3
"""
Surgical, reproducible Smali patcher for BoxProxy Honk (com.boxproxy.honk).

Preserves 100% of the native Jetpack Compose + Miuix KMP + Material 3 + Vico + Sora UI,
resources.arsc, strings, animations, QS tiles, persistent notification service, package
identity (`com.boxproxy.honk`), intents, and boot script (`/data/adb/service.d/boxproxy-honk.sh`)
from BoxProxy Honk v274, while rewiring 9 non-UI backend choke points to the app-managed
pure-Rust backend (`libboxproxyd.so`) via `com.box.rust.RustBackendClient` (appended as
`classesN.dex`, N = first free index after the base APK's own dex files):

  1. AppApplication.onCreate  -> RustBackendClient.ensureStarted(ctx)
  2. t76.v (x76.f / libsu)    -> POST /api/v1/exec (all 34 root/boxctl callers)
  3. kv0.v (x76.i, l != 0)    -> GET  /api/v1/health (root availability check)
  4. mt0.g (default branch)   -> GET  /api/v1/clash/endpoint -> Rust Clash HTTP+WS reverse proxy
  5. na6.e (YAML/JSONC->JSON) -> POST /api/v1/config/parse (offloads SnakeYAML/JSONC parsing)
  6. na6.c (Mihomo providers) -> POST /api/v1/rules/providers/parse
  7. na6.d (SingBox rule_set) -> POST /api/v1/rules/providers/parse
  8. e52.r (Sub-Userinfo)     -> POST /api/v1/subscription/userinfo
  9. lf0.t (File SHA-256)     -> POST /api/v1/files/sha256
"""

import re
import shutil
import sys
from pathlib import Path


def prune_stale_sdk_dex(decoded_dir: Path) -> None:
    """Drop the SDK dex left behind by an earlier build of this same pipeline.

    A base APK produced by this pipeline (instead of the pristine upstream
    v274) still carries the `com.box.rust.*` SDK injected last time. apktool
    decodes it into `smali_classesN/`, and `apktool b` re-assembles that
    directory back into `classesN.dex`. The package then holds two copies of
    every SDK class: ART resolves each one against the earliest dex, i.e. the
    stale copy, so the freshly compiled SDK is dead weight and any SDK fix
    silently fails to take effect.

    Removal is only safe when the whole directory is ours. Any file outside
    `com/box/rust/` means the second dex belongs to the base APK itself, and
    we leave it untouched.
    """
    for d in sorted(decoded_dir.glob("smali_classes*")):
        if not d.is_dir():
            continue
        files = [p.relative_to(d).as_posix() for p in d.rglob("*") if p.is_file()]
        if files and all(f.startswith("com/box/rust/") for f in files):
            shutil.rmtree(d)
            print(f"[patch] {d.name}/: removed stale SDK from an earlier build ({len(files)} classes)")


def verify_honk_identity(decoded_dir: Path) -> None:
    manifest = (decoded_dir / "AndroidManifest.xml").read_text(encoding="utf-8")
    if 'package="com.boxproxy.honk"' not in manifest:
        raise RuntimeError(
            "Safety abort: AndroidManifest.xml package is not com.boxproxy.honk; "
            "provide the BoxProxy Honk v274 APK as UPSTREAM_APK."
        )
    lf0 = (decoded_dir / "smali/lf0.smali").read_text(encoding="utf-8")
    if "boxproxy-honk.sh" not in lf0:
        raise RuntimeError("Safety abort: lf0.smali missing com.boxproxy.honk boot script isolation")
    print("[patch] Verified com.boxproxy.honk identity, manifest, resources & boot script intact")


def patch_apktool_yml_and_profiles(decoded_dir: Path) -> None:
    dexopt_dir = decoded_dir / "assets/dexopt"
    for prof in ("baseline.prof", "baseline.profm"):
        p = dexopt_dir / prof
        if p.exists():
            p.unlink()
            print(f"[patch] Removed stale ART baseline profile: {p.relative_to(decoded_dir)}")

    yml = decoded_dir / "apktool.yml"
    lines = yml.read_text(encoding="utf-8").splitlines()
    out_lines = [line for line in lines if "assets/dexopt/baseline.prof" not in line]
    if "- so" not in [line.strip() for line in out_lines]:
        out_lines.append("- so")
    yml.write_text("\n".join(out_lines) + "\n", encoding="utf-8")
    print("[patch] apktool.yml: cleaned baseline profile entries & kept .so uncompressed")


def patch_app_application(decoded_dir: Path) -> None:
    path = decoded_dir / "smali/com/box/app/AppApplication.smali"
    text = path.read_text(encoding="utf-8")
    anchor = "    sput-object v0, Lcom/box/app/AppApplication;->h:Landroid/content/Context;"
    hook = (
        anchor
        + "\n\n"
        + "    invoke-static {v0}, Lcom/box/rust/RustBackendClient;->ensureStarted(Landroid/content/Context;)V"
    )
    if "RustBackendClient;->ensureStarted" in text:
        print("[patch] AppApplication.smali: already patched")
        return
    if text.count(anchor) != 1:
        raise RuntimeError(f"Expected unique AppApplication.h sput anchor, found {text.count(anchor)}")
    path.write_text(text.replace(anchor, hook, 1), encoding="utf-8")
    print("[patch] AppApplication.smali: injected RustBackendClient.ensureStarted(v0) in onCreate()")


def patch_t76_exec(decoded_dir: Path) -> None:
    path = decoded_dir / "smali/t76.smali"
    text = path.read_text(encoding="utf-8")
    pattern = re.compile(
        r"\.method public final v\(Ljava/lang/Object;\)Ljava/lang/Object;.*?^\.end method",
        re.DOTALL | re.MULTILINE,
    )
    matches = list(pattern.finditer(text))
    if len(matches) != 1:
        raise RuntimeError(f"Expected exactly 1 v(Object) method in t76.smali, found {len(matches)}")

    replacement = """.method public final v(Ljava/lang/Object;)Ljava/lang/Object;
    .locals 6

    invoke-static {p1}, Lgm3;->p0(Ljava/lang/Object;)V

    iget-object v0, p0, Lt76;->s:Ljava/util/List;

    iget v1, p0, Lt76;->t:I

    invoke-static {v0, v1}, Lcom/box/rust/RustBackendClient;->exec(Ljava/util/List;I)[Ljava/lang/String;

    move-result-object v0

    const/4 v1, 0x0

    aget-object v2, v0, v1

    const/4 v1, 0x1

    aget-object v3, v0, v1

    const/4 v1, 0x2

    aget-object v4, v0, v1

    const/4 v5, 0x1

    invoke-static {v4, v5}, Lcom/box/rust/RustBackendClient;->parseIntOr(Ljava/lang/String;I)I

    move-result v1

    new-instance v4, Lo76;

    invoke-direct {v4, v1, v2, v3}, Lo76;-><init>(ILjava/lang/String;Ljava/lang/String;)V

    return-object v4
.end method"""

    new_text = text[: matches[0].start()] + replacement + text[matches[0].end() :]
    path.write_text(new_text, encoding="utf-8")
    print("[patch] t76.smali: rewired x76.f shell execution -> RustBackendClient.exec()")


def patch_kv0_root_check(decoded_dir: Path) -> None:
    path = decoded_dir / "smali/kv0.smali"
    text = path.read_text(encoding="utf-8")
    method_pattern = re.compile(
        r"(\.method public final v\(Ljava/lang/Object;\)Ljava/lang/Object;.*?packed-switch v0, :pswitch_data_0\s*\n)(.*?)(\n\s*:pswitch_0\b)",
        re.DOTALL,
    )
    m = method_pattern.search(text)
    if not m:
        raise RuntimeError("Could not locate packed-switch -> :pswitch_0 default branch in kv0.smali")

    replaced_body = m.group(2)
    if "RustBackendClient;->isRootAvailable()Z" in replaced_body:
        print("[patch] kv0.smali: already patched")
        return
    if "La28;->b:I" not in replaced_body or "Lx76;->c:Lok4;" not in replaced_body:
        raise RuntimeError("Safety abort: kv0.smali default branch did not match expected x76.i root check")

    new_branch = """    invoke-static {p1}, Lgm3;->p0(Ljava/lang/Object;)V

    invoke-static {}, Lcom/box/rust/RustBackendClient;->isRootAvailable()Z

    move-result v0

    invoke-static {v0}, Ljava/lang/Boolean;->valueOf(Z)Ljava/lang/Boolean;

    move-result-object v0

    return-object v0"""

    new_text = text[: m.start(2)] + new_branch + text[m.end(2) :]
    path.write_text(new_text, encoding="utf-8")
    print("[patch] kv0.smali: rewired x76.i root probe (l != 0) -> RustBackendClient.isRootAvailable() (preserved :pswitch_0)")


def patch_mt0_clash_endpoint(decoded_dir: Path) -> None:
    path = decoded_dir / "smali/mt0.smali"
    text = path.read_text(encoding="utf-8")
    method_pattern = re.compile(
        r"(\.method public final g\(Ljt0;\)Ljava/lang/Object;.*?^\s*:cond_1\s*\n)(.*?)(^\.end method)",
        re.DOTALL | re.MULTILINE,
    )
    m = method_pattern.search(text)
    if not m:
        raise RuntimeError("Could not locate mt0.g(Ljt0;) :cond_1 branch in mt0.smali")

    old_branch = m.group(2)
    if "RustBackendClient;->resolveClashEndpoint" in old_branch:
        print("[patch] mt0.smali: already patched")
        return
    if "Lmt0;->h(Ljava/lang/String;Lo9;Lmg1;)Ljava/lang/Object;" not in old_branch:
        raise RuntimeError("Safety abort: mt0.g :cond_1 branch did not match expected mt0.h call")

    new_branch = """    invoke-static {v4}, Lcom/box/rust/RustBackendClient;->resolveClashEndpoint(Ljava/lang/String;)[Ljava/lang/String;

    move-result-object v0

    const/4 v1, 0x0

    aget-object v2, v0, v1

    const-string v3, "1"

    invoke-virtual {v3, v2}, Ljava/lang/String;->equals(Ljava/lang/Object;)Z

    move-result v2

    const/4 v3, 0x1

    aget-object v5, v0, v3

    const/4 v3, 0x2

    aget-object v6, v0, v3

    const/4 v3, 0x3

    aget-object v7, v0, v3

    invoke-static {v7, v1}, Lcom/box/rust/RustBackendClient;->parseIntOr(Ljava/lang/String;I)I

    move-result v10

    const/4 v3, 0x4

    aget-object v8, v0, v3

    const/4 v3, 0x5

    aget-object v9, v0, v3

    if-eqz v2, :cond_rust_unsupported

    if-lez v10, :cond_rust_unsupported

    new-instance v1, Lht0;

    const/4 v2, 0x0

    const/4 v3, 0x1

    move-object v4, v5

    move-object v5, v6

    invoke-static {v10}, Ljava/lang/Integer;->valueOf(I)Ljava/lang/Integer;

    move-result-object v6

    move-object v7, v8

    const/4 v8, 0x0

    invoke-direct/range {v1 .. v8}, Lht0;-><init>(ZZLjava/lang/String;Ljava/lang/String;Ljava/lang/Integer;Ljava/lang/String;Ljava/lang/String;)V

    new-instance v0, Lft0;

    invoke-direct {v0, v10, v4, v5, v7}, Lft0;-><init>(ILjava/lang/String;Ljava/lang/String;Ljava/lang/String;)V

    new-instance v6, Lgt0;

    move-object v7, v0

    move-object v8, v1

    const/4 v9, 0x0

    const/4 v10, 0x0

    const/4 v11, 0x0

    invoke-direct/range {v6 .. v11}, Lgt0;-><init>(Ljava/lang/Object;Lht0;Ljava/lang/String;Ljava/lang/Integer;I)V

    return-object v6

    :cond_rust_unsupported
    new-instance v1, Lht0;

    const/4 v2, 0x0

    const/4 v3, 0x0

    move-object v4, v5

    const/4 v5, 0x0

    const/4 v6, 0x0

    const/4 v7, 0x0

    move-object v8, v9

    invoke-direct/range {v1 .. v8}, Lht0;-><init>(ZZLjava/lang/String;Ljava/lang/String;Ljava/lang/Integer;Ljava/lang/String;Ljava/lang/String;)V

    new-instance v6, Lgt0;

    const/4 v7, 0x0

    move-object v8, v1

    const/4 v10, 0x0

    const/4 v11, 0x0

    invoke-direct/range {v6 .. v11}, Lgt0;-><init>(Ljava/lang/Object;Lht0;Ljava/lang/String;Ljava/lang/Integer;I)V

    return-object v6
"""

    new_text = text[: m.start(2)] + new_branch + text[m.end(2) :]
    path.write_text(new_text, encoding="utf-8")
    print("[patch] mt0.smali: rewired default Clash API endpoint discovery -> RustBackendClient.resolveClashEndpoint()")


def _build_rule_providers_method(method_name: str, core_name: str) -> str:
    return f""".method public static {method_name}(Ljava/lang/String;)Ljava/util/List;
    .locals 15

    const-string v0, "{core_name}"

    invoke-static {{v0, p0}}, Lcom/box/rust/RustBackendClient;->parseRuleProvidersRaw(Ljava/lang/String;Ljava/lang/String;)[[Ljava/lang/String;

    move-result-object v0

    new-instance v1, Ljava/util/ArrayList;

    invoke-direct {{v1}}, Ljava/util/ArrayList;-><init>()V

    if-nez v0, :cond_nonnull

    return-object v1

    :cond_nonnull
    array-length v2, v0

    const/4 v3, 0x0

    :goto_loop
    if-ge v3, v2, :cond_done

    aget-object v4, v0, v3

    if-eqz v4, :cond_next

    array-length v5, v4

    const/16 v6, 0x8

    if-lt v5, v6, :cond_next

    const/4 v5, 0x0

    aget-object v7, v4, v5

    const/4 v5, 0x1

    aget-object v5, v4, v5

    invoke-static {{v5}}, Lcom/box/rust/RustBackendClient;->mapCoreOrd(Ljava/lang/String;)I

    move-result v5

    sget-object v8, Lta6;->k:[Lta6;

    aget-object v8, v8, v5

    const/4 v5, 0x2

    aget-object v9, v4, v5

    const/4 v5, 0x3

    aget-object v10, v4, v5

    const/4 v5, 0x4

    aget-object v5, v4, v5

    invoke-static {{v5}}, Lcom/box/rust/RustBackendClient;->mapFormatOrd(Ljava/lang/String;)I

    move-result v5

    sget-object v11, Lva6;->l:[Lva6;

    aget-object v11, v11, v5

    const/4 v5, 0x5

    aget-object v5, v4, v5

    invoke-static {{v5}}, Lcom/box/rust/RustBackendClient;->mapBehaviorOrd(Ljava/lang/String;)I

    move-result v5

    sget-object v12, Lma6;->l:[Lma6;

    aget-object v12, v12, v5

    const/4 v5, 0x6

    aget-object v5, v4, v5

    const-string v6, "1"

    invoke-virtual {{v6, v5}}, Ljava/lang/String;->equals(Ljava/lang/Object;)Z

    move-result v13

    const/4 v5, 0x7

    aget-object v14, v4, v5

    new-instance v6, Lob6;

    invoke-direct/range {{v6 .. v14}}, Lob6;-><init>(Ljava/lang/String;Lta6;Ljava/lang/String;Ljava/lang/String;Lva6;Lma6;ZLjava/lang/String;)V

    invoke-virtual {{v1, v6}}, Ljava/util/ArrayList;->add(Ljava/lang/Object;)Z

    :cond_next
    add-int/lit8 v3, v3, 0x1

    goto :goto_loop

    :cond_done
    return-object v1
.end method"""


def patch_na6_config_and_rule_providers(decoded_dir: Path) -> None:
    path = decoded_dir / "smali/na6.smali"
    text = path.read_text(encoding="utf-8")

    # Hook #5: na6.e(String) -> JSONObject
    e_pat = re.compile(
        r"\.method public static e\(Ljava/lang/String;\)Lorg/json/JSONObject;.*?^\.end method",
        re.DOTALL | re.MULTILINE,
    )
    m_e = list(e_pat.finditer(text))
    if len(m_e) != 1:
        raise RuntimeError(f"Expected 1 na6.e(String)JSONObject method, found {len(m_e)}")
    e_repl = """.method public static e(Ljava/lang/String;)Lorg/json/JSONObject;
    .locals 1

    invoke-static {p0}, Lcom/box/rust/RustBackendClient;->parseConfigToJson(Ljava/lang/String;)Lorg/json/JSONObject;

    move-result-object v0

    return-object v0
.end method"""
    text = text[: m_e[0].start()] + e_repl + text[m_e[0].end() :]

    # Hook #6: na6.c(String) -> List<ob6> (Mihomo/Meow rule-providers)
    c_pat = re.compile(
        r"\.method public static c\(Ljava/lang/String;\)Ljava/util/List;.*?^\.end method",
        re.DOTALL | re.MULTILINE,
    )
    m_c = list(c_pat.finditer(text))
    if len(m_c) != 1:
        raise RuntimeError(f"Expected 1 na6.c(String)List method, found {len(m_c)}")
    if "RustBackendClient;->parseRuleProvidersRaw" not in m_c[0].group(0):
        if '"rule-providers"' not in m_c[0].group(0):
            raise RuntimeError("Safety abort: na6.c(String)List did not match Mihomo rule-providers parser")
        text = text[: m_c[0].start()] + _build_rule_providers_method("c", "mihomo") + text[m_c[0].end() :]

    # Hook #7: na6.d(String) -> List<ob6> (SingBox rule_set)
    d_pat = re.compile(
        r"\.method public static d\(Ljava/lang/String;\)Ljava/util/List;.*?^\.end method",
        re.DOTALL | re.MULTILINE,
    )
    m_d = list(d_pat.finditer(text))
    if len(m_d) != 1:
        raise RuntimeError(f"Expected 1 na6.d(String)List method, found {len(m_d)}")
    if "RustBackendClient;->parseRuleProvidersRaw" not in m_d[0].group(0):
        if '"rule_set"' not in m_d[0].group(0):
            raise RuntimeError("Safety abort: na6.d(String)List did not match SingBox rule_set parser")
        text = text[: m_d[0].start()] + _build_rule_providers_method("d", "sing-box") + text[m_d[0].end() :]

    path.write_text(text, encoding="utf-8")
    print("[patch] na6.smali: rewired e(JSONC/YAML), c(Mihomo rule-providers), d(SingBox rule_set) -> RustBackendClient")


def patch_e52_subscription_userinfo(decoded_dir: Path) -> None:
    path = decoded_dir / "smali/e52.smali"
    text = path.read_text(encoding="utf-8")
    pat = re.compile(
        r"\.method public static r\(Ljava/lang/String;\)Lub7;.*?^\.end method",
        re.DOTALL | re.MULTILINE,
    )
    matches = list(pat.finditer(text))
    if len(matches) != 1:
        raise RuntimeError(f"Expected 1 e52.r(String)Lub7 method, found {len(matches)}")
    if "RustBackendClient;->parseSubscriptionUserinfo" in matches[0].group(0):
        print("[patch] e52.smali: already patched")
        return
    if '"download"' not in matches[0].group(0) or '"expire"' not in matches[0].group(0):
        raise RuntimeError("Safety abort: e52.r(String)Lub7 did not match Subscription-Userinfo parser")

    repl = """.method public static r(Ljava/lang/String;)Lub7;
    .locals 11

    invoke-static {p0}, Lcom/box/rust/RustBackendClient;->parseSubscriptionUserinfo(Ljava/lang/String;)[J

    move-result-object v0

    if-nez v0, :cond_valid

    const/4 v0, 0x0

    return-object v0

    :cond_valid
    const/4 v1, 0x0

    aget-wide v2, v0, v1

    const/4 v1, 0x1

    aget-wide v4, v0, v1

    const/4 v1, 0x2

    aget-wide v6, v0, v1

    const/4 v1, 0x3

    aget-wide v8, v0, v1

    const/4 v10, 0x0

    new-instance v1, Lub7;

    invoke-direct/range {v1 .. v10}, Lub7;-><init>(JJJJLjava/lang/String;)V

    return-object v1
.end method"""

    text = text[: matches[0].start()] + repl + text[matches[0].end() :]
    path.write_text(text, encoding="utf-8")
    print("[patch] e52.smali: rewired r(Subscription-Userinfo) -> RustBackendClient.parseSubscriptionUserinfo()")


def patch_lf0_sha256(decoded_dir: Path) -> None:
    path = decoded_dir / "smali/lf0.smali"
    text = path.read_text(encoding="utf-8")
    pat = re.compile(
        r"\.method public static t\(Ljava/io/File;\)Ljava/lang/String;.*?^\.end method",
        re.DOTALL | re.MULTILINE,
    )
    matches = list(pat.finditer(text))
    if len(matches) != 1:
        raise RuntimeError(f"Expected 1 lf0.t(File)String method, found {len(matches)}")
    if "RustBackendClient;->sha256File" in matches[0].group(0):
        print("[patch] lf0.smali: already patched")
        return
    if '"SHA-256"' not in matches[0].group(0):
        raise RuntimeError("Safety abort: lf0.t(File)String did not match SHA-256 file digest method")

    repl = """.method public static t(Ljava/io/File;)Ljava/lang/String;
    .locals 1

    invoke-static {p0}, Lcom/box/rust/RustBackendClient;->sha256File(Ljava/io/File;)Ljava/lang/String;

    move-result-object v0

    return-object v0
.end method"""

    text = text[: matches[0].start()] + repl + text[matches[0].end() :]
    path.write_text(text, encoding="utf-8")
    print("[patch] lf0.smali: rewired t(File SHA-256) -> RustBackendClient.sha256File()")


def main() -> int:
    if len(sys.argv) != 2:
        print(f"Usage: {sys.argv[0]} <apktool-decoded-dir>", file=sys.stderr)
        return 2
    decoded_dir = Path(sys.argv[1]).resolve()
    if not (decoded_dir / "AndroidManifest.xml").is_file():
        print(f"Error: {decoded_dir} does not look like an apktool-decoded directory", file=sys.stderr)
        return 1

    verify_honk_identity(decoded_dir)
    prune_stale_sdk_dex(decoded_dir)
    patch_apktool_yml_and_profiles(decoded_dir)
    patch_app_application(decoded_dir)
    patch_t76_exec(decoded_dir)
    patch_kv0_root_check(decoded_dir)
    patch_mt0_clash_endpoint(decoded_dir)
    patch_na6_config_and_rule_providers(decoded_dir)
    patch_e52_subscription_userinfo(decoded_dir)
    patch_lf0_sha256(decoded_dir)
    print("[patch] All 9 surgical non-UI Smali patches applied to com.boxproxy.honk successfully.")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
