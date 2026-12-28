---
title: Study the synced collection online
date: 2026-12-24
type: feat
execution: code
artifact_contract: ce-unified-plan/v1
product_contract_source: design-package
---

# Study the synced collection online

## Goal Capsule

**Objective.** A signed-in Meguri Sync member can do a full day of reviews in the browser, and every answer reaches their devices through ordinary sync.

**Product authority.** Antoine approved this design on 2026-12-24. It lifts “study sessions” out of the excluded scope of the online Browse plan.

**Blockers.** None for the product. `06-build-order.md` starts with a technical trial that must pass before the rest.

## Product Contract

### Summary

Add Study to the signed-in site: a home page with today's cards, a page per deck, a full-window review, study settings, and custom study. The server schedules each card with Meguri's own code. Browse gains card states, so a card suspended during review can be brought back.

### Key decisions

- **Study is the home page.** Governs R1. (session-settled: user-approved. Chosen over keeping Collection, which is mostly storage and backups.)
- **Today first, then decks.** Governs R2. (session-settled: user-approved. Chosen over a plain deck list and over a list with a detail pane.)
- **Review fills the window.** Governs R8. (session-settled: user-approved. Chosen over keeping the sidebar and over a centred card.)
- **Four equal answer buttons.** Governs R10. (session-settled: user-approved. Chosen over a prominent Good and over two buttons.)
- **Edit beside the card.** Governs R20. (session-settled: user-approved. Chosen over a dialog and over leaving for Browse.)
- **The server schedules.** Governs R12 to R16. (session-settled: user-approved. Chosen over running the core in the browser, which would make each browser a sync client, and over a TypeScript scheduler, which would drift.)
- **Docker first.** Governs R31. (session-settled: user-approved.)
- **Connection required.** Governs R17. (session-settled: user-approved.)

### Requirements

**Pages**

- R1. After sign-in, and at `/`, the member lands on Study. Navigation order: Study, Collection, Browse, Connection, Security, then Accounts for administrators.
- R2. Study shows today's total, its split into new, learning and to review, one Study button, the deck tree with the same three counts, activity for the last 26 weeks, and what was studied today.
- R3. Study on that page walks the top-level normal decks one after another and ends on one summary. Study on a deck covers its subdecks.
- R4. A deck page shows its counts, Study, Custom study, subdecks, and links to all, suspended and buried cards. Buried cards can be unburied. A filtered deck shows Rebuild and Return cards to their decks instead of Custom study.
- R5. Study settings separate what is kept in this browser from what syncs to every device.
- R6. Browse adds a State filter, shows each card's state, and can suspend and unsuspend.
- R7. When the server cannot study, Study is absent from the navigation, its addresses lead to Collection, and Collection stays the home page.

**Review**

- R8. Review uses the whole window. The card page is white, or dark in the dark appearance; the template's own styling decides everything inside it.
- R9. Show answer needs no request. The answer area has the same height on both sides.
- R10. Again, Hard, Good and Easy each show the interval that answering will apply. Practice sessions show no interval.
- R11. A session ends with the number of different cards answered, the time, and Done. It also has Undo last answer, and Keep going while cards are left.
- R12. Card order, counts, the four intervals and the result of an answer equal the native engine's for the same collection, time and settings, including sibling burying, daily limits, load balancing and leeches.
- R13. Each answer is saved on its own, in one transaction, and reaches devices by incremental sync.
- R14. Sending an answer again never records it twice.
- R15. An answer for a card that changed elsewhere writes nothing.
- R16. A device can sync at any moment of a session.
- R17. Losing the connection never loses or duplicates an answer. At most one answer is unconfirmed, and the page says so.

**Actions**

- R18. Undo and redo cover answers and every action below, up to 30 steps, within the session. An answer that a device has already downloaded can no longer be undone.
- R19. During review: flag, mark, bury and suspend (card or note), set due date, forget, card info, previous card info, replay audio, delete note.
- R20. Edit note opens beside the card, keeps the current side, and never overwrites a newer version.
- R21. Delete note is last in the menu, red, and asks first only when the note has several cards.
- R22. A leech is shown as `02-screens.md` describes, and never interrupts.
- R23. Custom study: more new cards, review ahead, forgotten cards, practice all.

**Cards**

- R24. Standard, reversed, cloze, typed-answer and image-occlusion cards, maths, custom fonts, scripts, furigana, right-to-left text and audio render as in the native app.
- R25. A card cannot read or change anything outside itself: no cookies, API, navigation, windows or network.

**Access**

