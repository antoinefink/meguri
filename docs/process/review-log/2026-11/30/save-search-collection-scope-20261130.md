# Save Search collection scope

Starting commit `95d4dcc3eeb3747b6afbad9a946ea5c1c242692b`.
Scope is `search/filter-tokens` T13 and `browser/config-keys` K7.2.

Save Search converts the query before writing. Cancel or collection
replacement could overtake that read, and the previous writer could
use whichever collection was open when its native call ran. The sheet
now checks its presentation, epoch and generation after conversion.
Core takes the captured generation and submits the write on its original
collection handle. Cancel after dispatch still affects only the sheet.

With the Swift check disabled, the four held-conversion cases dispatched
stale writes after Cancel, collection replacement, an epoch change or a
generation change (`swift-test/20261130T162628Z-43618`). With the native
check disabled, a stale Save Search overwrote a saved search in the
synthetic successor (`core-test/20261130T161659Z-39438`). The corrected
FFI test refused that write, kept the saved value and undo and redo state,
and permitted a current-generation write. All five Browse FFI tests
passed (`core-test/20261130T161850Z-41570`).

The matching Swift bindings and both Debug Rust slices rebuilt together.
The original fixture's mutable capture failed to compile in Swift 6. It
now changes generation by installing a fresh callback. All 42 search-field
tests passed with both checks restored (`swift-test/20261130T162852Z-45826`).
They cover Cancel before and after dispatch and the normal save and replace
paths. The Swift race fixture uses a scripted backend.

The implementation exports are `cleanroom/20261130T160455Z-35184`,
`cleanroom/20261130T161240Z-37644` and `cleanroom/20261130T162351Z-43005`,
from session `s-20261130T160129Z-2da03040`. Independent source review
prompted the fixture's bounded waits. An independent privacy reviewer
classified the complete session record as public. Verified SHA-256
`8150fb4d07fb6491606212ee450254d16915530b32443ba9e883cc54fe369335`.
