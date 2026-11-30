# Delayed collection replacement

AppModel can adopt a restore's Ready snapshot before it consumes
the queued replacement event. A replacement from an older
generation could then rewind AppModel, clear the deck list, disable
Browse and invalidate Statistics for the wrong collection.

AppModel checks the replacement generation before handing the event
to any of its consumers. It still processes a replacement for the
current generation. That event can follow its own Ready snapshot
and still needs to invalidate Statistics.

The regression performs two real restores on a synthetic collection.
It captures both replacement events from Core. After the second
restore reaches Ready, it delivers the first restore's event again
and checks the resulting state before any further asynchronous work.
On the original handler, the owner went from generation 3 to 2,
lost the deck list and Browse access, and invalidated Statistics in
`swift-test/20261130T224658Z-57380`. The control also delivers the
second restore's event and checks that Statistics receives it.

The filtered export `cleanroom/20261130T224442Z-55601` has SHA-256
`d77cd28eb570bea71059e637e767f3fd9168f7c618a1501480313e3d9c4d5627`.
The corresponding implementer record has SHA-256
`a86924e7b42b06d661e6cb051976b2a52273016a845478fbff81197c43b1b507`.

The repaired test and its adjacent startup and backup suites passed.
The Swift run passed all 171 methods in
`swift-test/20261130T224802Z-59438`.
