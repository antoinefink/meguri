# SPDX-License-Identifier: MIT
mg_job cloudflare-provider host mg_cloudflare_provider \
  "Manual synthetic Cloudflare six-phase check; --selftest (admission), --proxy-selftest (isolated Docker TLS); tools/cloudflare-provider/verification.md"

mg_cloudflare_provider__container() {
  local name="$1" owner="$2" image="$3" network="$4"
  mg_meguri_provider__owned "$name" "$owner" "$image" running || return 1
  docker inspect "$name" | jq -e --arg network "$network" '
    length==1 and .[0].HostConfig.NetworkMode==$network and
    ((.[0].HostConfig.PortBindings // {}) | length)==0 and
    ((.[0].NetworkSettings.Ports // {}) | all(.[]; .==null)) and
    .[0].HostConfig.Privileged==false and .[0].HostConfig.ReadonlyRootfs==true' >/dev/null
}

mg_cloudflare_provider__directories() {
  local previous rc=0
  previous="$(umask)"; umask 077
  mkdir "$MG_RUN_DIR/private" "$MG_RUN_DIR/product" &&
    mkdir "$MG_RUN_DIR/private/fixture" "$MG_RUN_DIR/private/secrets" \
      "$MG_RUN_DIR/private/evidence" "$MG_RUN_DIR/private/A" \
      "$MG_RUN_DIR/private/B" "$MG_RUN_DIR/private/expected" || rc=1
  umask "$previous"
  return "$rc"
}

mg_cloudflare_provider__diagnostics() {
  # Publish only a closed vocabulary from private evidence, including on failure.
  # No target-controlled strings, headers, response bodies or exception messages.
  local path="$MG_RUN_DIR/private/evidence/proxy.json" diagnostic
  [ -f "$path" ] || return 0
  diagnostic="$(jq -ce '
    def stage: IN("request","connect","response-head","response-body","client-response",
      "request-deadline","handshake","handler","admission","dns","fixture","listen","run-deadline");
    def status: .==null or (type=="number" and floor==. and .>=100 and .<=599);
    select((.ready | type=="boolean") and (.failed | type=="boolean") and
      (.last_status | status) and
      (.last_error | .==null or (type=="object" and keys==["category","stage","status"] and
        (.category | IN("timeout","tls","network","request","response","redirect","upstream-status","startup")) and
        (.stage | stage) and (.status | status)))) |
    {ready,failed,last_status,last_error}
  ' "$path" 2>/dev/null)" || return 0
  mg_detail proxy "$diagnostic"
}

mg_cloudflare_provider__proxy_selftest() {
  local name="meguri-cloudflare-proxy-test-$MG_RUN_ID" owner image count
  cloudflare_phase=proxy-selftest
  mg_cloudflare_provider__directories || return 1
  mg_compose --progress plain build dev || return 1
  image="$(mg_sync_server__image dev)" || return 1
  [[ "$image" =~ ^sha256:[0-9a-f]{64}$ ]] || return 1
  owner="$(mg_meguri_provider__nonce)" || return 1
  mg_on_exit "$(printf '%q ' mg_meguri_provider__remove "$name" "$owner")"
  docker create --name "$name" --init --pull never --network none \
    --user "$(id -u):$(id -g)" --read-only --cap-drop ALL --security-opt no-new-privileges \
    --tmpfs /tmp:mode=1777,size=256m -e PYTHONDONTWRITEBYTECODE=1 \
    --label "meguri.mg.run-id=$MG_RUN_ID" --label "meguri.sync.owner=$owner" \
    --mount "type=bind,src=$MG_TOOLS/cloudflare-provider,dst=/runner,readonly" \
    --entrypoint python3 "$image" /runner/proxy_test.py \
    >"$MG_RUN_DIR/private/selftest-id" 2>"$MG_RUN_DIR/private/selftest-create.stderr" || return 1
  mg_meguri_provider__wait_client "$name" || return 1
  docker logs "$name" >"$MG_RUN_DIR/private/selftest.log" 2>&1 || return 1
  mg_meguri_provider__owned "$name" "$owner" "$image" exited || return 1
  count="$(cat "$MG_RUN_DIR/private/selftest.log")"
  [[ "$count" =~ ^[1-9][0-9]*$ ]] || return 1
  mg_meguri_provider__remove "$name" "$owner" || return 1
  mg_count total "$count"; mg_count passed "$count"; mg_count failed 0; mg_count skipped 0
  mg_detail scope '"isolated-docker-proxy-tls-only"'
}

mg_cloudflare_provider__run() {
  local credentials="$1" allowed="$2"
  # These dynamically scoped names are consumed by the existing unmodified
  # build/phase/assertion helpers. No packaged-server receipt is read.
  local provider_commit provider_dev_image provider_binary_sha provider_service
  local provider_review_round=1 provider_private="$MG_RUN_DIR/private"
  local script="$MG_TOOLS/cloudflare-provider"
  local proxy="meguri-cloudflare-proxy-$MG_RUN_ID" proxy_owner phase root
  cloudflare_phase=admission
  mg_cloudflare_provider__directories || return 1
  # Offline admission precedes any Docker/image/build work. Mount one snapshot,
  # never the machine-local credentials directory.
  python3 "$script/preflight.py" --root "$MG_ROOT" --credentials "$credentials" \
    --allow-origin "$allowed" --output "$provider_private/secrets/account.json" || return 1
  cloudflare_phase=build
  mg_sync_server__clean || return 1
  provider_commit="$(mg_meguri_provider__commit)" || return 1
  mg_meguri_provider__build || return 1
  cloudflare_phase=fixture
  proxy_owner="$(mg_meguri_provider__nonce)" || return 1
  mg_on_exit "$(printf '%q ' mg_meguri_provider__remove "$proxy" "$proxy_owner")"
  docker run -d --name "$proxy" --init --pull never --network bridge \
    --user "$(id -u):$(id -g)" --read-only --cap-drop ALL --security-opt no-new-privileges \
    --tmpfs /tmp:mode=1777,size=64m -e PYTHONDONTWRITEBYTECODE=1 \
    --label "meguri.mg.run-id=$MG_RUN_ID" --label "meguri.sync.owner=$proxy_owner" \
    --mount "type=bind,src=$script,dst=/runner,readonly" \
    --mount "type=bind,src=$provider_private/secrets/account.json,dst=/secrets/account.json,readonly" \
    --mount "type=bind,src=$provider_private/fixture,dst=/fixture" \
    --mount "type=bind,src=$provider_private/evidence,dst=/evidence" \
    --entrypoint python3 "$provider_dev_image" /runner/proxy.py "$allowed" \
    >"$provider_private/proxy-id" 2>"$provider_private/proxy-create.stderr" || return 1
  mg_meguri_provider__fixture_wait "$proxy" || return 1
  mg_cloudflare_provider__container "$proxy" "$proxy_owner" "$provider_dev_image" bridge || return 1
  provider_service="$(cat "$provider_private/proxy-id")"
  [[ "$provider_service" =~ ^[0-9a-f]{64}$ ]] || return 1
  for phase in upload download reopen review-send review-receive review-reopen; do
    cloudflare_phase="$phase"
    mg_detail phase "\"$phase\""
    case "$phase" in upload|review-send) root="$provider_private/A" ;; *) root="$provider_private/B" ;; esac
    if [ "$phase" = download ]; then [ -z "$(ls -A "$root")" ] || return 1; fi
    mg_meguri_provider__phase "$phase" "$root" || return 1
  done
  cloudflare_phase=evidence
  mg_cloudflare_provider__container "$proxy" "$proxy_owner" "$provider_dev_image" bridge || return 1
  jq -e '
    keys==["completed","failed","format","inflight","last_error","last_status","msync",
           "peer_certificate_sha256","ready","redirects","sync"] and
    .format==1 and .ready==true and .failed==false and .last_error==null and
    .redirects==0 and .inflight==0 and .last_status>=200 and .last_status<300 and
    ([.completed,.sync,.msync] | all(.[]; type=="number" and floor==. and .>0)) and
    .completed==(.sync+.msync) and
    (.peer_certificate_sha256 | type=="string" and test("^[0-9a-f]{64}$"))
  ' "$provider_private/evidence/proxy.json" >/dev/null || return 1
  cp "$provider_private/evidence/proxy.json" "$MG_RUN_DIR/target.json" || return 1
  mg_artifact target-traffic "$MG_RUN_DIR/target.json"
  cloudflare_phase=cleanup
  mg_meguri_provider__remove "$proxy" "$proxy_owner" || return 1
  mg_meguri_provider__source || return 1
  mg_detail identities "$(jq -nc --arg commit "$provider_commit" --arg dev "$provider_dev_image" \
    --arg binary "$provider_binary_sha" --arg origin "$allowed" \
    '{source_commit:$commit,dev_image_id:$dev,client_sha256:$binary,target_kind:"workers-dev",target_origin:$origin}')"
  mg_count total 6; mg_count passed 6; mg_count failed 0; mg_count skipped 0
}

mg_cloudflare_provider() {
  local credentials= allowed= remote=0 count bad=0 cloudflare_phase=arguments
  if [ "$#" = 1 ] && [ "$1" = --selftest ]; then
    if count="$(python3 "$MG_TOOLS/cloudflare-provider/preflight.py" --selftest "$MG_RUN_DIR")" &&
      [[ "$count" =~ ^[1-9][0-9]*$ ]]; then
      mg_count total "$count"; mg_count passed "$count"; mg_count failed 0; mg_count skipped 0
      mg_detail scope '"offline-negative-preflight-only"'; mg_status pass
    else
      mg_failure cloudflare-preflight-selftest "Offline admission self-test failed"; mg_status fail
    fi
    return
  fi
  if [ "$#" = 1 ] && [ "$1" = --proxy-selftest ]; then
    if mg_cloudflare_provider__proxy_selftest; then mg_status pass
    else mg_failure cloudflare-proxy-selftest "Isolated Docker TLS proxy test failed; private evidence retained"; mg_status fail; fi
    return
  fi
  while [ "$#" -gt 0 ]; do
    case "$1" in
      --credentials|--allow-origin)
        [ "$#" -ge 2 ] && [ -n "$2" ] && [[ "$2" != --* ]] || { bad=1; break; }
        case "$1" in
          --credentials) [ -z "$credentials" ] || { bad=1; break; }; credentials="$2" ;;
          --allow-origin) [ -z "$allowed" ] || { bad=1; break; }; allowed="$2" ;;
        esac
        shift 2 ;;
      --disposable-remote) [ "$remote" = 0 ] || { bad=1; break; }; remote=1; shift ;;
      *) bad=1; break ;;
    esac
  done
  [ -n "$credentials" ] && [ -n "$allowed" ] && [ "$remote" = 1 ] || bad=1
  if [ "$bad" = 1 ]; then
    mg_failure usage "cloudflare-provider --selftest | --proxy-selftest | --credentials <ignored-0600-file> --disposable-remote --allow-origin <generated-workers.dev-origin>"
    mg_status error; return
  fi
  if ! mg_cloudflare_provider__run "$credentials" "$allowed"; then
    mg_detail phase "\"$cloudflare_phase\""
    mg_cloudflare_provider__diagnostics
    mg_failure cloudflare-provider "Synthetic target verification failed; private evidence retained"
    mg_status fail; return
  fi
  mg_status pass
}
