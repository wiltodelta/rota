#!/bin/bash
# Two-tier quality gate for Rota (Rust engine + SwiftUI/AppKit UI).
# Modes:
#   ./maintain.sh            fast commit gate (skips Rust rebuild/tests when crates/ and Cargo.* untouched and librota_ffi.a exists; skips release .app bundle; audits Cargo.lock only when changed)
#   ./maintain.sh --release  full release gate (or GATE_RELEASE=1): rebuilds release Rust FFI, builds release .app bundle, and runs fix-aware Cargo.lock audit

set -euo pipefail
cd "$(dirname "$0")"
export PATH="/opt/homebrew/opt/rustup/bin:$HOME/.cargo/bin:/opt/homebrew/bin:$PATH"

MODE="commit"
for arg in "$@"; do
  case "$arg" in
    --release) MODE="release" ;;
    *) echo "usage: $0 [--release]" >&2; exit 2 ;;
  esac
done
if [ "${GATE_RELEASE:-0}" = "1" ] || [ "$MODE" = "release" ]; then
  MODE="release"
  export GATE_RELEASE=1
fi

export CARGO_BUILD_JOBS="${CARGO_BUILD_JOBS:-4}"
SWIFT_JOBS="${SWIFT_JOBS:-4}"

command -v cargo >/dev/null 2>&1 ||
    { echo "error: cargo is not installed (brew install rustup && rustup default stable)" >&2; exit 1; }
command -v osv-scanner >/dev/null 2>&1 ||
    { echo "error: osv-scanner is not installed (brew install osv-scanner)" >&2; exit 1; }
command -v swiftlint >/dev/null 2>&1 ||
    { echo "error: swiftlint is not installed (brew install swiftlint)" >&2; exit 1; }

run_fix_aware_audit() {
  if [ -x "$HOME/.claude/bin/audit-lockfile.py" ]; then
    "$HOME/.claude/bin/audit-lockfile.py" osv Cargo.lock
    return
  fi
  python3 - <<'PY'
import json, subprocess, sys
proc = subprocess.run(["osv-scanner", "scan", "source", "--format", "json", "--lockfile=Cargo.lock"], capture_output=True, text=True)
if proc.returncode not in (0, 1):
    sys.stderr.write(proc.stderr or proc.stdout)
    sys.exit(2)
data = json.loads(proc.stdout) if proc.stdout.strip() else {"results": []}
fixable = 0
for res in data.get("results") or []:
    for pkg in res.get("packages") or []:
        name = (pkg.get("package") or {}).get("name", "")
        ver = (pkg.get("package") or {}).get("version", "")
        by_id = {v["id"]: v for v in pkg.get("vulnerabilities") or [] if "id" in v}
        for grp in pkg.get("groups") or []:
            fixes = sorted({
                ev["fixed"]
                for vid in grp.get("ids") or []
                for aff in (by_id.get(vid, {}).get("affected") or [])
                if not (aff.get("package") or {}).get("name") or (aff["package"]["name"].lower() == name.lower())
                for rng in (aff.get("ranges") or [])
                for ev in (rng.get("events") or [])
                if ev.get("fixed")
            })
            tag = "BLOCK" if fixes else "REPORT"
            if fixes:
                fixable += 1
            print(f"[{tag}] {name} {ver} - {(grp.get('ids') or ['?'])[0]} ({'fixed in ' + ', '.join(fixes) if fixes else 'no fix available'})")
if fixable:
    sys.exit(1)
PY
}

run_in_gate_slot() {
  if [ -x "$HOME/.claude/bin/gate-slot.py" ]; then
    "$HOME/.claude/bin/gate-slot.py" gate -- "$@"
  else
    "$@"
  fi
}

rust_changed=0
if ! git diff --quiet HEAD -- crates Cargo.toml Cargo.lock 2>/dev/null \
   || [ -n "$(git ls-files --others --exclude-standard -- crates Cargo.toml Cargo.lock 2>/dev/null || true)" ]; then
  rust_changed=1
elif [ -f target/swift-ffi/librota_ffi.a ] \
   && [ -n "$(find crates Cargo.toml Cargo.lock -newer target/swift-ffi/librota_ffi.a -print -quit 2>/dev/null || true)" ]; then
  rust_changed=1
fi
if [ "$MODE" = "release" ] || [ ! -f target/swift-ffi/librota_ffi.a ] || [ "$rust_changed" -eq 1 ]; then
  cargo fmt --all
  cargo fmt --all -- --check

  OVER_LIMIT="$(find crates -name '*.rs' -print0 | xargs -0 wc -l | awk '$2 != "total" && $1 > 500 {print}')"
  if [[ -n "$OVER_LIMIT" ]]; then
      echo "error: Rust source files exceed 500-line limit:" >&2
      echo "$OVER_LIMIT" >&2
      exit 1
  fi

  run_in_gate_slot bash -c '
    set -euo pipefail
    cargo clippy --workspace --all-targets -- -D warnings
    cargo test --workspace
    cargo build --release --target aarch64-apple-darwin -p rota-ffi
  '
  mkdir -p target/swift-ffi
  cp target/aarch64-apple-darwin/release/librota_ffi.a target/swift-ffi/librota_ffi.a
else
  echo "Skipping Rust checks and FFI rebuild (crates/ and Cargo.* unchanged and librota_ffi.a exists; use --release for full run)"
fi

swiftlint lint --fix
swiftlint lint --strict --quiet

run_in_gate_slot swift test --disable-automatic-resolution -j "$SWIFT_JOBS"
python3 -B -m unittest discover -s scripts/tests -v

if [ "$MODE" = "release" ]; then
  run_in_gate_slot ./create-app.sh
else
  echo "Skipping release .app bundle build (use --release or GATE_RELEASE=1 for ./create-app.sh)"
fi

cargo_lock_changed=0
if ! git diff --quiet HEAD -- Cargo.lock 2>/dev/null; then
  cargo_lock_changed=1
fi
if [ "$MODE" = "release" ] || [ "$cargo_lock_changed" -eq 1 ]; then
  run_fix_aware_audit
fi