- R26. A whole session works with the keyboard only, with a screen reader, and by touch at 320 px wide.
- R27. Single-key shortcuts can be turned off. Space and Enter keep working.
- R28. Text can be read at 200% zoom, with reduced motion, and with forced colours.

**Limits**

- R29. A study day with 1,000 cards starts in under one second on the reference server, and the next card appears within 100 ms of a rating. (Targets.)
- R30. No account can see another's cards or media, including after switching accounts in the same tab.
- R31. The first release runs on the Docker server. Cloudflare stays off until measured.

### Acceptance examples

- AE1. Mina has 20 cards. They choose Study, answer them all with Space, and see “20 cards in 4 minutes”. Their phone syncs and shows no cards left.
- AE2. Mina loses the connection on card 7 and answers it. Card 8 shows with “Your last answer was not saved.” They can reveal card 8 but not rate it. The connection returns, they choose Try again, and card 7 has one history row.
- AE3. The server saved card 7, but its reply was lost. Try again returns the first result and writes nothing new.
- AE4. Mina answered “la mariposa” on the phone, and the phone synced. The browser still shows it. They rate it, nothing is written, and the next card appears with “You already answered this card on another device.”
- AE5. The phone only changed that card's deck options. The browser keeps the card, shows new intervals, and asks for the answer again.
- AE6. Mina presses Again on a card for the eighth time. The next card shows a yellow icon. Pressing it names the earlier card and says it is suspended. It is gone after the next answer.
- AE7. Mina suspends a card, then presses U. The card returns on its question side, active, with the timer at zero.
- AE8. Mina answers, the phone syncs, and they press U. The answer can no longer be undone, and Undo says “Nothing to undo”.
- AE9. A device uploads a full copy during review. The session closes with “Your collection was replaced”, and nothing is written to the new copy.
- AE10. A shared deck's script tries to call the account API and to open a window. Both fail, and the card can still be answered.
- AE11. Mina's session expires while an answer is waiting. After signing in as Mina, that answer is saved. If someone else signs in, it is discarded.

### Scope and reuse

**Reuse.** The account shell, cards, buttons, inputs, navigation guard, session handling and error envelope of `server/web`; the note editor and edit endpoint of Browse; core scheduling, template and text crates.

**Outside this work.** Studying offline, deck options and preset editing, auto advance, voice recording, copying a note, full statistics, changing note types, notifications, and remote images or scripts inside cards.

## Verification Contract

Use synthetic collections only.

| Area | Check |
|---|---|
| Scheduling | A corpus of collections run through the native engine and the web server gives equal order, counts, labels, card rows and history rows, apart from ids and times. Include learning steps, FSRS on and off, limits, siblings, filtered decks and a day change |
| Saving | Same `answer_id` sent twice, and at the same time; reply lost after commit; process stopped before and after commit |
| Conflicts | Card answered, edited, moved, suspended or deleted by a syncing device between question and rating; full upload mid-session |
| Undo | Each action restores card, siblings, daily counts, tags and history; refused after a device download and after a day change |
| Card frame | Hostile cards for each line of the threat table in `05-card-frame.md` |
| Rendering | Same corpus as the native renderer, compared in the frame |
| Browser | Full session by keyboard, by touch at 390 and 320 px, with a screen reader; US, French and German layouts; Chromium, Safari, Firefox |
| Failure states | Every scenario in the prototype's situation list |
| Accounts | Two accounts in turn in one tab: no card, media, draft or waiting answer crosses over |
| Speed | R29 on the reference server, with the measurement recorded |

## Definition of Done

- All requirements have a passing check, or a recorded exception approved by Antoine.
- The changes in `07-repo-changes.md` are merged before the code they allow.
- The built pages were compared with `screens/`, and differences were fixed or written down.
- `tools/mg` web and server jobs, provenance, privacy and similarity checks pass, with an independent review note.

## Implementation Plan

Product Contract unchanged. The package's prototype governs layout and copy. Meguri's own specs govern rendering, scheduling and refusal states. The prototype's JavaScript is illustrative only.

### Delivery and decisions

The integrator takes each batch through independent review, focused MG checks, the privacy and provenance checks, and hosted CI including similarity. Use at most one PR per batch. Merge the governing changes before production code. Report the disposable trial and choice before continuing. Ask Antoine if A requires rewriting session rules, B changes server storage or building the queue exceeds one second. Keep Docker study disabled until the first usable release. Back up the Meta volume, pin the merged image and verify health, revision, restart count and HTTPS routes on deployment. Keep the prior image for rollback.

