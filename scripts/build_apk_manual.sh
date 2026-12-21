#!/usr/bin/env bash
# Manual APK build for Novela-MD android/ without Gradle.
#
# Why: in this VM Sentinel blocks Java TCP (incl. Gradle daemon localhost
# sockets, "Unexpected type tag 109"), so Gradle cannot run at all.
# This script instead:
#   1. downloads Maven artifacts with curl (honours $HTTPS_PROXY env),
#      resolving transitive deps from POMs on Google Maven / Maven Central;
#   2. compiles Kotlin + Compose with kotlin-compiler-embeddable 2.0.21
#      and the Compose compiler plugin embeddable;
#   3. compiles/links resources + merged manifest + assets with aapt2;
#   4. dexes with d8, packs .so uncompressed, zipaligns, signs with a
#      local debug key kept OUTSIDE the repo.
#
# Usage: scripts/build_apk_manual.sh [output.apk]
# Env overrides: JAVA_HOME, ANDROID_HOME, BUILD_TOOLS_VERSION,
#   MANUAL_CACHE (artifact cache), NOVELA_DEBUG_KEYSTORE.
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
APP="$ROOT/android/app"
SRC="$APP/src/main"
OUT="${1:-$HOME/workspace/your_files/Novela-MD-SangTacViet-test.apk}"
WORK="$APP/build/manual-build"
CACHE="${MANUAL_CACHE:-$WORK/maven-cache}"
export JAVA_HOME="${JAVA_HOME:-$HOME/workspace/toolchains/jdk}"
export ANDROID_HOME="${ANDROID_HOME:-$HOME/workspace/toolchains/android-sdk}"
BT="$ANDROID_HOME/build-tools/${BUILD_TOOLS_VERSION:-35.0.0}"
export PATH="$JAVA_HOME/bin:$BT:$PATH"  # apksigner wrapper execs bare `java`
ANDROID_JAR="$ANDROID_HOME/platforms/android-34/android.jar"
KEYSTORE="${NOVELA_DEBUG_KEYSTORE:-$HOME/workspace/toolchains/debug.keystore}"
APP_ID="dev.hongtrantiende.novelamd"
KOTLIN_VERSION="2.0.21"

mkdir -p "$WORK" "$CACHE" "$(dirname "$OUT")"

# ---------------------------------------------------------------------------
# 1. Resolve + download dependencies (POM-based, highest version wins,
#    mirroring Gradle conflict resolution closely enough for this app).
#    Writes $WORK/deps.txt: one "group:artifact:version:packaging:path" per
#    line for runtime deps, and $WORK/toolchain.txt for compiler jars.
# ---------------------------------------------------------------------------
cat > "$WORK/resolve.py" <<'PYEOF'
import os, re, subprocess, sys
import xml.etree.ElementTree as ET

CACHE = sys.argv[1]
REPOS = ["https://dl.google.com/dl/android/maven2",
         "https://repo1.maven.org/maven2"]

def fetch(rel):
    """Download rel path from first repo that has it; return local path or None."""
    dest = os.path.join(CACHE, rel)
    if os.path.isfile(dest) and os.path.getsize(dest) > 0:
        return dest
    os.makedirs(os.path.dirname(dest), exist_ok=True)
    # Google-hosted groups first on Google Maven, rest on Central first,
    # to avoid a slow 404+retry on the wrong repo for every artifact.
    google_first = rel.startswith(("androidx/", "com/android/", "com/google/"))
    repos = REPOS if google_first else REPOS[::-1]
    for repo in repos:
        r = subprocess.run(["curl", "-fsSL", "--retry", "3", "-o", dest + ".tmp",
                            f"{repo}/{rel}"], capture_output=True)
        if r.returncode == 0 and os.path.getsize(dest + ".tmp") > 0:
            os.rename(dest + ".tmp", dest)
            return dest
        if os.path.exists(dest + ".tmp"):
            os.remove(dest + ".tmp")
    return None

