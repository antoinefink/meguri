# Which collection to keep

Started 2027-01-02 at `a57e37f144002f35fe4ea86aa2753363f7198fb6`. The user saw two identical lists of edits after a server change and no server date. [N15.3](../../../../design/native-interface-contract.md#n153-which-collection-to-keep) keeps both Keep actions, their consequences, Cancel and the backup and media warning visible. Totals stay in the disclosure.

The server can change the schema after a shared sync. In that case the comparison still protects both versions. Showing them once lets the person distinguish two versions of one item from two unrelated edits with the same totals. Later edit times describe the paired items alone. The server advances its collection modification time when serving a snapshot (`server/src/protocol/full.rs`), so the sheet uses recorded edits and reviews instead.

## Evidence

- Original comparison suite passed 11 tests in Docker, `core-test/20270102T091445Z-9444`.
- Antigravity read both complete session records and paths and confirmed public operational metadata. SHA-256 for `s-20270102T091317Z-dcf94466.json` is `f407e33db9e3c70e0fa784d68780417e410cde2c865ee7a7bf701492a600dd30` and for `s-20270102T091524Z-6201c3f4.json` is `ed457cbffc3c67bfa435e1ad1f316ad6449a04d69f3846ee752fef0326184ebe`.
- Antigravity independently reviewed the full public spec `specs/sync/status-strings.md` at SHA-256 `550606231bd20bf6ab5abe144b11c1db8e5c3d96c65db289e1d9b07badae59ce`. The hook flagged changed bytes. The admission covers only this digest.
- The [integration register](../../../verification-status.md) still records inherited failures. Focused verification does not establish full gate or design acceptance.
