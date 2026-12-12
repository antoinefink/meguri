# Find Troubleshooting in Mac Settings

Starting commit `e40843743038a4796b22da391e0b9d3980547237`.
The Settings search follows R111 and N11.4.

The Account & Sync sidebar filter now uses the localized Troubleshooting
label that appears in the section. Searching by the displayed name can
find the section and open that destination.

The native regression opens the real Mac Settings window on a synthetic
fixture. It selects Collection, enters Troubleshooting and checks that
Collection disappears. The old keyword set leaves Account & Sync out of
the results and fails at its sidebar row
(`ui-test/20261130T191345Z-68687`). The fixed run also opens
Troubleshooting and checks its Replace Device button.

The filtered implementation used session `s-20261130T191052Z-0238bd6f`.
A separate read-only review classified the complete export and session
record as public. The export `cleanroom/20261130T191111Z-67101` has
SHA-256 `95a8e158cd542051efdf2320e474223a02486c8cf290797e230ec470cafefb7f`.
The session record has SHA-256
`8cac65ed8c897fbad069b62ec77549e9c73546676b2907edb6a7a784928c8893`.
