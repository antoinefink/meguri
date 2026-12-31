# Meguri Sync, local Docker workflow

Run these commands from a clean, committed checkout. Docker/Compose and the
existing MG development/browser images and locked dependency preparation must
already be available. Build and verification run through MG; no host Rust, Node
or Python server is needed. Images remain local.

An external HTTPS proxy or tunnel is an operator prerequisite. Choose one exact
public HTTPS origin, without a trailing slash or explicit default port. Route
that origin to the loopback backend, preserve the browser's Origin, replace
forwarded headers with authoritative values, and send `X-Forwarded-Proto: https`
and one `X-Forwarded-For` client IP. Configure the exact IP from which the backend
sees the proxy connection; Docker may translate a host proxy's peer address.
Do not trust a subnet or user-supplied forwarded headers. Keep backend port 8080
private. TLS/proxy installation is outside this workflow. Secure cookies and
exact origin/peer checks remain enabled.
A proxy that buffers request bodies is optional (for nginx,
`proxy_request_buffering on`). It keeps slow uploads from holding the server's
limited request slots. Without one, the server's own limits apply: 10 seconds in
total for small requests and MCP media uploads, and 60 seconds without progress
for native transfers.

Behind a Cloudflare tunnel, no extra proxy is needed:

- Route the exact public hostname, not a wildcard, to the loopback port. Have
  Cloudflare redirect HTTP to HTTPS. The server does not check the Host header
  or redirect.
- Trust the exact address the backend sees. For a tunnel on the Docker host, this
  is usually the bridge gateway. Every process on that host that can reach the
  port then counts as trusted and can choose the client address.
- Add `--client-ip-header cf-connecting-ip` to the `serve` command. The default is
  `x-forwarded-for`. Never select this header when the trusted peer is not
  Cloudflare's connector: other proxies pass on a `CF-Connecting-IP` that the
  client supplied. `tools/mg sync-server-local` does not set this option.
- While the server restarts, clients get Cloudflare's own error page.

```sh
# Build the pinned server/Dockerfile from an MG-generated narrow context.
tools/mg sync-server-package

# Use your own HTTPS origin and the proxy's actual backend peer IP.
export MEGURI_SYNC_ORIGIN=https://sync.example.test
export MEGURI_SYNC_TRUSTED_PEER=192.0.2.10
# Optional: MEGURI_SYNC_PORT selects the loopback backend port (default 8080).
tools/mg sync-server-local init
tools/mg sync-server-local start

# Isolated rendered browser setup/login/account, native content/media, restart proof.
tools/mg sync-server-package-test

tools/mg sync-server-local stop
# Resume the same image and persistent volume:
tools/mg sync-server-local start
```

`init` records the immutable image ID and a new named volume in
`build/sync-server-local/instance.json`. Docker copies the image-owned private
`/data/owner` layout into the fresh volume. The service runs as UID/GID 10001,
with a read-only root filesystem and no capabilities. No root initialization or
permission repair runs. Use this named volume rather than an arbitrary bind
mount; do not change its owner or modes. `server/compose.yaml` supplies the same
service configuration to every MG local start. Stop retains the volume. Keep
the instance directory: it identifies the image, volume and lifecycle owner.
Do not run overlapping operator commands or remove the volume to resolve errors.
If volume creation fails and Docker proves the candidate absent, `init` discards
its candidate record and can be run again. An uncertain Docker observation keeps
the record; restore Docker access and inspect the recorded volume and owner label
before taking further action. Never delete a volume or record on uncertainty.
If service initialization fails after creating the owned volume, keep the record
and `setup.txt` private. Use the existing `rotate-setup` command below to complete
an interrupted initialization, then start. If rotation refuses the stored state,
retain the failed receipt, instance directory and volume for investigation; do
not reinitialize or replace data. A failure only removing the init container may
leave an initialized service: resolve that recorded cleanup before recovery.

Read the mode-0600 `build/sync-server-local/setup.txt` locally, open
`<public-origin>/setup`, and use the one-time code to create the administrator.
Keep that file private and delete it after successful setup. Later visits use
Login. Administrators create invitations; members choose their credentials and
find their server URL on Connection. Enter that URL and the account credentials
in a supported client's custom sync-server settings, including its media sync
setting where separate. Follow the client's explicit initial upload/download
choice; use synthetic data for local testing. This packaging smoke uses a
neutral native-protocol client; it does not establish Desktop or Mobile release
compatibility. The exact-client matrix is separate evidence.

MG result paths are printed on stdout. Build receipts retain the source commit,
manifest/lock hashes, imported-component provenance, Cargo audit and cargo-about
notices, frontend audit, actual production features, asset hashes, immutable
image IDs and a complete exported runtime inventory. The smoke starts the actual
runtime image on a fresh volume, submits real setup/login forms and renders connection/account state in Chromium
over private HTTPS, checks native
note/card/review/media bytes, then restarts on the same volume and reads them
again, including a fresh browser sign-in and rendered administrator account.
The browser uses the existing locked Docker web tool image and prepared Chromium,
separate from the scratch runtime. It performs no request or test retries and publishes no ports. It removes
only its owned synthetic containers and volume; operator data is separate.

The runtime contains one static executable and license/build evidence. It has
no Node, Python, package manager, reference client, test hooks or build tree.
`server/NOTICE` explains the license boundary. Complete, unmodified model source
and workspace inputs, plus generated third-party license texts, are available
offline at `/usr/share/meguri-sync/` in the image and in the package result's
`product/` directory (`covered-source.tar` and `rust-notices.json`). The model,
server and first-party browser code are MIT; third-party terms and notices
remain unchanged. `musl-tools`, `musl` and `musl-dev` are pinned to
`1.2.5-3.1~deb13u1` from authenticated Debian snapshots dated 2026-11-15.
`static-packages.txt`, `static-compiler.txt` and `static-inputs.sha256` retain the
actual package versions, compiler identity and static input hashes.
`musl-tools` is a build-only dependency for static linking; its runtime notice and compiler/standard-library notices ship
with the executable. The context builder rejects forbidden paths, recognized credential/key filenames and private-key input,
links and generated dependency/build directories. It uses only committed files.

If setup needs rotation before any administrator exists, stop the service and rotate
its existing setup credential using the same image and volume:

```sh
tools/mg sync-server-local stop
tools/mg sync-server-local rotate-setup
tools/mg sync-server-local start
```

For lost administrator access, prepare a private, owned mode-0600 file containing
the new password (one transport newline is allowed), then use the existing
recovery command. It stops the recorded lock owner before opening the same
volume. Add `--reenable` only when deliberately recovering a disabled admin.
No password is put on the command line or in the normal service log.

Select an existing, ready administrator by its opaque account ID, which differs
from its username. Obtain the ID from the existing authenticated accounts API
when available (`/api/admin/accounts`, or `/api/me` for your own identity), or
inspect the stopped service's local accounts SQLite database using
operator-chosen read-only tooling. The runtime has no SQLite CLI. Do not modify
account data for this lookup. Set `ADMIN_ACCOUNT_ID` to that ID before running:

```sh
tools/mg sync-server-local stop
MEGURI_SYNC_RECOVERY_FILE=/absolute/private/password.txt \
  tools/mg sync-server-local recover-admin "$ADMIN_ACCOUNT_ID"
tools/mg sync-server-local start
```

Recovery replaces every way to sign in: it removes the administrator's passkeys
and leaves only the new password. Add passkeys again under Security.

Remove the private password file after recovery. Keep failed MG evidence. This
workflow does not publish, deploy, upgrade, back up or restore a service.

### Passkeys

An account can sign in to the browser pages with a password, one or more
passkeys, or both. Setup, invitation and reset links offer the choice, and the
Security page adds, renames and removes passkeys and sets, changes or removes the
password. An account always keeps at least one way to sign in. The rules are in
`specs/servers/meguri-sync-web.md` W13.

- Passkeys belong to the host name of the configured public origin. Changing that
  host makes every existing passkey unusable: set a password first, or send
  members a reset link afterwards. Changing only the port keeps them.
- An origin that is an IP address offers passwords only, because browsers accept
  passkeys only for names. `https://localhost` works.
- Apps ask for a username and a password. An account without a password makes a
  one-time sign-in code on the Connection page and types it into the password
  field.
- The first start upgrades the metadata database to version 9. An older server
  refuses to open it afterwards, so back up the volume before upgrading.

### Collection MCP: shipped tools and recovery

POST to the configured origin's `/mcp`, acting on the consenting account's committed server collection. Unsent device edits are invisible. Discover again when tools change; discovery never grants authority.
Shared tools run on native and Worker backends; management tools below are native-only. Use live `tools/list` and `get_capabilities` for schemas, modes, limits and granted scopes.