def path_of(g, a, v, ext):
    return f"{g.replace('.', '/')}/{a}/{v}/{a}-{v}.{ext}"

def strip(tag):
    return tag.rsplit('}', 1)[-1]

def children(el, name):
    return [c for c in el if strip(c.tag) == name]

def child(el, name):
    for c in el:
        if strip(c.tag) == name:
            return c
    return None

def text(el, name):
    c = child(el, name)
    return c.text.strip() if c is not None and c.text else None

pom_cache = {}
def effective_pom(g, a, v):
    """Return dict(properties, dep_mgmt, deps, packaging) with parent merged."""
    key = (g, a, v)
    if key in pom_cache:
        return pom_cache[key]
    p = fetch(path_of(g, a, v, "pom"))
    if not p:
        raise SystemExit(f"POM not found: {g}:{a}:{v}")
    root = ET.parse(p).getroot()
    props, mgmt, deps = {}, {}, {}
    parent = child(root, "parent")
    if parent is not None:
        pg, pa, pv = text(parent, "groupId"), text(parent, "artifactId"), text(parent, "version")
        pe = effective_pom(pg, pa, pv)
        props.update(pe["props"]); mgmt.update(pe["mgmt"]); deps.update(pe["deps"])
    props.update({"project.groupId": g, "project.artifactId": a, "project.version": v,
                  "pom.groupId": g, "pom.artifactId": a, "pom.version": v})
    pel = child(root, "properties")
    if pel is not None:
        for c in pel:
            props[strip(c.tag)] = (c.text or "").strip()
    def subst(s):
        if s is None:
            return None
        for _ in range(10):
            m = re.search(r"\$\{([^}]+)\}", s)
            if not m:
                break
            s = s.replace(m.group(0), props.get(m.group(1), m.group(0)))
        return s
    dm = child(root, "dependencyManagement")
    if dm is not None:
        for d in children(child(dm, "dependencies"), "dependency"):
            dg, da = subst(text(d, "groupId")), subst(text(d, "artifactId"))
            dv, scope, typ = subst(text(d, "version")), text(d, "scope"), text(d, "type") or "jar"
            if scope == "import" and typ == "pom":
                bom = effective_pom(dg, da, dv)
                for k, val in bom["mgmt"].items():
                    mgmt.setdefault(k, val)
            else:
                mgmt[(dg, da)] = (dv, typ, scope)
    dep_el = child(root, "dependencies")
    if dep_el is not None:
        for d in children(dep_el, "dependency"):
            dg, da = subst(text(d, "groupId")), subst(text(d, "artifactId"))
            dv = subst(text(d, "version"))
            typ = text(d, "type") or "jar"
            scope = text(d, "scope") or "compile"
            if dv is None and (dg, da) in mgmt:
                dv, mtyp, mscope = mgmt[(dg, da)]
                if typ == "jar" and mtyp:
                    typ = mtyp
                if scope == "compile" and mscope:
                    scope = mscope
            deps[(dg, da)] = {"g": dg, "a": da, "v": dv, "type": typ,
                              "scope": scope,
                              "optional": (text(d, "optional") or "false") == "true"}
    result = {"props": props, "mgmt": mgmt, "deps": deps,
              "packaging": text(root, "packaging") or "jar"}
    pom_cache[key] = result
    return result

def vkey(v):
    parts = re.split(r"[.\-+_]", v)
    return tuple((0, int(p), "") if p.isdigit() else (1, 0, p) for p in parts)

# Root runtime dependencies: keep in sync with android/app/build.gradle.kts.
# Compose versions come from the BOM, exactly like the Gradle build.
bom = effective_pom("androidx.compose", "compose-bom", "2024.09.03")
def bom_version(g, a):
    return bom["mgmt"][(g, a)][0]

