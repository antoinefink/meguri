# Media ownership

- Native and MCP media producers take `PublicationBarrier::media_work` before resolving storage and retain it through publication, including every blocking stage and canceled result. Native downloads retain it from selection through their temporary ZIP response. Keep the barrier Arc with the lease: the registry is weak.
- Maintenance tries media cleanup, backup work, then publication; it never waits on these locks or worker capacity. Backup work protects unpublished capture manifests and restores. Check account/epoch again before deleting; commit unreachable index removal before unlink. Unknown filenames and tombstones survive.
- Retirement begins at the first sweep observing no live or recoverable-backup reference. Publication clears retirement even for transient reachability. Existing indexed history gets a fresh 30-day window after upgrade.