- KTD1 (R12–R16, R31). Compare a server adapter over shared rules with the native engine on a private synthetic copy. Preserve the existing schema, publication barrier and sync stamps. Only admit the selected dependency graph after the trial. A device's open, deck selection and undo journal have no authority over a server collection.
- KTD2 (R14–R18, R30). Check a durable account and generation scoped receipt before looking up a volatile session. Bind it to the request contents and reconcile publication across a crash using the server's MCP write pattern. A lost session cannot authorize a fresh rating. For the one pending answer after same-account reauthentication revalidate generation, card, original render key and scheduling token under the writer before accepting it. Discard pending data on an account change.
- KTD3 (R24–R25). Keep the authenticated shell separate from the opaque-origin card frame. Treat all frame messages as untrusted. Keep one iframe element with a fresh sandboxed document per card. Require explicit shell confirmation of any card link. Prove isolation between consecutive cards and prevent a message alone from opening a link before enabling scripted content.

### Implementation units

1. **Trial and contracts** (R12, R13, R18). Update W1, W3, W12, W14 and M14 with availability gates. Compute D2–D4 with validated minutes west converted to seconds east. D8.1 applies to searches only. Verify offset sign and bounds across rollover without writing localOffset or rollover. Apply D7 unburying on start and persist lastUnburied on actual buries. In disposable Docker inputs compare A (sched, storage, text, template and search, including the SQL functions for retrievability ordering) with B (engine). Use the same 50,000 synthetic cards, fixed clock and settings. Compare the first 50 identities and all four interval labels against native review, measure queue wall time and memory, measure static musl image sizes with live code and matching runtime inventory, then grade once through publication. Use current server USN U on all effects, advance col.usn once and check monotonic col.mod. Verify the changed row, counters and review log across a complete incremental round with a synthetic peer. Identify download evidence and record any missing checks. Discard trial sources before integration.
2. **Card isolation** (R24, R25, R30). Add the fixed document and its distinct headers to webassets, httpapi and the Worker. Keep DENY elsewhere. Route only approved media bytes from the current three cards. Test navigation, storage, message validation, activation, stale keys, script behavior, font loading and isolation with synthetic cards before exposing study.
3. **Online review** (R1–R3, R7–R18, R26–R31). Implement W14 under the account guard. Use shared queue and answer logic, a bounded session per account and no open transaction between calls. Invalidate undo at incremental history emission and full snapshot selection. Exercise native rendering parity for every R24 card type, then AE1–AE5, AE8–AE9 and AE11, simultaneous retries, restart and rollover. Include refusal parity for collections awaiting an FSRS decision. Add the Study and deck pages, stable review controls, keyboard and touch, timer, replay, typed answers, waiting and summary. Guard exit with an unconfirmed rating and keep recovery controls on the final card. Count only confirmed answers. Recheck eligibility on Study it now and announce when it is still too early. Exercise both sides of the learn-ahead boundary and a note-only edit before submission. Show no unavailable actions. Route to Study only when enabled.
4. **Actions and Browse** (R6, R18–R22). Ship card and note actions with Browse state filtering and recovery of suspended cards. Use the existing note editor with version checks. Capture the full effect of session-bound edits inside the Browse transaction. Invalidate undo on delivery of manual and reset history as well as grades. Verify AE6–AE7, stale writes and complete undo and redo of every affected row.
5. **Remaining study surfaces** (R2, R4, R5, R23). Implement activity details, filtered deck operations, custom sessions with a stable action_id for retries, unbury and browser versus synced settings. Exercise limits, subtree selection, day boundaries and practice without rescheduling.
6. **Appearance** (R8, R24, R26–R28). Apply system dark appearance across the site, preserving card styles. Compare the built screens with the supplied desktop and phone references in both themes. Recheck forced colours, zoom, focus and reduced motion.
7. **Worker assessment** (R7, R31). Keep Cloudflare off until measured CPU costs for overview, start and answer on a large synthetic collection have been reported to Antoine. This is separate from the Docker release.

For each shipping unit refresh the web assessment for changed inputs and run the affected MG server, browser, package and Worker checks. The verification contract above defines the required coverage. Record omissions explicitly. A passing trial alone does not establish feature readiness.

### Web differences from native review

The summary retains Undo last answer because the web has no menu bar. Keep going applies to any remaining cards after leaving early. Distinguish an answer already recorded elsewhere from a current card whose scheduling changed. Single keys replace app-specific Command shortcuts. Study it now rechecks the waiting queue under the same scheduling rules as Check Now.
