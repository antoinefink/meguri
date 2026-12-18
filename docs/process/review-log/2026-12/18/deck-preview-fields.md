# Deck Preview field spacing

Unit `deck-preview-fields` started on 2026-12-18 at
`0497e852930a8c6e1407b617c0d706229d775e20`.

The inspector helps someone decide whether to import a deck. Keep the
selected card and Import available (N33). Each field has a one-line plain
text value (D4). The card itself keeps its template and styling (D5).

## Reproduction and scope

The inspector used the same conversion as search. It removed paragraph tags
and styled divisions without a separator. With a synthetic deck, the new
package test failed on the original code with `First.Second.` instead of
`First. Second.` in `core-test/20261218T065218Z-38053`. The six existing
preview tests had passed in `core-test/20261218T064739Z-31168`.

Keep the change local to the selected note. Leave search, sort, rendering,
stored fields and imports alone. Do not guess missing words from whitespace.

## Review

- Implementer `s-20261218T064630Z-30c25645` produced the initial patch.
- Fixer `s-20261218T065048Z-6fb9cca4` corrected the draft sort assertion
  to use the saved sort field before converting it for display.
- Antigravity flagged possible lost text around comments and scripts and
  extra spaces around blocks. Fixer `s-20261218T065322Z-d701f769` addressed
  these cases.
- Antigravity confirmed that the first three complete session records,
  including their paths, contained only public operational metadata.
  Verified SHA-256 values in session order.
  - `21800a35ed83cbef7e897ac0a6ed4d23b7b6e03dcceed31cfa5ea6f9a349280b`
  - `645608cba51cebe7c8af0ea11573925f7926977947f3ac146f2ccfaff4e9c2d9`
  - `d3c65217eb71628a96c2010bc6c9779f15f0bb5e0efe81662e726669f2ee1876`
- Four package integration tests passed in `core-test/20261218T065605Z-43910`.
  Follow-up review found that repeated unclosed tags could scan the same
  input many times. Fixer `s-20261218T065642Z-415f6be1` bounded the scan
  and added a regression case. Session SHA-256
  `15121914de8ac0b918cc9a4cd36a6fee7cc9bc6276564fd54d31c350db527cdc`.
- Antigravity confirmed the last complete record contained only public
  operational metadata. Its final code review found no blocking issues.

## Verification

- Staged source privacy scan passed in `private/20261218T065808Z-46264`.
  Session and trailer checks passed in `static-checks/20261218T065825Z-46767`.
- Hosted CI covers similarity and the broader Rust suite. See the
  [verification register](../../../verification-status.md) for inherited
  failures. These focused results leave the full batch gate outstanding.
- All eight preview unit and integration tests passed in
  `core-test/20261218T065753Z-45583`, including malformed markup.
