# Cloudflare provider verification fixer

Filtered fixer session, 2026-12-17. `roles/fixer.md` is absent in this source
view; `roles/implementer.md` explicitly supplies the fixer rules. No forbidden
sources, builds, tests, commits or network services were accessed or run.
The seed's 29 passing negative preflights are inherited evidence only.

Fixed opaque request/response forwarding, both provider response headers,
non-redirect error status delivery, bounded framing, TLS readiness and absolute
deadlines. Added explicit Python/OpenSSL image dependencies and an opt-in
`cloudflare-provider --proxy-selftest`: real TLS exchanges with a local synthetic
mock in Docker with networking disabled. It mounts no credentials or collections.
Removed local workerd admission/options. Registered the manual utility, renamed
the new guide to `tools/cloudflare-provider/verification.md`, and added sanitized
phase/status/error diagnostics. Existing phase helpers and Rust clients remain
unchanged. One source consistency pass; execution remains unverified.

Integrator: review complete exported contents, run both explicit self-tests,
then the six-phase check against a newly provisioned disposable remote account.
Independent privacy/provenance/similarity review and deployment identity evidence
remain required. The inherited integration gate is failed; this change adds no
acceptance or waiver.

## Integration

The proxy now passes the original size and concurrency headers. Docker proof
20261217T142441Z-12401 passed all 25 checks. Preflight 20261217T142440Z-12411
passed 29. Antigravity's earlier review raised a readiness race and unsafe
retention of private evidence. The revised job removes the local workerd path
and restricts the remote run to a one-use synthetic account.

Independent reviewer repo classified the complete path and contents of
tools/cloudflare-provider/verification.md as public, including placeholders,
literals and synthetic credential generation. Verified SHA-256
ed12b1edd927ace3e0f9d6b8c70b1d34fef92dd407ac1fa126947495b8051382.
The session records were also reviewed by repo. Their verified digests are
c9d8dd1747c5e45380a9de3a9231174c170bff61f5d21da0c144a996c3dc4248
and f9811f96594d5a01d01adf9946e94dd9fa44efdec306b15d4134165b19d0d143
in implementation order. Only public operational information appears.
