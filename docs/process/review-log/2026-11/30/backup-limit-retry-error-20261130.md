# Backup limit retry error

The Backups form could keep showing a save error after a later limit
edit succeeded. It now clears the limit error when the service confirms
a write to the failed field for the same owner, generation and revision.
Create and restore errors carry their own work type. List errors use a
separate field.

The regression holds a limit read and write, refuses the weekly write,
and then tries the already-saved value. That no-op keeps the error.
With the original handler, the service saved the retry and the error
remained in `swift-test/20261130T220409Z-15261`.

Review found that the first correction removed the weekly notice when
a daily write succeeded. The extended control confirmed that result in
`swift-test/20261130T222101Z-37568`. It now reads back both successful
writes. The daily write must leave the notice visible and retain the
previous weekly value. The later weekly write must dismiss the notice
and retain the new daily value. Both preserve the monthly value read
from the service. A separate case checks that a successful limit edit
preserves an existing create failure.

An independent Codex review checked both complete files and the role
records. The original filtered export `cleanroom/20261130T220155Z-13315`
has SHA-256 `dafd034bac84c1b913709c7610ad9ca4858480457d50bba9a1a929a9034ad998`.
The original record has SHA-256
`f7b1c3e543b1fa7a4ed558a1106562d927d48f7f83b6919096334dc15b658a84`.
SHA-256 for `cleanroom/20261130T221659Z-36046`
`aa1beb48e9998fd5051f54de0a9cf3e91910f47507d6715de36d5427b279c353`.
The fixer record has SHA-256
`b528c8cd38adfa72d683ac6612ff51d4da9b5cc5045b27c06201b29c3e84a81a`.

All 26 tests across four suites passed in
`swift-test/20261130T222204Z-40070`. That run covered both write controls,
the held-read and generation cases, and the coordinator tests.
