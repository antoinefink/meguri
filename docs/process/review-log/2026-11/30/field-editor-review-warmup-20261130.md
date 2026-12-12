# FieldEditor Study fixture

Starting commit `5e919e8824d44681b85586ea13ac87c1259140ff`.
Scope is the durable Add-to-Study test for `editor/add-flow` A7 and
`sched/review-session` C1.

The test installed its fake review surface after collection startup and
foreground resume. By then warmup had retained a real WebKit pair. Study
can take those pages even when the review document is still loading. The
test fixture has no window for those pages. An earlier [isolated
trace](../26/mac-note-opening-focus-20261126.md) located the stall in
`ReviewCoordinator.start` after the note was saved.

An isolated baseline at `981cea5ef` started the case and stalled
(`swift-test/20261130T113820Z-19059`). A temporary assertion on the new
base showed a real, unloaded pair immediately before Study, after the
first durable save (`swift-test/20261130T141548Z-55992`). The assertion
and stage logs were removed after the diagnostic.

The fixture now installs the fake before startup. The original test
passed in 1.359 seconds with its original assertions, real editor and
Core writes (`swift-test/20261130T141833Z-58857`). It still compares the
exact first card presented in Study with the durable Add record.

The diagnostic and fix were exported by
`cleanroom/20261130T141445Z-54984` and `cleanroom/20261130T141648Z-58046`
from fixer session `s-20261130T141423Z-6789b40c`. The FieldEditor reviewer
classified the complete session record as public. Verified SHA-256
`9c8395f8927f560bc8107e7935b73004898f1e05b5652c0cc14a765fd2554acf`.
