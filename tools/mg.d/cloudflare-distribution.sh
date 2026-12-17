# SPDX-License-Identifier: MIT
# Host orchestrates Docker; no compiler, npm, Worker or HTTP client runs here.
mg_job cloudflare-distribution host mg_cloudflare_distribution \
  "Docker-only standalone Worker distribution: resolve, rust-resolve, rust-fetch, selftest, assemble or check with explicit reviewed build inputs"

mg_cloudflare_distribution__failure() {
  mg_artifact directory "$MG_RUN_DIR" "Cloudflare distribution evidence (failed candidates are not releases)"
  mg_failure cloudflare-distribution "$1"
  mg_status fail
}
mg_cloudflare_distribution__usage() {
  mg_failure usage "cloudflare-distribution resolve|rust-resolve|rust-fetch|selftest; assemble|check --wasm <build/file> --web-run <build/run> --engine-notices <build/file> --engine-licenses <build/dir> [--module name.mjs] [check: --package <build/dir|deploy/cloudflare> --source-revision <assembly-commit>]"
  mg_status error
}

# Inspect only explicit checkout build artifacts (or the adopted package).
# Check lexical location before touching ancestors. Do not follow symlinks.
mg_cloudflare_distribution__input() {
  python3 - "$MG_ROOT" "$1" "$2" <<'PY'
import os, pathlib, stat, sys
root, kind, value = sys.argv[1:]
path = pathlib.Path(value)
base = pathlib.Path(root)
if not path.is_absolute() or os.path.normpath(value) != value:
    raise SystemExit('input must be a normal absolute path')
try:
    relative = path.relative_to(base).as_posix()
except ValueError:
    raise SystemExit('input must be inside this checkout')
allowed = relative.startswith('build/')
if kind == 'package': allowed = allowed or relative == 'deploy/cloudflare'
if kind == 'worker': allowed = relative == 'server/cloudflare/worker'
if not allowed:
    raise SystemExit('input is outside the permitted artifact scope')
for parent in [*reversed(path.parents), path]:
    if stat.S_ISLNK(parent.lstat().st_mode):
        raise SystemExit('symlink input refused')
mode = path.lstat().st_mode
if not (stat.S_ISREG(mode) if kind == 'file' else stat.S_ISDIR(mode)):
    raise SystemExit('input has the wrong type')
print(path)
PY
}

mg_cloudflare_distribution__node() {
  # Same official Node/npm base already pinned by docker/dev.Dockerfile.
  # No host environment, credentials, Docker socket or checkout mount.
  local network="$1"; shift
  docker run --rm --init --read-only --cap-drop ALL --security-opt no-new-privileges \
    --user "$(id -u):$(id -g)" \
    --label "meguri.mg.run-id=$MG_RUN_ID" --network "$network" \
    --tmpfs /tmp:exec,mode=1777,size=2g --memory 2g --pids-limit 256 \
    -e HOME=/tmp/home -e XDG_CONFIG_HOME=/tmp/home/config -e XDG_CACHE_HOME=/tmp/home/cache \
    -e npm_config_cache=/tmp/npm-cache \
    -e npm_config_registry=https://registry.npmjs.org/ -e npm_config_fetch_retries=0 \
    -e WRANGLER_SEND_METRICS=false -e CI=true \
    "$@"
}

