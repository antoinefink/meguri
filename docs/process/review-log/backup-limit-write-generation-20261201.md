# Bind backup limit edits to the collection

A backup limit edit could reach Core after its collection had been
replaced. The old handler looked up the current collection when the
write started. Swift's later check protected the form after the write.

The edit now passes the generation captured when the coordinator accepts
it. Core checks that generation and uses the resulting collection
handle for the write. When Core refuses an older edit, the form keeps its
display and notice until it receives the replacement event.

The Rust control records the first generation, restores an archive and
delivers the delayed edit. With the old lookup, the restored collection's
weekly limit changed from 17 to 4 in `core-test/20261130T234401Z-18797`.
The repair refuses the edit and preserves the whole stored settings row.
A write for the new generation updates only the weekly limit. A repeat
keeps the row intact. All 20 selected Rust maintenance tests passed in
`core-test/20261130T234444Z-21216`.

The filtered export `cleanroom/20261130T233738Z-16626` has SHA-256
`8a7a2184d6570d94115cd37955524eaace1e5201b8986d713ebd2255c817686b`.
The corresponding implementer record has SHA-256
`beb929a321401d57d1bdc34f5cc2eb4548439a2fb8598ef370316f90ab229920`.
