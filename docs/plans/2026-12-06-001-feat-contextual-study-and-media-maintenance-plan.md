---
title: Statistics, Decks and Media Maintenance - Plan
type: feat
date: 2026-12-06
---

# Statistics, Decks and Media Maintenance - Plan

## Goal Capsule

Ship one ready-for-review PR against master with Statistics scoped from Decks, chart details on tap, aligned Duo review controls, visible and editable Custom Study settings, stable Deck Options editing, one deck-search control, and automated media maintenance. Capture the changed screens using synthetic data and attach the native captures to the PR. Meguri's cleanroom, provenance, privacy, and native verification rules apply. This work ends at the reviewed PR with CI decided.

## Product Contract

### Summary

Deck work should carry through to Statistics and back into study. The Duo should present the same centered controls as other iPhones. Collection maintenance should identify unused media safely and give the server a regular way to reclaim storage.

### Requirements

- R1. Opening Statistics from Today or the root Decks list opens All Decks. Opening it from a deck page, including after Done returns to that page, opens that deck and its descendants. Preserve the selected period, direct Deck Statistics commands, and Browse round trips.
- R2. Tap a Reviews Over Time column to see the date or date range, its series values, and the total. Show counts or durations and type or answer labels matching the chart. Preserve vertical scrolling and accessible chart values.
- R3. On the Duo held wide, lay out the standard centered review controls with normal spacing across the crease. Keep accessible text sizing and the content alignment.
- R4. Show active Custom Study settings on the source deck directly below its study summary. Give the user a way to edit or clear them. Daily changes expire at rollover. Clearing or replacing a setting must preserve review activity already recorded and follow existing parent-limit rules.
- R5. Editing New cards per day and the other fields in Deck Options keeps the form and focus stable on the Duo. Preserve validation, Save, and explicit protection for unsaved changes.
- R6. Remove the extra Decks toolbar search button and show the inline deck search where it was available. The Browse tab remains.
- R7. Settings → Collection offers Check Media with an unused/missing report and a recoverable trash flow. A roughly weekly read-only check runs opportunistically while idle and makes the latest result available. Only an explicit user action can move reported unused media to trash. Revalidate each proposed move, preserving note and template references and files with unresolved sync or ownership status.
- R8. Meguri Sync automatically reclaims abandoned staging and orphan blobs during service operation. Reclaim historical blobs only under an explicit retention rule that preserves active publication, pinned reads, and restores. Keep live media and deletion tombstones.
- R9. Attach native screenshots to the PR for each visible change. Use synthetic decks, review data, and media.

### Key Decisions

- User-directed. Use the originating deck to scope Statistics (R1). This replaces starting every visit with the last Statistics selection because the deck being studied provides the relevant context.
- User-directed. Use the normal centered review row on the opened Duo (R3). The fold gap in the current screen broke alignment under the card.
- User-directed. Remove the Decks toolbar magnifying glass (R6). The inline deck search already provides it and Browse has its own tab.
- User-approved. Provide a report-first local cleanup flow and automated server housekeeping (R7–R8). A weekly read-only pass avoids automatic deletion of user content. Server storage maintenance runs without user action.

## Planning Contract

### Key Technical Decisions

