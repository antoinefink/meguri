# Backup limit retry error

The Backups form could keep showing a save error after a later limit
edit succeeded. It now clears the limit error when the service confirms
the write for the same owner, generation and revision. Create and
restore errors carry their own work type. List errors use a separate
field.

The regression holds a limit read and write, refuses the write, and
then tries the already-saved value. That no-op keeps the error. A
later write succeeds and preserves the monthly value read from the
service. With the original handler, the service saved the new limit
and the error remained in `swift-test/20261130T220409Z-15261`.

A separate case checks that a successful limit edit preserves an
existing create failure.

The working-tree backup run passed 26 test methods in
`swift-test/20261130T220504Z-17303`. It included both controls,
the held-read and generation cases, and the coordinator tests.

An independent Codex review checked both complete files and the role
record. The filtered export `cleanroom/20261130T220155Z-13315` has SHA-256
`dafd034bac84c1b913709c7610ad9ca4858480457d50bba9a1a929a9034ad998`.
The corresponding role record has SHA-256
`f7b1c3e543b1fa7a4ed558a1106562d927d48f7f83b6919096334dc15b658a84`.
