# README gallery privacy receipt — 2026-12-03

PR #306's whole-file public-artifact admission covers `README.md` at SHA-256
`5a77c1ce66a5841f79be8d51982688c4ec318a248dce3314a2bb58240d231b80`.

A separate, read-only Codex cleanroom invocation by a non-author reviewer
decoded and computed SHA-256 for the complete final README candidate, supplied
as separate authorized task input because the root `README.md` is outside the
filtered source view. The run `20261203T160747Z-15316` used review session
`s-20261203T155955Z-a946dbcf` and filtered source commit
`735b3a5a40a6ce5e6230136c84327cfd3b014eb7`, identifying the workspace used to
check paths. The runner requires an implementer or fixer session record for
this review.

Decision from the run's `codex.out`

> ACCEPT — complete decoded `README.md` reviewed. No privacy issue introduced by the Markdown. All seven image paths exist, and image links match their `src` paths. Checkout unchanged; images not reopened.
>
> SHA-256: `5a77c1ce66a5841f79be8d51982688c4ec318a248dce3314a2bb58240d231b80`

The digest in the final report binds the acceptance to the exact published bytes.

The coordinator independently confirmed the exact `README.md` SHA-256 above
on the checkout. The images are separate files checked independently by the
privacy scan; the README pin covers only the Markdown. The previous renderer
and visual pass are separate from this receipt.
