# Receive mined sentences on macOS

The user wants to choose Anki in Migaku and save a sentence to the open Meguri collection. They approved limiting the first release to mining. The published Chrome extension (1.32.2.0) names localhost port 44432, the availability check, the connection WebSocket and the receive route documented in `specs/servers/migaku-protocol.md`. A JSON action listener alone cannot serve this client.

## Deliver the mining path

1. Add a Mac-only Integrations section in the native Settings sidebar. Independent, initially off controls enable Migaku on 44432 and AnkiConnect on 8765. Either, neither, or both can listen. Persist each selection, show each listener's actual status or port conflict, and share the destination deck and note type. Use native Form controls. The latest user decision is recorded in `servers/migaku-protocol#P1.1`.
2. Implement the mining subset of the public Meguri contracts in `specs/servers/{host-security,migaku-protocol,migaku-receive,migaku-routing}.md`. Serve the extension handshake, availability check, preflight and receive on loopback. Validate Host and origin before dispatch, bound requests and close connections when disabled. Use actual collection availability. Support the AnkiConnect root envelope for version, destination discovery and adding a note as a compatible subset on the same port.
3. Use existing collection operations to add a note and generate its cards. Use the selected destination, infer fields for imported note types, support ordinary front/back fields, and preserve the sentence, translation and mapped audio or image attachments. Errors must reach the caller and must not create partial notes or silently drop mapped media. Respect collection switches, duplicate retries and synchronization. Advanced routing, import into Migaku Memory and general collection management are outside this first version.
4. Exercise the extension's wire exchange using a synthetic collection, including a mined note with media, duplicate delivery, an unavailable collection, disabling the listener and an untrusted origin. Inspect the built Settings screen with the VM snapshot job. Include the resulting screenshot and the exact scope of verified behavior in the pull request.

Implementation and independent review run in the filtered project cleanroom. The coordinator applies the resulting patches, runs focused MG jobs, and records their receipts and the hosted checks on the open PR.

## Receive rejection diagnostics

The macOS receiver's terminal failures for enabled `POST /receive` requests
use the app's unified-log subsystem and category `Migaku`, at notice level
(error for unexpected internal failures). This supplements
`servers/migaku-receive#P19` without changing replies or write behavior.
The diagnostic model contains only closed stage/reason labels, the allowlisted
attachment kind (`sentenceAudio`, `wordAudio`, `images`), a 1-based position
bounded by the existing 256-item limit, and a closed input-kind label (`http`,
`https`, `blob`, `file`, `data`, `missing`, `other`). Malformed `data:` inputs
still classify as `data`. Absent metadata uses fixed sentinels.

Privacy invariant: no request or response body, caller-supplied string, error
description, link, hostname, path, ID, field content, filename or media bytes
enters this diagnostic. Successful receives, probes and root AnkiConnect
requests emit no receive rejection event. Transport refusals before receiver
handling remain outside its scope. Native verification and independent review
belong to the coordinator's handoff checks.