roots = [
    ("net.java.dev.jna", "jna", "5.14.0", "aar"),
    ("androidx.core", "core-ktx", "1.13.1", None),
    ("androidx.activity", "activity-compose", "1.9.2", None),
    ("androidx.lifecycle", "lifecycle-runtime-ktx", "2.8.6", None),
    ("androidx.compose.ui", "ui", bom_version("androidx.compose.ui", "ui"), None),
    ("androidx.compose.material3", "material3",
     bom_version("androidx.compose.material3", "material3"), None),
    ("androidx.compose.foundation", "foundation",
     bom_version("androidx.compose.foundation", "foundation"), None),
    ("org.json", "json", "20240303", None),
    ("org.jetbrains.kotlin", "kotlin-stdlib", "2.0.21", None),
]

# POM resolution pulls both base and -jvm/-android variants of multiplatform
# libraries. The base jars are empty redirects and the variant jars hold the
# real classes (e.g. LifecycleOwner lives in lifecycle-common-jvm), so keep
# both; verified no duplicate classes beyond module-info.
# Exception: collection-ktx classes were merged into collection-jvm >= 1.4
# (Gradle capability conflict resolution drops collection-ktx); POM
# resolution keeps both and D8 rejects the duplicate ArrayMapKt.
DROP_ALWAYS = {("androidx.collection", "collection-ktx")}

selected = {}   # (g,a) -> dict(v,type)
queue = []
def require(g, a, v, typ):
    if v is None:
        raise SystemExit(f"No version for {g}:{a}")
    if v.startswith(("[", "(")):  # Maven version range, e.g. [1.9.2]
        inner = v[1:-1].split(",")
        v = inner[0].strip() or inner[-1].strip()
    cur = selected.get((g, a))
    if cur is None or vkey(v) > vkey(cur["v"]):
        selected[(g, a)] = {"v": v, "type": typ}
        queue.append((g, a, v))

for g, a, v, t in roots:
    require(g, a, v, t)

while queue:
    g, a, v = queue.pop(0)
    if selected[(g, a)]["v"] != v:
        continue
    eff = effective_pom(g, a, v)
    if selected[(g, a)]["type"] is None:
        selected[(g, a)]["type"] = eff["packaging"]
    for d in eff["deps"].values():
        if d["optional"] or d["scope"] in ("test", "provided", "system", "import"):
            continue
        require(d["g"], d["a"], d["v"], d["type"] if d["type"] in ("aar", "jar") else None)

for ga in DROP_ALWAYS:
    selected.pop(ga, None)

lines = []
for (g, a), info in sorted(selected.items()):
    v, typ = info["v"], info["type"] or "jar"
    if typ not in ("aar", "jar", "pom"):  # e.g. org.json packaging=bundle
        typ = "jar"
    if typ == "pom":
        continue
    p = fetch(path_of(g, a, v, typ))
    if not p:
        # Some POMs declare packaging aar but only jar exists and vice versa.
        alt = "jar" if typ == "aar" else "aar"
        p = fetch(path_of(g, a, v, alt))
        if not p:
            raise SystemExit(f"Artifact not found: {g}:{a}:{v} ({typ})")
        typ = alt
    lines.append(f"{g}:{a}:{v}:{typ}:{p}")
with open(sys.argv[2], "w") as f:
    f.write("\n".join(lines) + "\n")
print(f"resolved {len(lines)} runtime artifacts", file=sys.stderr)

# Compiler toolchain jars (not dexed).
tool = []
for g, a, v in [("org.jetbrains.kotlin", "kotlin-compiler-embeddable", "2.0.21"),
                ("org.jetbrains.kotlin", "kotlin-compose-compiler-plugin-embeddable", "2.0.21"),
                ("org.jetbrains.kotlin", "kotlin-stdlib", "2.0.21"),
                ("org.jetbrains", "annotations", "13.0"),
                # kotlin-compiler-embeddable needs coroutines on its own classpath
                ("org.jetbrains.kotlinx", "kotlinx-coroutines-core-jvm", "1.8.0"),
                ("org.jetbrains.intellij.deps", "trove4j", "1.0.20200330")]:
    p = fetch(path_of(g, a, v, "jar"))
    if not p:
        raise SystemExit(f"Toolchain jar not found: {g}:{a}:{v}")
    tool.append(f"{a}={p}")
