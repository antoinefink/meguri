# Custom Study continuity on the source deck

The implementation follows `decks/filtered-study#F5.1` and F6.
Refreshing counts used to remove Custom Study and move Activity.
Keep the last verified settings during the same visit until a successful
read replaces them, including when there are no longer active settings.
A failed read offers Try Again. A cancelled or superseded read cannot
overwrite a newer result.

## Independent review

Initial filtered run `cleanroom/20261214T070501Z-64830`.
Independent `agy -p` review identified unresponsive retained buttons,
an unnecessary read behind review and lost continuity during a pending
selection. The revised patch from `cleanroom/20261214T071956Z-78718`
ties actions to the rendered receipt and page visit. Edit checks freshly
loaded defaults. Clear goes through the writer's existing token check.
Tests suspend the reads and change the receipt between rendering and a tap.

## Checks

The [companion review note](stale-review-save.md) records shared session,
privacy and full-gate scope. No controls or design tokens were restyled.
The design artifact tool was unavailable. The repository design brief,
workflow, native screen contracts and motion rubric supplied the reference
in place of the artifact guide and component reads. No option page or
mock kit was needed. No shared component or pattern changed.

Implementation base `868b7136db79421249d517c26ac5b17896927c3d`.
The deck commit follows `9cfe6cebb25a653f703923707ef46d519a9cc1b0`.
A second independent `agy -p` review identified a stale failure message
if a deck became filtered during a read. The correction in
`cleanroom/20261214T073718Z-90756` limits the retry action to a normal source.
Final `agy -p` review cleared the change. The spy captures both its value
and error before waiting. Invalidation clears the error and the prior settings.

- `swift-test/20261214T073904Z-91279` passed all 197 tests with no skips.
  These include the filtered transition, overlapping failed reads, a successful
  empty result and taps made while a read is pending.
- `ui-test/20261214T073501Z-87780` passed both iPhone checks before the final
  filtered transition guard. At the largest text size the app saved, edited
  and cleared the new-card adjustment.
