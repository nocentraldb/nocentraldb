#!/usr/bin/env bash
# Runs host.py under Xvfb and prints one JSON line per report.
# Usage: ./run.sh [host.py args...]
set -euo pipefail
here="$(cd "$(dirname "$0")" && pwd)"
out="$(mktemp)"
xvfb-run -a /usr/bin/python3.12 -I "$here/host.py" "$@" >"$out" 2>/dev/null || true
/usr/bin/python3.12 -I -c '
import json, sys
t = open(sys.argv[1]).read()
r = json.loads(t[t.index("{"):t.rindex("}") + 1])
print("# WebKitGTK", r["webkit"], "features", r["enabled"], "timeout" if r.get("timeout") else "")
for x in r["reports"]: print(json.dumps(x))
' "$out"
rm -f "$out"
