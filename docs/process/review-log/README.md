# Review notes

Each file follows one unit through review, fixes and verification.
For open checks start in the [verification register](../verification-status.md).
For current instructions see the [process guide](../README.md).

## Find a note

Browse by month, then day. Earlier filenames are unchanged. If a link in
an old receipt names a flat path, look up its filename anywhere below this
directory. The migration uses the date in the filename when present and
otherwise the first Git addition date.

| Month | Examples |
| --- | --- |
| [December 2026](2026-12/) | [Scheduler deck indexing](2026-12/12/scheduler-deck-index.md), [backup storage](2026-12/10/backup-storage-20261210.md), [Browse table](2026-12/07/browse-native-table-20261207.md) |
| [November 2026](2026-11/) | [Meguri Sync](2026-11/16/meguri-provider-contract-20261116.md), [Browse and note types](2026-11/20/browse-note-types-specs-20261120.md), [iCloud retirement](2026-11/27/remove-icloud-20261127.md) |
| [October 2026](2026-10/) | Initial units, local review integration and compatibility decisions |

From the repository root, search by filename or by text.

```sh
git ls-files 'docs/process/review-log/**/U61.md'
rg -l -i 'deck counts' docs/process/review-log
```

## Write a note

Use `docs/process/review-log/YYYY-MM/DD/<topic>.md` with the date work started.
Use a short descriptive filename, including the unit ID when helpful. Keep
the same path through fixes and acceptance. Add a month link here when a new
month starts.

- Lead with the change, starting commit and governing spec or decision.
- Record independent review, findings, fixes and the required provenance and
  [privacy evidence](../provenance.md#routine-privacy-admissions).
- Record the checks, run IDs and outcomes. Say what is still open. Link the
  shared gate receipt when it exists. See [integration rules](../merge.md).

## Fixed historical paths

Five notes are cited by the append-only escalation ledger. Keep these paths
stable. New notes go in the dated folders.

- [Row producer](k10-row-producer-20261113.md)
- [Native recovery](U113-native-recovery-20261114.md)
- [Recovery extension](cloud-recovery-extension-20261114.md)
- [Meguri Sync plan](meguri-sync-plan-20261115.md)
- [Similarity dispositions](similarity-test-data-dispositions-20261121.md)