- KTD1. Set Statistics scope on navigation intent before the page opens. Resolve the visible deck from the source route. Preserve the current scope for requests originating in Statistics or unrelated destinations where no new Decks context applies. The explicit deck command takes priority.
- KTD2. Reuse the Swift Charts callout and native inset-grouped deck and Settings rows. Use touch selection without making the scroll gesture exclusive. Use native back and discard conventions that keep Deck Options navigation and the text field stable when the draft first becomes dirty.
- KTD3. Record each Custom Study change, day and affected deck. Use this state to edit or clear that change without touching counts from reviews or changes made by other decks. Use the existing scheduler transaction and undo. Record the source for a generated session. Check the current session ID and definition before editing or clearing it. Transfer the source only after a successful rebuild. Preserve legacy counts. Store the new state with its deck data or check that it still matches after sync or restore. If it does not match, refuse to undo the old change.
- KTD4. Keep detection and file movement distinct. Use the same report-first inspection for the manual command and the weekly pass while the separately specified C2 repair workflow remains deferred. Reuse the media store, journal, and reference parser. Use a collection-generation and media-job guard for the scan, and current reference/identity validation under the existing writer/media coordination for trash. Follow the Check Media safety backup and exact-file rules. Protect static, CSS, LaTeX-derived, case-variant and dynamic template references, pending media, and uncommitted attachments. A scheduled check persists a last-success time per collection. A canceled or stale check must remain eligible to run. The existing specification for on-demand repair remains distinct from scheduled scanning.
- KTD5. Automate server maintenance using the service's scheduled work and ownership patterns. A sweep can dispose of an unregistered publication candidate only once it owns or excludes the staging/upload lifetime. For older indexed blobs, mark when a blob stopped being live, apply a 30-day retention window, and verify reachability from live names and recoverable backups before removing it. Take the existing backup-work coordination across staged capture, publish, and restore. Revalidate account and epoch at deletion. Hold an account-scoped lease across native and MCP media preparation through publication and the download's pre-open pin. Commit removal of unreachable metadata before unlinking, so startup can finish an interrupted sweep. Keep filename, account, and storage checks from startup reconciliation. Logs identify work and failures without publishing media names.
- KTD6. Use synthetic captures from the native app. Review dark and light appearances and check accessible text and compact widths for affected controls. Check the user-provided Duo captures against the expected result and disclose any real-device equivalence the simulator cannot prove.

### High-Level Technical Design

- Statistics entry: source route → resolved deck scope → existing Statistics selection → deck/period-specific query. Selecting a chart bar → current date bucket → existing callout.
- Custom Study: source deck → active same-day changes and optional session definition → existing scheduling/filtered operation → atomic refresh and undo.
- Local media: collection ready and idle → reference/file report → Settings → explicit confirmation and revalidation → recoverable media trash. A stale report returns to Check Media.
- Server media: timer → bounded candidate scan → age and ownership checks → metadata and file cleanup with startup recovery. Pinned requests and retained restore points protect media during this flow.
- Deck Options: clean draft → focused edit → dirty draft → Save or discard confirmation. Preserve the form's identity and focus across the dirty transition.

## Implementation Units

### U1. Statistics from the current deck and tap-to-inspect reviews

- Goal and requirements. R1–R2, KTD1–KTD2.
- Files. AppNavigation, SectionDestinationView, StatsPage, StatsChartPlot, StatsChartFormat, Statistics design spec and tests.
- Approach. Carry the visible Home deck or All Decks into explicit Statistics entries, including sidebar and tab routes. Keep explicit Deck Statistics and Browse back routes. Reuse the existing callout, with actual start and end dates where a bucket spans several days.
- Test scenarios. Today → Statistics after a scoped visit resets to All. Spanish → study → Done → Statistics retains Spanish and the period. Switching source decks changes scope. A tap opens the count or time breakdown, and a swipe scrolls. A first and last partial interval use their true boundaries. Capture a root and deck-scoped view with the callout visible.
- Verification. Focused navigation/Statistics Swift and touch UI cases, native captures.

### U2. Duo review row, Decks search, and Deck Options editing

- Goal and requirements. R3, R5, R6, KTD2.
- Files. Review.swift, Home.swift, DeckOptionsPage.swift, CompactRootView as needed, native interface contract and touch fixtures.
- Approach. Remove fold geometry from the touch answer bar. Keep the inline search available on the root Decks list. Trace first-edit focus, title and path changes in the Duo layout. In particular, verify whether the keyboard changes the aspect ratio used by CompactRootView to choose between stacked and split navigation. Measure posture independently of keyboard avoidance if it does. Keep discard protections.
- Test scenarios. Show Answer and the four grades align in wide layout. Accessible text still fits. The inline search filters a known deck and Browse still opens. Begin by editing New cards per day on a clean draft, type multiple digits, validate and save, and reopen to verify persistence. Exercise discard separately. Capture the review answer row, root search, and edited Deck Options.
- Verification. Focused app tests on supported synthetic postures, with the real-device limit recorded if the runner cannot reproduce the Duo environment.

