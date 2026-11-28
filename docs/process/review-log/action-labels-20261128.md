# Meguri action labels

Base `9c40cbc8925ff70c0739967e09a022e52b8e46e9`.

The owner requested plain action labels across Meguri after reviewing the
Browse multi-selection inspector. The label change covers the commands in
that inspector and related menus, buttons and accessibility labels.

The independent cleanroom review found no actionable defects
(`cleanroom/20261128T213719Z-34531`). It checked label coverage, localization
lookups, plurals, test expectations and existing command behavior.

The reviewer read both complete session records and classified them as public
operational metadata. The coordinator verified these SHA-256 digests.

| Session record | SHA-256 |
| --- | --- |
| `s-20261128T213212Z-ed0cce39.json` | `6f60f3b3dea22edeca061b6113afbc462e6d63af87c7369b610fffd736efffe2` |
| `s-20261128T213613Z-e0cab15c.json` | `83b19341af2369a78e36d06c3ec25b3f78ebf12d3d82bb61cbf6953dc6c90876` |

UI lint passed (`lint-ui/20261128T213745Z-35141`). The design inventory
validated (`design-docs/20261128T213750Z-36326`). The pull request records native
verification and the hosted similarity result.