| Runtime / scope | Shipped tools |
| --- | --- |
| Shared / read: discovery and notes | `get_capabilities`, `download_collection`, `search_notes`, `list_decks_and_note_types`, `export_notes` |
| Shared / read: cards and history | `search_cards`, `get_cards`, `get_card_history`, `get_review_history` |
| Shared / read: objects and settings | `get_deck_tree`, `get_deck`, `get_note_type`, `list_tags`, `get_deck_options`, `list_presets`, `get_scheduling_preferences` |
| Shared / read: checks and statistics | `validate_notes`, `find_duplicates`, `validate_note_type`, `check_collection`, `get_collection_stats`, `get_due_forecast`, `get_study_activity`, `get_sync_status` |
| Shared / write: immediate legacy note writes and staging | `create_note`, `edit_note`, `prepare_media_upload` |
| Native / write: graded reviews | `submit_reviews` saves at once and needs no management consent; see [Submit graded reviews](#submit-graded-reviews) |
| Native / write with management consent | `store_media` publishes staged files immediately |
| Native read tools for deck analysis | `audit_cards`, `download_notes`, `count_cards`, `simulate_workload` |
| Native / read: feedback to the operator | `send_feedback` saves the message on the server, never in the collection |
| Native / write: plans and receipts | `preview_changes` (including the `atomic_plan` action), `apply_changes`, `get_operation`, `list_operations`, `undo_operation` |
| Native / write: note previews | `create_notes`, `edit_notes`, `delete_notes`, `find_and_replace`, `merge_notes`, `generate_cards`, `manage_empty_cards`, `import_notes`, `manage_tags` |
| Native / write: deck and card previews | `create_deck`, `update_deck`, `move_decks`, `delete_decks`, `move_cards`, `set_card_flags`, `set_card_state`, `forget_cards`, `manage_filtered_deck`, `set_due_date`, `reposition_cards` |
| Native / write: authoring previews | `create_note_type`, `update_note_type`, `update_deck_options`, `manage_presets`, `update_scheduling_preferences` |

**Read** is the default. It includes the collection database download, review history, and native card preview images and audio. **Read + Write** adds note edits and file uploads, plus native management actions including bulk edits, deletion, deck changes, templates and scheduling. Management actions retain their preview and confirmation requirements.
For `2026-07-28`, start with `server/discover`; for `2025-11-25`, use `initialize`, then `notifications/initialized` and `tools/list`. Use the negotiated revision's headers and one OAuth bearer per request. The following are JSON-RPC `method` / `params` pairs for a native connection:

```text
tools/list   {}
tools/call   {"name":"get_capabilities","arguments":{}}
tools/call   {"name":"create_deck","arguments":{"name":"MCP example"}}
tools/call   {"name":"apply_changes","arguments":{"plan_id":"<returned plan_id>","request_id":"create-deck-example-1"}}
tools/call   {"name":"get_deck","arguments":{"deck_id":"<ID from committed effects.readback.decks>"}}
```

`create_deck` returns `status: preview`, not a saved deck. No revision input is needed: the server captures and freezes it. Optional `expected_revision` rejects an already stale baseline. Inspect effects, losses, `apply_allowed`, recovery and expiry before applying; only `apply_changes` commits management mutations. Read the actual committed deck ID as a string, never infer an ID from the name.
Plans last at most ten minutes and bind the grant, account, publication and exact state. Changes or lost authority refuse apply. Use a fresh caller-generated `request_id` (1–128 ASCII letters/digits or `._:-`) per commit; reuse the identical plan/request pair after a lost response. Durable receipts survive restart for 24 hours; reuse with another plan conflicts. `get_operation` / `list_operations` expose only that grant's receipts. For an oversized receipt, `list_operations` returns metadata with `effects_omitted` and `effects_tool: get_operation`; use `get_operation` for its effects. Never create a new request to repeat an ambiguous commit; unresolved journal intents fence writes until reconciled.
Unknown/duplicate members, wrong types, explicit nulls and duplicate targets are rejected. Collection IDs are positive canonical decimal strings through signed 64-bit maximum. HTTP bodies cap at 1 MiB, collection arguments at 256 KiB and result JSON at 512 KiB; pages normally default to 20, maximum 50. Respect per-tool caps and continue `scan_incomplete` pages with the same filters and returned cursor, even when empty.
Native history pages default to 100, maximum 500. Native history/statistics aggregates allow up to 2.5 million rows with a 12-second work bound.

To show the newest saved card in the interactive viewer, call `get_cards` directly. Set `latest_count` to a number from 1 to 5. This selects the highest card IDs first, including siblings. Imported IDs can predate the import.

```json
{"name":"get_cards","arguments":{"latest_count":1}}
```

For a specific note, call `search_cards` with its `note_id`, then pass the returned card IDs to `get_cards` as `card_ids`. Use one selector per call. A note can produce several cards with different IDs. Pass `preview_css` to try replacement CSS without saving. For a new note, call `validate_notes` before creating it. Both read tools show up to five cards in [MCP Apps](https://modelcontextprotocol.io/extensions/apps/overview) hosts. Turn a card over or step through the examples without grading anything. Other clients can read `card_previews` from the ordinary result. Use Space to flip a focused card and the left and right arrow keys to navigate. The viewer omits active content and external resources.

For audio and images on the native server, reconnect the client and choose **Read** or **Read + Write**. Both let the connected app receive synced audio and images referenced by saved cards and drafts. Drafts can name files directly. The server reads up to eight supported files within a 2 MiB raw budget. File data travels in tool result metadata outside the 512 KiB result. The entire encoded response must fit in 1,600 KiB. Large or unsupported files may be omitted. An otherwise empty side shows a short unavailable message. This approval never grants media management or package access. Playback starts only when you press the speaker button. The Worker does not send preview media.

```json
{"name":"get_cards","arguments":{"card_ids":["123"],"preview_css":".card { font-size: 24px }"}}
```

To save the style, preview an `update_note_type` with the note type ID and `css`, inspect its effects, then use `apply_changes`. This updates the shared style for every card of that type.

`manage_empty_cards` takes `{"note_ids":["1","2"],"keep_notes":true}` with 1–50 unique string note IDs; `keep_notes` defaults to true. It previews removal of cards no longer required by current generation rules in those notes, inspecting at most 2,048 siblings and 2 MiB of note text. Empty includes a card with a malformed or static-only front, a missing template, or an obsolete cloze ordinal. Required cards always stay. For a note whose cards are all empty, the default keeps the lowest ordinal, then lowest card ID; `keep_notes:false` removes the note if its last card is removed, even when its fields contain nonblank text. Inspect `effects.rows` for every original, empty, kept and deleted sibling, `effects.deleted_card_ids` / `deleted_note_ids`, and `effects.losses` for discarded note fields/tags and scheduling losses before applying. Each row's `template_revision` binds template names, ordinals, exact config bytes and stamps. Surviving notes have full readback. Apply only the returned frozen plan with `apply_changes`; stale notes, siblings or templates (including answer-only edits) require a new preview. Deletions write card/note graves and retain review history; a no-op preserves collection stamps. This tool accepts no arbitrary card selection and offers no collection-wide scan.

Invalid arguments may be JSON-RPC invalid-params; domain failures use `isError` with fixed codes such as `invalid_input`, `not_found`, `conflict`, `result_too_large`, `unsupported_collection`, `busy` or `internal_error`. Missing/invalid OAuth gets 401; insufficient scope gets 403 or the bound ChatGPT authentication challenge. Re-read/re-preview conflicts; narrow oversized requests. Diagnostics contain fixed labels, never arguments or collection content.
MCP collection admission queues for at most six seconds; reads wait at most 500 ms for publication, writes fail fast. Native sync writers retain priority. A retryable `busy` asks for a one-second delay; an uncertain apply does not certify no commit. Retry only the original plan/request pair or inspect its receipt, including after disconnect/restart. Run one offline operator command at a time; never run two servers on volume copies.

Destructive native previews include note deletion/merge, empty-card removal, deck subtree deletion, forgetting cards and tag removal. They require a verified account safety point before apply; failure to reserve recovery refuses the operation. Note/deck deletion retains review history. Structural full-sync changes remain withheld. `undo_operation` offers a ten-minute compensating preview only for eligible note field/tag and card flag/home-deck changes whose post-state still matches; other changes need operator recovery.
Each account has a separate recovery store for up to 16 safety points and 512 MiB of payload. A later capture can reclaim preview-only points after ten minutes. Reusing the same point refreshes that deadline. Before writing an intent the server retains the point for seven days. Operator rollback points also get seven days. Cleanup can lag expiry. Two maximum-size slots stay reserved for recovery, leaving up to 14 ordinary points and 254 MiB of payload. The database and rollback journal each have a 576 MiB limit. Capture has a three-minute budget. Offline recovery allows 30 minutes.

Each point holds a collection of up to 64 MiB and a manifest of up to 32 MiB. The server verifies each file. Up to 1,024 names and 64 MiB of media fit inline. Larger libraries use the account’s immutable local media files, with up to 100,000 names including aliases and tombstones, 100 MiB per file and 8 GiB total. While any such point exists, cleanup defers reclaiming indexed media for that account. Protect and back up the entire server volume together. If the server cannot secure recovery, the preview returns `safety_unavailable` before changing the collection.
Native previews journal only touched keyed rows, including newly inserted review logs. Old review history does not consume row-image budgets. Ordinary tag application, state changes, card flags, moves, due changes, deck edits, filtered-deck operations and eligible atomic plans use a trusted projection of targets and dependencies, without copying or capping the source database. Eligible undo previews of targeted operations use the same projection and recheck exact post-state and original dependencies against the source. Projections cap at 200,000 total rows / 128 MiB across tables, with a separate 50,000-card cap including siblings and at most 2,048 siblings per note. Filtered-deck create/rebuild projects the bounded source card set; empty projects current/original members. Order zero also requires the latest review-log ID per candidate, including prior members whose restored state can change search membership. A `rated:` condition needs at most one matching review row per candidate and condition. Other predicates and sort orders leave historical events out of staging. Oversized sets are refused, never silently truncated. This supports collections above 100,000 history rows and 16 MiB. Tag removal, including within an atomic plan, requires full safety staging and a verified safety point rather than the targeted projection. CSS/options-only note-type previews retain the narrower 758-row / 4 MiB dependency limit. Other actions use private SQLite staging up to 256 MiB, with no collection row cap. Destructive safety copies remain mandatory and independent of preview staging. Plans cap at 30,000 changed rows / 16 MiB serialized images. Measured size refusals include `error.actual`, `error.limit` and `error.unit`, with no content. Plan storage admits 256 per grant, 1,024 globally / 64 MiB. Receipts cap at 768 / 48 MiB per account and 1,024 / 64 MiB globally. Exhaustion refuses admission. Keep external bookkeeping with the volume, never edit it to clear a fence.

### Connect another application with an API key

On the native server, the **API keys** card of the Connection page creates a key with **Read** or **Read + Write** access. The key is shown once. Every tool of the [collection MCP](#collection-mcp-shipped-tools-and-recovery) is then one address that takes and returns JSON:

```sh
ORIGIN=https://sync.example.test   # this server's address
KEY=meguri_...                     # the key you copied
curl "$ORIGIN/api/v1/search_notes" -H "Authorization: Bearer $KEY" \
  -H "Content-Type: application/json" -d '{"query":"aprovechar"}'
curl -X POST "$ORIGIN/api/v1/get_deck_tree" -H "Authorization: Bearer $KEY"
```

`$ORIGIN/api/v1/openapi.json` describes all of them for tools that import OpenAPI. `create_note`, `edit_note`, `store_media` and `submit_reviews` save at once, and `prepare_media_upload` only prepares an upload. Other changes return a preview with a `plan_id`; send it to `apply_changes` with a `request_id` of your own to commit it. Failures have an HTTP error status and `{"error":{"code","message"}}`. On 503 `busy`, wait a second and try again. MCP clients that accept a fixed bearer can use the same key at `/mcp`.

- A key keeps working after a password change, **Sign out everywhere** and a restart, until you revoke it. Previews, cursors and downloads that were in progress may have to be started again. Disabling or deleting the account and an offline safety restore end its keys.
- A Read key can download the whole collection. Give each application its own key, keep keys out of URLs and web pages, and use the API from servers, scripts or native applications: it sends no CORS headers.
- Applications that the operator [registered for OAuth](#optional-native-operator-mcp-clients) can send their access token instead of a key. **Read** and **Read + Write** mean the same for both. An expired token, or a key without its `meguri_` prefix, answers 401 `invalid_token`; too little access answers 403 `insufficient_scope`.
- API and MCP requests share twelve slots. Device sync has priority over both.
- `recover-admin` keeps API keys too. If someone else may have had access to the account, also revoke its keys.
- A release without API keys ignores them, and cannot end them when it disables an account or restores a safety point. Revoke keys before a downgrade unless they should work again after the next upgrade.

#### Submit graded reviews

An application that shows cards itself sends the answers with `submit_reviews`. It needs a Read + Write key and has the effect of answering in Meguri: schedule, history, daily counts, siblings and leeches. Devices get the change in their next sync.

```sh
curl "$ORIGIN/api/v1/submit_reviews" -H "Authorization: Bearer $KEY" \
  -H "Content-Type: application/json" -d '{"minutes_west":-60,"reviews":[
    {"review_id":"6f1c2a44-9d0e-4b53-8a3e-0c7a5b1f2d90","card_id":"1767000000000",
     "rating":"good","answered_at_ms":1798714800000,"taken_ms":4200}]}'
```

- Send 1 to 100 reviews, oldest first. Each succeeds or fails alone, so read every `status` in `results`: `accepted`, `already_recorded`, `conflict`, `not_found`, `suspended`, `filtered_deck`, `unsupported_preset` or `unsupported_card`.
- Give each answer its own `review_id` and keep it until you have the result. After a lost response or a 5xx error, send the same request again: within 30 days a repeat returns the first outcome and counts once.
- Intervals start when the server handles the request. The history keeps `answered_at_ms`, moved between the card's last review and now if it lies outside, and `taken_ms` up to the preset's maximum.
- `minutes_west` is the person's offset from UTC, positive to the west: Berlin is -60 in winter and -120 in summer.
- Before a downgrade to a release without this tool, let applications finish sending. Such a release does not know the receipts, and leaves them behind when it deletes an account.
- FSRS must be on for the collection, otherwise a call with new reviews fails with `unsupported_collection`.

Contracts: `specs/servers/meguri-sync-api.md` and, for reviews, `specs/servers/meguri-collection-mcp.md` M18.

### Append fields to a note type

Sync every device first and pause other edits and transfers. In the native `update_note_type` preview, pass `append_fields` in order and explicitly acknowledge the one-way full sync with `full_sync_ok: true`. Each field accepts the same options as on creation. You can patch existing templates by ordinal and supply CSS in the same preview. Read the current formats with `get_note_type` first. Each supplied format replaces that entire side.

```json
{"name":"update_note_type","arguments":{"note_type_id":"123","append_fields":[{"name":"Translation","font_size":16}],"full_sync_ok":true,"templates":[{"ordinal":0,"back":"{{FrontSide}}<hr>{{Answer}}{{#Translation}}<div style='color:gray;font-size:small'>{{Translation}}</div>{{/Translation}}"}]}}
```

Check the proposed fields, templates, note count, `full_sync_required`, `backup_retained` and `apply_allowed` before using `apply_changes`. The server keeps a recovery point. The append preserves existing fields and adds empty values on every note of that type. It leaves cards, scheduling and reviews alone. Use fresh note revisions with `edit_notes` to fill the new fields.

**After applying, keep the server copy on each device.** Downloading replaces local data, including any unsynced edits. Uploading the old device copy can overwrite the new fields. If a device has unsynced work, preserve that work before choosing a copy. The server cannot see pending device changes.

### Searching a whole deck

Use `get_capabilities` with `compact: true` to see the tool names, scopes, modes and limits without each input schema. Use the same option on `get_note_type` for the ordered fields, templates, CSS and revision without repeated formatting options. Omit `compact` for the full definitions.

Use the full deck path in a search, such as `deck:"Course::Unit 1"`. Check `warnings` before interpreting a zero count. If a literal deck term has no match, `deck_not_found` can suggest full paths and IDs for decks with the same final name. The server keeps the original query intact, including under negation and OR. A deck that exists but has no matching cards produces no such warning.

Template names also require an exact match, ignoring case. If the collection has only a template called `Exercise Answer`, searching for `card:Exercise` returns no cards and can include a `template_not_found` warning suggesting the full name. Retry with `card:"Exercise Answer"`. A valid name with no matching cards produces no warning. Numeric selectors such as `card:3` still refer to the one-based ordinal.

Use `search_notes` for one row per note and `search_cards` for one row per card. On the native server, use `search` for expressions and `query` for a literal substring. Send `fields` to request just the columns of interest. For example, these independent calls use a generated deck with two fields named Prompt and Answer.

```jsonl
{"name":"search_notes","arguments":{"search":"deck:Sample","fields":["Prompt","Answer"],"limit":5000}}
{"name":"search_notes","arguments":{"search":"deck:Sample","fields":["Prompt"],"field_regex":[{"field":"Prompt","pattern":" / "}],"field_comparisons":[{"left":"Prompt","operator":"contains","right":"Answer"}]}}
{"name":"audit_cards","arguments":{"search":"deck:Sample","template_name":"Meaning","answer_field":"Answer","checks":["answer_visible_on_front"]}}
{"name":"audit_cards","arguments":{"search":"deck:Sample","rendered_queries":[{"side":"front","pattern":"(yes|no) / ","regex":true}]}}
{"name":"download_notes","arguments":{"search":"deck:Sample","fields":["Prompt","Answer"],"format":"jsonl"}}
```

Projected note pages contain up to 5,000 distinct notes. `note_id_after` and `note_id_before` exclude the endpoints. Pass IDs as decimal strings. The 512 KiB result limit can shorten a page. Read `matching_count` for the total, then pass `next_cursor` as `cursor` with the same arguments if you need more rows. Request `include_html: true` to retain the original field markup. Use an exact `note_id` lookup to get the revision for editing.

For a collection-wide audit, omit the deck selector. This example returns totals by deck, no examples and at most one matching card ID.

```json
{"name":"audit_cards","arguments":{"example_limit":0,"group_by":"deck","limit":1,"whole_word":true}}
```

The server examines the full selection to compute exact totals. `limit` controls the page of matching IDs or exclusions. It does not reduce the work needed for the totals. A scan can process more than 128 MiB of stored fields and expanded markup by releasing each card's data as it proceeds. Individual records, rendering, cached data and sorting still have bounds. Audits accept up to 50,000 candidates and pages remain limited to 512 KiB.

Native audits and compact note and card searches can run for up to 60 seconds or 300 million SQLite instructions, whichever comes first. They read a consistent snapshot while sync remains free to publish changes. The server rechecks access and the collection revision before returning the result. If the collection changes, start again with a fresh request. A measured `result_too_large` reports the kind of limit and, when available, how many candidates were examined. That count is diagnostic and does not represent a partial result. Narrow the selection for a scan limit. Reduce the returned fields or examples for a response limit.

Native audits and compact searches share two scan slots. A request can wait up to six seconds in arrival order for a slot before returning `busy`. Waiting requests hold no collection lock.

Use `output: "table"` with either search to return the columns once and the rows as arrays. On the native server, the last metadata column in `search_cards` is the zero-based `template_ordinal`. Locate fields by column name. Field columns use the prefix `fields.` to distinguish them from metadata. A missing field is null. When a client cannot fetch an external file, use `search_notes` with explicit `fields` and `output: "csv"` or `"jsonl"`. Concatenate the decoded `data` strings in cursor order. Pages end on record boundaries and only the first CSV page includes the header.

Use `audit_cards` for questions about expanded templates. It can match text or regexes on the front, back or answer alone. It can also check for `empty_front`, `empty_back` or `missing_fields`. Specify the expected field names in `missing_fields`.

The default answer check looks for the whole answer on the visible front. It uses a single nonempty `.answer` element when available. Otherwise it compares the complete rendered answer with the repeated front removed. If that text includes an explanation, specify `answer_selector` for one element on the answer side, set `answer_field`, or map templates to fields with `answer_fields`. Choose one method. A missing mapping or an ambiguous explicit selector produces an exclusion. Read `answer_source_counts` to see which methods the audit used, even if it found no matches. The old `min_answer_length` option for field fragments has been removed.

Visible and hidden answer checks default to whole words, including short answers. Set `whole_word: false` for substrings. Other predicates retain their substring defaults when omitted. Boundaries use Unicode letters, marks and numbers. Matching ignores case and preserves accents by default. Use `case_sensitive` and `accent_sensitive` to change this.

To find both visible answers and hidden hints, request both checks. Read `check_counts` for the separate totals. A card can satisfy both checks and contributes only once to `matched_count`.

```json
{"name":"audit_cards","arguments":{"search":"deck:Sample","checks":["answer_visible_on_front","answer_hidden_on_front"],"answer_selector":".answer","include_details":true}}
```

These calls check the hints on two templates and retrieve the excluded cards separately.

```jsonl
{"name":"audit_cards","arguments":{"search":"deck:Sample","answer_fields":{"Forward":"Answer","Reverse":"Prompt"},"whole_word":true,"front_selector":".hint","include_details":true,"group_by":"template"}}
{"name":"audit_cards","arguments":{"search":"deck:Sample","answer_fields":{"Forward":"Answer","Reverse":"Prompt"},"whole_word":true,"front_selector":".hint","page_mode":"excluded","group_by":"reason","example_limit":0}}
```

`include_details` adds evidence for each match on the page, including normalized text, context, word boundaries and the field when known. With `page_mode: "excluded"`, omit `include_details` to get skipped and unreliable card IDs with reasons. Follow `next_cursor` within each mode. Totals and groups cover the entire selection. Group by `deck`, `template`, `note_type` or `reason`. The default sample contains up to five examples. Set `example_limit` from zero to twenty.

The hidden answer check inspects text concealed by supported static styles or HTML, including `display: none`, `visibility: hidden`, zero opacity, the `hidden` attribute and closed details. Normal front text excludes those hints. Neither check counts script or style contents. Selectors can combine tags, IDs, classes and descendants. Use `front_selector` to restrict the front, `selector` for a rendered query or `left_selector` and `right_selector` for comparisons. Inspect exclusions and examples before acting. Static analysis cannot reproduce browser layout, scripts or every CSS rule.

These examples find cards where the front contains the entire answer, where the two sides are identical, or where the front exceeds 500 characters.

```jsonl
{"name":"audit_cards","arguments":{"search":"deck:Sample","rendered_comparisons":[{"left":"front","operator":"contains","right":"answer_only"}]}}
{"name":"audit_cards","arguments":{"search":"deck:Sample","rendered_comparisons":[{"left":"front","left_selector":".hint","operator":"contains","right_field":"Answer"}],"whole_word":true}}
{"name":"audit_cards","arguments":{"search":"deck:Sample","rendered_comparisons":[{"left":"front","operator":"equals","right":"back"}]}}
{"name":"audit_cards","arguments":{"search":"deck:Sample","rendered_lengths":[{"side":"front","operator":">","value":500}]}}
```

Choose `front`, `back` or `answer_only` on either side. Replace either operand with `left_field` or `right_field` to compare a stored field. The back includes any repeated front. The answer omits `{{FrontSide}}` but keeps explanations. The `answer_visible_on_front` check can detect an answer field among other text.

Comparisons support `contains`, `equals`, `starts_with` and `ends_with`. Set `negate` to true to invert a comparison. Empty operands never match, even when inverted. Length filters accept `=`, `!=`, `<`, `<=`, `>` and `>=`, including comparisons with zero. Length counts Unicode scalar values after markup removal, whitespace normalization, NFC normalization and case folding.

All rendered filters must match. If you also supply `checks`, at least one check must match. With no rendered filters or checks, the default is `answer_visible_on_front`.

For larger results use `download_notes` with `jsonl` or `csv` and the desired fields. Fetch `download_url` once with `Authorization: Bearer <download_token>` before expiry. Keep this credential out of URLs, logs and chat. The file is limited to 32 MiB. CSV escapes spreadsheet formulas. Use JSONL with `include_html: true` for exact field values. Narrow a query that exceeds the 50,000-candidate or work limits.

Compare the names and input schemas from `get_capabilities` with the tools your client exposes. If the client lacks `audit_cards`, `download_notes` or the new search parameters, refresh the Meguri tool list or reconnect. The server reports a catalog fingerprint and cannot force a stateless client to reload its tools.

Native `search_notes`, `search_cards`, `count_cards` and `simulate_workload` share the same bounded expression compiler. Supported predicates include `deck:` with descendants and quoted names, `tag:`, `note:`, `nid:`, `cid:`, `is:new/learn/review/due/suspended/buried`, `flag:`, numeric `prop:due/ivl/reps/lapses/s/d/r` comparisons and named field wildcard matches. AND, OR, parentheses and negation are supported. Use `added:7` for cards created in the last seven collection days, `rated:7` for reviewed cards, or `rated:7:1` for those rated Again. These also work in saved filtered-deck searches. Unsupported reserved predicates such as `re:` refuse the request. Compact rows share a collection revision for analysis. Fetch individual revisions through `get_cards` when needed. The older `search_cards.query` remains a literal Unicode substring; structured filters run before its SQL page limit. Card moves between decks preserve FSRS stability, difficulty, last review, retention, decay and opaque card data.

```json
{"name":"search_cards","arguments":{"search":"deck:\"Japanese Vocabulary\" -is:suspended","numeric_fields":[{"field":"Frequency","operator":"<=","value":500}],"numeric_sort_field":"Frequency","fields":["Frequency","Expression"],"limit":1000}}
{"name":"count_cards","arguments":{"search":"deck:\"Japanese Vocabulary\" is:new","group_by":"state"}}
{"name":"simulate_workload","arguments":{"search":"deck:\"Japanese Vocabulary\" -is:suspended","desired_retention":0.9,"new_per_day":20,"days":60,"backlog_spread_days":30}}
```

Compact card pages default to 200, maximum 1,000, within the 512 KiB result limit. Continue with the same arguments and `next_cursor`. Cursors bind publication, collection revision, filters, sort and one frozen observation instant. They expire after ten minutes. Compact cards include card/note IDs, home/current decks, state, queue, due and unit, interval, lapses, stability, difficulty, retrievability and requested fields. Numeric comparisons/sorting require a complete finite numeric field value. Missing/non-numeric values never match and sort last. Reads refuse incomplete totals or more than 50,000 matches. Compact searches use the scan limits above. Counts and simulations retain their 300 million instruction, 12 second and 128 MiB input limits. Counts group by home deck, state or direct stored tag; multi-tag cards contribute to every tag. Workload results explicitly label assumptions: fixed current stability/decay, successful recall without memory growth/lapses, no deck limits/burying, and one introduction event per new card without predicted learning repetitions. This is a scenario estimate, not FSRS fitting.

`check_collection` inspects stored references and layouts in key order. Native
pages examine at most 20,000 rows and 32 MiB of work, using bounded reference and
layout caches, and return a resumable page after 500 ms between bounded operations.
Continue every `next_cursor`, including empty `scan_incomplete` pages, with the
same limit (default 20, maximum 50 findings). Single note content is capped at
128 KiB and raw notes at 512 KiB; other records are capped at 128 KiB and aggregate
note types at 512 KiB, with 256 fields and 500 templates. Native SQL retains an
outer 300-million-instruction / 12-second ceiling.

`find_duplicates` streams the complete chosen field/note-type scope before
paging normalized-key groups. Native bounds are 100,000 notes, 128 MiB input
work, 32 MiB accounted grouping/cache allocations, 300 million SQLite instructions
and 12 seconds including grouping. It validates note sizes and layouts and
retains compact field positions per type. Groups contain every matching note ID
in ascending order, including distant duplicates. A group must fit 128 KiB and
a response 512 KiB (default 20, maximum 50 groups). Oversized scopes, groups and
exhausted budgets fail closed with `result_too_large`, without partial groups.
Both tools retain the Worker's 200-row / 2 MiB bounds and host instruction ceiling;
shared candidate limits for other tools are unchanged.


Use `card:Exercise` or `card:"Front Name"` in native searches and one-time write selections for an exact, case-insensitive template name. A cloze template name matches its cloze cards. Numeric `card:1` selects the first ordinal, shown as 0 in the table. Saved filtered decks do not support this predicate.

```json
{"name":"set_card_state","arguments":{"search":{"search":"tag:generated::exercise::selected card:Exercise"},"state":"suspend"}}
```

`reposition_cards` and `set_card_state` accept up to 1,000 explicit card IDs. Both summarize results above 100 cards. To request compact results at any size on `reposition_cards`, `create_notes` or `import_notes`, add `"readback":"summary"` to the action arguments. Inspect the counts and sample IDs. The digest covers omitted details. Apply and retries inherit the same result format. Omit the option for full note and generated card IDs.

```json
{"name":"reposition_cards","arguments":{"card_ids":["3","2","1"],"start":1,"readback":"summary"}}
```

For `manage_tags`, `set_card_state`, `move_cards` and `set_due_date`, `search` is an exclusive alternative to explicit targets and uses the same expression/numeric filters. Up to 10,000 matching cards can be resolved; tagging deduplicates notes. Results return exact selected-card/target counts, a bounded sample, a selection digest and the frozen collection revision. Apply rechecks raw dependencies and the entire membership set, including same-count identity swaps. There is no 50/100-item cap on search selection. `spread:true` assigns ascending card IDs cyclically across a `days` range, deterministically, adding one manual history row per card. Suspension preserves memory. All commits remain atomic and idempotent through the existing plan/request journal.

```json
{"name":"manage_tags","arguments":{"search":{"search":"deck:\"Japanese Vocabulary\"","numeric_fields":[{"field":"Frequency","operator":"<=","value":500}]},"mode":"apply","tags":["frequency::top500"]}}
{"name":"set_card_state","arguments":{"search":{"search":"deck:\"Japanese Vocabulary\" is:new"},"state":"suspend"}}
{"name":"preview_changes","arguments":{"action":"set_due_date","arguments":{"search":{"search":"deck:\"Japanese Vocabulary\" prop:due<0"},"days":"1-30","spread":true}}}
{"name":"preview_changes","arguments":{"action":"atomic_plan","arguments":{"actions":[{"action":"manage_tags","arguments":{"search":{"search":"tag:generated"},"mode":"apply","tags":["generated::selected"]}},{"action":"set_card_state","arguments":{"search":{"search":"tag:generated is:new"},"state":"suspend"}}]}}}
```

Each named write above returns a preview. Inspect it, then call `apply_changes` with only the returned `plan_id` and a fresh `request_id`. `atomic_plan` supports at most 16 ordered actions from those four tools, with one rollback/commit and one durable receipt. Nested plans and arbitrary tools are rejected. Tag removal still requires a safety point.

```json
{"name":"manage_filtered_deck","arguments":{"mode":"create","name":"Generated Due Study","search":"deck:\"Japanese Vocabulary\" is:due","limit":100,"order":6,"reschedule":true}}
{"name":"manage_filtered_deck","arguments":{"mode":"rebuild","deck_id":"123"}}
{"name":"manage_filtered_deck","arguments":{"mode":"empty","deck_id":"123"}}
```

Filtered create requires name/search; limit defaults to 100 (maximum 5,000 for create/rebuild), order to random (1), reschedule to true. Orders 0–10 follow filtered-study F2. Rebuild releases current members first, excludes suspended/buried cards and cards in other filtered decks, and preserves home schedules and memory. A create or definition edit with no eligible cards refuses with `no_matching_cards` and rolls back unless `allow_empty:true`; a standalone rebuild can empty. Empty retains the definition and the day-zero preview restoration rule. Existing two-term definitions rebuild as stored; editing search/limit/order on them is refused. Structural actions, graded study and management extensions remain subject to their existing native gates; these additions are not advertised on Worker.

Offline native recovery uses the shipped `meguri-sync-server` executable directly; there is no MCP restore or MG local-wrapper safety command. Stop the service and all other volume users first. Run as the existing owner with exclusive root ownership; keep the root and stable lock inode in place. Authenticate with an enabled, ready administrator's opaque account ID and current password; the target account ID is also opaque. An administrator who signs in only with a passkey must first set a password under Security, or use `recover-admin`.
Prepare an owned private mode-0600 file locally containing that administrator password, never a command-line value. Stdin accepts protected pipes or a terminal with echo explicitly disabled; regular files must belong to the effective UID and have no group/other permissions. Input must be UTF-8; one final LF/CRLF is stripped, other password bytes are preserved. No password is printed. Set the nonsecret placeholders below from the existing instance:

```sh
meguri-sync-server safety-list "$SERVER_ROOT" "$PUBLIC_ORIGIN" "$ADMIN_ACCOUNT_ID" "$TARGET_ACCOUNT_ID" < /absolute/private/admin-password.txt
# Review account, points, current_generation, admission_open and recovery locally.
# Set POINT_ID and CURRENT_GENERATION to the exact selected values from that list.
meguri-sync-server safety-restore "$SERVER_ROOT" "$PUBLIC_ORIGIN" "$ADMIN_ACCOUNT_ID" "$TARGET_ACCOUNT_ID" "$POINT_ID" "$CURRENT_GENERATION" < /absolute/private/admin-password.txt
meguri-sync-server safety-list "$SERVER_ROOT" "$PUBLIC_ORIGIN" "$ADMIN_ACCOUNT_ID" "$TARGET_ACCOUNT_ID" < /absolute/private/admin-password.txt
```

Restore verifies ownership, manifest, collection and media, retains the current state as a rollback point, publishes a fresh generation and advances account data/credential authority; reconnect clients afterwards. Other accounts are preserved. On interruption keep the service stopped and evidence intact; repeat the same restore tuple, including the original generation confirmation, to reconcile its durable intent. Confirm `admission_open: true` and no pending recovery before restart. Do not remove locks, databases or intents. Remove the private input file when finished.
The first reference-backed point upgrades the account safety store to version 2. Never run an older image against a volume with a version 2 store. Older cleanup code can remove files needed for recovery. Use a compatible release or a complete matching pre-upgrade backup with an explicit data recovery plan.

Before downgrade, reconcile unresolved operations and establish that the older release understands all retained journal/safety data and schemas. Follow the consent version, media, management and additional-client history restrictions below. Revocation alone may leave records until cleanup. If compatibility or cleanup cannot be established, stay on the current release. Never strip approval/history/journal data to force admission.

After a large import, check that retained records leave room for new work under the target release’s limits. The release before batched media uploads allowed 8 previews per grant and 64 globally (64 MiB total), plus 128 receipts (16 MiB) per account and 1,024 (64 MiB) globally. If capacity is tight, pause new writes and stay on the current release until normal cleanup frees space. Previews expire after 10 minutes and terminal receipts after 24 hours. Keep all retry evidence intact.

Unavailable: `render_cards`, `analyze_fsrs`, `change_note_type`, `delete_note_type`; media inventory/management and image-occlusion editing; study sessions; package import/export; MCP backup management/restore. `import_notes` accepts structured rows only, not CSV/updates; tags only apply/remove, repositioning neither randomizes nor shifts others. Note-type edits preserve layout/order/kind; preset removal, FSRS transitions/parameter edits and changes needing secondary scheduling recomputation remain withheld. No external executor fallback exists. Live discovery and domain validation remain authoritative for narrower modes.

### Import a deck with images or audio on the native server

Use a current Read + Write connection. Store the files first, then preview and apply the notes. For 552 small files this takes six preparation calls and six storage calls, plus one binary POST per file.

1. Call `prepare_media_upload` with `{"count":100}` or the remaining file count, whichever is smaller. Keep the ordered `upload_ids`, shared `upload_url` and `expires_at` private. Omitting `count` preserves the single `upload_id` response.
2. POST each file to that URL using its own bearer as described below. Use up to four concurrent requests. Check every response. Convert SVG to PNG before uploading. Each file can be up to 8 MiB.
3. Call `store_media` with `upload_ids` in the same order. Optional `name_stems` must supply one lowercase ASCII stem per file. Start with a letter or digit and use only letters, digits, underscores and hyphens, up to 48 characters. For example, `flag-blur` gives `meguri-<sha256>-flag-blur.png` for PNG bytes. Without stems the names use only the prefix, digest and detected extension. Read `filenames` in input order. Never put upload IDs in note fields.
4. Insert the returned filenames in the appropriate fields, for example `<img src="…">` or `[sound:…]`. Preview `import_notes` with a column mapping and duplicate policy, or `create_notes` with named fields. Inspect the preview and call `apply_changes` before previewing the next batch. Each accepts up to 1,000 entries. Split large requests to fit the byte and generated-card limits.

`store_media` publishes files immediately. It never replaces existing bytes or creates a note. A successful call consumes the IDs and frees staging space. Identical bytes under the same name reuse existing media. If the reply was lost, preparing and storing the same bytes with the same stems produces the same names. Canceling a later note import leaves the stored media in place.

Only eligible ChatGPT grants can use `files[].download_url` for client-supplied files on `files.oaiusercontent.com`. Public URLs are unsupported. For a public image, download it locally and use the binary upload path.

When creating more than 50 notes, full readback omits the display timestamps. IDs, revisions, fields, tags and generated card IDs remain available. Native uploads allow 2,048 outstanding files per account, 4,096 globally and 256 MiB staged in total. A peer can POST up to 4,096 pending uploads in five minutes. If staging fills up, store the completed files and continue with smaller batches.

For a new deck, `manage_presets` in `clone` mode accepts `name`, `source_preset_id` and optional `settings` and `deck_ids` together. Preview and apply before adding cards. Assignment still requires empty normal decks.

### Attach files directly to a note

MCP note attachments use `files` with matching `file_fields` first where the
client supports the official OpenAI file path. When direct transfer is unavailable,
call `prepare_media_upload` for each local file, then POST its bytes to the returned
canonical `/api/mcp/media-upload` URL with one `Authorization: Bearer upload_id`
header and `Content-Type: application/octet-stream`. Use `upload_id` from structured
output; keep it out of URLs and chat. Then call `create_note` or `edit_note` with
`uploads` containing the ID and target field. No browser, cookies, sign-in or user
action is needed. An ID stages one file, expires after ten minutes and is redeemable
only by the requesting OAuth grant; staged bytes may be reused until expiry or successful `store_media`.
Restart discards uploads. Grant invalidation, data reset and collection replacement
fence them. The former `/mcp/upload` page is removed.

Discovery and challenges advertise `collection:read` and `collection:write`.
New native approvals record permission version 2. A stale page that omits
the version can still approve limited access without media or management. A legacy write connection
can still edit notes and attach files without gaining management access.
Existing management approvals keep their original permissions, including
preview media only where previously selected. Refreshing a token preserves
that choice. Reconnect for a new approval to expand access. `submit_reviews` needs write access
only, so a limited write connection can use it. General media management and backup management remain unavailable.

Check native `get_capabilities` for `modes.management` and `modes.preview_media`.
A limited legacy writer receiving `insufficient_scope` must reconnect and
choose **Read + Write** to use management tools. The Worker stays unversioned,
rejects new `collection:manage` requests and uses staged uploads only.

### Connect an application with OAuth

Any application can ask a user of the native server for access to `/mcp` and `/api/v1`.
It needs no registration and no client secret. For a single script or application of your
own, an [API key](#connect-another-application-with-an-api-key) is simpler.

The application's client ID is the HTTPS address of a small public JSON file that it
serves itself, a [Client ID Metadata Document](https://www.ietf.org/archive/id/draft-ietf-oauth-client-id-metadata-document-03.html):

```json
{"client_id":"https://reader.example.test/oauth/client.json",
 "client_name":"Example Reader",
 "redirect_uris":["https://reader.example.test/oauth/callback"],
 "token_endpoint_auth_methods_supported":["none"],
 "grant_types":["authorization_code","refresh_token"],"response_types":["code"]}
```

- `client_id` is exactly the address of the file, and the callback of the request is
  exactly one of `redirect_uris`. The singular `token_endpoint_auth_method` with the value
  `none` works too.
- The callback has the same origin as the client ID. Custom schemes and `localhost` do
  not work.
- Both addresses are canonical ASCII HTTPS URLs with a DNS name and a path, without a
  port, user info, query, fragment or percent escape.
- The file is served on port 443 with status 200, as `application/json` or
  `application/…+json`, uncompressed, without a redirect, within 5 seconds and at most
  5,120 bytes. Its host must have only public addresses: an application that your DNS
  resolves to a private address from this server cannot connect this way.
- `client_name` must not resemble the name of Claude, ChatGPT or a client that you
  configured. It is up to 64 characters of words in Latin, Chinese, Japanese or Korean
  characters, with spaces and the marks `- _ & + ' ’ ( ) · ・`, and mentions Meguri only
  as in “Example Reader for Meguri”. Any other name is replaced with the hostname.

The token requests come from the application's server: `/oauth/token` refuses requests
from another website's pages.

The application opens `/oauth/authorize` in the user's browser with S256 PKCE. `scope` is
`collection:read` for Read or `collection:read collection:write` for Read + Write, and
`resource` is this server's origin followed by `/mcp`. It exchanges the code at
`/oauth/token` with the same `resource`. It has no client secret. Access tokens last 15
minutes. Each refresh returns a new refresh token and ends the old one; presenting an old
one again ends the connection. A connection ends after 30 days without a refresh, so an
application in use stays connected.
`/.well-known/oauth-authorization-server` lists the addresses.

The server reads the file when a connection starts, at most 20 times in five minutes per
client address, and does not cache it. The connection keeps the callback and name of that
moment; exchanging and refreshing tokens never read it again. The consent page shows the
application's hostname most prominently and says that Meguri has not reviewed it. Users see and
revoke these connections on the Connection page.

Set `MEGURI_SYNC_MCP_UNKNOWN_CLIENTS=off` for the `serve` command to allow only the
built-in clients and the ones you configure below. The server then reads no such file, and
a start with this setting deletes the connections of all other applications for good. The
default is `on`; any other value is refused. `server/compose.yaml` passes the variable on
when it is set. The Worker allows only the built-in clients.

**Before a downgrade** to a release without this feature, start the current release once
with `MEGURI_SYNC_MCP_UNKNOWN_CLIENTS=off`. The older release refuses to start while such
connections or their requests remain.

### Optional native operator MCP clients

The operator can also register reviewed applications. They connect like Claude and
ChatGPT: under the name you give them, without the notice on the consent page, and the
server never contacts them. This is for applications that cannot serve a client ID
document, that your server can only reach at a private address, or with unknown
applications turned off.

Set `MEGURI_SYNC_MCP_CLIENTS` for the native `serve` command to inline JSON, not a
filename or URL. `server/compose.yaml` passes the variable into the container when it is
set; with `docker run`, add `-e MEGURI_SYNC_MCP_CLIENTS`. Unset it to remove these
clients; an empty value is refused. **Set it at every start**, also after changing a log
level or recovering an administrator: a start without a client's record ends its
connections. `sync-server-local` takes it from the current shell and does not store it. Administrative commands ignore it, and the Worker
does not support it. No HTTP or MCP operation registers, edits or enables a client. Do
not put credentials in this configuration.

```sh
export MEGURI_SYNC_MCP_CLIENTS='{"reviewed":true,"clients":[
  {"id":"https://reader.example.test/oauth/client.json",
   "redirect":"https://reader.example.test/oauth/callback","name":"Example Reader"}]}'
```

The JSON object requires exactly `reviewed` (boolean `true`) and `clients` (one
to eight records). Each record requires exactly three strings: `id` (published
client ID), `redirect` (one exact callback), and `name` (consent display name).
Review all three against the client's publisher information before setting
`reviewed`; the server never looks these clients up. No additional client
has hosted compatibility credit from the synthetic tests. Validate its negotiated
MCP revision and real code/refresh flow in a disposable account before rollout.
Enable only individually reviewed clients, with read consent first.

IDs and callbacks must be canonical ASCII HTTPS DNS URLs, at most 2,048 bytes,
with no explicit port, userinfo, query, fragment, wildcard, percent escape or URL
normalization. Paths use letters, digits, `/`, `-`, `.`, `_` and `~` only. Names
are trimmed, nonempty ASCII letters/digits/spaces plus `-`, `.` and `_`, at most
80 bytes. Duplicate IDs, callbacks, cross-collisions between those fields and
case-insensitive duplicate names are refused. Built-in hosts and consent names
are reserved. Unknown/duplicate JSON fields, wrong types, an empty value and
configuration over 40 KiB fail closed. Configuration errors report only
`validation_failed field=mcp_clients`; values are never included in diagnostics.

The active allowlist is fixed when the service opens. An ID's first callback and
name are retained as immutable metadata history, outside collection files; an
attempt to change either under that ID refuses startup. Callback/name rotation
requires a fresh client ID and a stopped-service configuration change. To retire
a client, stop the service, remove its record (or unset the variable), then start
again. With unknown applications allowed, a removed client that serves its own document can
ask users for access again, as an application that nobody reviewed. Do not edit the database or prune registration history. History is capped
at 256 identities; exhaustion refuses new identities rather than forgetting old
bindings. Retired history never enables admission.

A restart keeps the connections, pending requests and codes of every client whose record
is unchanged. A client that is no longer in the configuration loses all of them before the
server accepts requests, for good: registering it again needs new consent. Restored
metadata is validated before admission and follows the same rule; history cannot override
the active configuration. An older release ends these connections at its next start. Users see and revoke these connections on the Connection page.

Additional clients are public clients using the existing S256 code and rotating
refresh flow, exact resource/redirect bindings and explicit consent scopes. They
never receive the built-in ChatGPT direct-file acquisition capability. Existing
scoped staged uploads remain available. No client secret, direct file URL,
filesystem path or dynamic registration capability is added. A pre-option binary
cannot validate records for additional clients: do not downgrade a volume with
this history to such a binary or remove history to force a downgrade.

Before downgrading to a release without version 2 consent, pause new approvals and retire outstanding transfers. Wait at least 60 seconds for the last codes to expire. Revoke version 2 grants. Cleanup runs on successful OAuth writes, including revocation. Waiting alone does not remove expired codes. If needed, begin a read authorization and deny it on the current release to trigger cleanup. Verify that no version 2 codes or `oauth_permissions_v2` entries remain. Revoked grant history can outlive those entries. Keep the current release if you cannot establish compatibility. Never remove permission records manually.

Before downgrading to a build without preview media support, retire outstanding management requests and codes and revoke grants with preview media access using the current release. Earlier builds reject requests or codes with `media_offered` or `allow_media` set to true. False values are omitted. Wait for expiry and credential cleanup. Verify that no such requests, codes or preview approvals remain, including records from revoked grants. Stay on the current release if you cannot verify cleanup. Never strip consent fields or tables.

Pre-management binaries can read historical unversioned read/write pending requests and
codes: the false `manage` member is omitted. Management requests/codes contain
`manage: true`, and grants retain a separate management approval row. Do not
start a pre-management binary against those records. Before a downgrade, use the
current release to revoke affected grants and retire pending requests, codes and
derived transfers; wait for pending/code expiry and credential cleanup, then
verify no management records remain. Revocation alone may leave retained records
until cleanup. Do not strip approval fields or tables to make an older binary
accept them: that can reinterpret an approval as legacy write. If cleanup cannot
be established, stay on the current release. This compatibility rule does not
waive the older release's other schema/version requirements.

After deploying changes to MCP tool descriptions, refresh the Meguri Testing
connection in [ChatGPT Plugins](https://chatgpt.com/plugins). In a new
conversation, check that `prepare_media_upload` describes posting the file
bytes. A description asking the user to sign in and return to chat is stale.
Test with a generated PNG in a disposable collection. Read the resulting note
by ID and compare the image reference with the SHA-256 of the original file.
[OpenAI's custom connection refresh procedure](https://developers.openai.com/plugins/deploy/connect-chatgpt#refresh-metadata)

MCP paged search builds an optional in-memory candidate index in a separate
blocking job. One build and two retained snapshots are allowed per service;
there is no queue or persisted index. Builds have a five-second cooperative
limit. Snapshots have a 60-second eligibility lifetime, and failed builds have
a 60-second cooldown. An idle repository retains this memory until the next
lookup/cache operation removes expired entries or the service restarts. The
index has fixed facet capacities (about 116 MiB peak requested Rust heap per
build, excluding SQLite/allocator overhead); unavailable facets and capacity
misses use the existing bounded search. Completed entries retain no SQLite
reader, collection pin or root owner. Restart discards all entries. Epoch,
publication and committed collection stamps are checked on every use. No
operator rebuild, schema migration or additional permission is needed.

Native collection and MCP diagnostics are opt-in for `serve` through
`MEGURI_SYNC_LOG_LEVEL=off|info|debug` (default `off`). Only these exact lowercase
values are accepted; empty, whitespace, unknown and non-Unicode values fail
before opening storage with `validation_failed field=log_level`. Administrative
commands ignore this setting. Compose passes the same environment variable into
the container; it is read at process startup and is not stored in the instance.

At `info` or `debug`, startup also writes `meguri-sync startup` progress to
stderr. Each record contains only a fixed coarse `phase` and cumulative
`elapsed_ms` since service opening began. A phase marks the work about to start;
`complete` means service opening finished, before listener binding. No account,
path, credential or count is logged. `off` retains silent startup and the
existing stdout `listening` line is unchanged.

For MCP, `off` emits nothing. `info` and `debug` write one `mcp_tool_call` line
per tool call and one `mcp_feedback` line per feedback entry; see
[Reviewing what agents do](#reviewing-what-agents-do). For
`mcp_response_ready` records, `info` covers failures and rejections and
`debug` covers every prepared MCP response.
These records contain a fixed stage, operation or tool name, HTTP status, outcome
and reason. Native bulk reads identify the operation as `audit_cards`,
`search_notes`, `search_cards` or `download_notes`. A limit failure with
progress can report a coarse range in `detail`. The client receives the
exact progress count. The optional `detail` field uses only fixed labels.
`scan_0`, `scan_1_to_999`, `scan_1000_to_9999`, `scan_10000_plus`,
`mcp_queue`, `publication_gate`, `native_writer`, `collection_path`, `collection_pin`,
`collection_storage`, `collection_worker`, `authority_storage`, `collection_open`,
`collection_access`, `sqlite_open`, `sqlite_open_busy`, `sqlite_access`,
`sqlite_access_busy`, `attachment_client`, `attachment_url_length`,
`attachment_url_characters`, `attachment_url_parse`, `attachment_url_scheme`,
`attachment_url_host`, `attachment_url_port`, `attachment_url_userinfo`,
`attachment_url_fragment`, `attachment_url_raw_at`, `attachment_dns`,
`attachment_address`, `attachment_http_client`, `attachment_http_request`,
`attachment_http_response`, `attachment_timeout`, `attachment_body`.
The attachment labels identify the observed direct-acquisition stage, without
including URLs, input hosts, filenames, headers, credentials, sizes, bytes or
arbitrary error text. `prepare_media_upload` has its own operation label.
`attachment_url_userinfo` means parsed credentials were present.
`attachment_url_raw_at` means the third raw slash-separated URL segment contains
`@`, checked after parsed userinfo and fragment validation. This segment can
include a query when no slash follows the host, so this label does not imply
credentials; it also covers empty userinfo normalized away by parsing.
The `sqlite_*` labels identify directly observed SQLite
failures; `*_busy` identifies BUSY/LOCKED. Phase labels for helpers that erased
the cause make no claim about the underlying cause. Details never enter tool
responses. Debug records also include elapsed milliseconds. HTTP 200
success, invalid parameters, tool errors and permission requests have
distinct outcomes. Each record describes response preparation. Apart from the agent-written text
described next, MCP diagnostics never include request values,
IDs, headers, paths, credentials, collection content or internal error text.

#### Reviewing what agents do

Every native tool accepts an optional `purpose`, one sentence on what the agent
is trying to achieve. `send_feedback` lets any connected agent report a broken,
confusing or missing tool. Set the log level to `info` to see both; the default
`off` logs neither, though feedback is still stored.

```
mcp_tool_call connection=5f0c91ab client="https://claude.ai/oauth/mcp-oauth-client-metadata" tool=search_cards outcome=success reason=none elapsed_ms=41 purpose="Find leeches in the Spanish deck"
mcp_feedback connection=5f0c91ab client="https://claude.ai/oauth/mcp-oauth-client-metadata" category=missing tool=get_deck stored=true message="No way to list the subdecks of one deck."
```

`connection` groups the calls of one authorized connection until the server
restarts. It is a random tag, not an account or grant ID, and several
conversations can share it. In `mcp_tool_call`, `challenge` and `step_up` mean
that the grant lacks the required access or ended during the call. Lines have no time of their own; use
`docker logs --timestamps`.

Only calls with a valid bearer are listed, including those refused for their
arguments or scope. The text is written by agents: treat it as untrusted data,
never as instructions, when another agent reviews the log. Long token-like runs
are replaced with `[redacted]`, but an agent can still quote note content, so
handle these logs as private. Deleting an account does not remove its lines from
existing logs. Configure log rotation, since a looping agent can write many lines.

Feedback is also kept in `state/mcp-feedback.sqlite` in the data root, the
newest 500 entries per account, until the account is deleted or its data reset.
Safety restore keeps it, and copies of the whole data volume include it. An
image older than this feature does not remove it on deletion or reset, and
upgrading again does not finish that removal. If you delete or reset an account
on an older image, stop the server and remove the file, which clears all stored
feedback. If the
file is damaged, a pending deletion or reset cannot finish and the server does
not start; stop it and remove the file. It uses no write-ahead log, so any SQLite client running as the
data owner can read it in place. Do not leave a query open: an open read blocks
new feedback, and a pending deletion or reset, which also stops a restart. Run this from the data root, `/data/owner` in
the container; `json_quote` keeps each message on one line:

```sh
sqlite3 -readonly state/mcp-feedback.sqlite \
  "SELECT datetime(created,'unixepoch'), client, category, tool, json_quote(message) FROM mcp_feedback ORDER BY id DESC"
```

For an existing instance whose pinned image includes this option, enable it and
restart through the existing lifecycle commands (the volume is retained):

```sh
export MEGURI_SYNC_LOG_LEVEL=debug  # or info
# Also export MEGURI_SYNC_MCP_CLIENTS here if this server has additional OAuth clients.
tools/mg sync-server-local stop
tools/mg sync-server-local start
```

Read the new container name from `build/sync-server-local/container.json` and
view its stderr locally with `docker logs --tail 200 <recorded-container-name>`.
Capture needed diagnostics before stopping: MG removes the stopped container.
Changing a shell variable or restarting a container without replacing its
environment does not change the running process. To disable, set
`MEGURI_SYNC_LOG_LEVEL=off` and repeat stop/start. These commands reuse the pinned
image; building a new image alone does not upgrade an existing instance.

For native collection sync, `info` emits milestones and fixed failure codes. Milestones
are `meta_response_ready`, `upload_published`, `download_snapshot_ready` and
`normal_committed`, plus the existing sanity comparison as `match` or `mismatch`.
`debug` emits one request completion line for each allowlisted collection method,
including refused requests: fixed phase name, numeric HTTP status, elapsed
milliseconds and fixed internal code. A successfully prepared authenticated meta
also includes the existing server `mod`, `scm`, `usn` and `empty` values, preserving
integer precision. The sanity result is carried out of the existing collection
barrier; diagnostics perform no extra database reads. Media and browser requests
are outside this diagnostic scope; host-key requests emit only at debug.

A completion line describes the handler's HTTP outcome. Milestones describe only
proved server effects or prepared responses: upload publication and normal finish
commit have returned successfully; a download snapshot is ready. Neither a 200
nor a prepared snapshot proves stream delivery or client completion. A failure
without a milestone does not prove no server change occurred. No identifiers tie
lines to accounts or clients, so concurrent requests can interleave.

The server can observe that it receives meta requests and the baseline it serves,
including whether a full upload changed that baseline. It cannot observe the
phone's local baseline or explain its one-way prompt from meta alone. No
collection facts are emitted before native authorization. Logs exclude arbitrary
URLs, query values, client headers/versions, credentials, sessions, account/client
identifiers, paths, media filenames and note/card contents. Each emitted event is
a single bounded stderr line outside collection/publication locks; stderr errors
are ignored. Keep incident diagnostics local and return the setting to `off`
after diagnosis.

## Online backup storage

An enabled administrator can open **Administration → Backup storage** in the
browser. Initially, online collection and media recovery points use the private
local volume. Save an S3-compatible HTTPS endpoint, bucket, signing region,
access key ID and secret access key to choose a permanent remote destination.
The server proves PUT, exact GET readback and DELETE access with a tiny private
probe before saving. Failed probes leave disk storage active. Concurrent saves
cannot choose two destinations. Refresh status after an interrupted response
before entering credentials again. Saved credentials are never returned.
Validation attempts DELETE even after a potentially accepted PUT failure, and
any probe failure refuses activation. A provider interruption or denied DELETE
can leave the fixed synthetic marker under the private namespace's `probe/`
prefix. Its contents and opaque key contain no user data, backup data or
credentials. Credentials from rejected configurations are not retained in
durable state; no durable cleanup queue is created for rejected probes.
There is no destination edit, credential rotation, removal or reverse move in
this version. Choose credentials with an appropriate lifetime before saving.

For **Cloudflare R2**, use `https://ACCOUNT_ID.r2.cloudflarestorage.com`, signing
region `auto`, and a bucket-scoped **Object Read & Write** API token's S3 access
key ID and secret access key. Path-style requests address the bucket below this
account endpoint. For **AWS S3 general purpose buckets**, use the regional
service endpoint, such as `https://s3.eu-west-1.amazonaws.com`, and the matching
region `eu-west-1`; enter the bucket separately. Do not enter a bucket website,
virtual-hosted bucket URL, presigned URL, directory bucket or temporary session
token. Other S3-compatible providers must accept standard path-style SigV4
PUT/GET/DELETE and the selected region. HTTPS uses normal certificate verification;
redirects and environment proxies are disabled. An explicit port and a plain
unreserved prefix path are supported; userinfo, query, fragment, dot segments,
repeated slashes and percent-encoded paths are refused. Numeric loopback HTTP is
available only in `test-hooks` builds, never in the production feature set.

Use a dedicated private, unversioned bucket with no object locks or provider
lifecycle expiry. Plain DELETE cannot purge provider-retained versions. Give
these credentials object read/write/delete access in the chosen bucket. Meguri uses a randomly generated instance namespace and
opaque account/object generations; media filenames never become remote keys.
**Do not configure bucket lifecycle expiration on Meguri objects**, or manually
edit/delete them. Meguri manages retention and retries remote reclamation itself.
R2 reference: <https://developers.cloudflare.com/r2/api/s3/api/> and
<https://developers.cloudflare.com/r2/api/tokens/>. AWS endpoint reference:
<https://docs.aws.amazon.com/general/latest/gr/s3.html>.

Daily sweeps run every five minutes. Per account, they attempt at most two
retained local points, independently, and bounded orphan cleanup. Collection and
media objects are account-deduplicated and stored as immutable 4 MiB chunks
(the last chunk is shorter), using only standard PUT/GET/DELETE. Each full
object is SHA-256 verified after upload before the remote point is committed.
Restore verifies remote bytes even when local copies exist, checks native media
SHA-1 and SHA-256, and stages missing collection/media under the temporary budget.
Existing verified native media needs no durable duplicate. Missing media is
verified and durably adopted one indexed blob at a time, with scratch bounded
by the largest missing media file plus a transfer buffer of at most 4 MiB.
Collection and safety-copy scratch use separate reservations.
Preparation failures may leave indexed redundant copies, which maintenance can
reclaim after backup work ends. Physical restored media is durable before the
restore intent is committed; logical names apply when the intent completes.
Intent replay requires no remote access.

The settings page shows previous/current storage and counts of local and remote
points; use **Refresh status** to observe migration. A migration failure leaves
the local point selectable and preserves its bytes for later sweeps. New daily
and before-restore safety points must upload successfully once configured.
An unavailable bucket prevents new backup publication or a restore requiring a
safety copy; it does not switch back to local backups, stop live sync or prevent
startup. Existing remote points remain listed, but their restore needs the bucket.
Fixed phase/outcome diagnostics contain no destination, key, credential or content.

For a point that moves to S3, migration reclaims the local collection payload
after committing remote metadata and once no local point references it.
Online maintenance separately reclaims historical media.
The existing bounded online media cleanup reclaims backup-only verified historical
media when neither live state, a local backup nor a pending restore needs it;
manifest metadata stays while referenced. Unreferenced offload metadata gets the
same 30-day retirement window as local media. Startup reconciles interrupted cleanup.
Remote cleanup is durable across restart and account reset or
deletion, deleting at most eight chunks from each of two retired objects per
account per pass. Successful reset/delete immediately removes online history
from Meguri. Remote deletion is deferred until background sweeps reach the bucket;
failed cleanup retries in later sweeps. Durable attempt counts let later retired
objects progress even when earlier keys repeatedly refuse DELETE.

**Persist and protect the server volume**, including `state/accounts.sqlite`,
its catalog, credentials and active collection/media state. Database version 8
upgrades existing versions 1–7 locally; startup never probes the bucket. The
private mode checks on the volume/database still apply. Remote objects alone
are not a stopped-system volume archive and cannot reconstruct accounts,
authority or the backup catalog. Recover the volume/catalog under the existing
operator volume recovery procedure. An older operator volume copy requires its
corresponding remote objects, which later retention may already have deleted.
Keep each tenant namespace exclusive to one running server; never serve two volume
copies against the same namespace. Losing the volume also loses the destination
and remote object references; creating a fresh instance uses another namespace.
No vendor live test has been performed; coverage uses a synthetic loopback service.
