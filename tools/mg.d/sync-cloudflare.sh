# SPDX-License-Identifier: MIT
# Parallel workspace: native server/core/app jobs and their dependency graphs stay unchanged.
mg_job sync-cloudflare-image host mg_sync_cloudflare_image "Build Wasm tooling from this checkout's dev image, Rust 1.99 and Node 26"
mg_job sync-cloudflare-resolve host mg_sync_cloudflare_resolve "Generate/adopt locks, or warm pinned dependencies read-only with --locked, in Docker"
mg_job sync-cloudflare-check host mg_sync_cloudflare_check "Independent locked offline native and Wasm cargo checks in Docker"
mg_job sync-cloudflare-build host mg_sync_cloudflare_build "Locked offline Rust/Wasm production build in Docker"
mg_job sync-cloudflare-rust-test host mg_sync_cloudflare_rust_test "Locked offline host-target Worker library tests in Docker, independent of Wasm and npm"
mg_job sync-cloudflare-test host mg_sync_cloudflare_test "Locked offline Rust/workerd suites in Docker (--diagnose adds local sanitized evidence)"
mg_job sync-cloudflare-format host mg_sync_cloudflare_format "Docker rustfmt for Cloudflare Rust files only (check by default, --write to format)"
mg_sync_cloudflare__tag() { printf '%s-sync-cloudflare:local\n' "$(mg_compose_project)"; }
mg_sync_cloudflare_image() {
  [ "$#" -eq 0 ] || { mg_failure usage "sync-cloudflare-image takes no arguments"; mg_status error; return; }
  local base tag after rc=0
  mg_compose build dev || rc=$?
  if [ "$rc" -eq 0 ]; then
    tag="$(mg_compose config --images dev)" || rc=$?
    [ -n "$tag" ] && [ "$(printf '%s\n' "$tag" | wc -l | tr -d ' ')" = 1 ] || rc=1
  fi
  if [ "$rc" -eq 0 ]; then
    base="$(docker image inspect --format '{{.Id}}' "$tag")" || rc=$?
    [[ "$base" =~ ^sha256:[0-9a-f]{64}$ ]] || rc=1
  fi
  if [ "$rc" -eq 0 ]; then
    printf '%s\n' "$base" > "$MG_RUN_DIR/dev-image.txt"
    docker build --pull=false --build-arg "MEGURI_DEV_IMAGE=$tag" -t "$(mg_sync_cloudflare__tag)" \
      -f "$MG_ROOT/server/cloudflare/Dockerfile" "$MG_ROOT/server/cloudflare" || rc=$?
    after="$(docker image inspect --format '{{.Id}}' "$tag")" || rc=$?
    [ "$base" = "$after" ] || rc=1
    mg_artifact text "$MG_RUN_DIR/dev-image.txt" "Dev image identity verified before and after the tooling build"
  fi
  if [ "$rc" -eq 0 ]; then mg_status pass; else mg_failure cloudflare-image "Wasm tooling image failed; inspect log.txt"; mg_status fail; fi
}
mg_sync_cloudflare__run() {
  local mode="$1"; shift
  local format_write=0 diagnose=0 web_run='' web_dist=''
  if [ "$mode" = resolve ] && [ "${1:-}" = --locked ]; then mode=fetch; shift; fi
  if [ "$mode" = format ] && [ "${1:-}" = --write ]; then format_write=1; shift; fi
  if [ "$mode" = test ]; then
    while [ "$#" -gt 0 ]; do
      case "$1" in
        --diagnose) [ "$diagnose" -eq 0 ] || break; diagnose=1; shift ;;
        --web-run) [ -z "$web_run" ] && [ "$#" -ge 2 ] || break; web_run=$2; shift 2 ;;
        *) break ;;
      esac
    done
    if [ -z "$web_run" ]; then
      mg_failure usage 'Use sync-cloudflare-test --web-run "$PWD/build/mg/sync-web-build/<timestamp>" [--diagnose]'; mg_status error; return
    fi
    # Accept only an explicit, direct successful build receipt in this checkout.
    # Only dist/ enters Docker; neither its receipt nor sibling outputs are bound.
    web_dist="$(python3 - "$MG_ROOT" "$web_run" <<'PYWEB'
