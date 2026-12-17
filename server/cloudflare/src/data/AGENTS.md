# Worker data

- Every call runs inside U1's synchronous transaction spanning metadata, VFS blocks, publications and retirements. An error rolls back all four, including private collection COMMITs. Never invoke through a metadata-only transaction.
- Collection copies move `current` on incremental web writes. Token publication identity is credential generation plus data epoch; U1 must advance epoch on full replacement. Revision/current fences remain separate.
- Before retiring any media blob, check `retained_blob` with its account. Run erase before reset/deletion; recovery owns its catalogued files, never a host-directory scan.
