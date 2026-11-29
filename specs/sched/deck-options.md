# Deck options and scheduling preferences

Spec: sched/deck-options
Requirements: R636, R665, R686, R690, R719, R730, R731, R732, R733, R734, R735, R736, R737, R738, R739, R740, R741, R742, R743, R744, R745, R746, R747, R748, R749, R750, R751, R752, R753, R760, R761, R1476, R2008, R2053 (preset removal side)
Anki: 26.09.3
Scenarios: conformance/scenarios/sched/options/

The core behind the deck options screen (U232) and the scheduling settings (U160): what the screen reads, the options it shows with their defaults, ranges and warnings, how a step text is read and written, how the screen's preset menu stages its changes, and the one undoable save that applies everything. Also the re-sorting of new cards when the insertion order changes, the deck-level limits a save writes, and the scheduling preferences op.

This file builds on:

- `sched/presets`: the option fields and their schema-11 keys (V2), the read bounds (V3), enums (V4), steps (V5), desired retention in force (V7), how a preset is written (V8, V9), the deck fields and limits in force (D1 to D3);
- `decks/deck-presets`: the default preset and built-in defaults (P2), the preset of a deck (P3), add, clone, rename, remove, assign and update (P4 to P10), and the preset menu's naming rule (P7);
- `sched/step-remap`: the step translation the save applies;
- `sched/memory-state`: the recompute (M4), which decks a save recomputes (M7.1), and the "N of M cards included" count (M5);
- `notetypes/schema-changes`: the schema stamp, the no-confirmation rule and the stamp's write (G1, G4, G5);
- `sched/config-keys`: the collection keys, their readers and defaults (G1, G2);
- `sched/day-clock`: today, the rollover hour and when the day is computed afresh (D2, D6, D8, D13).

The snapshot's shape (O2) and the validation codes (O4) are Meguri's own, from the Product Contract; everything a save writes follows Anki 26.09.3, except where O12 says otherwise.

## O1. Terms

- **Target deck**: the normal deck whose options screen is open. A filtered deck has no options screen: reading or saving one is refused with `filtered_deck`; a deck that does not exist with `not_found`.
- **Snapshot**: what the screen reads when it opens (O2). **Draft**: the screen's editable copy of it (O6). **Save**: the op that applies a draft (O7).
- **Target preset**: the preset selected in the draft when it is saved; the target deck gets it.
- For a normal deck and a save: its **previous preset** is the preset its `config_id` named before the save (none when it named no preset); its **current preset** is the one it uses after the save.
- **Today** is the day clock's day number at the read or the save (`sched/day-clock`), and **today's date** the local calendar date of that day's start: the local date of `next_day_at` − 86,400 s.
- **Built-in defaults**: `decks/deck-presets#P2`. An option's **default** is its built-in default (O3); it is what "restore default" puts back (R734). The three tabbed rows (New cards/day, Maximum reviews/day, Desired retention) restore by O14.7.
- Floating-point options are stored as `f32`. Two values are **equal** when their `f32` values are equal; step lists are equal when they have the same length and equal elements.

## O2. The snapshot (Meguri-defined shape)

A read that writes nothing (apart from the day clock's own query, `sched/day-clock#D5`). It holds:

1. **Presets**: every `deck_config` row, each with its id, name, use count and options. The use count is the number of normal decks whose `config_id` is the preset's id (`decks/deck-presets#P3`). Options are read with the read bounds (`sched/presets#V3`), so a value an old client stored as 0 or NaN appears as its built-in default (R753). Order: by name with the `unicase` comparison (`text/unicode-primitives#U2`), then by the name's bytes, then by id.
2. **The target deck**: its id, its name in human form, its stored `config_id`, and the **opening preset**: the preset `config_id` names, or the default preset (id 1) when it names none (then `preset_missing` is true).
3. **Deck values** (`sched/presets#D1`), each optional: This-deck new and review limits (`new_limit`, `review_limit`); Today-only new and review limits (`new_limit_today`, `review_limit_today`), each given as its stored `limit` with `active` = its stored `today` equals today; the deck's own desired retention (`sched/presets#V7`).
4. **Global options** (R735), each marked global: `newCardsIgnoreReviewLimit` and `applyAllParentLimits` (Daily Limits), `loadBalancerEnabled` (Advanced), read with `sched/config-keys#G1` (missing reads as false, false and true).
5. **Defaults, ranges and choices** of every option of O3, for the restore-default controls (R734) and the editor's bounds.
6. Removed (2026-10-27): the snapshot no longer has `schema_modified`. Nothing on the screen depends on it (O6.5); the manual Anki transfer preview reads `scm > ls` itself (`notetypes/schema-changes#G1`).
7. **The ignore-date count** (R690): for the opening preset and its stored `ignore_revlogs_before_date`, the result of `sched/memory-state#M5`: `included`, `total`, and the warning flag (M5: `total` > 0 and 10 × `included` < `total`). It is absent when the stored date is empty or `1970-01-01`, as Anki shows no count for those. The screen asks M5 again for each date the user enters, for the preset being edited. For a preset the draft adds (O6.3), M5's card set is its `param_search` when that is not empty (a clone copies it), otherwise empty: 0 of 0, since no deck uses it yet.

The screen holds no scheduling rule of its own (U232): ranges, defaults, warnings and the count all come from here and from O4.

## O3. The options the screen shows (R736, R739 to R751)

"Essentials" holds New cards/day, Maximum reviews/day, Desired retention and Don't play audio automatically; every other option sits under "Advanced" in Anki's sections (R736). Fields are `sched/presets#V2`; deck values `sched/presets#D1`; keys `sched/config-keys#G2`. Editor values are the values a user can enter; O4 checks them.

| Section | Option | Field or key | Default | Editor values | Warnings (O4) |
|---|---|---|---|---|---|
| Daily Limits | New cards/day | `new_per_day` | 20 | integer 0 to 9999 | |
| Daily Limits | Maximum reviews/day | `reviews_per_day` | 200 | integer 0 to 9999 | `reviews_below_ten_times_new` |
| Daily Limits | This deck: new, reviews | deck `new_limit`, `review_limit` | none stored; restore by O14.7 | integer 0 to 9999, or none (O14.1) | (as above) |
| Daily Limits | Today only: new, reviews | deck `new_limit_today`, `review_limit_today` | none stored; restore by O14.7 | integer 0 to 9999, or none (O14.1) | (as above) |
| Daily Limits | New cards ignore review limit (global) | `newCardsIgnoreReviewLimit` | false | boolean | |
| Daily Limits | Limits start from top (global) | `applyAllParentLimits` | false | boolean | |
| FSRS | Desired retention | `desired_retention` | 0.90 | 0.70 to 0.99 | `retention_low`, `retention_high` |
| FSRS | Desired retention, This deck | deck `desired_retention` | none stored; restore by O14.7 | 0.70 to 0.99, or none (O14.1) | (as above) |
| New Cards | Learning steps | `learn_steps` | `1m 10m` | step text (O5) | `steps_one_day_or_more` |
| New Cards | Insertion order | `new_card_insert_order` | 0 Sequential | 0 Sequential, 1 Random | |
| Lapses | Relearning steps | `relearn_steps` | `10m` | step text (O5) | `steps_one_day_or_more` |
| Lapses | Minimum interval | `minimum_lapse_interval` | 1 | integer 1 to 9999 | |
| Lapses | Leech threshold | `leech_threshold` | 8 | integer 1 to 9999 | |
| Lapses | Leech action | `leech_action` | 1 Tag Only | 0 Suspend Card, 1 Tag Only | |
| Display Order | New card gather order | `new_card_gather_priority` | 0 | 0, 5, 1, 2, 3, 4 | |
| Display Order | New card sort order | `new_card_sort_order` | 0 | 0, 1, 2, 3, 4 | |
| Display Order | New/review order | `new_mix` | 0 | 0, 1, 2 | |
| Display Order | Interday learning/review order | `interday_learning_mix` | 0 | 0, 1, 2 | |
| Display Order | Review sort order | `review_order` | 0 | 0, 1, 2, 3, 4, 6, 5, 7, 11, 12, 8, 9, 10 | |
| Burying | Bury new siblings | `bury_new` | false | boolean | |
| Burying | Bury review siblings | `bury_reviews` | false | boolean | |
| Burying | Bury interday learning siblings | `bury_interday_learning` | false | boolean | |
| Audio | Don't play audio automatically | `disable_autoplay` | false | boolean | |
| Audio | Skip question when replaying answer | `skip_question_when_replaying_answer` | false | boolean | |
| Timers | Maximum answer seconds | `cap_answer_time_to_secs` | 60 | integer 1 to 7200 | `answer_seconds_high` |
| Auto Advance | Seconds to show question for | `seconds_to_show_question` | 0.0 (off) | 0 to 9999, step 0.1 | |
| Auto Advance | Seconds to show answer for | `seconds_to_show_answer` | 0.0 (off) | 0 to 9999, step 0.1 | |
| Auto Advance | Wait for audio | `wait_for_audio` | true | boolean | |
| Auto Advance | Question action | `question_action` | 0 Show Answer | 0 Show Answer, 1 Show Reminder | |
| Auto Advance | Answer action | `answer_action` | 0 Bury Card | 0 Bury Card, 1 Answer Again, 2 Answer Good, 3 Answer Hard, 4 Show Reminder | |
| Advanced | Maximum interval | `maximum_review_interval` | 36500 | integer 1 to 36500 | `max_interval_short` |
| Advanced | Historical retention | `historical_retention` | 0.90 | 0.70 to 0.97 | |
| Advanced | Ignore cards reviewed before | `ignore_revlogs_before_date` | empty | empty, or a date `YYYY-MM-DD` not after today's date | the count (O2 item 7) |
| Advanced | Load balancer (global) | `loadBalancerEnabled` | true | boolean | |

- Changed 2026-11-19 (`review/timers#T2`): the rows "Show on-screen timer" (`show_timer`) and "Stop on-screen timer on answer" (`stop_timer_on_answer`) left this table. Both are hidden options (below): the screen has no control for them and a save keeps their stored values. The Timers section holds Maximum answer seconds alone.
- Enum lists are in the order the menus show them; the values and their meanings are `sched/presets#V4`. Under FSRS, Review sort order labels 6 "ascending difficulty" and 5 "descending difficulty" (they are the stored ease orders), and 7 and 11 the retrievability orders. These are short descriptions, not display text: the text shown for every choice is `decks/deck-options-strings#K5` (for example `Easy cards first` for 6, `Difficult cards first` for 5, `Sequential (oldest cards first)` for Insertion order 0).
- Desired retention and Historical retention are edited as percentages (R742): the field shows whole percent and its stepper moves by 1 %. The core takes any value in range, a fractional percent included.
- The Auto Advance times are any value from 0 to 9999 seconds. The stepper moves by 0.1 s and the field shows one decimal place. A typed value with more decimals (1.25) is stored as given: the core neither refuses nor rounds it, and O4 has no code for it, as in Anki.
- **Hidden options** (R752): every other field of `sched/presets#V2` (`initial_ease`, `easy_multiplier`, `hard_multiplier`, `lapse_multiplier`, `interval_multiplier`, `graduating_interval_good`, `graduating_interval_easy`, `easy_days_percentages`, the three FSRS parameter lists, `param_search`, `new_per_day_minimum`, `other` and unknown fields), and the keys `fsrs`, `fsrsHealthCheck`, `cardStateCustomizer` and `fsrsShortTermWithStepsEnabled`. The screen has no control for them and a save does not change them: they keep their values as read, with the read bounds applied (`sched/presets#V3`). A preset that the save writes (O7.2 step 2) therefore stores V3's replacement for every hidden field that was out of bounds, as Anki does: a stored starting ease of 1.3 is written as 2.5 (`sched/presets#V8`, golden `sched/data/preset-bounds`). A preset that the save does not write keeps its stored bytes. The keys are never written (O7.2; `sched/config-keys#G2`; `sched/presets#V9`).

## O4. Validation (Meguri-defined codes)

A pure function of the draft, the snapshot it came from and today's date. It returns a list of issues `{field, code, severity, params}`; `severity` is `error`, `warning` or `strong_warning`. The editor shows them next to their fields; a save with any `error` is refused (O7.1). `field` names the option by its field or key name in O3 (`learn_steps`, `new_limit_today`, `applyAllParentLimits`), and for preset options also the preset (its id, or the draft's handle for a preset the draft adds). The warnings of the tabbed rows are the exception (O4.3).

