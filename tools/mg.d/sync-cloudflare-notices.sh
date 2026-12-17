# SPDX-License-Identifier: MIT
mg_job sync-cloudflare-notices host mg_sync_cloudflare_notices "Offline Wasm distribution notices and blocking completeness evidence"

mg_sync_cloudflare_notices() {
  local module= run_path image project rc=0
  if [ "$#" -eq 2 ] && [ "$1" = --module ]; then module="$2"; else
    mg_failure usage "sync-cloudflare-notices --module <sync-cloudflare-build run>/engine.wasm"; mg_status error; return
  fi
  run_path="$(cd "$MG_RUN_DIR" && pwd -P)" || { mg_status error; return; }
  if [ "$run_path" != "$MG_ROOT/build/mg/$MG_JOB/$MG_RUN_ID" ]; then
    mg_failure output-path "Notices require the canonical MG run directory"; mg_status error; return
  fi
  # Only an existing public build product can enter this otherwise offline job.
  module="$(python3 - "$MG_ROOT" "$module" <<'PY'
from pathlib import Path
import sys
root = Path(sys.argv[1]).resolve() / 'build/mg/sync-cloudflare-build'
p = Path(sys.argv[2]).resolve(strict=True)
if p.name != 'engine.wasm' or p.parent.parent != root or not p.is_file():
    sys.exit('Expected engine.wasm directly inside a sync-cloudflare-build run')
print(p)
PY
)" || { mg_failure module-path "Select an existing sync-cloudflare-build engine.wasm"; mg_status error; return; }
  image="$(docker image inspect --format '{{.Id}}' "$(mg_sync_cloudflare__tag)")" || {
    mg_failure image-missing "Run sync-cloudflare-image and sync-cloudflare-resolve first"; mg_status error; return
  }
  [[ "$image" =~ ^sha256:[0-9a-f]{64}$ ]] || { mg_failure image-id "Cannot pin image identity"; mg_status error; return; }
  project="$(mg_compose_project)"
  # This governing file is deliberately absent from the filtered source export.
  # Require the exact checkout-root file at runtime; never create a Docker bind
  # directory in its place or substitute the historical server guidance.
  if [ ! -f "$MG_ROOT/LICENSING.md" ] || [ -L "$MG_ROOT/LICENSING.md" ]; then
    mg_failure licensing-policy "Missing regular root LICENSING.md"; mg_status error; return
  fi
  # No checkout-wide, home, credential, private, reference or network mounts.
  # Cargo needs its usual writable cache lock; all source inputs and target
  # artifacts stay read-only. Offline mode and network=none prevent resolution.
  docker run --rm --init --network none --read-only --cap-drop ALL --cap-add DAC_OVERRIDE --cap-add CHOWN \
    --security-opt no-new-privileges --memory 2g --cpus 2 --tmpfs /tmp:exec,mode=1777,size=256m \
    --label "meguri.mg.run-id=$MG_RUN_ID" \
    -e CARGO_HOME=/cargo-home -e CARGO_TARGET_DIR=/cargo-target -e CARGO_NET_OFFLINE=true \
    -e HOME=/tmp -e TMPDIR=/tmp -e PYTHONDONTWRITEBYTECODE=1 \
    -e "MG_OUTPUT_UID=$(id -u)" -e "MG_OUTPUT_GID=$(id -g)" -e "MG_NOTICES_IMAGE=$image" \
    -v "$project-cloudflare-cargo:/cargo-home" -v "$project-cloudflare-target:/cargo-target:ro" \
    -v "$MG_ROOT/server/cloudflare/Cargo.toml:/work/server/cloudflare/Cargo.toml:ro" \
    -v "$MG_ROOT/server/cloudflare/Cargo.lock:/work/server/cloudflare/Cargo.lock:ro" \
    -v "$MG_ROOT/server/cloudflare/rust-toolchain.toml:/work/server/cloudflare/rust-toolchain.toml:ro" \
    -v "$MG_ROOT/server/cloudflare/.cargo:/work/server/cloudflare/.cargo:ro" \
    -v "$MG_ROOT/server/cloudflare/src:/work/server/cloudflare/src:ro" \
    -v "$MG_ROOT/server/cloudflare/examples:/work/server/cloudflare/examples:ro" \
    -v "$MG_ROOT/core/Cargo.toml:/work/core/Cargo.toml:ro" \
    -v "$MG_ROOT/core/crates/meguri-model:/work/core/crates/meguri-model:ro" \
    -v "$MG_ROOT/server/LICENSE:/evidence/server-LICENSE:ro" \
    -v "$MG_ROOT/server/NOTICE:/evidence/server-NOTICE:ro" \
    -v "$MG_ROOT/LICENSING.md:/evidence/LICENSING.md:ro" \
    -v "$MG_ROOT/server/cloudflare/notices:/notices:ro" \
    -v "$module:/module.wasm:ro" -v "$MG_RUN_DIR:/out" \
    "$image" python3 /notices/gather.py || rc=$?
  mg_artifact notices "$MG_RUN_DIR/dependency-notices.txt" "Distribute with licenses/ only after completeness passes"
  mg_artifact licenses "$MG_RUN_DIR/licenses" "Flat license and attribution texts"
  mg_artifact completeness "$MG_RUN_DIR/internal/completeness.json" "Internal evidence and unresolved obligations"
  if [ "$rc" -eq 0 ]; then mg_status pass; else
    mg_failure notices-incomplete "Notices incomplete; inspect internal/completeness.json before adoption"; mg_status fail
  fi
}
