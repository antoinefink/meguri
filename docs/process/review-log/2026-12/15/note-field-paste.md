# Paste text into note fields

Started from `14933ae0c1d2ecd9ef42d0a830c8e6e3727ed813`. The user wants to
enter Front and Back, then Add. Keep both editable fields and the native
actions in place. The existing listener cancelled every paste and only
asked the Mac picture importer for a result. Ordinary text had no consumer.

## Scope

Use the plain representation of copied text, including text from formatted
sources. Insert literal text at the selection with field undo, preserving
the source editor's separate rules and the Mac picture path. Full external
formatting, downloads and drops remain outside this repair. No control,
style or screen contract changed. The private design artifact was unavailable,
so the repository workflow, screen contract, design system and rubric supplied
the reference in place of its guide and component pages. No option page,
mock kit or design update was needed.

## Provenance and review

The independent ledger reviewer checked the complete operational record
`s-20261215T070051Z-0736abf1`, including its path and description, and
approved it as public operational metadata. The committed and working SHA-256
both equal `00b9a4ccb8ab380c7e3a086e789c3badba61f14f924688b5214ea0fbf337c5a1`.

Implementation export `cleanroom/20261215T070140Z-15560`. Independent
Antigravity (`agy -p`) identified two cases to fix, bitmap previews of
copied text and image links with no image data. I also checked empty
paste. The insertion helper exits before changing the selection or history.

## Checks

- Base `swift-test/20261215T070148Z-15884` passed all 13 existing
  BrowseFieldEditingTests. With the new tests and original runtime,
  `swift-test/20261215T071020Z-27190` failed all four new tests, including
  both selections, source paste, whitespace and 12 history messages during
  one burst of typing.
- `swift-test/20261215T071057Z-29030` passed 42 tests with the initial
  fix, including a temporary synthetic timing probe. The burst required
  one undo availability update and the flush cloned the live field once.
  Each of ten WKWebViews received 16,383 ASCII bytes across 256 lines
  followed immediately by 120 WebKit insertText commands. The complete
  flushed contents matched in every case. The median synchronous paste
  took 2.5 ms, p95 3 ms. This measures editor work, excluding rendering
  and system keyboard latency. Temporary probe from
  `cleanroom/20261215T070357Z-20756` excluded from the commit.

## Test fixture privacy

After `private/20261215T071149Z-31082` flagged test statements, independent
reviewer `ledger_review` checked both complete files, including all paths,
comments, literals and test inputs. Both contain only public Meguri code and
synthetic fixtures. Verified these exact SHA-256 values before updating the
public artifact map. Staged scan `private/20261215T071304Z-32302` passed.

| Test file | Reviewed SHA-256 for 8662bb4f5 |
| --- | --- |
| `app/MeguriUITests/ReviewEditorRegressionMacUITests.swift` | `6a57ac54396d71d2ae0c86abe197f2c72f393b1ea4463ce69481c560d0256728` |
| `app/Packages/MeguriKit/Tests/AppModelTests/BrowseFieldEditingTests.swift` | `f844c1f5ee8062e44f4f70a80045185fa3b8087b44a3177ae5ae83075c4fc4a9` |

## Follow-up

Filtered export `cleanroom/20261215T071326Z-32679` gives copied text
precedence over a formatted selection's bitmap preview. Only a missing
native image source can fall back to alternate text, using the captured
caret and request. The runtime skips an unnecessary parse, clone and
serialization on the text path.

After full independent review of the revised contents, `ledger_review`
confirmed public source and synthetic data only. Verified and refreshed
the two exact hashes below.

| File | Revised SHA-256 |
| --- | --- |
| `app/Packages/MeguriKit/Tests/AppModelTests/BrowseFieldEditingTests.swift` | `6787a3c32ee277794212386ab783d0aba9e401764770805cc4c148272176bb80` |
| `app/Packages/MeguriKit/Sources/Features/Editor/FieldEditorHost.swift` | `561d9ae28fbe65f47f706dfed98ada322ad7960faef47e3da694901e8f065224` |

- `swift-test/20261215T071733Z-37452` passed 46 tests, including the
  same temporary probe and both image persistence cases in a synthetic
  collection. Median and p95 synchronous paste were both 2 ms. The
  p95 for 100 twelve-character batch averages was 0.25 ms per character.
  Each complete draft matched after flush.
- `ui-test/20261215T071225Z-31574` passed real Mac ⌘V in Front and Back,
  immediate typing and Add. The Browse bitmap case found the image but
  sampled a white pixel in its screenshot. A prior failure of this case
  on master is recorded in the [Browse review](../07/browse-native-table-20261207.md).
- The isolated bitmap screenshot test failed at line 287 with a white
  pixel in `ui-test/20261215T071828Z-39642`. The identical assertion
  failed with the same white sample in `ui-test/20261215T072111Z-42824`
  after reversing only the branch's app changes and verifying that all
  of `app/` matched `14933ae0c`. Both saved crops were white. The image
  appeared in the accessibility tree. Visual verification of that Browse
  thumbnail remains open. The original assertion is unchanged.

## Bitmap with an empty text representation

The second Antigravity review found that an empty text representation
and ancillary HTML could prevent the runtime from asking for a bitmap.
Export `cleanroom/20261215T072053Z-42474` keeps the native path when the
bitmap has no meaningful text. Added empty and whitespace-only cases.
The staged privacy scan after the previous review passed in
`private/20261215T072042Z-42101`. Independent reviewer `ledger_review`
checked the complete final `BrowseFieldEditingTests.swift` again, including
the new synthetic cases. Verified the public file at SHA-256
`dd3f8bf58381917ba8addccf601cf8d6fdcfa4769c64f09d08f7b4861e544125`.

Antigravity confirmed the fix in a final incremental review. The final
focused run `swift-test/20261215T072239Z-45196` passed 45 tests with no
skips. This includes the actual editor, both clipboard variants with
blank text and both collection image persistence cases. The temporary
timing probe was removed. PR 337 uses hosted Linux similarity, with
focused checks here and the existing full-gate status left unchanged.

Final Mac VM run `ui-test/20261215T072401Z-47410` passed real ⌘V in
Front and Back, immediate typing, Add and the next blank draft.
