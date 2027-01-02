# Which collection to keep

Started 2027-01-02 at `a57e37f144002f35fe4ea86aa2753363f7198fb6`. The user saw two identical lists of edits after a server change and no server date. [N15.3](../../../../design/native-interface-contract.md#n153-which-collection-to-keep) keeps both Keep actions, their consequences, Cancel and the backup and media warning visible. Totals stay in the disclosure.

The server can change the schema after a shared sync. In that case the comparison still protects both versions. Showing them once lets the person distinguish two versions of one item from two unrelated edits with the same totals. Later edit times describe the paired items alone. The server advances its collection modification time when serving a snapshot (`server/src/protocol/full.rs`), so the sheet uses recorded edits and reviews instead.

## Evidence

- Original comparison suite passed 11 tests in Docker, `core-test/20270102T091445Z-9444`.
- Antigravity read both complete session records and paths and confirmed public operational metadata. SHA-256 for `s-20270102T091317Z-dcf94466.json` is `f407e33db9e3c70e0fa784d68780417e410cde2c865ee7a7bf701492a600dd30` and for `s-20270102T091524Z-6201c3f4.json` is `ed457cbffc3c67bfa435e1ad1f316ad6449a04d69f3846ee752fef0326184ebe`.
- Antigravity independently reviewed the full public spec `specs/sync/status-strings.md` at SHA-256 `550606231bd20bf6ab5abe144b11c1db8e5c3d96c65db289e1d9b07badae59ce`. The hook flagged changed bytes. The admission covers only this digest.
- The [integration register](../../../verification-status.md) still records inherited failures. Focused verification does not establish full gate or design acceptance.

## Implementation and review

The filtered implementation (`cleanroom/20270102T091424Z-8592`) and refinement (`cleanroom/20270102T092403Z-21375`) use synthetic collections. No device collection or live sync operation was needed.

Antigravity flagged the scope of replacement, mixed losses, empty checkmarks when settings differ, technical wording, wrapping, ambiguous deck names and the review-only date fallback. The sheet now says keeping one collection replaces the other. It names additional losses by side and hides misleading empty lists. A shared note gets deck context only when the first cards agree on deck identity and name. The counts fallback distinguishes a last review from a known collection change.

Antigravity independently reviewed the complete public contents and paths of the following files. The staged scan passed (`private/20270102T093112Z-28606`). No new exemption was needed for these files.

| File | SHA-256 |
| --- | --- |
| `core/crates/meguri-ffi/src/provider_bootstrap.rs` | `7d8133c3b2f57b7d78cd7ed7507ae05cd360faa3bf6ca74ecd2220cd87e54263` |
| `app/Packages/MeguriCore/Sources/CoreBridge/Sync/ProviderBootstrapService.swift` | `7cce0886bb6605bcc28ed280aa58a2c9be2bb7fa63a32d1ae0256ac15f19d921` |
| `app/Packages/MeguriKit/Sources/AppModel/Sync/Resources/Sync.xcstrings` | `625ce33d9f55b2918e3e02ee1be856a85c6441c84381e7bd51b2949fab0187b1` |

## Focused checks

- Docker comparison and setup suites passed 68 tests on the first revision (`core-test/20270102T092432Z-22100`) and 71 after refinement (`core-test/20270102T093103Z-27127`). The server schema example shows 27 notes and one note type once. A download stamp far in the future has no effect. Equal counts with unrelated ids stay separate.
- Swift baseline passed 5 tests (`swift-test/20270102T091722Z-12053`). The three bridge mapping tests passed (`swift-test/20270102T092751Z-23631`). The bridge did not change in refinement.
- All six static checks passed on `eadff09eb` (`static-checks/20270102T093150Z-29140`). [PR #415](https://github.com/antoinefink/meguri/pull/415) carries the hosted similarity check and CI results.
- Swift choice, setup and catalog tests passed 29 cases (`swift-test/20270102T093102Z-26598`). The iPhone VM passed all nine steps with zero hierarchy issues (`drive/20270102T093757Z-31564`). I inspected the synthetic 27-note sheet built from `eadff09eb`. The two times, single list and replacement warnings are legible. The build logged an unrelated existing actor isolation warning in `OcclusionNoteEditor.swift` at line 459.

## Follow-up

Antigravity's next review found two remaining issues. A single named deck might hold only some of the notes, and the settings warning could say “also” without a preceding loss. The final patch (`cleanroom/20270102T093914Z-34273`) keeps a partial deck count, fixes the settings sentence and labels a later review in the fallback. Antigravity reviewed the fixes and found no regression. The final Docker selection passed all 72 tests (`core-test/20270102T094048Z-35978`).

The final Swift selection passed all 30 cases (`swift-test/20270102T094201Z-37476`).

## Expanded counts

The iPad and Mac previews passed nine steps each (`drive/20270102T094325Z-39972`, `drive/20270102T094528Z-44000`). A separate iPhone check exposed the same identifier on 15 elements when counts opened (`drive/20270102T094812Z-47927`). Each row repeated three times. Moving the identifier to the label duplicated it on the text and button (`095025Z-51633`). Grouping the grid fixed the repeated values but left two elements with the same identifier (`095300Z-55633`).

The final change (`cleanroom/20270102T095438Z-59191`) keeps the grid outside the native disclosure's hit area. Each row exposes both named values on its leading text. Antigravity reviewed the iterations and found no blocking issue in the final patch. The iPhone passed ten steps with rotation (`drive/20270102T095551Z-59679`). The Mac driver missed the triangle by clicking the middle of the label (`095711Z-63224`). Clicking the triangle passed nine steps including the unavailable comparison (`drive/20270102T095945Z-69198`). The expanded accessibility trees on both platforms expose all four rows once, each with both values. An unrelated Xcode permission prompt partly covered the Mac capture. No permissions changed.

The private design artifact was unavailable. The repository design sources and native renders supplied the reference. Artifact reads, use of its mock kit and updates to it were skipped.

On iPad the disclosure was below the visible sheet (`095827Z-66076`). Scrolling to it first passed ten steps, including checks that the totals appeared on opening and disappeared on closing (`drive/20270102T100052Z-71934`).
