# Private operator recovery

Exclusive Durable Object initialization and serialized publication protect
recovery for this optional Workers Free deployment. Only the provider can
install the temporary Wrangler secret
`MEGURI_MAINTENANCE`. The constructor reads its private environment before
admitting requests. There is no operator URL, remote RPC, admin bearer bypass,
setup reopening, username lookup or arbitrary file interface. The Worker makes
no outbound network request for this flow.

**Before lockout, save the administrator's opaque account ID** from the normal
authenticated account view (`GET /api/me` or the admin account list) in the
operator's protected recovery record. Keep the provider access/recovery record
outside transferable collections. A username cannot select recovery. This flow
cannot create an administrator or discover a lost ID through an anonymous route.

## Before recovery

Use the prepared standalone deployment directory and its pinned Wrangler.
Keep the Cloudflare account, Worker name, binding, Durable Object namespace and
object identity, existing setup secret and claimed HTTPS origin. Recovery
requires no paid service or billing changes. Do not delete storage or reopen
setup to work around lockout.

For ordinary quota failures, stop repeated requests, retain local exports and
check Cloudflare usage and errors first. Daily allowances reset at midnight UTC.
Storage pressure, CPU and memory failures need separate investigation. See
[deployment limits](distribution/template/DEPLOY.md#limits-and-first-recovery-steps).
Same-object recovery points are not independent disaster recovery.

## Procedure

1. Retain independent collection/media exports and a per-client recovery checklist.
   A full-service restore additionally requires a verified consistent service
   backup and a rehearsed provider restore procedure. Close admission durably
   before any restored account can
   be exposed. Do not copy a live SQLite file, reset data or assume a collection
   is disposable because it has no cards. Provider backup/restore orchestration
   must preserve the closure in the restored metadata. Recovery commands do not
   perform backups or substitute for consistent provider ownership of the object.
2. Install a fresh `close` envelope through protected Wrangler stdin using the
   example below, targeting the reviewed deployment. Secret changes/deployment
   updates restart initialization. An ordinary `GET /health` may wake the object.
   Its path, headers and body cannot select or supply any operation.
3. Match the `meguri_operator` event's digest to the locally printed command ID.
   Require `command=close`, `outcome=success`, `reason=completed` and
   `replayed=false`. Closure requires consumed bootstrap and a ready existing
   administrator (a disabled administrator can be explicitly reenabled during
   recovery). In the same transaction, close globally deletes browser sessions,
   hostkeys, app sign-in codes, open passkey ceremonies and OAuth
   sessions/pending requests/codes/tokens, revokes all grants
   and invite/reset capabilities, clears the setup digest and retires transfers.
   No other restored account's pre-backup authority can survive reopen.
   Save that digest as the closure ID. Remove the temporary
   secret after observing the result. Run `./node_modules/.bin/wrangler secret delete MEGURI_MAINTENANCE`.
   Deletion/restart preserves the closure. Health alone is never success evidence.
4. Install a separately generated `recover` envelope naming that closure and the
   saved administrator ID. Enter a new password through the hidden local prompt.
   `reenable=true` explicitly enables that existing administrator. False preserves
   its enabled state. Only a ready existing administrator is eligible. Require
   its matching success event and save its digest as the recovery ID. Delete the
   temporary secret again. Admission stays closed on both success and failure.
   Password recovery increments generation and revokes browser sessions, native
   hostkeys, issued/targeted invitation/reset capabilities and OAuth grants,
   pending authorizations, codes, sessions and transfers in one transaction.
   It also removes all of that account's passkeys and any app sign-in code.
   Other accounts keep their passkeys, so review those accounts too.
   Collection/media files, pointers, revision, data epoch and cursors are not
   rewritten. Recovery issues no session, token or setup capability.
5. Separately review restored identities, administrator roles, enabled states and
   password state against the protected restore inventory. This is a provider
   review while closed, not a new HTTP inspection API. If the inventory cannot
   establish these facts, keep admission closed. Decide the authoritative copy
   and retain each client's full-transfer/media-reset checklist for recovery.
6. Only after that review, install a fresh `reopen` envelope with the current
   closure ID, the successful recovery ID and `reviewed=true`. Require its own
   matching success event, then delete the temporary secret. Opening needs a
   ready enabled administrator and never happens as part of password repair.
   Verify renewed authentication, rejection of old credentials and preserved
   content through normal authenticated interfaces. Service admission and each
   client's verified recovery are separate outcomes. Reconnect through Meguri's
   Account & Sync settings and follow its explicit collection-choice workflow.

Every command needs a new cryptographically random 32-byte nonce. A canonical
unpadded base64url nonce has 43 characters. The command ID is unpadded base64url
SHA-256 of the nonce's **encoded UTF-8 string**, matching `credential::bearer`.
Retain this digest as the receipt identifier. Never share the envelope or put
it in logs.
Times are integer Unix milliseconds, with `issued_at <= now < expires_at` and
`0 < expires_at - issued_at <= 300000`. No future-issued command is accepted.
The entire UTF-8 JSON envelope is at most 4096 bytes. Unknown/duplicate fields,
unknown commands, noncanonical nonces and invalid passwords are refused.

The envelopes have the following shapes.

```text
{version:1, nonce:"<32 random bytes, base64url>", issued_at:<ms>, expires_at:<ms>,
 command:{op:"close"}}
{version:1, nonce:"...", issued_at:<ms>, expires_at:<ms>,
 command:{op:"recover", closure:"<close digest>", account_id:"<saved opaque ID>",
          password:"<new password>", reenable:<boolean>}}
{version:1, nonce:"...", issued_at:<ms>, expires_at:<ms>,
 command:{op:"reopen", closure:"<close digest>", recovery:"<recovery digest>",
          reviewed:true}}
```

Use the reviewed, pinned Wrangler installation in the correct deployment's
directory. This local example uses a protected pipe, not argv, environment vars,
shell history or a plaintext file for the envelope/password. Disable shell
tracing/debug logging and run on the operator's trusted terminal. Wrangler's
provider credentials remain in its usual protected login/secret-manager path.
Do not pass them as command arguments. Run this once per separately reviewed
command. The example does not call public service routes or automatically reopen admission.

```sh
python3 - <<'PY'
import base64, getpass, hashlib, json, secrets, subprocess, time, warnings

# Refuse getpass's echoing fallback if a hidden terminal read is unavailable.
warnings.simplefilter('error', getpass.GetPassWarning)

def b64(value):
    return base64.urlsafe_b64encode(value).decode().rstrip('=')

with open('/dev/tty', 'r+') as tty:
    def ask(label):
        tty.write(label + ': ')
        tty.flush()
        return tty.readline().strip()

    op = ask('Command (close/recover/reopen)')
    command = {'op': op}
    if op == 'recover':
        command['closure'] = ask('Confirmed close event digest')
        command['account_id'] = ask('Previously saved administrator ID')
        password = getpass.getpass('New password: ', stream=tty)
        if password != getpass.getpass('Confirm new password: ', stream=tty):
            raise SystemExit('Password confirmation differs')
        command['password'] = password
        enabled = ask('Enable this existing administrator (yes/no)')
        if enabled not in ('yes', 'no'):
            raise SystemExit('Explicit enabled-state decision required')
        command['reenable'] = enabled == 'yes'
    elif op == 'reopen':
        command['closure'] = ask('Confirmed close event digest')
        command['recovery'] = ask('Confirmed recovery event digest')
        if ask('Separately reviewed identities, enabled states and password state (yes/no)') != 'yes':
            raise SystemExit('Review required; admission remains closed')
        command['reviewed'] = True
    elif op != 'close':
        raise SystemExit('Unknown command')
    nonce = b64(secrets.token_bytes(32))
    now = time.time_ns() // 1_000_000
    envelope = json.dumps(dict(version=1, nonce=nonce, issued_at=now,
        expires_at=now + 180_000, command=command), separators=(',', ':')).encode()
    if len(envelope) > 4096:
        raise SystemExit('Envelope exceeds byte limit')
    print('Command digest:', b64(hashlib.sha256(nonce.encode()).digest()), flush=True)
    subprocess.run(['./node_modules/.bin/wrangler', 'secret', 'put', 'MEGURI_MAINTENANCE'],
        input=envelope, check=True)
PY
```

## Outcomes and replay

The durable metadata journal stores only digest, command, outcome, fixed reason
and timestamp. The public-safe event additionally includes `replayed` and fixed
review instructions. It contains no password/hash, username, account ID, nonce,
bearer token, cookie, setup/authentication state or file identifier. Events are
provider logs, never HTTP response/health fields. Protect and retain those logs
and match digests rather than treating an ordinary health result as a receipt.

Accepted nonce digests are retained without expiry/pruning. Repeated commands
return the recorded outcome with `replayed=true`, even if their fields changed.
An old successful reopen secret therefore cannot undo a later close on restart
or code rollback. A replayed success describes an earlier operation, not current
admission. A new close replaces the closure ID and invalidates prior recovery
authority for reopening. No command silently retries a failure.

Recovery first persists a `pending` journal entry and keeps only an opaque proof
in the existing Rust session. After actual host storage I/O and a fresh clock,
finish revalidates the account snapshot, closure, command expiry and proof lease
before committing credentials and success together. A lost session marks that
entry `failure/interrupted` at the next initialization. It never rehashes/replays
it. Check the event, remove the old secret, investigate, and use a new nonce for
an explicitly chosen retry. A failed operation rolls back account/admission
changes and persists a failure event. Malformed outer envelopes/nonces cannot
receive a reliable journal ID. They produce only a generic nonsecret failure.
Storage/publication errors fail initialization with a generic nonsecret event.
The outcome may be uncertain. Reconcile the durable outcome before retrying
or reopening admission. Do not claim success from health alone. Never bypass these failures by enabling a public repair route.

Remove temporary secrets after each outcome. Before restoring older durable
storage or rolling code back, remove them first. Code rollback must preserve the
journal and support this schema and durable admission closure. Deployment of a
version that ignores durable closure is not a supported rollback. A
storage rollback can also roll back its journal, so remove outstanding secrets,
establish a fresh closure and perform the full identity review and recovery
procedure before opening. Expiry is an additional bound, not a substitute for that step.
