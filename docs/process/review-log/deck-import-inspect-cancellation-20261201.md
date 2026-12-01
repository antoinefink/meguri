# Honor Cancel after deck package inspection settles

A deck package inspection can end while the options read is still
pending. During that wait, Cancel marks the import as cancelled. An
already completed inspection can still return its error when asked for
its result. The old model could show that error after Cancel.

The current inspection now finishes silently after an accepted Cancel.
It closes any returned session before it releases the source file.

The synthetic test keeps the options read open while the inspection
returns an unreadable-file refusal. It presses Cancel through the model
while the progress sheet is visible. The test on the original code
failed the checks for dismissal, clearing the refusal and releasing the
source in `swift-test/20261201T072358Z-7992`.

The filtered patch `cleanroom/20261201T072151Z-6878` has SHA-256
`21a7181604a9191f05eb03535ab15d30c287a70b12bae9c81f181dd2c62f5348`.
The implementer record diff has SHA-256
`f8b6a6778e10f816e784f383005dec07e57afe4ad33d19ada589fc17c35e6586`.