import json, pathlib, sys
root=pathlib.Path(sys.argv[1]).resolve()
run=pathlib.Path(sys.argv[2])
try:
    assert run.is_absolute() and not run.is_symlink()
    run=run.resolve(strict=True)
    assert run.parent == root/'build/mg/sync-web-build'
    receipt=run/'result.json'
    assert not receipt.is_symlink()
    r=json.loads(receipt.read_text())
    assert r['root']==str(root) and r['job']=='sync-web-build' and r['run_id']==run.name
    assert r['args']==[] and r['dry_run'] is False
    assert r['status']=='pass' and r['exit_code']==0 and r['failures']==[]
    assert isinstance(r['started_at'],str) and isinstance(r['finished_at'],str)
    dist=run/'dist'
    assert not dist.is_symlink() and dist.resolve(strict=True).parent==run
    assert dist.is_dir() and (dist/'index.html').is_file()
    for child in dist.rglob('*'):
        assert not child.is_symlink() and (child.is_file() or child.is_dir())
    print(dist)
except (AssertionError, KeyError, ValueError, OSError):
    sys.exit('Expected a direct successful sync-web-build run with dist/ in this checkout')
PYWEB
)" || { mg_failure web-run 'Invalid sync-web-build run or dist/'; mg_status error; return; }
  fi
  [ "$#" -eq 0 ] || { mg_failure usage "Unexpected sync-cloudflare-$mode arguments"; mg_status error; return; }
  # Never let a custom run path turn a narrow output mount into a checkout/home mount.
  local run_path
  run_path="$(cd "$MG_RUN_DIR" && pwd -P)" || { mg_status error; return; }
  if [ "$run_path" != "$MG_ROOT/build/mg/$MG_JOB/$MG_RUN_ID" ]; then
    mg_failure output-path "Cloudflare output must be this MG job's canonical run directory"; mg_status error; return
  fi
  local image project network=none source_mode=ro rc=0
  image="$(docker image inspect --format '{{.Id}}' "$(mg_sync_cloudflare__tag)")" || {
    mg_failure image-missing "Run tools/mg sync-cloudflare-image first"; mg_status error; return;
  }
  [[ "$image" =~ ^sha256:[0-9a-f]{64}$ ]] || { mg_failure image-id "Cannot pin image identity"; mg_status error; return; }
  project="$(mg_compose_project)"
  case "$mode" in
    resolve) network=bridge; source_mode=rw ;;
    fetch) network=bridge ;;
    format) [ "$format_write" -eq 0 ] || source_mode=rw ;;
    check|build|rust-test|test)
      if [ ! -s "$MG_ROOT/server/cloudflare/Cargo.lock" ]; then
        mg_failure locks-missing "Run tools/mg sync-cloudflare-resolve, then review and adopt the Cargo lock"; mg_status error; return
      fi ;;
    *) mg_failure usage "Unknown Cloudflare mode"; mg_status error; return ;;
  esac
  if [ "$mode" = fetch ] && { [ ! -s "$MG_ROOT/server/cloudflare/Cargo.lock" ] || [ ! -s "$MG_ROOT/server/cloudflare/package-lock.json" ]; }; then
    mg_failure locks-missing "sync-cloudflare-resolve --locked requires reviewed Cargo and npm locks"; mg_status error; return
  fi
  if [ "$mode" = test ] && [ ! -s "$MG_ROOT/server/cloudflare/package-lock.json" ]; then
    mg_failure locks-missing "Run tools/mg sync-cloudflare-resolve and review the npm lock"; mg_status error; return
  fi
  local -a test_mounts=()
  if [ "$mode" = test ]; then
    test_mounts=(-v "$web_dist:/web-dist:ro" -v "$MG_ROOT/server/web/src/api.ts:/work/server/web/src/api.ts:ro")
  fi
  # Deliberately narrow mounts. No build/, private data, native runtime assets,
  # reference sources, host home, ports, devices or credentials reach workerd.
  # Root needs write access to host-owned output/source binds, then CHOWN
  # restores the invoking user's ownership. All other capabilities stay dropped.
  docker run --rm --init --network "$network" --cap-drop ALL --cap-add DAC_OVERRIDE --cap-add CHOWN --security-opt no-new-privileges \
    --read-only --memory 2g --cpus 2 --pids-limit 256 --tmpfs /tmp:exec,mode=1777,size=768m \
    --tmpfs /work/server/cloudflare:exec,mode=1777,size=128m \
    --label "meguri.mg.run-id=$MG_RUN_ID" \
    -e "MG_CLOUDFLARE_JOB=$mode" -e "MG_CLOUDFLARE_FORMAT_WRITE=$format_write" -e "MG_CLOUDFLARE_DIAGNOSE=$diagnose" \
    -e "MG_OUTPUT_UID=$(id -u)" -e "MG_OUTPUT_GID=$(id -g)" \
    -e CARGO_HOME=/cargo-home -e CARGO_TARGET_DIR=/cargo-target -e TMPDIR=/tmp \
    -e HOME=/tmp -e npm_config_cache=/tmp/npm-cache -e npm_config_update_notifier=false \
    -e npm_config_registry=https://registry.npmjs.org/ -e npm_config_fetch_retries=0 \
    -v "$project-cloudflare-cargo:/cargo-home" -v "$project-cloudflare-target:/cargo-target" \
    -v "$project-cloudflare-node:/work/server/cloudflare/node_modules" \
    -v "$MG_ROOT/server/cloudflare:/source:$source_mode" \
    -v "$MG_ROOT/server/src:/work/server/src:ro" \
    -v "$MG_ROOT/server/web/mcp/card-preview-v1.html:/work/server/web/mcp/card-preview-v1.html:ro" \
    -v "$MG_ROOT/server/web/card-frame.html:/work/server/web/card-frame.html:ro" \
    -v "$MG_ROOT/server/tests/support/attachment_formats.rs:/work/server/tests/support/attachment_formats.rs:ro" \
    ${test_mounts[0]+"${test_mounts[@]}"} \
    -v "$MG_ROOT/core/Cargo.toml:/work/core/Cargo.toml:ro" \
    -v "$MG_ROOT/core/crates/meguri-model:/work/core/crates/meguri-model:ro" \
    -v "$MG_RUN_DIR:/out" "$image" bash /source/scripts/job.sh "$mode" || rc=$?
  mg_artifact cloudflare-output "$MG_RUN_DIR" "Wasm, lock/dependency or synthetic workerd evidence"
  if [ "$mode" = test ] && [ -f "$MG_RUN_DIR/workerd.tap" ]; then
    local counts
    counts="$(python3 - "$MG_RUN_DIR/workerd.tap" <<'PY'