with open(sys.argv[3], "w") as f:
    f.write("\n".join(tool) + "\n")
PYEOF
python3 "$WORK/resolve.py" "$CACHE" "$WORK/deps.txt" "$WORK/toolchain.txt"
cat "$WORK/deps.txt" | cut -d: -f1-4

# ---------------------------------------------------------------------------
# 2. Extract AARs, merge manifests/assets, collect classpath + dex inputs.
# ---------------------------------------------------------------------------
cat > "$WORK/prepare.py" <<'PYEOF'
import os, shutil, sys, zipfile
import xml.etree.ElementTree as ET

work, deps_file, app_manifest, app_id = sys.argv[1:5]
extract = os.path.join(work, "aar")
if os.path.isdir(extract):
    shutil.rmtree(extract)
os.makedirs(extract)

ANDROID = "{http://schemas.android.com/apk/res/android}"
TOOLS = "{http://schemas.android.com/tools}"
ET.register_namespace("android", "http://schemas.android.com/apk/res/android")

app_tree = ET.parse(app_manifest)
app_root = app_tree.getroot()
app_root.set("package", app_id)  # AGP injects this; aapt2 standalone needs it
app_el = app_root.find("application")
seen_perms = {p.get(ANDROID + "name") for p in app_root.findall("uses-permission")}
# Honour tools:node="remove" declarations in the app manifest (the v3
# diagnostic build removes AndroidX Startup + ProfileInstaller from the
# launch path). The declarations themselves must not reach aapt2.
removed_children = set()
for c in list(app_el):
    if c.get(TOOLS + "node") == "remove":
        removed_children.add((c.tag, c.get(ANDROID + "name")))
        app_el.remove(c)
existing_children = {(c.tag, c.get(ANDROID + "name")): c for c in app_el}

classpath, dex_inputs, res_dirs, packages, jni = [], [], [], [], []
assets_dir = os.path.join(work, "assets")
if os.path.isdir(assets_dir):
    shutil.rmtree(assets_dir)
os.makedirs(assets_dir)

def clean(el):
    for k in list(el.attrib):
        if k.startswith(TOOLS):
            del el.attrib[k]
        elif isinstance(el.attrib[k], str):
            el.attrib[k] = el.attrib[k].replace("${applicationId}", app_id)
    for c in el:
        clean(c)
    return el

