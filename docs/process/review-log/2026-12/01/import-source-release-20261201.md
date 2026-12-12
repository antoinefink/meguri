# Release delivered collection copies

An imported collection can dismiss its sheet while the app still
finishes setup. The sheet observer leaves the source hold in place
while import or recovery is active. The completion path used to leave
that hold in place after success, so a delivered copy could remain in
Files.

Normal confirmation and Continue Recovery now release the source hold
after the host is ready. Both paths check the revision that owns the
input. An incomplete recovery still keeps the source.

The tests deliver the sheet notification during real host setup using
synthetic inputs. With the original handler, normal completion left
the delivered copy present and successful recovery left its hold open
in `swift-test/20261130T231250Z-98594`. The repaired controls check
one release, the original's bytes, and the retained safety backup.
The reopen-required case keeps its source and recovery evidence.

The filtered export `cleanroom/20261130T231002Z-95334` has SHA-256
`e2015482e93d8a8e3c3cc4d1280cfd0b396f2ea7696bbfd631613508004963c9`.
The corresponding implementer record has SHA-256
`93d567f0fa4f2939629c9f1756f1e05cc00c1f96531f012d9ad92a19e029e6aa`.

Both repaired controls passed alongside the startup tests. The Swift
run passed 146 methods in `swift-test/20261130T231403Z-2002`.
