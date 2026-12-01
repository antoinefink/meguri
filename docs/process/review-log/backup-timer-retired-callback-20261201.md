# Skip retired backup timer callbacks

A backup timer could fire, wait behind an earlier maintenance call, and
check for backups after Core had moved or cleared its deadline. The old
callback lost the timer's revision after it started waiting. It could also
start registering after a collection change.

The callback registers its maintenance task before returning. After that
task waits for its predecessor, it checks that the original timer revision
is current before calling the service. A valid timer still uses the
service's returned deadline. Core still decides when a backup is due.

The synthetic test holds Opened inside the service, fires the timer, then
rearms it, pauses it or replaces the collection. It checks which calls and
refreshes run, then fires the current timer and checks its new deadline.
All three cases passed in `swift-test/20261201T064807Z-88226`.

The filtered patch `cleanroom/20261201T063958Z-84970` has SHA-256
`356d098433dec9ed3fb782c57324d613eec17155267a9088724db84822ad497a`.
The implementer record diff has SHA-256
`9e80976e6e577c4a2ee4d9fbe18618cce0bd727107072db513aed4675b1f5c4c`.
