# Comment lines in the Note Types template editor

The unit starts at `823b4535ca457b53bb269358f69c6eb304dacacc`.
[W6](../../../../../specs/notetypes/workspace.md#w6-the-template-editor) covers the stored
template text and the Command-Slash edit.

The editor finds the selected line range in UTF-16. The old helper split
that block at LF. An internal CR could therefore put text from two lines in
one comment, and a final CR could move the caret beyond the line body.

The helper now reads each line's content and separator using the same
Foundation line boundaries as the selection. It applies the existing
indentation and comment rules to the content and appends the exact
separator. The caret ends at the last rewritten body. Both native
coordinators call this helper.

## Verification

The clean baseline `swift-test/20261201T025157Z-57699` passed the existing
LF and CRLF cases on the T9 checkout. This run built the Debug Core
framework slices for macOS and iOS simulator and compiled the Swift
packages.

In the test-only control `swift-test/20261201T030621Z-65580`, the prior
helper put both CR-separated HTML lines inside one comment. It returned
UTF-16 caret 22 where the independently wrapped lines need caret 30.
In the mixed CSS case it attached the blank CR line to the next comment
and returned caret 37 where the line ends at 36.

The regression applies and reverses the edit and verifies the exact UTF-8
bytes, selected UTF-16 range and caret for HTML and CSS. It covers mixed
line endings, an emoji, a blank line, the exclusive selection endpoint,
and empty ranges at the end of the document. Exact passing checks are
recorded on the pull request.
