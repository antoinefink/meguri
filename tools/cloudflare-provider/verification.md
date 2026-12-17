# Cloudflare provider verification

`tools/mg cloudflare-provider` independently builds the existing
`real_server_provider` example in Docker and uses the unmodified build, phase,
180-second deadlines and exact assertions in `tools/mg.d/meguri-provider-test.sh`.
It runs upload, fresh download, reopen, review-send, review-receive and
review-reopen, each with `--review-round`. This covers Good review submission,
FSRS, exact collection/history/media equality and cold receiver retention.
It reads neither a packaged-server acceptance receipt nor deployment sources.

## Disposable remote target

Use a clean committed checkout, host Python 3, jq and Docker through MG.
An authorized provisioner must create a fresh dedicated Worker and storage
with one preclaimed synthetic user implementing `/sync/*` and `/msync/*`.
Provisioning and Cloudflare credentials remain outside this job. The account
and storage must not be shared, contain real data or be reused across runs.

Generate the admission file, then provision that exact Worker and user through
the trusted provisioning workflow. Replace the subdomain before generation:

```sh
umask 077
mkdir -p .local/cloudflare-provider
python3 - <<'PY'
import json, os, secrets, time
subdomain = "replace-with-test-account-subdomain"
test_id = secrets.token_hex(16)
origin = f"https://meguri-u1-{test_id}.{subdomain}.workers.dev"
value = dict(format=1, scope="disposable-synthetic-only", test_id=test_id,
             target_origin=origin, username="u1-" + test_id,
             password=secrets.token_urlsafe(32), expires_at=int(time.time()) + 21600,
             fresh_account=True, isolated_site=True)
fd = os.open(".local/cloudflare-provider/account.json", os.O_WRONLY | os.O_CREAT | os.O_EXCL, 0o600)
with os.fdopen(fd, "w") as stream:
    json.dump(value, stream)
print(origin)  # Public origin only.
PY
```

The 32 lowercase hex digits must match in the hostname, `test_id` and username.
`fresh_account` and `isolated_site` are provisioner attestations; sync cannot
prove exclusivity or the absence of real data. Expiry must be within 24 hours.
The admission file must be an owned mode-0600 single-link regular JSON file
directly inside the ignored `.local/cloudflare-provider/` directory. Symlinks,
tracked files and group/world-writable parents are refused. Admission happens
before Docker work; startup revalidates the private snapshot after the build.

```sh
tools/mg cloudflare-provider --selftest
tools/mg cloudflare-provider --proxy-selftest
tools/mg cloudflare-provider \
  --credentials "$PWD/.local/cloudflare-provider/account.json" \
  --disposable-remote \
  --allow-origin 'https://meguri-u1-<32-lowercase-hex>.<test-account>.workers.dev'
```

Only that exact HTTPS origin is admitted. No custom domain, explicit port,
path, userinfo, query or fragment is allowed. Docker resolves DNS once, refuses
non-global answers and pins one address. Upstream TLS verifies the normal trust
chain and hostname/SNI; proxy environment variables are ignored. Redirects fail
without following or forwarding their Location or body. There is no local
workerd mode.

## Proxy and self-tests

The proxy binds `127.0.0.1:18443` inside Docker. Phase clients join its network
namespace at the example's fixed `https://localhost:18443`. Nothing publishes a
host port or installs host trust. A per-run CA/localhost leaf supplies the
existing fixture's CA DER and input JSON before the readiness marker. TLS keys
stay in tmpfs. The dev image explicitly provides Python and OpenSSL. Bind
mounts and mode-0600 files use the invoking UID/GID, shared by proxy and clients;
private directories are mode 0700. Runtime containers do not mount the checkout.

Only documented POST sync routes are forwarded. The proxy decodes HTTP chunked
request framing, bounds each body to 64 MiB and forwards opaque bytes without
compression changes. Requests carry only Host, `anki-sync`, Content-Type and
new HTTP framing. Responses retain status, bytes and individual Content-Type,
Content-Encoding, `anki-original-size` and `meguri-media-download-concurrency`
headers, including duplicates for the client's protocol checks. Cookies,
authorization, forwarding, redirect and other target headers are excluded.
Ambiguous framing and hop-by-hop nomination of protocol headers fail. Bounded
4xx/5xx responses reach the client unchanged and also mark verification failed.

Readiness has one 30-second wait. Each request has a 90-second absolute bound,
30-second socket timeouts and a 10-second inbound TLS handshake limit. The proxy
exits after 20 minutes or account expiry, whichever comes first. The existing
client helper enforces 180 seconds per phase. Timeout is failure; ownership
checks remove only this run's containers on completion or cancellation.

`--selftest` exercises offline admission negatives without Docker or real
credentials. `--proxy-selftest` builds only the dev image and runs actual TLS
proxy exchanges with a synthetic local TLS mock in one `--network none`
container, with no credential or collection mounts. It checks request/response
bytes and headers, both HTTP body framings, duplicate protocol headers, dangerous
header filtering, error statuses, redirects, framing/truncation, route rejection
and the absolute request deadline. Both are opt-in checks; neither proves a
remote deployment. No test automatically reruns or changes targets.

## Evidence

A remote pass requires all six exact phase artifacts, successful collection and
media traffic, zero redirects/failures/inflight requests, and a verified upstream
certificate digest. `target.json` contains counts, readiness, numeric status and
certificate SHA-256. MG identities record source commit, dev image ID, example
binary SHA-256 and public target origin. These prove observed behavior through
that origin; the provisioner must separately record deployment identity and
remove its Worker/storage afterward.

Failures retain the current MG phase and, when available, a sanitized proxy
error with a closed category/stage and numeric upstream status. Admission
reports a closed stage. No exception text, credential, request/response body,
header or target reason is published. Raw build/client diagnostics, synthetic
secrets and client state remain in ignored mode-0700 `private/`; never publish
that directory. This manual utility grants no app, device, deployment or full
gate acceptance. Independent review, privacy, provenance and similarity checks
remain the integrator's responsibility.