### O4.1 Which values are checked

- Range and choice checks apply only to values that differ from the snapshot's value (O1's equality). A stored value outside the editor's range but inside the read bounds (for example Maximum answer seconds 8000, or a deck desired retention of 0.5 stored by another client) is shown as it is and saved unchanged; it becomes an error only when the user changes it to another out-of-range value. A preset the draft adds (O6.3) is checked whole.
- Warnings apply to the values the draft holds, whatever their origin.

### O4.2 Errors

| Code | Field | When | `params` |
|---|---|---|---|
| `out_of_range` | any numeric option or deck value | the value is outside O3's editor range, or is NaN or infinite | `{min, max}` |
| `not_whole` | integer options and deck limits | the value has a fraction | |
| `invalid_choice` | enum options | the value is not in O3's list | |
| `step_malformed` | `learn_steps`, `relearn_steps` | a token of the step text is not a step (O5.1) | `{index, token}` (0-based token index) |
| `step_zero` | the same | a token is a step of length zero (`0m`, `0`) | `{index, token}` |
| `step_negative` | the same | a token is `-` followed by a step (`-5`, `-1h`) | `{index, token}` |
| `step_too_long` | the same | a token's length is above 2,147,483,648 seconds (O5.1) | `{index, token}` |
| `invalid_date` | `ignore_revlogs_before_date` | the text is not empty and is not a date `sched/fsrs-items#I1.3` reads | |
| `date_in_future` | `ignore_revlogs_before_date` | the date is after today's date (R690) | `{today}` (the date text) |

Each step token gives at most one error, the first that applies in the order `step_malformed`, `step_negative`, `step_zero`, `step_too_long`; one issue is reported per bad token.

### O4.3 Warnings

| Code | Field | Severity | When |
|---|---|---|---|
| `steps_one_day_or_more` | `learn_steps`, `relearn_steps` | warning | any step is 1,440 minutes or longer (R743, R745) |
| `reviews_below_ten_times_new` | `reviews_per_day` | warning | the smaller of 9999 and 10 × `new` is greater than `reviews`, where `new` and `reviews` are the limits the editor shows: the Today-only value when the draft holds one, else the This-deck value when it holds one, else the preset's (R739); `params` `{expected}` = that smaller value |
| `retention_low` | `desired_retention` | warning; strong_warning below 0.70 | the desired retention in force for the target deck (the deck's own value when the draft holds one, else the selected preset's), rounded as below, is below 0.80 (R742) |
| `retention_high` | the same | warning; strong_warning above 0.97 | that rounded value is above 0.95 (R742) |
| `max_interval_short` | `maximum_review_interval` | warning; strong_warning below 50 | the value is below 180 (R751) |
| `answer_seconds_high` | `cap_answer_time_to_secs` | warning | the value is above 600 (R749) |

- **Tabbed rows.** `reviews_below_ten_times_new`, `retention_low` and `retention_high` belong to a row, not to a tab. Their `field` is the preset option's name (`reviews_per_day` or `desired_retention`) whichever tab is active, and it names no preset. The screen shows the issue under that row (Maximum reviews/day or Desired retention) on every tab, as Anki shows one warning under the row. Errors on deck values keep their own field (`new_limit_today`, deck `desired_retention`, O4.2).
- **Kept deck values** (O17.3). Changed 2026-11-29: a deck value that the save input gives as `keep` counts as the value the deck stores. A kept This-deck value counts, and a kept Today-only limit counts when it is active (O2 item 3). Before, a kept value played no part.
- **Rounding the retention.** Take the exact decimal value of the `f32` the draft holds and round it to 2 decimal places, a tie going up. Both the warning and the strong-warning thresholds compare that result. Scaling by 100 in `f32` first gives other results at the band edges. Examples: 0.955 is stored as 0.95499998…, which rounds to 0.95, so there is no `retention_high`. 0.695 is stored as 0.69499999…, which rounds to 0.69, so `retention_low` is `strong_warning`. 0.70 rounds to 0.70 and gives `retention_low` as `warning`.

The ignore-date count's warning (R690) is part of the count (O2 item 7), not of this list.

## O5. Step text (R636)

Steps are stored as minutes (`f32`, `sched/presets#V5`); the editor shows and takes them as text.

### O5.1 Reading a step text

- The text is split at runs of white space (Unicode `White_Space`); leading and trailing white space is ignored. An empty or blank text is the empty list, which is valid (no steps).
- Each token must be one or more ASCII digits `0`–`9`, optionally followed by exactly one unit letter: `s` (1 second), `m` (60 s), `h` (3,600 s), `d` (86,400 s). No unit means minutes. Upper-case units, decimals (`1.5m`), signs, other letters (`5x`) and separators inside a token are malformed (O4.2).
- The token's length in seconds is its number times its unit (computed without overflow: a very long digit string is simply too long). Zero is `step_zero`; above 2,147,483,648 seconds (2^31, the longest step Anki stores) is `step_too_long`.
- The step is that length divided by 60, rounded to the nearest `f32`. Steps keep the text's order; repeated and decreasing steps are allowed.

| Text | Steps (minutes) |
|---|---|
| `2m 15m 3h 4h 2d` | 2, 15, 180, 240, 2880 |
| `2s 20s 45s 135s 75m` | 2/60, 20/60, 0.75, 2.25, 75 (each as `f32`) |
| `10` | 10 |
| `  1m   10m ` | 1, 10 |
| empty | none |
| `0m`, `5x`, `-5`, `1.5m`, `1M` | errors: `step_zero`, `step_malformed`, `step_negative`, `step_malformed`, `step_malformed` |

### O5.2 Writing a step text

Each step becomes one token and the tokens are joined by one space, in order:

1. `t` = the step's minutes (the stored `f32`, exactly) × 60, in `f64`.
2. The unit is the largest of `d`, `h`, `m` whose length in seconds divides `t` exactly, that is `|t − round(t / u) × u|` is below 2^−52; otherwise `s`. Only units not longer than `t` are tried.
3. The number is `round(t / u)` for that unit, halves rounded up.

| Steps (minutes, `f32`) | Text |
|---|---|
| 2, 15, 180, 240, 2880 | `2m 15m 3h 4h 2d` |
| 2/60, 20/60, 0.75, 2.25, 75 | `2s 20s 45s 135s 75m` |
| 0.11666667 (7/60; t = 7.00000003) | `7s` |
| 0.6666667 (40/60; t = 40.0000012) | `40s` |
| 2160 (1.5 days) | `36h` |
| 525600 (365 days) | `365d` |
| 61/60 (61 s) | `61s` |
| 3599/60 (3,599 s) | `3599s` |
| 3601/60 (3,601 s) | `3601s` |
| 86401/60 (86,401 s) | `86401s` |
| 43800 (2,628,000 s, a twelfth of 365 days) | `730h` (Anki: `30d`, O12) |

A step of 2.25 minutes is 135 s. Rule 2 tries `m`, which does not divide 135, so the unit is `s` and the text is `135s`, not `2m`.

- A stored step that is zero, negative, infinite or NaN (only a damaged or foreign preset holds one) is written as the token `invalid`.
- The draft keeps a preset's stored list until the user edits that field's text. An unedited field is never read back, so showing a list as text and saving it changes nothing even where the text would read back to other `f32` values.

## O6. The draft and the preset menu (R731 to R735)

The draft starts as a copy of the snapshot, with the opening preset selected. Nothing is written until the save (O7). The screen may hold one draft per target deck.

### O6.1 Selecting a preset (R731)

Selecting a preset makes it the target preset; the save assigns it to the target deck (or its subtree, O7). The picker shows each preset as its name and a use count: the stored count, minus 1 for the preset the deck's stored `config_id` names, plus 1 for the selected preset. The counts do not change for "Save to all subdecks".

### O6.2 Editing options

Edits change the draft's values for the selected preset. Values of other presets edited earlier in the same draft are kept and saved too. The deck values and the global options are edited directly.

