# Cumulative Swift fixtures

The MeguriKit gate on `40fb870e20954e07711919cf6e63eab1599167ad`, against
`981cea5ef74035816f02ab29b3ec8e300912f40f`, ran 1,283 tests and found two
failures. See `gate/20261130T191936Z-76278` and
`swift-test/20261130T191938Z-76933`.

- The Settings visibility case failed again alone
  (`swift-test/20261130T193326Z-86481`). N11.4 puts Backups after Collection
  on Mac and touch. Both exact ordered lists now expect it. They still
  check that Anki Server is hidden and Integrations is Mac-only.
- The Deck Import progress test passed by itself. A separate task starts
  the 30 ms reveal delay. The previous test checked after a fixed elapsed
  time. It now waits up to five seconds for sheet presentation. It still
  checks immediate suppression, visible progress during inspection, and
  the final options state.

The repaired cases and adjacent tests passed 58/58 on the working tree
in `swift-test/20261130T193911Z-92862`. A clean MeguriKit package run and
the broader integration gate remain pending. The separate synthetic
VNC teardown failure is tracked in the [verification register](../../../verification-status.md).

Independent source and public-content review by
`cumulative_swift_failure_triage` approved the filtered patch
`f1faaeddf558137f85f83c0020430dbef1dca8b677fa2c7b5c2ddbad277d1cea`
and session record
`79ceb91952d60afea8d0d875be1f84517d69fab95e3891f2ed041056b47b5299`.
The patch was exported by `cleanroom/20261130T193656Z-91324`.