import re,sys
text=open(sys.argv[1],encoding='utf-8').read()
values={k:int(v) for k,v in re.findall(r'^# (tests|pass|fail|cancelled|skipped) (\d+)$',text,re.M)}
if not values.get('tests') or values.get('pass',0)+values.get('fail',0)+values.get('cancelled',0)+values.get('skipped',0)!=values['tests']: sys.exit(1)
print(values['tests'],values.get('pass',0),values.get('fail',0)+values.get('cancelled',0),values.get('skipped',0))
PY
)" || rc=1
    if [ -n "$counts" ]; then
      local total passed failed skipped
      read -r total passed failed skipped <<<"$counts"
      mg_count total "$total"; mg_count passed "$passed"; mg_count failed "$failed"; mg_count skipped "$skipped"
      [ "$failed" -eq 0 ] && [ "$skipped" -eq 0 ] && [ "$passed" -gt 0 ] || rc=1
    fi
  elif [ "$mode" = test ]; then rc=1; fi
  if [ "$rc" -eq 0 ]; then mg_status pass; else mg_failure "cloudflare-$mode" "Cloudflare $mode failed; inspect retained output (no retries)"; mg_status fail; fi
}
mg_sync_cloudflare_resolve() { mg_sync_cloudflare__run resolve "$@"; }
mg_sync_cloudflare_check() { mg_sync_cloudflare__run check "$@"; }
mg_sync_cloudflare_build() { mg_sync_cloudflare__run build "$@"; }
mg_sync_cloudflare_rust_test() { mg_sync_cloudflare__run rust-test "$@"; }
mg_sync_cloudflare_test() { mg_sync_cloudflare__run test "$@"; }
mg_sync_cloudflare_format() { mg_sync_cloudflare__run format "$@"; }
