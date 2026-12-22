# Sidebar deck names after the disclosure triangle

Started 2026-12-22 from `6d3c56f44a0215bf6b0933942c0ed5f4e3b3686e`. Follows R36 and [N14.6](../../../../design/native-interface-contract.md). The [inherited integration findings](../../../verification-status.md) remain open.

## Change

On the Mac an open triangle ended 3.5 points before a plain deck name. The system sizes that gap for a leading icon, which deck rows do not have. Every deck name in the main sidebar now starts 4 points further in. Antoine chose this over the system's gap, a symbol on every deck and an emoji column. The iPad and Browse are unchanged.

## Review

Antigravity reviewed the diff for click area, accessibility, alignment, truncation and platform scope and found no code defect. It flagged the reason given for the gap, which read as if an empty column existed, and the missing verification in N14.6. Both are corrected.

It also reviewed the test correction and found that exempting Custom Study from the enabled check weakened it. All ten items are now required to be enabled.

CodeRabbit did not review [pull request #380](https://github.com/antoinefink/meguri/pull/380): its review limit was reached.

Antigravity read the complete session record and confirmed public operational metadata only.

```
25901499d367e842426e7549e6012d81b97f0824ae6c4ac969055f99c6bd74c9  docs/process/provenance/sessions/s-20261222T090441Z-27ee7a6e.json
```

## Evidence

- Filtered runs `20261222T090518Z-384` and `20261222T093035Z-50671` produced the padding and its comment.
- Captured the route in the Mac VM before (`20261222T090520Z-1880`) and after (`20261222T092331Z-27908`) the change, in light and dark. Names move by 4 points at every depth shown. Nothing else in the rows moves.
- `lint-ui` `20261222T092432Z-37806`, static checks `20261222T092432Z-37808` and `design-docs` `20261222T092432Z-37809` passed.
- `MacHomeHierarchyTests` expanded tree case first failed (`20261222T092432Z-37768`) after its triangle and page clicks passed: it still expected four items of a deck menu that has ten. The menu is unchanged here, so the test was corrected.
- With the final test, that case and the `MacDeckListKeysTests` double-click case passed in the Mac VM (`20261222T094116Z-77161`).
