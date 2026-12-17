# Sync destination policy

The unit starts at `dc8126314919e8303bcb0ab122fdfea0dde90a1b`.
The owner requested a block on the official hosted service in every build.
The [sync reports](https://forums.ankiweb.net/t/media-sync-fails-with-error-sending-request-for-url-while-collection-sync-succeeds/71070)
include numbered hosts. L1 covers the whole domain on DNS label boundaries.
This is a hostname policy. It cannot identify a third-party relay using another domain.

## Implementation and review

- Filtered implementation runs `20261217T124958Z-25698` and `20261217T125207Z-27051` produced the changes in `31e9b04fb`. The no-feature library compares a digest so the binary scan remains unchanged.
- Antigravity reviewed the diff and raised potential alternate clients and shared stand-in state. The provider and manual-transfer paths both use the same endpoint parser. Automatic HTTP redirects are disabled, the app's reachability delegate refuses redirects, and a saved binding must pass endpoint validation before it can report ready. Nextest runs each test in its own process as required by the sync crate.
- Independent read-only review `20261217T125641Z-29380` found no blockers. The follow-up exercises a local stub returning a numbered service host in a 308 response and checks the native provider parser.
- No live sync service was used. The tests use local stubs and parse constructed names. The legacy settings remain hidden.

## Focused evidence

The baseline selection passed 100 tests in `core-test/20261217T125021Z-26369`.
The broader selection passed 178 tests in `core-test/20261217T125343Z-27740`.
Clippy, layering and the no-feature binary scan passed in `core-lint/20261217T125418Z-28116`.
The initial staged privacy scan and static checks passed. The PR carries the final static, privacy and hosted similarity results.
The inherited full-gate status is unchanged.

The follow-up from `20261217T125756Z-31277` passed the same 178 tests in
`core-test/20261217T125845Z-31705`, including the local 308 case.
Antigravity found no blockers in the test follow-up. The native provider maps all invalid endpoints to a storage error, so the adjacent parser assertion checks the precise rule.