The limit tabs (R740, Anki's rule, for U232): the editor opens on the most specific tab that is set, Today only when the snapshot's Today-only limit is active, else This deck when set, else Preset. Using a tab sets that tab's value and clears the more specific ones in the draft (choosing This deck clears the Today-only limit; choosing Preset clears both); less specific tabs go back to their opening values (O14.2), which for Preset need not be the snapshot's. Opening the Today-only tab while its stored limit is not active offers the stored `limit` again. The same holds for Desired retention's Preset and This deck tabs. What the save writes for each state is O9. The value each tab shows when it becomes active, and what happens to edits on a tab the user leaves, are in O14.

### O6.3 Add and Clone (R732)

- Both prompt for a name; the menu applies `decks/deck-presets#P7` (trimming, empty does nothing, a duplicate gets the time appended).
- Add stages a new preset with the values `decks/deck-presets#P4` gives (the built-in defaults with the FSRS-6 default parameters). Clone stages a new preset with the selected preset's draft values, unsaved edits included, and everything `decks/deck-presets#P5` copies (`other`, unknown fields, the three parameter lists).
- The staged preset becomes selected, with a use count of 0.

### O6.4 Rename (R732)

Renames the selected preset in the draft, following `decks/deck-presets#P7` (no trimming; a text equal to the current name does nothing; a duplicate gets the time appended).

### O6.5 Remove (R733)

- The default preset (id 1) cannot be removed; the menu disables the item, and a save that tries is refused (O7.1).
- A staged preset is simply dropped. An existing preset is added to the draft's removals.
- Removing an existing preset is a schema change (`preset_removed`, `notetypes/schema-changes#G2`). The save sets `scm` (O7.2 step 1), so the next manual Anki transfer must be one-way (KTD26); CloudKit receives the removal in a coherent new generation (R2053, U114; record layout: `sync/cloudkit-records`). Routine sync is not made one-way.
- The screen asks no schema confirmation (`notetypes/schema-changes#G4`). Its only question is R733's: which decks the removal moves to the target preset (U232). The save takes a safety backup first (O7). Changed 2026-10-27: this replaces a confirmation that the screen asked when `schema_modified` was false and that travelled with the save.
- After a removal the preset before it in the draft's order (O6.7) becomes selected (the first preset when it was first).

### O6.7 The draft's order

The preset menu, the selection after a removal (O6.5) and the save's write order (O7.2 step 2) use one order of the draft's presets. It is O2's comparison applied to the draft's current names: a renamed preset sorts by its new name, and a staged preset by the name it was given. When two presets tie on both the `unicase` comparison and the bytes of their names, existing presets come first, by id, then staged presets in the order they were staged. The order is applied again after every Add, Clone, Rename and Remove. Anki also re-sorts its list by name after each Add and Rename.

### O6.6 Unsaved changes and defaults (R734)

- The draft has unsaved changes when, compared with the draft's starting point under O1's equality, a preset's value or name differs, a preset was staged or removed, another preset is selected, or a deck value or global option differs. The starting point is the snapshot with O14.3's opening state applied: a stored Today-only limit that is not active is none there, so it is not a change. The check first commits the field being edited (O15.3). Dismissing the screen then asks Discard or Keep editing.
- An option shows its restore-default control when its draft value differs from its default (O2 item 5). Restoring puts the default into the draft. The three tabbed rows follow O14.7 instead.

## O7. The save (R737)

One op, named "Deck Options" (undo id `deck_options`, `conformance/undo-ops#V4`), source user. Input: the target deck; the target preset (an existing preset or one the draft staged); the draft's presets with their values and names; the staged presets; the removals; whether to save to all subdecks; the five deck values, each of which may be `keep` (O17.3); and the three global options. Changed 2026-10-27: the input no longer says whether the user confirmed a schema change (`notetypes/schema-changes#G4`).

A save whose removals contain an existing preset is a structural edit: it takes one safety backup after O7.1's checks pass and before its first write (`package/backup-triggers#T6.1`, T6.2). When the backup fails, the save is refused with `SafetyBackupFailed` and writes nothing.

### O7.1 Refusals

The save writes nothing and records no undo step when:

- the target deck is filtered (`filtered_deck`) or missing (`not_found`), or a preset the draft edits, removes or selects no longer exists (`not_found`);
- the removals contain the default preset (`default_preset`), or the target preset (invalid argument);
- validation (O4) gives an error: the result carries the issues;
- Removed 2026-10-27: the `NeedsSchemaConfirmation` refusal of an unconfirmed removal (`notetypes/schema-changes#G4`).
- after the checks above pass, the safety backup before a removal of an existing preset fails: `SafetyBackupFailed` (`package/backup-triggers#T6.2`).

Validation runs before anything is written; the effects below run in one transaction.

### O7.2 Effects, in order

1. **Removals.** Each removed preset's row is deleted, without a grave (`decks/deck-presets#P8`); `scm` and `col.mod` become now (`notetypes/schema-changes#G5`). Decks that used it are reassigned in step 3.
2. **Presets.** Written in this order: the draft's other staged or changed presets in the draft's order (O6.7), then the target preset last. A staged preset is added (a new id per `storage/ids-usn-mtime#I2`, allocated in that write order, and stamped). An existing preset is updated field by field from the preset as read, with the read bounds applied (`sched/presets#V3`, `#V8`, `decks/deck-presets#P10`). Only the fields of O3 and the name can differ. Every hidden option keeps its value as read, so a hidden field that was out of bounds is written as its V3 replacement (O3). A preset equal to the preset as read is not written, and its stored bytes stay.
3. **Assignment and deck values.** The deck set is: the target deck; with "Save to all subdecks", every normal descendant (`decks/decks#D3`), filtered decks left alone; and every normal deck whose `config_id` names no preset after steps 1 and 2 (those of removed presets, and any deck whose preset was already missing). Each deck of the set gets the target preset's id as `config_id`, and the save's five deck values written as O9 says. A deck whose record ends equal to the stored one is not written; the others are stamped (`decks/decks#D13`). Every deck of the set gets the same values, the target deck's: a descendant's own limits and desired retention, and those of a deck whose preset was removed or missing, are replaced (Anki's save; R732 and R733 name only the preset).
4. **Insertion order.** Every normal deck whose previous and current presets have different insertion orders gets its new cards re-sorted (O8). A deck with no previous preset counts as Sequential before.
5. **Steps.** The remaining steps of learning and relearning cards are translated (`sched/step-remap#R3`).
6. **Memory states.** Recompute the decks selected by `sched/memory-state#M7.1` using M4 inside this operation. Do not change the FSRS setting. Changes to parameter lists or effective desired retention trigger this work; a missing previous preset also qualifies (`sched/options/missing-preset`). Skip presets that cannot construct a next-state engine (M4.3).
7. **Global options.** Each of `newCardsIgnoreReviewLimit`, `applyAllParentLimits` and `loadBalancerEnabled` is written when the draft's value differs from the stored value (a missing key reads as its default and is not added when the value stays the default; `sched/config-keys#G1`).

- No other key is written: not `fsrs`, `fsrsHealthCheck`, `cardStateCustomizer`, nor `nextPos` (O8).
- `col.mod` moves once when anything changed (`storage/ids-usn-mtime#S5`). A save that changes nothing writes nothing and records no step.
- The change set carries every row written, the recomputed cards marked as memory-state changes (U46), so the study queue is rebuilt (U43) and counts refresh.
- Undo restores every row the save changed, removed presets and `scm` included (`notetypes/schema-changes#G5`); redo applies them again.

## O8. Re-sorting new cards (R744)

For one normal deck `D` and the order in force after the save:

1. The cards: every card of `type` 0 (new) whose `did` is `D` or whose `odid` is `D`, whatever its `queue` (suspended and buried new cards included).
2. Their notes, each once, in this order: Sequential, by note id ascending (the order the notes were added); Random, a random permutation drawn from the core's random source (the randomness seam, R1875).
3. The first note gets position 1, the next 2, and so on; every card of `D` of that note gets its note's position, also when the note has cards elsewhere. A card in a filtered deck gets it in `odue`, any other card in `due`.
4. Cards outside `D` are not touched. Positions start at 1 for each deck, whatever positions other decks hold, and `nextPos` (`sched/config-keys#G2`) does not change.
5. A card whose position is already the new one is not written; the others are stamped.

New cards added later get their positions from card generation, which reads the insertion order of their deck's preset (U27, `sched/card-data#K7`).

Because a random order cannot be reproduced, scenarios check its result as a set: each deck's positions are 1 to the number of its notes with new cards, siblings share one, and other decks are untouched (golden `sched/options/insertion-order-switch`).

## O9. Deck values written by a save (R740, R742)

For each deck of O7.2 step 3, with the save's value for each field:

| Field | Value given | Value none |
|---|---|---|
| `new_limit`, `review_limit` (This deck) | stored | removed |
| `desired_retention` (This deck) | stored | removed |
| `new_limit_today`, `review_limit_today` (Today only) | `{limit: value, today: today}` | `sched/presets#D3`: removed when its stored `today` is 0 or after today; otherwise kept with `today` = the smaller of its `today` and today − 1 |

- On the collection's first day (today is 0) a cleared Today-only limit is therefore removed, not kept.
- What the screen passes (O6.2): a Today-only value only when that tab is the one in use; so a save from a screen opened while the stored Today-only limit is not active passes none, which removes a future one and keeps a past one as it is.
- The limits in force follow from the result (`sched/presets#D2`): after clearing a Today-only limit of 50, the stored `limit` stays 50 with a past day, and the This-deck limit, else the preset's, applies.

## O10. Scheduling preferences (R760, R761, R665)

A separate op, named "Preferences" (undo id `preferences`), source user: the core's scheduling preferences save, which `conformance/deck-options-ops` E4 drives. Settings › Review submits its Settings form (below); the Load balancer toggle is deck options' own (R751, O7.2). Its input is any of:

| Setting | Key (`sched/config-keys#G2`, `sched/day-clock#D2`) | Default | Values | Stored as |
|---|---|---|---|---|
| Next day starts at | `rollover` | 4 | integer hour 0 to 23 | that integer |
| Learn ahead limit | `collapseTime` | 20 minutes | integer minutes 0 to 999 | minutes × 60, an integer |
| Load balancer | `loadBalancerEnabled` | on | boolean | `true` or `false` |

- Values outside these ranges are refused (`out_of_range`), nothing written. The screen shows the effective values: the hour of `sched/day-clock#D2`, `collapseTime` / 60 rounded down, and the load balancer read with `sched/config-keys#G1`.
- A save first reads all three effective settings, then replaces the supplied fields. An omitted field retains its effective value; it does not skip that setting's save behavior. Preserve an omitted learn-ahead value in seconds exactly: for example, 333 seconds stays 333 seconds. Do not round it through the editor's minutes or apply editor bounds to it. Explicit minute input uses the conversion in the table. Validate the supplied fields before writing anything.
- Submit the resulting `collapseTime` and `loadBalancerEnabled` values through `storage/config-table#C4`, even when they equal their read defaults. An absent row is inserted; a stored equal value keeps its bytes and stamps. This also applies to an explicitly supplied default value. A read default and an equal stored row are distinct states.
- Save `rollover` when the resulting hour differs from its effective hour before the save. When the hour is unchanged, this save does not materialize a missing rollover row. This conditional rule follows the pinned preferences save; the day query's own writes remain D5's responsibility.
- An empty request is invalid before execution: require at least one supplied field (E4). Completing omitted fields applies only after a request passes that validation.
- No other preference key is written. All actual writes belong to one Preferences undo step; no changed row means no new step. Undo restores the preceding rows exactly, including absence for a key this save inserted; redo reapplies the saved rows. These rules are separate from O7.2 step 7: the deck options save preserves a missing global key when its default stays unchanged.
- **Settings form (U160).** Settings › Review's "Next day starts at" and "Learn ahead limit" rows submit this op with exactly one field, `rollover` or the learn-ahead minutes (`review/review-preferences` P6.1). It differs from the save above in three points. (1) The field is written only when it differs from the value shown: the effective hour, or `collapseTime` / 60 rounded down; otherwise nothing is written. (2) Only that key is written: omitted fields are not completed, so no `collapseTime` or `loadBalancerEnabled` row is inserted or rewritten. (3) It is an op of source `UserNonUndoable` marked skip-undo (`engine/undo` M2, R115): no "Preferences" step, earlier undo steps kept, redo emptied. Validation, the day clock rules and the queue rebuild and count refresh (R761) apply unchanged. `conformance/deck-options-ops` E4 runs the save above, not this form.
- A change of `rollover` makes the day clock compute afresh at once (`sched/day-clock#D6`, `#D8`, `#D13`): today and `next_day_at` follow the new hour, and when the day number changes the rollover op runs (`sched/day-clock#D9`: unbury when the day moved forward past `lastUnburied`, undo history cleared).
- The change set rebuilds the study queue and refreshes deck counts at once (R761); a learn-ahead change takes effect at the next queue build. Scenario `sched/options/prefs-rollover` (recorded, O13): with the hour moved from 4 to 6, 05:00 UTC on 2030-01-17 is still day 1, so a review due on day 2 is not due; moving the hour back to 4 at that instant makes today 2 at once, unburies a card buried on day 1 and writes `lastUnburied` 2. A learn-ahead and load balancer change is then one "Preferences" step, and undo restores `collapseTime` 1200 and `loadBalancerEnabled` true.

## O11. Strings

Section names, option names, the limit tabs, the choice labels of every menu and the preset picker's label are Anki's English text, given in `decks/deck-options-strings` K2 to K6 (R736). O3's names and choice descriptions are short forms; the text shown is the one there. Only the texts of `decks/deck-options-strings#K7` are Meguri's: help texts, warning wording and the other texts K7 lists (R734, U232). This file defines codes, not text.

## O12. Differences from Anki

- **Validation** (O4, O5.1): Meguri refuses malformed, zero, negative and too-long step tokens, values outside the editor ranges and dates after today. Anki's screen splits a step text only at single U+0020 spaces and reads each piece as its first run of digits, with all the text after that run as the unit. It drops a piece that it cannot read that way, or that reads as zero. So `5x` and `-5` read as 5 minutes. A tab, a no-break space or another space character inside a piece does not separate steps: `1<TAB>2` is one step of 1 minute. A step longer than 2^31 seconds is cut to 2^31 seconds. Anki's spin boxes clamp values, and its save replaces an ignore date that comes after today's date with today's date. Today's date is the local date of the day's start (O1), so before the rollover hour it is the previous calendar day. When the replaced value equals the stored one, the preset is not written (golden `sched/options/ignore-date/future`). Both Anki and Meguri store past dates, today's date and the empty text as given (golden `sched/options/ignore-date/kept`). Anki compares the date texts as plain strings, not as dates. For the canonical `YYYY-MM-DD` form both orders agree. For other forms that `sched/fsrs-items#I1.3` reads leniently they can differ. Example: on 2030-01-15, Anki replaces `2030-1-5`, a past date, with today. Example: Anki keeps `+2031-01-01`, a future date, because it sorts below today's text. Meguri reads the text as I1.3 does (O4.2) and compares the dates it reads: it keeps `2030-1-5` as given and refuses `+2031-01-01` (`date_in_future`).
- **Opening preset** (O2 item 2): when the deck's `config_id` names no preset, Meguri opens on the default preset; Anki's screen opens on the first preset by name.
- **Global keys** (O7.2 step 7): Anki's save writes `newCardsIgnoreReviewLimit`, `applyAllParentLimits`, `cardStateCustomizer` and `fsrsHealthCheck` every time, adding them when missing, and `fsrs` when it was switched. Meguri writes the first two and `loadBalancerEnabled` only when they change, and never the others (R763, R702).
- **Parameter lists**: Anki's screen copies an older FSRS list into `fsrs_params_6` for display, so its save stores it there. Meguri never writes a parameter list (R752, R1486).
- **Ignore date**: Anki's screen fills an empty ignore date with `1970-01-01` when it shows the FSRS section, and its save stores it. Meguri keeps the empty text (both mean no cutoff, `sched/fsrs-items#I1.3`).
- **Refused ignore date in a sent preset** (O7.2): A save that recomputes with a preset it sends, whose stored cutoff text is refused (`sched/fsrs-items#I1.3`) and sorts after today's date as a string (such as `garbage`), fails in Meguri with nothing written. Anki's save first replaces that text with today's date, so it saves and recomputes (`sched/memory-state#M4.3`, `#M10`).
- **Re-sorting** (O8 step 5): Anki stamps every new card of a re-sorted deck; Meguri only the cards whose position changes (R1472).
- **Historical retention** range 0.70 to 0.97, the read bounds (R753). Anki's screen accepts 0.5 to 1.0 and then reads values outside the bounds as 0.9.
- **Step warning** on any step of 1 day or more (R743). Anki looks at the last step only.
- **Step text** (O5.2): for a step of an exact multiple of 43,800 minutes that is not a multiple of 525,600, Anki shows a rounded number of days; Meguri shows exact hours.
- **Load balancer** toggle on the deck options screen (R665, R751); Settings has none (`storage/settings-keys` S2). Anki's desktop shows none.
- **Preset removal** (O6.5): Anki's screen warns before the first schema change since a sync that the next sync must upload the whole collection; Meguri asks nothing and takes a safety backup before the save (`notetypes/schema-changes#G9`).
- **Minimum interval under FSRS** (R745): Anki's screen hides Minimum interval while FSRS is on, because FSRS does not use it (`sched/fsrs-transitions#T2.5`). Meguri, always under FSRS, shows it in Lapses as R745 asks; the stored value is still written and read by SM-2 clients. Added 2026-11-10; see O16.
- **Opening from a review** (R730, O15.1): Anki asks which deck when the studied deck is not the card's own deck; Meguri opens the card's home deck without asking.
- **After a save during a review** (O15.2): Anki's reviewer moves to the rebuilt queue's next card, which can be another card when the save changed order options; Meguri keeps the shown card first (`sched/review-session#C4`, recorded in `sched/review-session#P11`).
- **Insertion order Random**: Anki warns whenever Random is selected that, with its current scheduler, Sequential plus a New card gather order is the better way to get random new cards. No Product Contract requirement asks for this warning (R743 and R744 do not), so O4 has no code for it. The screen's R744 footer about re-sorting is a different note. Added 2026-11-10.
- **Restore Default visibility** (O6.6, O14.7): Anki compares a number with its default after rounding both to 2 decimal places; Meguri uses O1's equality.

Only the future ignore date shows in a golden (`sched/options/ignore-date/future`, with its deviation entries in `conformance/deviations.yaml`); scenarios avoid the others (O13).

## O13. Scenarios and tests

| Scenario | Covers | Golden |
|---|---|---|
| `sched/options/remap-steps` | O7.2 step 5 (`sched/step-remap#R3`) | recorded |
| `sched/options/undo-save` | O7 as one step: desired retention and steps changed, undone, redone | recorded |
| `sched/options/insertion-order-switch` | O8 through preset switches: Random as a set, Sequential exactly, other decks untouched, undo | recorded |
| `sched/options/missing-preset` | O7.2 step 3 for a deck whose preset is missing: assigned the saved preset and given the target deck's values, no remap | recorded |
| `sched/options/live-save` | a Meguri save read back by Anki: every preset and the deck decode, legacy JSON equal (T1, R762, R765) | recorded (live) |
| `sched/options/remove-preset-undo-rows` | O7.2 step 1 and the save's undo step: undo restores the removed preset's row unchanged (id, name, `mtime_secs`, `usn`, config bytes with `other`) and the deck that used it; `scm` back to its value before the save (here equal to `ls`); redo removes it again | recorded |
| `sched/options/save-writes` | O7.2 steps 1 to 4: a save that changes nothing writes no row; a changed option writes only the preset; a preset switch writes only the deck; Random re-sort from cleared positions; removal with reassignment to Default, re-sort in note order and `scm` moving past `ls` (it did not before) | recorded |
| `sched/options/ignore-date/kept` | O3/O4.2 ignore date: past, yesterday, today's date (also before the rollover hour) and empty stored as given | recorded |
| `sched/options/ignore-date/future` | O12: Anki's save stores today's date for a later date; Meguri refuses (deviation) | recorded |
| `sched/options/remap-floor-shortened` | O7.2 step 5: shortened steps keep at least one remaining step (`sched/step-remap#R2`) | recorded |
| `sched/options/remap-passed-step-inserted` | O7.2 step 5: inserted steps no longer than the passed step keep the remaining count (`sched/step-remap#R2`) | recorded |
| `sched/options/nested-deck-opening-preset` | O2 item 2 and O6: the screen for a nested deck opens on that deck's own preset, not on its parent's or Default; a save without a preset change edits only that preset and reassigns no deck | recorded |
| `sched/options/insertion-order-option` | O8 when the option changes on a preset used by two decks | recorded |
| `sched/options/deck-limits` | O9: set, cleared on day 0, cleared later, a future Today-only limit, This deck | recorded |
| `sched/options/subtree` | O7.2 step 3 with "Save to all subdecks" | recorded |
| `sched/options/remove-preset` | O7.1, O7.2 steps 1 and 3: removal, reassignment with the target deck's values, `scm`, `default_preset`, undo | recorded |
| `sched/options/globals` | O7.2 step 7 for the two limit keys | recorded |
| `sched/options/prefs-rollover` | O10 (`conformance/deck-options-ops#E4`) | recorded |
| `sched/options/remap-answered/learning` | O7.2 step 5 for a learning card reached by answering: an added learning step it has not reached, and a relearning-only edit that leaves it alone (`sched/step-remap#R2`, `#R3`) | recorded |
| `sched/options/remap-answered/relearning` | O7.2 step 5 for relearning cards reached by answering, on their first and second steps, as their presets' relearning steps grow or shrink, and a learning-only edit that leaves a relearning card alone (`sched/step-remap#R2`, `#R3`) | recorded |
| `sched/options/staged-presets` | O6.3, O6.4, O6.7 and O7.2 step 2 through a save: Add saved to a deck (the stored preset equals `decks/deck-presets#P4`'s, the deck gets the new id), Clone with an unsaved edit, Rename of an existing preset (stamped), undo | planned: no scenario file yet. Blocked until `conformance/deck-options-ops#E1` has members for Add, Clone and Rename, with their schema and oracle driver |
| `sched/options/step-text-units` | O5.1 and O5.2 for whole units: `2m 15m 3h 4h 2d` read and written | planned: no scenario file yet. Blocked until `conformance/deck-options-ops#E6` has an oracle driver and a Meguri executor |
| `sched/options/step-text-seconds` | O5.1 and O5.2 for steps that are not whole minutes, below and above one minute, read back to the same `f32` | planned, as above (E6) |
| `sched/options/step-text-rounding` | O5.2 rules 1 to 3 for stored `f32` values just above a whole second (7/60, 40/60) | planned, as above (E6) |
| `sched/options/step-text-empty` | O5.1: empty text, space-only text and tab-only text read as no steps | planned, as above (E6) |

Meguri's executor runs the recorded scenarios that `conformance/scenarios/sched/area.yaml` lists as active with U49's adapters; the two `remap-answered` scenarios are not listed there yet and stay pending (`conformance/deck-options-ops#E3`).

Meguri's own tests (no oracle): O2's snapshot on a collection with an out-of-range preset (V3 replacements shown), a missing preset (`preset_missing`), use counts and order; O4's every code and the "changed values only" rule; O4.3's tabbed-row `field` on each tab and its rounding examples (0.955 no warning, 0.695 `strong_warning`, 0.70 `warning`); O5's two tables and round trips; the step-text issues of O4.2 and O5.1 (malformed, zero, negative and too-long tokens, and tokens separated by other white space) with their `index` and `token` (no golden: Anki's screen drops or reads such tokens, O12); O6's staging (add, clone with unsaved edits, rename, remove with `scm <= ls` committing with no confirmation input, selection after removal, use counts, O6.7's order after a rename and after staging, with ties, and the save's write order and staged id allocation); the safety backup before a save that removes an existing preset, and none before one that only drops a staged preset; O7.1's refusals each writing nothing; O7's undo restoring presets, decks, cards and `scm`; O7.2 step 7 not adding missing keys; O10's ranges, its undo step and the day clock recomputing. Swift tests in CoreBridge cover the snapshot and validation API (U49 Verification).

## O14. Limit and retention tabs in detail (R740, R742)

Added 2026-11-10 for U233. Anki's rule, which decides what a save sends for the five deck values (O9). It refines O6.2 and O6.6; where their short wording differs, this section decides.

The tab state (the active tab, each tab's remembered and opening values, the fallback) is screen state, kept by U233's limit tabs, not by the core draft. The core draft holds only the values of O14.2's "Draft value" column, and the screen writes each of them as a plain field edit. O6.2's short rule (set the active tab's value, clear the more specific ones) is not enough for a switch: it does not put a less specific tab back to its opening value.

### O14.1 Tabs and their values

- New cards/day and Maximum reviews/day each have three tabs, from least to most specific: Preset, This deck, Today only. Desired retention has two: Preset, This deck. Each row's tabs are independent of the other rows'.
- Each tab keeps a **remembered value**, a number or none, for as long as the screen is open. At opening it starts as:
  - Preset: the opening preset's value of the option; never none. O14.4 replaces it when another preset is selected. It is not tied to the draft afterwards: after an edit on Preset and a switch to a more specific tab, Preset remembers the edit while the draft holds its opening value (O14.2).
  - This deck: the deck value (O2 item 3) when set, else none.
  - Today only: the stored Today-only `limit` when it is active (O2 item 3), else none.
- Today only also has a **fallback**: the stored Today-only `limit` whatever its day, or none when the deck has no Today-only limit stored.
- Exactly one tab is **active**. The row shows and edits the active tab's remembered value. Editing changes that remembered value.
- The active tab always holds a number (O14.3 gives it one when it becomes active). The user cannot enter none: emptying the field, or entering text that is not a number, changes nothing, and the field shows the remembered value again when it is committed (Anki keeps the previous value). A tab is none in the draft only when it is more specific than the active tab (O14.2).
- A committed number outside O3's editor range, or one with a fraction on a limit row, also changes nothing: the remembered value stays and the field shows it again. So 10000 on New cards/day and 65 % on Desired retention leave the row as it was. Anki clamps instead (10000 becomes 9999, 65 % becomes 70 %; O12). The core's `out_of_range` and `not_whole` (O4.2) still apply to drafts that other callers build.

### O14.2 What the draft holds

With tab A active, the draft holds for each tab of the row:

| Tab | Draft value |
|---|---|
| A | A's remembered value |
| a tab less specific than A | its **opening value**: for This deck, its value when the screen opened; for Preset, the preset's draft value when that preset was selected (at opening, or by O14.4) |
| a tab more specific than A | none |

So a value edited on a tab and then left behind by choosing a more specific tab is not saved. The tab still remembers it: choosing that tab again shows the edited value and puts it back in the draft. Choosing a less specific tab clears the more specific ones in the draft without losing what they remember.

### O14.3 Opening and switching

- **Opening.** The active tab is the most specific tab whose remembered value is not none. O14.2 then applies at once: a stored Today-only limit that is not active is none in the draft from the start. This opening state is the draft's starting point and is not an unsaved change (O6.6). A save from an untouched screen therefore sends it, and O9 turns it into: a future Today-only limit removed, a past one kept as it is.
- **Switching.** When the user makes tab T active, T's remembered value is kept if it has one. Otherwise it becomes T's fallback (Today only only), else the value the row showed just before the switch. That value is T's remembered value from then on, and goes into the draft by O14.2. Choosing the active tab again changes nothing.

### O14.4 Selecting another preset

Selecting another preset (O6.1, O6.3, O6.5) gives the Preset tab of each row the newly selected preset's draft value as both its remembered and its opening value. The active tab stays as it is, and This deck and Today only keep their remembered values. When Preset is active, the row shows the new preset's value.

The Preset tab's old remembered value is dropped. A Preset edit left behind by a more specific tab (O14.2) is therefore lost once another preset is selected, also when the user then selects the first preset again: its draft value, which is its opening value, is what the tab remembers then.

### O14.5 Examples (New cards/day)

Preset value 20 at opening unless the row says otherwise. Today is day 100.

| Stored deck values | User actions | Row shows | Save sends (then O9) |
|---|---|---|---|
| none | open | Preset, 20 | This deck none, Today only none |
| none | open, choose This deck | This deck, 20 | This deck 20 |
| This deck 5 | open | This deck, 5 | This deck 5 |
| This deck 5, Today only 10 for day 100 | open | Today only, 10 | This deck 5, Today only 10 |
| This deck 5, Today only 10 for day 100 | open, choose Preset | Preset, 20 | both none: `new_limit` removed, Today-only limit kept with day 99 |
| Today only 10 for day 97 | open | Preset, 20 | Today only none: the stored limit stays as it is |
| Today only 10 for day 97 | open, choose Today only | Today only, 10 (the fallback) | Today only 10 for day 100 |
| none | open, edit Preset to 30, choose This deck | This deck, 30 | preset 20 (unchanged), This deck 30 |
| none | open, edit Preset to 30, choose This deck, choose Preset | Preset, 30 | preset 30, This deck none |
| This deck 5 | open, choose Today only, edit to 8, choose This deck | This deck, 5 | This deck 5, Today only none |
| This deck 5 | the same, then choose Today only again | Today only, 8 | This deck 5, Today only 8 for day 100 |
| none | open, edit Preset to 30, choose This deck, select preset B (value 25), select the first preset again, choose Preset | Preset, 20 | first preset 20, This deck none |

Desired retention follows the same rules with its two tabs. This deck has no fallback, so choosing This deck when the deck has no value of its own shows the preset's value just shown.

### O14.6 Warnings and tests

- The warnings of O4.3 read the values the rows show: `reviews_below_ten_times_new` compares the two rows' shown values, and `retention_low` and `retention_high` the shown desired retention.
- Meguri's tests (no oracle; the screen state is not core output): every row of O14.5 and O14.7, the same for Maximum reviews/day and for Desired retention's two tabs, O14.4 with each tab active, an emptied field on each tab, and the opening state not counting as an unsaved change. What each sent state writes is covered by O9's scenario `sched/options/deck-limits`.

### O14.7 Restore Default on the tabbed rows (R734)

- Each tabbed row has one Restore Default control, whichever tab is active. It compares the value the row shows (the active tab's remembered value) with the preset option's built-in default: 20 for New cards/day, 200 for Maximum reviews/day, 0.90 for Desired retention, under O1's equality. It shows when they differ.
- Restoring sets the active tab's remembered value to that default, as an edit on that tab would. The active tab stays active and O14.2 puts the value into the draft. Restoring never sets a tab to none and never switches tabs.

| Stored deck values | User actions | Row shows | Save sends (then O9) |
|---|---|---|---|
| none, preset value 30 | open | Preset, 30, with Restore Default | nothing changed |
| none, preset value 30 | open, Restore Default | Preset, 20, no Restore Default | preset 20, This deck none |
| This deck 5 | open, Restore Default | This deck, 20 | This deck 20 (`new_limit` 20) |
| Today only 10 for day 100 | open, Restore Default | Today only, 20 | Today only 20 for day 100 |
| This deck 20 | open | This deck, 20, no Restore Default | This deck 20 |

## O15. Opening the screen and leaving it (R730, R734, R719)

Added 2026-11-10 for U232. The screen's placement, layout, wording and dismissal are Meguri's (`docs/design/native-interface-contract.md` N11.9 and the screen contract `deckOptions.options`). This section states which deck the screen opens for and the save and leave rules Meguri shares with Anki; sentences marked "for information" describe Anki only and require nothing.

### O15.1 Which deck

| Entry point | Target deck (O1) |
|---|---|
| a deck's menu in the deck list, the deck page | that deck |
| the key O on the deck list and the deck page (R223) | the selected or shown deck |
| Deck ▸ Deck Options… (⌥⌘O, R283), outside a review | the selected deck |
| during a review: the review session's menu, Deck ▸ Deck Options… (Mac), and the key O (R241, R421) | the current card's home deck: its `odid` when that is not 0, else its `did` (`sched/card-data#K2`) |
| the finished state's limit text (U155) | the deck that finished |

- During a review with no current card (the session waits or has finished), Anki opens the deck being studied. Meguri does the same: the review entries target the deck the session studies, when it is a normal deck (a filtered deck has no options screen, O1).
- A filtered deck has no deck options screen (O1). For a filtered deck, Anki's Options command opens that deck's own filtered-deck settings instead. Which screen Meguri opens for a filtered deck is the entry point's contract, never this one.
- For information: in a review, Anki asks which deck when the card's home deck or current deck differs from the deck being studied (for example when a parent deck or a filtered deck is studied), offering those decks with normal decks first. Meguri does not ask (R730, O12).

### O15.2 After a save during a review

The save rebuilds the study queue (O7.2). The review continues by `sched/review-session#C4`: the shown card stays first while the rebuilt queue still presents it. A save that changes nothing records no step and does not rebuild (O7.2). For information: Anki's reviewer moves to the rebuilt queue's next card instead (O12).

### O15.3 Saving and leaving

- Before a save, and before the unsaved-changes check when the screen closes, the field being edited is committed first, as Anki does. A value typed but not yet committed is therefore saved, and counts as a change when the screen closes. This holds for Meguri's Save button, ⌘S, ⌘↩ and every leave of O6.6's check.
- Anki saves with Control+Enter, which its macOS build shows and takes as ⌘↩. Meguri takes ⌘↩ and ⌘S (R734).
- For information: Anki's screen closes after a successful save. What Meguri's screen does after a save is the screen contract's (`deckOptions.options`, N11.9, U232).
- In Anki, closing the screen with unsaved changes asks whether to discard them: confirming closes without saving and cancelling keeps the screen open. Meguri's Discard / Keep editing prompt (R734) is the same choice. O6.6 decides what counts as an unsaved change. Values are compared as `f32` (O1), so a typed value that rounds to the stored `f32` is not a change.
- The save's undo step is named "Deck Options" (O7, R719). Undo after closing the screen restores every row the save changed (O7.2) and rebuilds the queue.

## O16. Options Anki's screen shows only without FSRS

Added 2026-11-10. Anki's FSRS screen hides the SM-2 options that R752 hides. It also hides Minimum interval (Lapses), which R745 keeps in Meguri. FSRS never reads that value (`sched/fsrs-transitions#T2.5`). The control only edits the stored `lapse.minInt` that SM-2 clients use. Anki shows the relearning-steps warning against Minimum interval only without FSRS, so Meguri has no such warning. O12 records the difference. R745 keeps the row.

## O17. The native deck options page (Meguri UI)

Added 2026-11-20 (`docs/design/native-interface-contract.md` N20.9, decided by Antoine, option 6B). Extended 2026-11-25 at the user's request: Display Order under a collapsed Advanced disclosure, and New Preset… beside Preset.

Changed 2026-11-29: the owner's chat picks "1B 2C 3B 4A" (N20.9) replace the 2026-11-20 rows and the 2026-11-25/27 Advanced disclosure. The page now has a main page and one sub-page per section (3B), choice rows that fit the width (1B), a scope menu on the three rows a deck can override (2C) and one explicit Save for everything (4A). This section states the page as it is now. The core of this file is unchanged except for O17.3: the save input and the warnings with kept deck values (also O4.3).

Changed 2026-11-29 (follow-up, the owner's chat after he reviewed the merged page on macOS): the Advanced section row has no summary (O17.1). The Advanced page explains each option under its label, shows the unit after Maximum interval and groups the three global options under "All Decks" (O17.6). The core is unchanged.

The subsections are in reading order: O17.1, O17.5, O17.6, O17.7, O17.2, O17.3, O17.4.

### O17.1 The main page

Top to bottom, on every platform:

| Group | Row | Option (O3) | Editor | Checks (O4) |
|---|---|---|---|---|
| Status | the status rows, only when they apply (O17.7) | | | |
| Preset | Preset | the target preset (O6.1) | a menu of the snapshot's presets in O2's order, and New Preset… | |
| Daily Limits | New Cards per Day | `new_per_day`, deck `new_limit` and `new_limit_today` (O17.5) | integer 0 to 9999 | `out_of_range`, `not_whole` |
| Daily Limits | Maximum Reviews per Day | `reviews_per_day`, deck `review_limit` and `review_limit_today` (O17.5) | integer 0 to 9999 | `out_of_range`, `not_whole`, `reviews_below_ten_times_new` |
| Memory | Desired Retention | `desired_retention`, deck `desired_retention` (O17.5) | 70 % to 99 %, whole percent, stepper 1 % (O3) | `out_of_range`, `retention_low`, `retention_high` |
| Sections | New Cards, Lapses, Display Order, Burying, Audio, Auto Advance, Advanced | the sub-pages (O17.6) | a navigation row with a summary value (none on Advanced) | the error symbol (below) |

- The preset footer is O6.1's use count of the selected preset. When O2's `preset_missing` holds, the footer adds that the deck's preset is missing and that saving gives the deck the selected preset. The footer only says what a save will do: an untouched page on such a deck has no unsaved change (O6.6), so Save stays disabled until the user changes something.
- Daily Limits has no footer. Memory's footer is the desired-retention sentence alone. The 2026-11-20 "own value" footers are removed: the scope captions (O17.5) now show those facts.
- The section rows are one grouped list. Each pushes its sub-page. Every row except Advanced shows a short summary of the selected preset's draft values:

| Row | Summary |
|---|---|
| New Cards | the Learning steps text as the field shows it, or "None" for no steps |
| Lapses | the Relearning steps text, or "None" |
| Display Order | the K5 label of Review sort order |
| Burying | "Off" when the three options are off, "On" when the three are on, "Some" otherwise |
| Audio | "On" when audio plays automatically (`disable_autoplay` false), "Off" when it is true |
| Auto Advance | "Off" when both times are 0, else "On" |
| Advanced | none: only the system chevron. Changed 2026-11-29 (follow-up): the row showed Maximum interval in days ("36,500 days"). |

- On iOS, while the draft has unsaved changes, Back on a section or choice page goes up one page only, with no back-history menu (O17.6).
- A section row whose sub-page holds an O4 error shows the error symbol (`xmark.octagon`, system red) before its summary, or on Advanced before the chevron. VoiceOver reads its value as "Contains an error". With no error, the Advanced row's VoiceOver value is empty.
- An emptied field or text that is not a number changes nothing, and the field shows its value again when committed. A committed value outside the range is kept in the draft and gives O4's error, which disables Save. O17.6 gives the one exception (the Auto Advance times).
- There are no limit tabs: O14 does not apply. The scope menu of O17.5 takes their place.
- Changed 2026-11-29: the warnings compare the values the rows show, kept deck values included (O17.3, O4.3). `reviews_below_ten_times_new` compares the two limit rows, and the retention warnings the Desired Retention row. This replaces the 2026-11-20 rule that the deck's own values play no part in them, which held while the rows showed only preset values.
- Not shown, and so not changed: the hidden options (O3, R752: the FSRS switch and parameters, Easy Days, the SM-2 options, the graduating intervals), the Timers section (`cap_answer_time_to_secs`, so `answer_seconds_high` never shows) and the on-screen timer options. No Clone, Rename, Remove or Save to All Subdecks ("save to all subdecks" is off), no restore-default controls, no review-time sheet, no two-column layout.
- **New Preset…**, beside the picker (stacking at compact width as needed), prompts for a name in a native form. Trim surrounding whitespace; a blank name cannot be submitted. The existing core draft Add applies O6.3/P7's canonical naming, stages built-in defaults and selects the returned preset. Its use count is 0 until saved (O6.3). Save creates all staged presets and assigns the currently selected preset to this deck. Cancel name entry changes nothing; discarding the page creates nothing. No UI naming or scheduler rules replace the core's.
- Edits, selections and Add are serialized. While Add is in flight, further edits, selection, submission and Save are disabled. Save waits for pending edits; obsolete completions cannot replace a newer draft. Switching between existing and staged presets keeps every preset's draft values and O6.1/O6.3's use counts.
- During a review the screen is not offered in this version (N20.9); O15.1's review rows apply once it is.

### O17.5 The three rows a deck can override (2C)

| Row | Preset field | This deck | Today only |
|---|---|---|---|
| New Cards per Day | `new_per_day` | `new_limit` | `new_limit_today` |
| Maximum Reviews per Day | `reviews_per_day` | `review_limit` | `review_limit_today` |
| Desired Retention | `desired_retention` | deck `desired_retention` | none |

- **Value shown.** The row always shows the value in force: an active Today-only limit (its stored day is today, O2 item 3), else the This-deck value, else the selected preset's draft value.
- **Scope caption.** Under the label, a small menu states the scope:
  - "Preset value": the row shows the preset's value.
  - "This deck only": a This-deck value is in force. When it differs from the selected preset's draft value, the caption adds that value: "This deck only · preset is 20".
  - "Today only": an active Today-only limit is in force (limit rows only). It adds the preset's value in the same way: "Today only · preset is 20".
  - The number in a caption is the preset's value written as the row writes it: an integer for a limit, a whole percent for the retention.
- **Menu items.**
  - "Use Preset Value (20)", with the selected preset's draft value: drops the deck's own value, that is the This-deck value and an active Today-only limit. The row then shows and edits the preset's value.
  - "This deck only": the number now edits the deck's own value. It starts from the deck's This-deck value when the draft holds one; else from the This-deck value the row had earlier in this draft, before a Use Preset Value; else from the value the row showed. An active Today-only limit is dropped. The preset's draft value does not change: an edit made earlier on Preset value stays in the draft and is saved (unlike O14.2's tab rule).
  - The current scope has a checkmark. While Today only is in force, no item has one.
- **Editing.** On Preset value, an edit changes the selected preset's draft value, which every deck that uses the preset shares (O17.3). On This deck only, an edit changes the deck's value. On Today only, the number is read-only.
- **Today only.** Nothing on the page creates a Today-only limit. An active one (for example, synced from Anki) is shown as the value in force, with the Today only caption. The save keeps it byte for byte unless the user picks one of the two menu items. A stored one that is not active (a past or a future day) is never shown, and the save always keeps it byte for byte.
- **A new study day.** When the day changes (`sched/day-clock`) while the page is open:
  - A draft with no unsaved change is read again silently, so today's date, and with it the ignore date's bound, follows the new day.
  - A changed draft is asked about only when a row shows a Today-only limit: the changed-elsewhere row shows (O17.7). While that row shows, the scope menu is disabled until Reload or Keep Editing. Keep Editing's fresh read gives the Today-only state in force on the new day.
  - A day change during a read is handled once the read lands: the page reads again.
  - So a Today-only limit that has ended is never shown as in force, nor used as the start of This deck only.
- **Preset switch.** The captions and Use Preset Value's number name the selected preset's draft value, so they follow a preset switch (O17.2). On Preset value, the row then shows the new preset's value.
- **Issues.** Errors on the deck fields (`new_limit`, `new_limit_today`, `review_limit`, `review_limit_today`, deck `desired_retention`) show under their row. So do the row's warnings (O4.3's tabbed-row rule: `field` is `reviews_per_day` or `desired_retention`).

Examples for New Cards per Day. The preset value is 20 and today is day 100. "Save sends" is O17.3's input; O9 then writes it.

| Stored deck values | User actions | Row shows | Save sends (This deck, Today only) |
|---|---|---|---|
| none | open | Preset value, 20 | keep, keep |
| none | This deck only, edit to 30 | This deck only · preset is 20, 30 | 30, keep |
| none | This deck only, then Use Preset Value (20) | Preset value, 20 | none, keep: nothing written |
| This deck 5 | open | This deck only · preset is 20, 5 | keep, keep |
| This deck 5 | Use Preset Value (20) | Preset value, 20 | none, keep: `new_limit` removed |
| This deck 5, Today only 10 for day 100 | open | Today only · preset is 20, 10, read-only | keep, keep |
| This deck 5, Today only 10 for day 100 | This deck only | This deck only · preset is 20, 5 | 5, none: the Today-only limit kept with day 99 |
| Today only 10 for day 100 | This deck only | This deck only · preset is 20, 10 | 10, none: the Today-only limit kept with day 99 |
| This deck 5, Today only 10 for day 100 | Use Preset Value (20) | Preset value, 20 | none, none: `new_limit` removed, the Today-only limit kept with day 99 |
| This deck 5 | edit to 8, Use Preset Value (20), then This deck only | This deck only · preset is 20, 8 | 8, keep |
| none | edit Preset value to 30, then This deck only | This deck only, 30 | 30, keep; the preset's 30 is saved too |
| This deck 5, Today only 10 for day 103 | open, then Use Preset Value (20) | This deck only · preset is 20, 5; then Preset value, 20 | none, keep: `new_limit` removed, the future limit kept byte for byte |

On the collection's first day (today is 0), a dropped Today-only limit is removed (O9).

### O17.6 Sub-pages and choice rows (1B, 3B)

Each section row pushes a page titled with its K2 section name. Option names are K3's, in its sentence case; choice labels are K5's, in O3's menu order. The main page keeps K10's title case. Every value is the selected preset's draft value, except the global options. Sub-pages have only Back. Leaving a sub-page keeps the draft. On iOS, while the draft has unsaved changes, Back on a section page or a choice page goes up one page only: there is no back-history menu, which could close the draft without asking (O6.6).

| Page | Options (O3), in order | Editor | Footer |
|---|---|---|---|
| New Cards | Learning steps; Insertion order | step text; choice | under Insertion order: saving a new insertion order re-sorts the new cards of every deck that uses the preset (R744, O8) |
| Lapses | Relearning steps; Minimum interval; Leech threshold; Leech action | step text; integer 1 to 9999; integer 1 to 9999; choice | |
| Display Order | the five Display Order options | choices | |
| Burying | Bury new siblings; Bury review siblings; Bury interday learning siblings | toggles | what a sibling is, and that a buried sibling returns the next day |
| Audio | Don't play audio automatically; Skip question when replaying answer | toggles | |
| Auto Advance | Seconds to show question for; Seconds to show answer for; Wait for audio; Question action; Answer action | seconds (below); seconds; toggle; choice; choice | |
| Advanced | Maximum interval; Historical retention; Ignore cards reviewed before; then, as the last group under the header "All Decks", the global options New cards ignore review limit, Limits start from top and Load balancer | integer 1 to 36500, with the unit "days" after the field (below); 70 % to 97 %, whole percent, stepper 1 %; toggle and date (below); toggles | under the All Decks group: these three apply to every deck, not only to decks that use this preset |

- **Steps.** A step text is checked when the field commits (focus loss, Return). A valid text is then shown as O5.2 writes its steps. The step issues of O4 show under the row.
- **Issues.** Every numeric and steps field shows its O4 issues under its row. An error disables Save and marks the section row (O17.1).
- **Auto Advance times.** 0 to 9999 seconds. The field shows one decimal place, and 0 shows as the placeholder "Off". An emptied field means 0 (the exception to O17.1's rule). A value with more decimals is stored as typed (O3).
- **Ignore cards reviewed before.** A toggle. It is off when the stored text is empty or `1970-01-01` (both mean no cutoff, `sched/fsrs-items#I1.3`).
  - When it is on, a date picker up to today's date (O1) and the line "<included> of <total> cards included" (O2 item 7: M5 is asked again for each date picked). The line has the warning symbol when M5's flag is set.
  - Turning it on starts at today's date, because the core has no read of the collection's creation date.
  - Turning it off sets the empty text, or sets the stored text again when that was `1970-01-01`.
  - A stored text that is not a date on or before today's date shows as read-only secondary text. It stays as stored until the user picks a date (O4.1 checks only changed values).
- **Global options.** Changed 2026-11-29 (follow-up): the three are the Advanced page's last group, under the section header "All Decks", with a footer saying that they apply to every deck, not only to decks that use this preset (K10). On this page the group replaces R735's "Global" text: no label shows "Global". VoiceOver learns from the group that they are global: it reads the header as a heading before the three and the footer after them. Each of the three toggles also has the VoiceOver hint "Applies to every deck." (K10), so a user who reaches one out of reading order, by the controls rotor or by Tab, still hears that it is global. The Load balancer label is Meguri's (K7). The values are the draft's (O2 item 4), and the save writes those that changed (O17.3).
- **Descriptions.** Added 2026-11-29 (follow-up): each of the six Advanced options has a one-line description under its label, which wraps when needed, in the system's secondary subtitle style, as System Settings explains a row (K10). The controls stay trailing. Under Ignore cards reviewed before, the count line and the issue lines follow the description; the issues of the other options also show under it.
- **Maximum interval's unit.** Added 2026-11-29 (follow-up): the unit follows the field in secondary text, "days", or "day" when the field's draft value is 1 (K10, K1's plural rule).
- **Choice rows.** Insertion order, Leech action, the five Display Order lists, Question action and Answer action:
  - Compact width (iPhone, narrow iPad, and any accessibility text size on iOS): a navigation row with the label, the current value as secondary text, and a chevron. It pushes a page titled with the option's name. The page lists every choice of O2 item 5 in O3's menu order, with a checkmark on the current one and a one-line explanation under each (Meguri's help strings). It has no info button and no footer. Picking a choice moves the checkmark and stays on the page, as Settings does.
  - Mac and regular-width iPad: one row with the label, a small `info.circle` help button right after it, and a native menu picker trailing at its own width. The help opens N20.9's popover or sheet: a title, an intro and one line per choice. Never `LabeledContent` with a custom stacked label and a menu of unbounded width.

### O17.7 Status rows, Save and refusals (4A)

- **Status rows.** Plain native rows in their own first group, shown only when they apply:
  - Changed elsewhere: the draft has unsaved changes (O6.6) and the target deck, a preset or the collection config changed outside the page. The row says the options were changed elsewhere and has Reload and Keep Editing. While the row shows, Save is disabled; the row explains why, and no save-unavailable row is added. Reload reads a new snapshot (O2); the draft is lost.
  - Keep Editing keeps the page's own edits, not the stale draft. O7's save refuses a draft read before a change elsewhere (the decks, presets and config must be untouched since its read), so Keep Editing moves the page's edits onto a freshly read core draft. Options the page did not change take their new values. Applied again: the preset options the page edited, the deck values it changed through the scope menu or a This-deck edit, a Today-only limit it ended, the global options it changed, its staged presets (staged again, in their order) and the selected preset. The row then hides. Save is then available only when the usual conditions pass: no O4 error and the collection admits the change (for example, no sync running); otherwise the save-unavailable row shows. The save checks against the fresh read. A deck value still at keep (O17.3) keeps what the deck holds then.
  - When the edits cannot be applied (a preset is gone, or the core refuses an edit), the row stays, with Reload only. The same Reload-only row shows when the core refuses an edit the page made.
  - Save unavailable: the draft has unsaved changes, Save is disabled and the changed-elsewhere row is not shown. One line gives the reason, from the first condition that holds, in this order: an O4 error in the draft (on a sub-page too); sync running; the collection not ready; a review in progress; Undo running; an export running; a transfer running; any other collection work. The conditions after the first mirror the collection's general admission of a change, so "a review in progress" is shown only when that condition holds; it does not make the page reachable during a review (O17.1).
- **Save.** Save stays on the main page's toolbar, as its confirmation button. ⌘S works through File › Save and the toolbar; ⌘↩ through the toolbar button. File › Save (⌘S) saves only while the main Deck Options page is the top page, so its refusals show there; a section page offers only Back. The field being edited is committed first (O15.3). One Save covers the main page and every sub-page: one draft, one O7 save, one "Deck Options" undo step.
- **Refusals.** A refused save always explains itself: the issues show under their rows (O4), the section row of a sub-page that holds one shows the error symbol (O17.1), and, when none of the refusal's issues belongs to a row the page shows, an alert says that some options are not valid, so nothing was saved. Nothing is written (O7.1), and the draft stays as it was.

### O17.2 Switching the preset

Selecting another preset makes it the target preset (O6.1). The rows on Preset value, the captions (O17.5), the section summaries and every sub-page then show its draft values (an edit made to the first preset stays in the draft and is saved too, O6.2). A save that only switches the preset writes the deck's `config_id` (O7.2 step 3) and no preset row (step 2 writes a preset only when it differs from the preset as read). It still applies O7.2 steps 4 to 6, which follow from the change of preset as in Anki: new cards are re-sorted when the two insertion orders differ, the remaining learning steps are translated, and memory states are recomputed when the desired retention in force changes.

### O17.3 The save

- O7's save, with: the draft's presets (including staged presets and edits to previously selected presets, from the main page and every sub-page), no removals, "save to all subdecks" off, the three global options as the draft holds them (O7.2 step 7 writes each one that changed), and the five deck values below.
- **Keep** is a value of O7's deck-value input, used only by this page: O9 writes nothing for that field and the deck record keeps it byte for byte. O9's "value given" and "value none" would rewrite a Today-only limit's day (or remove a future one).
- Changed 2026-11-29: the five deck values are keep when the page opens. A value becomes a real O9 value only when the user changes it through the scope menu or by an edit on This deck only (O17.5). The core's edit of a deck field ends its keep. An edit on Preset value leaves the deck values as they are.

| User action on a row | This-deck field | Today-only field (limit rows) |
|---|---|---|
| none, or edits on Preset value | keep | keep |
| Use Preset Value | none | none when an active Today-only limit was in force, else keep |
| This deck only | its start value (O17.5) | none when an active Today-only limit was in force, else keep |
| an edit on This deck only | the edited number | as the menu item left it |

- O9 then writes the real values: none removes a This-deck value; none on an active Today-only limit keeps it with day today − 1, so it is no longer in force (on day 0 it is removed). A Today-only limit that is not active is always keep.
- The target deck is written only when its `config_id` changes or a real deck value changes its record (O7.2 step 3).
- **Warnings with kept values.** Changed 2026-11-29, a core change: O4.3's warnings compare the values the rows show, kept deck values included. A kept This-deck value counts as stored, and a kept Today-only limit counts when it is active (O2 item 3). Before, a kept value played no part, because the 2026-11-20 rows showed only preset values.
- A preset that the save writes keeps every field the page does not show as read, with the read bounds applied (O3's hidden-options rule, as Anki writes it): a field only another client could have stored out of bounds is written as its V3 replacement. Every preset the save does not write keeps its stored bytes.
- A change to a preset applies to every deck that uses it: the save writes the preset row, not the decks.
- Refusals and the undo step are O7.1's and O7's ("Deck Options"); the page explains a refusal by O17.7. After a save the screen closes (N20.9).

### O17.4 Tests

| Case | Required result |
|---|---|
| Open on a deck with a This-deck new limit, an active Today-only review limit and its own desired retention; change Leech threshold; save | The preset's `leech_threshold` changes; the deck's values and their stored days are unchanged byte for byte. The rows show This deck only, Today only (read-only) and This deck only, each with "preset is N" when it differs. |
| A future Today-only limit (stored day after today); switch preset; save | `config_id` changes; the Today-only limit stays as stored (keep), unlike O9's none. |
| Switch to a preset with another insertion order and save | `config_id` written, no preset row written, new cards re-sorted (O8). |
| Edit a shared preset used by 3 decks; save | One preset row written; all 3 decks use the new value; the footer read "Used by 3 decks. Changes apply to all of them." |
| 10000 in New Cards per Day; 65 % in Desired Retention; an empty field | `out_of_range` under the row and Save disabled; the empty field shows its value again. |
| Add with whitespace-only name; cancel name entry | No staged preset; no write. |
| Add a name equal to an existing name; switch existing/staged; Save | Core P7 name, built-in defaults; draft edits and counts preserved; creation and target assignment in one undoable save. |
| Add, edit Display Order, then discard; reopen | No preset or edits persisted. |
| Change each Display Order choice, including gather 5 and review 6, 5, 11, 12; save and reopen | Exact values round-trip; labels and order are K3/K5; all other preset, deck and global values preserved. |
| Untouched page; open and leave every sub-page; back | Nothing written, no step, no prompt. |
| A change, then Cancel (it replaces back) or another sidebar row | "Discard changes?"; Keep Editing keeps the draft; Discard leaves with nothing written. |
| No deck values stored; on New Cards per Day pick This deck only, then Use Preset Value; save | Nothing written, no step. |
| An active Today-only new limit; edit Maximum Reviews per Day on Preset value; save | The preset row written; the Today-only limit unchanged byte for byte, its day included. |
| A This-deck new limit of 5 and an active Today-only new limit of 10; pick Use Preset Value; save. Again from the same state with This deck only | Use Preset Value: `new_limit` removed, the Today-only limit kept with day today − 1; the preset's limit is in force. This deck only: the row edits the This-deck value 5; `new_limit` as stored, the Today-only limit kept with day today − 1; the This-deck limit of 5 is in force and the Today-only limit no longer is. |
| Changed elsewhere with page edits; Keep Editing; Save | The page's edits are applied to a freshly read draft; options the page did not change take their new values; the save succeeds. |
| Changed elsewhere after the page's edited preset was removed elsewhere; Keep Editing | The edits cannot be applied: the row stays with Reload only. |
| The study day changes while the page shows an active Today-only limit; once untouched, once with a change | Untouched: the options are read again silently and the row no longer shows the limit. Changed: the changed-elsewhere row shows and the scope menu is disabled until Reload or Keep Editing. In neither case does This deck only start from the ended limit. |
| The study day changes on an untouched page without a Today-only limit; again with a change | Untouched: read again silently; the ignore date's bound is the new today's date. Changed: no row; the draft stays. |
| The study day changes while a read is in progress | The page reads again once that read lands. |
| A This-deck new limit and a Today-only new limit for a future day; pick Use Preset Value; save | `new_limit` removed; the future Today-only limit unchanged byte for byte. |
| Edit Learning steps on New Cards and New Cards per Day on the main page; save; undo | One save and one "Deck Options" step writing both; undo restores both. |
| `5x` in Learning steps, committed | `step_malformed` under the row; the New Cards row shows the error symbol; Save disabled; the status row "Correct the errors to save." |
| A refusal whose issues all name fields no row shows (a test double, for example on `cap_answer_time_to_secs`) | The alert "Some options are not valid, so nothing was saved."; nothing written; the draft kept. |
| A kept This-deck new limit of 50, preset reviews 200; a kept deck desired retention of 0.75; untouched page | `reviews_below_ten_times_new` under Maximum Reviews per Day; `retention_low` under Desired Retention (kept values count, O17.3). |
| Toggle Load balancer; save | Only `loadBalancerEnabled` written (O7.2 step 7). |
| Ignore cards reviewed before: turn on, then off, on a preset storing the empty text, then on one storing `1970-01-01` | On: today's date and the count line. Off: the empty text, then `1970-01-01` again; no unsaved change for either preset. |
| Empty Seconds to show question for | 0 stored; the field shows "Off"; the Auto Advance summary follows. |
| Compact width: pick a choice on a choice page | The checkmark moves; the page stays; the row's secondary text follows. |
| Changed elsewhere: Reload; again with Keep Editing, then Save | While the row shows: Save disabled, no save-unavailable row. Reload: the new snapshot, the draft lost. Keep Editing: the row hidden; Save enabled when the usual conditions pass, else the save-unavailable row (for example, an O4 error or sync running); Save writes the page's edits over the fresh read. |
| A deck whose preset is missing; untouched, then one change and Save | Untouched: the preset footer adds the missing-preset sentence, and Save is disabled. After the change, the save assigns the selected preset. |
| A This-deck limit of 5; edit to 8, Use Preset Value, then This deck only | The row starts from 8, the draft's earlier This-deck value. |
| The main page's Advanced row, untouched; then 0 committed in Maximum interval | Untouched: no summary, only the chevron, and an empty VoiceOver value; every other section row keeps its summary. With 0: the error symbol before the chevron, and VoiceOver reads "Contains an error". |
| Open the Advanced page; set Maximum interval to 1, then 2; turn on Ignore cards reviewed before | Each of the six options shows its K10 description under its label. The unit reads "day" for 1 and "days" for 2. The last group has the header "All Decks", the three global options and the All Decks footer; no row shows "Global". The count line shows under the ignore date's description. |