### U3. Active Custom Study on the source deck

- Goal and requirements. R4, KTD3.
- Files. Core custom_study, filtered deck handling, FFI and CoreBridge bindings, FilteredStudyModel, Home, filtered-study spec and tests.
- Approach. Display active changes and the active generated session on the source deck where available. Use the existing form or a matching native edit sheet. Clear an change by undoing its recorded contribution in one transaction. Clear an active filtered session through its existing release operation. Ensure successful mutations publish updated counts and settings.
- Test scenarios. Apply both daily limits, rate a card, edit one change and clear the other, and verify the actual reviewed count is preserved. Cover rollover, parent setting changes, undo/redo, separate subdecks, a prospective failed rebuild, legacy collections, and two-device sync or restore followed by edit and clear. Capture active settings and edit controls.
- Verification. Focused core, FFI and Swift tests, plus a native deck and edit capture.

### U4. Local Check Media and weekly reporting

- Goal and requirements. R7, KTD4.
- Files. Media reference/report and trash code in core, host and FFI APIs, app Settings and collection lifecycle, the Check Media spec and synthetic tests.
- Approach. Use existing ownership of collection work to schedule an idle scan about every seven days and expose a manual scan plus results. Base detection on supported note fields and template references. Conservatively hold uncertain references. Use the existing media journal for a separately confirmed, recoverable trash action and show restore status. Gate publication and moves on collection and media freshness.
- Test scenarios. Detect one missing and one unused file with live media preserved. Cover template references, a file reattached after the report, offline or pending media, cancellation/collection replacement, scheduling and reset rules, and trash/restore. Capture the Settings row and representative results with synthetic files.
- Verification. Targeted core and Swift tests, UI flow and screenshots.

### U5. Automated Meguri Sync storage maintenance

- Goal and requirements. R8, KTD5.
- Files. Server media recovery, upload and backup ownership, service scheduler and integration tests, server media spec.
- Approach. Integrate automatic maintenance under compatible ownership with request lifetimes. Keep shutdown deterministic. Server tests can reuse the existing publication, download-pin and backup-snapshot test hooks. Use an injectable clock for retention and a bounded sweep. Prove metadata and restore reachability before deleting historical blobs.
- Test scenarios. Remove abandoned stage files and old blobs with no live or backup references. Keep bytes used by active uploads, reads and backups. Test concurrent updates, account isolation, restart and a stop after metadata deletion but before file removal.
- Verification. Focused Docker sync-server tests and hosted checks.

## Verification Contract

Use tools/mg for every build, test and render. Run focused core, Swift and server tests plus lint-ui, native builds and UI journeys in the configured VM. Review the actual pixels in the screenshots before attaching them with GitHub CLI. Use the project cleanroom for implementation and independent review. Capture each unit's starting commit, receipt, provenance and privacy evidence. Check the current integration-failure register and report inherited failures. Verify GitHub renders the uploaded media and inspect CI on the exact branch head.

## Definition of Done

All five implementation units are committed, reviewed and represented in the ready PR. Each requirement has direct behavioral evidence. Record any environment verification gaps in the PR and keep the affected requirement open. Remove abandoned attempts and keep the main checkout clean. The PR contains viewable synthetic screenshots for every changed screen and describes any remaining gaps accurately.

### Design and attachment references

- [GitHub CLI attachments](https://docs.github.com/en/github-cli/github-cli/attaching-files-with-github-cli)
