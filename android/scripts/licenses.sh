#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-3.0-or-later
# Lists every library in the release APK with the licence its POM names, fails on one that does not go with GPL-3.0-or-later or names none, and writes android/THIRD_PARTY_NOTICES.md (with --check: only compares it).
# Run it where the app is built: scripts/remote-ci.sh 'android/scripts/licenses.sh'
set -euo pipefail
here=$(cd "$(dirname "$0")/.." && pwd)
if [ -x "$here/../scripts/android-gradle.sh" ] && [ -z "${GRADLE_USER_HOME:-}" ]; then
  # shellcheck source=scripts/android-env.sh
  source "$here/../scripts/android-env.sh"
fi
tree=$(mktemp); trap 'rm -f "$tree"' EXIT
(cd "$here" && ./gradlew --no-daemon --console=plain -q ${NA:+--project-cache-dir "$NA/project-cache"} :app:dependencies --configuration releaseRuntimeClasspath </dev/null >"$tree")
python3 -I - "$tree" "${GRADLE_USER_HOME:-$HOME/.gradle}/caches/modules-2/files-2.1" "$here/THIRD_PARTY_NOTICES.md" "${1:-}" <<'PY'
import glob, re, sys, xml.etree.ElementTree as E
tree, cache, out, mode = sys.argv[1:5]
# Licences that may be combined into a GPL-3.0-or-later program (gnu.org/licenses/license-list.html); EPL only in version 2.0 with the GPL as its secondary licence, so it is not here.
GOOD = {"Apache-2.0": r"apache.*2|^apache-2\.0$", "MIT": r"\bmit\b", "BSD-3-Clause": r"bsd.*3|3-clause", "BSD-2-Clause": r"bsd.*2|2-clause", "MPL-2.0": r"mozilla.*2|mpl.*2", "LGPL-2.1-or-later": r"lesser.*2\.1|lgpl.*2\.1", "CC0-1.0": r"cc0"}
deps = set()
for line in open(tree):
    m = re.search(r"[+\\]--- ([\w.-]+):([\w.-]+)(?::([\w.-]+))?(?: -> (?:([\w.-]+):([\w.-]+):)?([\w.-]+))?", line)
    if m and "project " not in line and not line.rstrip().endswith("(c)"):
        deps.add((m[4] or m[1], m[5] or m[2], m[6] or m[3]))
def pom(g, a, v):
    f = glob.glob(f"{cache}/{g}/{a}/{v}/*/{a}-{v}.pom")
    return E.parse(f[0]).getroot() if f else None
def text(n, path):
    return (n.findtext("/".join("{*}" + p for p in path.split("/"))) or "").strip()
def licences(g, a, v, depth=0):
    r = pom(g, a, v)
    if r is None: return None
    l = [text(x, "name") or text(x, "url") for x in r.findall("{*}licenses/{*}license")]
    p = r.find("{*}parent")
    return l or (licences(text(p, "groupId"), text(p, "artifactId"), text(p, "version"), depth + 1) if p is not None and depth < 5 else [])
rows, bad = [], []
for g, a, v in sorted(deps):
    named = licences(g, a, v)
    ids = [next((i for i, rx in GOOD.items() if re.search(rx, n, re.I)), None) for n in named or []]
    if not any(ids): bad.append(f"{g}:{a}:{v}: {named}")
    r = pom(g, a, v)
    rows.append((f"{g}:{a}", v, " or ".join(i for i in ids if i) or "?", (text(r, "url") or text(r, "scm/url")) if r is not None else ""))
body = "# Third-party software in the Android app\n\nThe release APK contains these libraries. Written by `android/scripts/licenses.sh` from their POMs; do not edit by hand. The font Inter (`app/src/main/res/font/inter.ttf`) is under the SIL Open Font License 1.1.\n\n| Library | Version | Licence | Home |\n|---|---|---|---|\n"
body += "".join("| " + " | ".join(r) + " |\n" for r in rows)
if bad: sys.exit("not allowed or unknown:\n" + "\n".join(bad))
if len(rows) < 20: sys.exit(f"only {len(rows)} libraries found: the dependency tree was not read")
if mode == "--check":
    if open(out).read() != body: sys.exit("android/THIRD_PARTY_NOTICES.md is out of date: run android/scripts/licenses.sh")
else: open(out, "w").write(body)
from collections import Counter
print(len(rows), "libraries:", dict(Counter(r[2] for r in rows)))
PY
