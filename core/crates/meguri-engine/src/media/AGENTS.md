# Local media maintenance

- `inspect_references` is report-only; never call registration or the C2 repair pipeline from it. Its storage reads bypass receipt recovery deliberately.
- Trash orders locks writer → attachment pins → journal. Adds take pins → journal and never wait for the writer while holding pins. Release the maintenance reader before safety capture, which needs that reader itself.
- Immediate attachment pins last for the opening; any staged-op lifetime holds candidates, even when it reused live bytes without a staged-file row. Dynamic expressions and all `latex-` names are conservatively held.
- Directory listings/hashes run off the writer. Writer batches catch up references before the journal-serialized exact-file move. The report's opaque evidence and latest-report identity are required, not caller-supplied filenames.
- Report publication uses collection table preconditions and a read-only journal/directory seal after off-writer hashing. Restore pins the opened media directory and retains trash bytes until descriptor-bound publication and registration succeed.