for line in open(deps_file):
    g, a, v, typ, path = line.strip().split(":", 4)
    if typ == "jar":
        classpath.append(path)
        # org.json is provided by the Android framework at runtime;
        # dexing it too would shadow/conflict. Compile-only here.
        if (g, a) != ("org.json", "json"):
            dex_inputs.append(path)
        continue
    dest = os.path.join(extract, f"{a}-{v}")
    with zipfile.ZipFile(path) as z:
        z.extractall(dest)
    classes = os.path.join(dest, "classes.jar")
    if os.path.isfile(classes):
        classpath.append(classes)
        dex_inputs.append(classes)
    libs = os.path.join(dest, "libs")
    if os.path.isdir(libs):
        for fn in sorted(os.listdir(libs)):
            if fn.endswith(".jar"):
                classpath.append(os.path.join(libs, fn))
                dex_inputs.append(os.path.join(libs, fn))
    res = os.path.join(dest, "res")
    if os.path.isdir(res) and os.listdir(res):
        res_dirs.append(res)
    lib_assets = os.path.join(dest, "assets")
    if os.path.isdir(lib_assets):
        for dirpath, _, files in os.walk(lib_assets):
            for fn in files:
                src = os.path.join(dirpath, fn)
                rel = os.path.relpath(src, lib_assets)
                dst = os.path.join(assets_dir, rel)
                os.makedirs(os.path.dirname(dst), exist_ok=True)
                shutil.copy2(src, dst)
    jni_dir = os.path.join(dest, "jni", "arm64-v8a")
    if os.path.isdir(jni_dir):
        for fn in sorted(os.listdir(jni_dir)):
            if fn.endswith(".so"):
                jni.append(os.path.join(jni_dir, fn))
    manifest = os.path.join(dest, "AndroidManifest.xml")
    if os.path.isfile(manifest):
        try:
            lib_root = ET.parse(manifest).getroot()
        except ET.ParseError:
            lib_root = None
        if lib_root is not None:
            pkg = lib_root.get("package")
            if pkg and pkg != app_id:
                packages.append(pkg)
            for perm in lib_root.findall("uses-permission"):
                name = perm.get(ANDROID + "name")
                if name and name not in seen_perms:
                    seen_perms.add(name)
                    app_root.insert(0, clean(perm))
            for q in lib_root.findall("queries"):
                app_root.append(clean(q))
            lib_app = lib_root.find("application")
            if lib_app is not None:
                # Merge library <application> attributes the app did not
                # set (e.g. android:appComponentFactory from androidx.core,
                # which the old merger silently dropped).
                for k, v in lib_app.attrib.items():
                    if k not in app_el.attrib and not k.startswith(TOOLS):
                        app_el.set(k, v.replace("${applicationId}", app_id))
                for child_el in lib_app:
                    key = (child_el.tag, child_el.get(ANDROID + "name"))
                    if key in removed_children:
                        continue
                    existing = existing_children.get(key)
                    if existing is not None:
                        # Same component declared by several AARs (e.g.
                        # InitializationProvider from emoji2, lifecycle,
                        # profileinstaller): merge sub-elements such as
                        # <meta-data>/<intent-filter> instead of dropping
                        # every declaration after the first.
                        have = {(s.tag, s.get(ANDROID + "name")) for s in existing}
                        for sub in child_el:
                            skey = (sub.tag, sub.get(ANDROID + "name"))
                            if skey not in have:
                                existing.append(clean(sub))
                        continue
                    cleaned = clean(child_el)
                    existing_children[key] = cleaned
                    app_el.append(cleaned)

# App assets last so they win on conflicts.
app_assets = sys.argv[5]
for dirpath, _, files in os.walk(app_assets):
    for fn in files:
        src = os.path.join(dirpath, fn)
        rel = os.path.relpath(src, app_assets)
        dst = os.path.join(assets_dir, rel)
        os.makedirs(os.path.dirname(dst), exist_ok=True)
        shutil.copy2(src, dst)

app_tree.write(os.path.join(work, "AndroidManifest.merged.xml"),
               encoding="utf-8", xml_declaration=True)
for name, items in [("classpath.txt", classpath), ("dex-inputs.txt", dex_inputs),
                    ("res-dirs.txt", res_dirs), ("packages.txt", sorted(set(packages))),
                    ("jni-libs.txt", jni)]:
    with open(os.path.join(work, name), "w") as f:
        f.write("\n".join(items) + ("\n" if items else ""))
print(f"classpath={len(classpath)} dex={len(dex_inputs)} res={len(res_dirs)} "
      f"packages={len(set(packages))} jni={jni}", file=sys.stderr)
PYEOF
python3 "$WORK/prepare.py" "$WORK" "$WORK/deps.txt" "$SRC/AndroidManifest.xml" \
    "$APP_ID" "$SRC/assets"

KOTLINC_JAR="$(grep '^kotlin-compiler-embeddable=' "$WORK/toolchain.txt" | cut -d= -f2-)"
COMPOSE_PLUGIN="$(grep '^kotlin-compose-compiler-plugin-embeddable=' "$WORK/toolchain.txt" | cut -d= -f2-)"
KOTLIN_STDLIB="$(grep '^kotlin-stdlib=' "$WORK/toolchain.txt" | cut -d= -f2-)"
ANNOTATIONS="$(grep '^annotations=' "$WORK/toolchain.txt" | cut -d= -f2-)"
COROUTINES_JVM="$(grep '^kotlinx-coroutines-core-jvm=' "$WORK/toolchain.txt" | cut -d= -f2-)"
TROVE="$(grep '^trove4j=' "$WORK/toolchain.txt" | cut -d= -f2-)"

