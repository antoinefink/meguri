# Heatmap day details

Started 2026-12-22 from `6978a529a3d312970d2a00a589d8d2111c20c2e9`. Follows [N14.11](../../../../design/native-interface-contract.md), `stats/activity-heatmap` AH10, `stats/statistics-page` S7.5 and S8.4, and `browser/workspace` V15. The [inherited integration findings](../../../verification-status.md) remain open.

## Change

A heatmap day shows its date, its number of reviews and how they split into New, Learning and Review: on hover on the Mac, on a tap or a sideways slide on iPhone and iPad, on Today, the deck list, deck pages and Statistics' Activity. A pinned day offers Show in Browse. Antoine chose option B of a page of options.

New is the card's first review over its whole history, as the Started chart counts it. The Statistics review-log columns now keep a deleted card's rows together, so both screens give the same split; their version changed, so they are rebuilt once.

## Review

Antigravity reviewed the specification and asked for changes, all made: the encoding table, deleted cards in the Statistics columns, one reading of odd `type` values, the callout's place in Statistics, pin and key rules, and the spoken form.

Antigravity read each complete session record and confirmed public operational metadata only.

```
57a6b892d7412b7bbba329a9d202e925b9fa7372111552d6117893553389c133  docs/process/provenance/sessions/s-20261222T110353Z-59485097.json
fe3a39a1a56ad7d4f39780fd5f28898068c2578d5bbcbf44624d2cec907f9c8c  docs/process/provenance/sessions/s-20261222T110354Z-9a32cfc6.json
96be532515aaebf2f61c0fa100ac6eaf1fa129005c55d03930d76cd13afec16f  docs/process/provenance/sessions/s-20261222T112255Z-5bc17b37.json
9cf6c3f007dc6c5b651d2626ac6604636b01deb2d062e1a752f93c494631c7ff  docs/process/provenance/sessions/s-20261222T120240Z-f8a305ed.json
```

## Evidence

- Filtered runs `20261222T110426Z-75523` (core), `20261222T110426Z-75560` (interface) and `20261222T112259Z-94834` (core fixes) produced the code. The orchestrator added the imports the colour type's move needed and an actor-isolation fix.
