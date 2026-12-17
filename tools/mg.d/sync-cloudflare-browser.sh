# SPDX-License-Identifier: MIT
# Manual, offline consumer of an explicit standalone distribution assembly.
mg_job sync-cloudflare-browser host mg_sync_cloudflare_browser \
  "Offline Docker Chromium flows against a standalone production Worker; --distribution-run <absolute assembly run>"

mg_sync_cloudflare_browser__failure() {
  mg_failure sync-cloudflare-browser "$1"
  mg_status fail
}

mg_sync_cloudflare_browser() {
  if [ "$#" -ne 2 ] || [ "$1" != --distribution-run ]; then
    mg_failure usage "Use sync-cloudflare-browser --distribution-run <absolute build/mg/cloudflare-distribution/assemble-run>; prepare sync-web-image, sync-web-deps --install and sync-web-browser-install first"
    mg_status error; return
  fi
  local distribution project image owner name cid container_user rc=0 key value
  # Never resolve latest, traverse links or inspect an arbitrary/private path.
  if ! distribution="$(python3 - "$MG_ROOT" "$2" <<'PY'
import json, os, pathlib, stat, sys
root, value = sys.argv[1:]
path = pathlib.Path(value)
base = pathlib.Path(root) / 'build/mg/cloudflare-distribution'
if not path.is_absolute() or os.path.normpath(value) != value or path.parent != base:
    raise SystemExit('Provide a normal absolute assembly run path, not latest or a package path')
try:
    for entry in [*reversed(path.parents), path, path / 'product', path / 'npm-deps']:
        if not stat.S_ISDIR(entry.lstat().st_mode):
            raise ValueError()
    for entry in [path / 'result.json', path / 'npm-deps/install.json']:
        mode = entry.lstat()
        if not stat.S_ISREG(mode.st_mode) or mode.st_nlink != 1:
            raise ValueError()
    receipt = json.loads((path / 'result.json').read_text())
    if not (receipt['root'] == root and receipt['job'] == 'cloudflare-distribution'
            and receipt['run_id'] == path.name and receipt['args'][0] == 'assemble'
            and receipt['status'] == 'pass' and receipt['exit_code'] == 0
            and receipt['dry_run'] is False and receipt['failures'] == []
            and receipt['finished_at']):
        raise ValueError()
except (OSError, ValueError, KeyError, IndexError, TypeError):
    raise SystemExit('Assembly must have a passing receipt, product/ and npm-deps/install.json, without linked inputs')
print(path)
PY
  )"; then
    mg_sync_cloudflare_browser__failure "Invalid explicit assembly input; use a passing cloudflare-distribution assemble run in this checkout"; return
  fi
  project="$(mg_compose_project)" || return
  image="$(docker image inspect --format '{{.Id}}' "$project-sync-web:local")" || {
    mg_sync_cloudflare_browser__failure "Run tools/mg sync-web-image before this offline job"; return;
  }
  if ! [[ "$image" =~ ^sha256:[0-9a-f]{64}$ ]] ||
      ! docker volume inspect "${project}_sync-web-deps" "${project}_sync-web-browsers" >/dev/null; then
    mg_sync_cloudflare_browser__failure "Prepare sync-web-deps --install and sync-web-browser-install in this checkout; this job never downloads dependencies"; return
  fi
  owner="$(python3 -c 'import secrets; print(secrets.token_hex(16))')" || return
  name="meguri-cloudflare-browser-$MG_RUN_ID-$owner"
  # Established ownership-checked cleanup also covers cancellation/partial start.
  mg_on_exit "$(printf '%q ' mg_sync_server__remove_container "$name" "$owner")"
  mkdir -m 700 "$MG_RUN_DIR/evidence" || return
  container_user="$(id -u):$(id -g)"
  mg_artifact child-receipt "$distribution/result.json" "Explicit standalone assembly input (reused, not a fresh child)"
  mg_artifact directory "$MG_RUN_DIR/evidence" "Secret-free flow results and dependency/asset identities"
  mg_detail image_id "$(jq -nc --arg image "$image" '$image')"
  if ! docker create --init --read-only --cap-drop ALL --security-opt no-new-privileges \
      --user "$container_user" \
      --name "$name" --label "meguri.mg.run-id=$MG_RUN_ID" --label "meguri.sync.owner=$owner" \
      --network none --tmpfs /tmp:exec,mode=1777,size=4g --shm-size 256m --memory 6g --pids-limit 512 \
      -e HOME=/tmp/home -e XDG_CONFIG_HOME=/tmp/home/config -e XDG_CACHE_HOME=/tmp/cache \
      -e WRANGLER_SEND_METRICS=false -e CI=true -e PLAYWRIGHT_BROWSERS_PATH=/browsers \
      -e npm_config_offline=true \
      --mount "type=bind,src=$distribution/product,dst=/bundle,readonly" \
      --mount "type=bind,src=$distribution/npm-deps,dst=/worker-deps,readonly" \
      --mount "type=volume,src=${project}_sync-web-deps,dst=/web-deps,readonly" \
      --mount "type=volume,src=${project}_sync-web-browsers,dst=/browsers,readonly" \
      --mount "type=bind,src=$MG_ROOT/server/web/package.json,dst=/frontend/package.json,readonly" \
      --mount "type=bind,src=$MG_ROOT/server/web/package-lock.json,dst=/frontend/package-lock.json,readonly" \
      --mount "type=bind,src=$MG_ROOT/server/cloudflare/distribution/npm-tools.mjs,dst=/distribution-tools/npm-tools.mjs,readonly" \
      --mount "type=bind,src=$MG_ROOT/tools/cloudflare-browser,dst=/tools,readonly" \
      --mount "type=bind,src=$MG_RUN_DIR/evidence,dst=/evidence" \
      --entrypoint node "$image" /tools/run.mjs >"$MG_RUN_DIR/container.id"; then
    mg_sync_cloudflare_browser__failure "Cannot create offline browser container"; return
  fi
  cid="$(cat "$MG_RUN_DIR/container.id")" || return
  if ! [[ "$cid" =~ ^[0-9a-f]{64}$ ]] || ! docker inspect "$cid" | jq -e \
      --arg image "$image" --arg owner "$owner" --arg run "$MG_RUN_ID" --arg user "$container_user" '
    length == 1 and (.[0] | .Image == $image and
      .Config.User == $user and
      .Config.Labels["meguri.sync.owner"] == $owner and .Config.Labels["meguri.mg.run-id"] == $run and
      .HostConfig.NetworkMode == "none" and (.HostConfig.PortBindings // {} | length) == 0 and
      .HostConfig.PublishAllPorts == false and .HostConfig.ReadonlyRootfs == true and
      .HostConfig.Privileged == false and .HostConfig.Init == true and
      .HostConfig.CapDrop == ["ALL"] and .HostConfig.SecurityOpt == ["no-new-privileges"] and
      all(.Mounts[]; .RW == false or .Destination == "/evidence" or
        (.Type == "tmpfs" and .Destination == "/tmp")))
    ' >/dev/null; then
    mg_sync_cloudflare_browser__failure "Container identity/isolation check failed"; return
  fi
  docker start -a "$cid" || rc=1
  # docker start -a need not propagate the container's exit code on every engine.
  docker inspect "$cid" | jq -e 'length == 1 and (.[0].State |
    .Status == "exited" and .ExitCode == 0 and .OOMKilled == false)' >/dev/null || rc=1
  mg_sync_server__remove_container "$name" "$owner" || rc=1
  if ! jq -e '.schema == 1 and .passed == true and .cleanup == true and
      .sqlite_databases > 0 and .counts.total == 8 and .counts.passed == .counts.total and
      .counts.completed == .counts.total and .counts.failed == 0' \
      "$MG_RUN_DIR/evidence/browser.json" >/dev/null; then rc=1; fi
  if [ "$rc" -ne 0 ]; then
    mg_sync_cloudflare_browser__failure "Worker/browser proof or cleanup failed; inspect evidence/browser.json for the failed phase and fixed API status diagnostics"; return
  fi
  while IFS=$'\t' read -r key value; do mg_count "$key" "$value"; done \
    < <(jq -r '.counts | to_entries[] | [.key,.value] | @tsv' "$MG_RUN_DIR/evidence/browser.json")
  mg_detail container_cleanup '{"absence_confirmed":true}'
  mg_status pass
}