mg_cloudflare_distribution() {
  local mode="${1:-}" source="$MG_ROOT/server/cloudflare/distribution"
  local node_image='node:26.13.1-bookworm-slim@sha256:5df79989ed685e09f0a98019db4cebfb22fb9df1a53c0161664a011f7ff6b0f1'
  [ "$#" -gt 0 ] || { mg_cloudflare_distribution__usage; return; }
  shift
  case "$mode" in
    resolve)
      [ "$#" -eq 0 ] || { mg_cloudflare_distribution__usage; return; }
      # Explicit resolution is the only mode that may change the npm lock.
      if ! mg_cloudflare_distribution__node bridge \
          -v "$source/npm-tools.mjs:/tools/npm-tools.mjs:ro" \
          -v "$source/template:/template:ro" -v "$MG_RUN_DIR:/out" \
          "$node_image" node /tools/npm-tools.mjs resolve /template /out/resolved; then
        mg_cloudflare_distribution__failure "Pinned npm resolution/official-registry verification or tooling notice collection failed"; return
      fi
      mg_artifact directory "$MG_RUN_DIR/resolved" "Review lock, registry identities and notices before template adoption"
      mg_status pass; return
      ;;
    rust-resolve|rust-fetch|selftest) [ "$#" -eq 0 ] || { mg_cloudflare_distribution__usage; return; } ;;
    assemble|check) ;;
    *) mg_cloudflare_distribution__usage; return ;;
  esac

  local wasm='' web='' engine_notices='' engine_licenses='' package='' worker='' revision='' source_revision=''
  local modules=() mounts=() args=()
  while [ "$#" -gt 0 ]; do
    [ "$#" -ge 2 ] || { mg_cloudflare_distribution__usage; return; }
    case "$1" in
      --wasm) [ -z "$wasm" ] || { mg_cloudflare_distribution__usage; return; }; wasm="$2" ;;
      --web-run) [ -z "$web" ] || { mg_cloudflare_distribution__usage; return; }; web="$2" ;;
      --engine-notices) [ -z "$engine_notices" ] || { mg_cloudflare_distribution__usage; return; }; engine_notices="$2" ;;
      --engine-licenses) [ -z "$engine_licenses" ] || { mg_cloudflare_distribution__usage; return; }; engine_licenses="$2" ;;
      --package) [ "$mode" = check ] && [ -z "$package" ] || { mg_cloudflare_distribution__usage; return; }; package="$2" ;;
      --source-revision)
        if [ "$mode" != check ] || [ -n "$source_revision" ] || ! [[ "$2" =~ ^[0-9a-f]{40}$ ]]; then mg_cloudflare_distribution__usage; return; fi
        source_revision="$2"
        ;;
      --module)
        if ! [[ "$2" =~ ^[A-Za-z0-9_][A-Za-z0-9_.-]*\.mjs$ ]]; then mg_cloudflare_distribution__usage; return; fi
        modules+=(--module "$2")
        ;;
      *) mg_cloudflare_distribution__usage; return ;;
    esac
    shift 2
  done
  if [ "$mode" != selftest ] && [ "$mode" != rust-resolve ] && [ "$mode" != rust-fetch ]; then
    if [ -z "$wasm" ] || [ -z "$web" ] || [ -z "$engine_notices" ] || [ -z "$engine_licenses" ] || \
        { [ "$mode" = check ] && [ -z "$package" ]; }; then
      mg_cloudflare_distribution__usage; return
    fi
    if ! wasm="$(mg_cloudflare_distribution__input file "$wasm")" || \
        ! web="$(mg_cloudflare_distribution__input directory "$web")" || \
        ! engine_notices="$(mg_cloudflare_distribution__input file "$engine_notices")" || \
        ! engine_licenses="$(mg_cloudflare_distribution__input directory "$engine_licenses")" || \
        ! worker="$(mg_cloudflare_distribution__input worker "$MG_ROOT/server/cloudflare/worker")"; then
      mg_cloudflare_distribution__failure "Explicit artifact inputs are missing, linked or outside the checkout build scope"; return
    fi
    if [ "$mode" = check ]; then
      if ! package="$(mg_cloudflare_distribution__input package "$package")"; then
        mg_cloudflare_distribution__failure "Standalone package is unavailable or outside the permitted scope"; return
      fi
      mounts+=(-v "$package:/inputs/package:ro")
    fi
    revision="$(git -C "$MG_ROOT" rev-parse HEAD)" || { mg_cloudflare_distribution__failure "Cannot identify source revision"; return; }
    if [ -n "$source_revision" ]; then
      if ! git -C "$MG_ROOT" merge-base --is-ancestor "$source_revision" HEAD; then
        mg_cloudflare_distribution__failure "The explicit assembly revision must be an ancestor of this checkout"; return
      fi
      revision="$source_revision"
    fi
    mounts+=(-v "$wasm:/inputs/engine.wasm:ro" -v "$web:/inputs/web:ro" \
      -v "$worker:/inputs/worker:ro" -v "$engine_notices:/inputs/engine-notices.txt:ro" \
      -v "$engine_licenses:/inputs/licenses:ro" \
      -v "$MG_ROOT/server/web/THIRD_PARTY_NOTICES.txt:/inputs/web-third-party.txt:ro")
    args=(--template /distribution/template --worker /inputs/worker --wasm /inputs/engine.wasm \
      --web-run /inputs/web --web-third-party /inputs/web-third-party.txt \
      --engine-notices /inputs/engine-notices.txt --engine-licenses /inputs/licenses --revision "$revision")
    args+=(${modules[0]+"${modules[@]}"})
  fi
  if [ -n "${MEGURI_CI_DEV_IMAGE:-}" ]; then
    mg_ci_dev_image || { mg_cloudflare_distribution__failure "Pinned CI dev image unavailable"; return; }
  elif ! mg_compose --progress plain build dev; then
    mg_cloudflare_distribution__failure "Pinned Docker dev image build failed"; return
  fi
  # Only explicit Rust resolution/fetch may access the registry and warm the normal
  # Cargo cache. Build/test stays locked, offline and read-only at the source.
  # Compose run has no network override flag. Merge its service configuration;
  # also make the inherited checkout mount read-only explicitly.
  local rust_network=none
  case "$mode" in rust-resolve|rust-fetch) rust_network=bridge ;; esac
  if ! jq -n --arg source "$MG_ROOT" --arg network "$rust_network" \
      '{services:{dev:{network_mode:$network,volumes:[{type:"bind",source:$source,target:"/work",read_only:true}]}}}' \
      > "$MG_RUN_DIR/docker-network.json"; then
    mg_cloudflare_distribution__failure "Cannot prepare isolated Docker configuration"; return
  fi
  if ! mg_compose -f "$MG_RUN_DIR/docker-network.json" run --rm -T --no-deps --label "meguri.mg.run-id=$MG_RUN_ID" \
      -e "MG_OUTPUT_UID=$(id -u)" -e "MG_OUTPUT_GID=$(id -g)" \
      -v "$source:/distribution:ro" -v "$MG_RUN_DIR:/out" \
      ${mounts[0]+"${mounts[@]}"} dev bash -euo pipefail -c '
        mode="$1"; shift
        [[ ${MG_OUTPUT_UID:?} =~ ^[0-9]+$ && ${MG_OUTPUT_GID:?} =~ ^[0-9]+$ ]]
        finish() {
          local rc=$? output
          trap - EXIT
          for output in /out/product /out/tls /out/rust-resolved; do
            [ ! -e "$output" ] || chown -R "$MG_OUTPUT_UID:$MG_OUTPUT_GID" "$output" || rc=1
          done
          exit "$rc"
        }
        trap finish EXIT
        if [ "$mode" = rust-fetch ]; then
          export CARGO_NET_OFFLINE=false
          cargo fetch --locked --manifest-path /distribution/Cargo.toml
          exit
        fi
        if [ "$mode" = rust-resolve ]; then
          export CARGO_NET_OFFLINE=false
          cp -R /distribution /tmp/distribution
          cd /tmp/distribution
          rm -f Cargo.lock
          cargo generate-lockfile --manifest-path /tmp/distribution/Cargo.toml
          cargo fetch --locked --manifest-path /tmp/distribution/Cargo.toml
          mkdir /out/rust-resolved
          cp Cargo.lock /out/rust-resolved/Cargo.lock
          exit
        fi
        export CARGO_NET_OFFLINE=true
        cd /distribution
        if [ "$mode" = selftest ]; then
          cargo test --locked --offline --manifest-path /distribution/Cargo.toml
          node --test /distribution/tests/npm-tools.test.mjs
          exit
        fi
        cargo build --locked --offline --release --manifest-path /distribution/Cargo.toml
        tool="$CARGO_TARGET_DIR/release/meguri-cloudflare-distribution"
        if [ "$mode" = assemble ]; then
          "$tool" assemble "$@" --out /out/product
        else
          "$tool" check "$@" --package /inputs/package
          cp -R /inputs/package /out/product
          "$tool" check "$@" --package /out/product
        fi
        # The pinned MG dev image supplies openssl and the Debian CA bundle
        # needed by the Node slim verifier alongside ephemeral local TLS files.
        mkdir -m 700 /out/tls
        cp /etc/ssl/certs/ca-certificates.crt /out/tls/ca-certificates.crt
        openssl req -x509 -newkey rsa:2048 -nodes -days 1 -subj /CN=localhost \
          -addext subjectAltName=DNS:localhost,IP:127.0.0.1 \
          -keyout /out/tls/key.pem -out /out/tls/cert.pem
      ' cloudflare-distribution "$mode" ${args[0]+"${args[@]}"}; then
    mg_cloudflare_distribution__failure "Rust resolution, unit checks, deterministic assembly or source-bound package check failed"; return
  fi
  if [ "$mode" = rust-fetch ]; then
    mg_status pass; return
  fi
  if [ "$mode" = rust-resolve ]; then
    mg_artifact file "$MG_RUN_DIR/rust-resolved/Cargo.lock" "Review and adopt the generated Cargo.lock; dependencies fetched into the normal MG Cargo cache"
    mg_status pass; return
  fi
  if [ "$mode" = selftest ]; then
    mg_artifact directory "$MG_RUN_DIR" "Rust and Node distribution unit evidence"
    mg_status pass; return
  fi

  mkdir -p "$MG_RUN_DIR/npm-deps" "$MG_RUN_DIR/verification" || { mg_cloudflare_distribution__failure "Cannot create verification scratch"; return; }
  # Only this exact package's locked npm ci can fetch archives. Never mounts
  # the checkout, home, cloud config or credentials. All install scripts disabled.
  if ! mg_cloudflare_distribution__node bridge \
      -v "$source/npm-tools.mjs:/tools/npm-tools.mjs:ro" -v "$MG_RUN_DIR/product:/bundle:ro" \
      -v "$MG_RUN_DIR/npm-deps:/deps" "$node_image" node /tools/npm-tools.mjs install /bundle /deps; then
    mg_cloudflare_distribution__failure "Standalone package locked npm ci failed"; return
  fi
  # Source-free copied bundle. No auth, host ports or network. Wrangler cannot
  # resolve imports/config from any parent checkout or contact a remote service.
  if ! mg_cloudflare_distribution__node none \
      -v "$source/npm-tools.mjs:/tools/npm-tools.mjs:ro" -v "$source/verify.mjs:/tools/verify.mjs:ro" \
      -v "$MG_RUN_DIR/product:/bundle:ro" -v "$MG_RUN_DIR/npm-deps:/deps:ro" \
      -v "$MG_RUN_DIR/tls:/tls:ro" \
      -v "$MG_RUN_DIR/tls/ca-certificates.crt:/etc/ssl/certs/ca-certificates.crt:ro" \
      -e SSL_CERT_FILE=/etc/ssl/certs/ca-certificates.crt \
      -v "$MG_RUN_DIR/verification:/evidence" "$node_image" node /tools/verify.mjs /bundle /deps /evidence; then
    mg_cloudflare_distribution__failure "Isolated no-auth dry-run or actual HTTPS Worker smoke failed; inspect verification/"; return
  fi
  if ! jq -e '.passed == true and .dry_run == true and .https == true and .health == true and .setup == true and .assets > 0 and .missing == true' \
      "$MG_RUN_DIR/verification/smoke.json" >/dev/null; then
    mg_cloudflare_distribution__failure "Standalone smoke report is missing or incomplete"; return
  fi
  mg_artifact directory "$MG_RUN_DIR/product" "Standalone distribution candidate (independent review/adoption required)"
  mg_artifact directory "$MG_RUN_DIR/verification" "No-auth Wrangler dry-run and actual HTTPS Worker smoke"
  mg_status pass
}