# ---------------------------------------------------------------------------
# 3. Resources: aapt2 compile app + library res, link with merged manifest.
# ---------------------------------------------------------------------------
rm -rf "$WORK/flat" "$WORK/gen"
mkdir -p "$WORK/flat" "$WORK/gen"
"$BT/aapt2" compile --dir "$SRC/res" -o "$WORK/flat/app.zip"
i=0
while IFS= read -r resdir; do
    [ -n "$resdir" ] || continue
    i=$((i + 1))
    "$BT/aapt2" compile --dir "$resdir" -o "$WORK/flat/lib$i.zip"
done < "$WORK/res-dirs.txt"
EXTRA_PACKAGES="$(paste -sd: "$WORK/packages.txt")"
"$BT/aapt2" link -o "$WORK/resources.apk" \
    -I "$ANDROID_JAR" \
    --manifest "$WORK/AndroidManifest.merged.xml" \
    -A "$WORK/assets" \
    --java "$WORK/gen" \
    --extra-packages "$EXTRA_PACKAGES" \
    --auto-add-overlay --non-final-ids \
    --min-sdk-version 26 --target-sdk-version 34 \
    --version-code 3 --version-name "0.1.2-test" \
    "$WORK"/flat/*.zip

# R.java for app + library packages.
rm -rf "$WORK/r-classes" && mkdir -p "$WORK/r-classes"
find "$WORK/gen" -name '*.java' > "$WORK/r-sources.txt"
"$JAVA_HOME/bin/javac" -source 17 -target 17 -cp "$ANDROID_JAR" \
    -d "$WORK/r-classes" @"$WORK/r-sources.txt"

# ---------------------------------------------------------------------------
# 4. Kotlin + Compose compile.
# ---------------------------------------------------------------------------
CLASSPATH="$(paste -sd: "$WORK/classpath.txt"):$ANDROID_JAR:$WORK/r-classes"
rm -rf "$WORK/classes" && mkdir -p "$WORK/classes"
find "$SRC/java" -name '*.kt' > "$WORK/kotlin-sources.txt"
"$JAVA_HOME/bin/java" -Xmx2g \
    -cp "$KOTLINC_JAR:$KOTLIN_STDLIB:$ANNOTATIONS:$COROUTINES_JVM:$TROVE" \
    org.jetbrains.kotlin.cli.jvm.K2JVMCompiler \
    -no-stdlib -no-reflect \
    -classpath "$CLASSPATH" \
    -Xplugin="$COMPOSE_PLUGIN" \
    -jvm-target 17 \
    -d "$WORK/classes" \
    @"$WORK/kotlin-sources.txt"

# ---------------------------------------------------------------------------
# 5. Dex with d8.
# ---------------------------------------------------------------------------
rm -rf "$WORK/dex" && mkdir -p "$WORK/dex"
(cd "$WORK/classes" && "$JAVA_HOME/bin/jar" cf "$WORK/app-classes.jar" .)
(cd "$WORK/r-classes" && "$JAVA_HOME/bin/jar" cf "$WORK/r.jar" .)
mapfile -t DEX_INPUTS < "$WORK/dex-inputs.txt"
# Debug dexing, like AGP assembleDebug: v1/v2 used --release, whose
# optimizations are one more uncontrolled variable while startup is broken.
"$JAVA_HOME/bin/java" -Xmx2g -cp "$BT/lib/d8.jar" com.android.tools.r8.D8 \
    --debug --min-api 26 --lib "$ANDROID_JAR" \
    --output "$WORK/dex" \
    "$WORK/app-classes.jar" "$WORK/r.jar" "${DEX_INPUTS[@]}"

# ---------------------------------------------------------------------------
# 6. Package: resources.apk + classes.dex + native libs (stored, page
#    aligned), zipalign, sign with local debug key outside the repo.
# ---------------------------------------------------------------------------
cp "$WORK/resources.apk" "$WORK/unsigned.apk"
python3 - "$WORK" "$SRC/jniLibs/arm64-v8a" <<'PYEOF'
import os, sys, zipfile
work, app_jni = sys.argv[1], sys.argv[2]
libs = []
for fn in sorted(os.listdir(app_jni)):
    if fn.endswith(".so"):
        libs.append(os.path.join(app_jni, fn))
with open(os.path.join(work, "jni-libs.txt")) as f:
    libs += [l.strip() for l in f if l.strip()]
dex_files = sorted(
    f for f in os.listdir(os.path.join(work, "dex"))
    if f.startswith("classes") and f.endswith(".dex")
)
if not dex_files:
    raise SystemExit("D8 produced no dex files")
# D8 splits into classes.dex, classes2.dex, ... past the 64K method
# limit. EVERY dex must be packaged: the first build shipped only
# classes.dex while MainActivity/EngineClient/JNA lived in
# classes2.dex, so the app died with ClassNotFoundException on launch.
print("packed dex:", dex_files, file=sys.stderr)
with zipfile.ZipFile(os.path.join(work, "unsigned.apk"), "a") as z:
    for dex in dex_files:
        z.write(os.path.join(work, "dex", dex), dex,
                compress_type=zipfile.ZIP_DEFLATED)
    for lib in libs:
        # Stored uncompressed + page-aligned; manifest sets
        # extractNativeLibs=true so JNA can dlopen them by name.
        z.write(lib, f"lib/arm64-v8a/{os.path.basename(lib)}",
                compress_type=zipfile.ZIP_STORED)
print("packed libs:", [os.path.basename(l) for l in libs], file=sys.stderr)
PYEOF

"$BT/zipalign" -f -p 4 "$WORK/unsigned.apk" "$WORK/aligned.apk"

if [ ! -f "$KEYSTORE" ]; then
    mkdir -p "$(dirname "$KEYSTORE")"
    "$JAVA_HOME/bin/keytool" -genkeypair -v \
        -keystore "$KEYSTORE" -storepass android -keypass android \
        -alias androiddebugkey -keyalg RSA -keysize 2048 -validity 10000 \
        -dname "CN=Android Debug,O=Android,C=US" >/dev/null
    echo "created debug keystore outside repo: $KEYSTORE" >&2
fi
"$BT/apksigner" sign --ks "$KEYSTORE" --ks-pass pass:android \
    --key-pass pass:android --ks-key-alias androiddebugkey \
    --out "$OUT" "$WORK/aligned.apk"
"$BT/apksigner" verify --verbose "$OUT"
"$BT/zipalign" -c -P 16 4 "$OUT"
python3 - "$OUT" <<'PYEOF'
import sys, zipfile
z = zipfile.ZipFile(sys.argv[1])
dex = [n for n in z.namelist() if n.startswith("classes") and n.endswith(".dex")]
blob = b"".join(z.read(n) for n in dex)
for cls in (b"Ldev/hongtrantiende/novelamd/NovelaApplication;",
            b"Ldev/hongtrantiende/novelamd/DiagnosticActivity;",
            b"Ldev/hongtrantiende/novelamd/CrashLog;",
            b"Ldev/hongtrantiende/novelamd/MainActivity;",
            b"Ldev/hongtrantiende/novelamd/EngineClient;",
            b"Lcom/sun/jna/"):
    if cls not in blob:
        raise SystemExit(f"APK self-check FAILED: {cls.decode()} not in {dex}")
libs = [n for n in z.namelist() if n.endswith(".so")]
print(f"APK self-check OK: dex={dex} libs={libs}", file=sys.stderr)
PYEOF
"$BT/aapt2" dump badging "$OUT" > "$WORK/badging.txt"
head -n 5 "$WORK/badging.txt"
ls -lh "$OUT"
echo "APK: $OUT"
