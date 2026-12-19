# Direct latest-card previews

2026-12-19. Unit base b143053b9. The initial fixer session is at c31cd2139, the specification session at d95fc71c6 and its contract at 28046551f. Filtered Docker sessions 20261219T104858Z-12296 and 20261219T104926Z-14782 covered selection, discovery and HTTP behavior. Review follow-up at a4c892dcf used 20261219T105443Z-24374.

Exact note filters were applied after a global candidate scan. Generated tests now locate cards after more than two pages of unrelated rows. Latest selection orders by positive stored card ID, preserving explicit lookup and its existing behavior on malformed cards. The viewer is unchanged. Clients still choose which tool to call.

Antigravity requested coverage of a media-bearing sibling in the denial test. The final test checks two latest cards for read and management grants without media approval. The one-card case verifies preview metadata and actual card selection when the card ID differs from the note ID.

## Docker verification

- Native 20261219T105250Z-20831 passed 656 selected tests. Lint 20261219T105453Z-20120 passed.
- Worker checks 20261219T105421Z-24037 and tests 20261219T105510Z-23181 passed 316 with one ignored after installing the isolated workspace image and resolving locked dependencies.
- Final native 20261219T105559Z-28295 passed all 656 selected tests. Lint 20261219T105712Z-27868 passed.
- Both selectors and the exclusive choice are documented in discovery. The separate contract commit includes the updated M11 row. The server README covers imported ID ordering. No live ChatGPT rendering test.
- See PR checks for full Linux and similarity. The inherited full verification gate remains failed.

## Public file decisions

Antigravity reviewed all changed server files, specification files and session records in full, including paths, comments, fixtures and literals. All are PUBLIC. SHA-256 values follow repository path order for those files. The scanner adds one reviewed whole-file admission for the synthetic read group tests and updates existing digests.

```text
2fce21c867e4a5d148f8df1d8743157ae40227ddce5e3aaef2562d217e5d062b
db112836306729b3b87edd9bd923d2fea04ed8c95f40a14687630763000d407b
41d6bb937ff72e6fbc34dfcd004b8bbae49061b8da533bdd2a8cacfdd8123a1e
de4b9c5d81d30b9513b86c2f25588c5e8b5120402b3fdac84854f03e573723cd
60fa8794bec98997678616c8be5d01fe000d98172e6e539b6659dc9d796750c2
d92c75f059d32dac71d0dcd14750ce82e114c2f90bc1930a2884b48956fd752b
570d96c9d4bcd0a9a771a79bcf1ec51b59372dc79b758358bc3290e8517c1532
f5435ee89361aed5b8b4515b5bfacde7a99c4d8c02c7304e771595a7d66227dc
8119bdd6202efe431500238613d23d5470b3d42dcc240957c81940707e81fef2
4a1da8c77e200a1f1060002c04e13200f65fb07db65759e127fac2ded8adb29d
4d256ca137c87af486295cc40bfcc8e282879f6e7e15c9aee0d994e886cb5120
```
