# App icon at 70%

Base `909c135e3`, following [the 76% framing](app-icon-framing.md). Antoine requested 70% for both app identities.
The red and blue layers match their public versions at `cc7ded12` byte for byte. Icon Composer now scales the original by 0.882 and moves it right 1 point and down 34.
The layer spans 1106 points, so even the smaller vertical margin exceeds 7 points.

## Checks

- In the 1024-pixel iOS Default export, the width ranged from 716 to 719 pixels (69.9% to 70.2%) using three thresholds for red over green and blue.
- Inspected both icons on iOS and macOS in all six appearances at 16, 32, 64 and 160 pixels. The crown and shadow fit.
- `dev-icon/20261227T165231Z-12434` passed. `image-tools-selftest/20261227T165233Z-12081` passed all 312 tests.
- `private/20261227T165351Z-16530` passed for the eight files below. The README pin is for these exact bytes only.

## Independent review

Antigravity reviewed the artwork changes, the complete README and the operational session record. Classification PUBLIC.

```
377fd7a6724951d499abea5c7a07efdb209da47eed93bae801369feabbf9db23  app/Artwork/AppIcon/README.md
a757fe917f84195c326d794cb800043d5c42e911b216ef5505516a2b9d8f16a9  app/Artwork/AppIcon/Preview-default.png
b4328882f34b5dfe28ff9627c851c39b9f93b2cc13823fc1bb0aac68f1fa5bea  docs/process/provenance/sessions/s-20261227T165207Z-fc821788.json
88dd32b76b361290a5ac43129f5c783c58b2157a8ef15a108548bfa28e91f159  app/Meguri/AppIcon.icon/icon.json
194b6b332938255458281a64670803ea86c09e056ffe71bd515c7d056c69a883  app/Meguri/AppIcon.icon/Assets/Pomegranate-original.png
88dd32b76b361290a5ac43129f5c783c58b2157a8ef15a108548bfa28e91f159  app/Meguri/AppIcon-Dev.icon/icon.json
93470548e6268f772c1e28f77f2d80cc3b781893b4edca1f67ee6559dc2bfb55  app/Meguri/AppIcon-Dev.icon/Assets/Pomegranate-original.png
5b2aa862aeb7eff03155c09cc9212fa60eba54f8a15b14d31a345abb43685cb0  tools/scripts/dev-icon/record.json
```
