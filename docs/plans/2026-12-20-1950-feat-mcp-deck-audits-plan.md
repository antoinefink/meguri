# Whole-deck searches and audits in Meguri Sync

This native MCP extension builds on [collection search, downloads and bounded reads](../../specs/servers/meguri-collection-mcp.md). All new operations use collection read access. They inspect committed server data. They grant no edit authority and do not change the search language for existing writes.

## Tool discovery

Offer one search tool per result type. Add advanced options to `search_notes` and `search_cards`. Remove the separate advanced card tool from both discovery and dispatch. Preserve the literal semantics and result keys of simple searches. A client with a stale list can still call an older tool, so include a short discovery hint on paginated results when space permits. Publish the native catalog identity, limits and schemas through `get_capabilities`. Keep discovery accurate on runtimes without the new operations.

Meguri uses a stateless HTTP endpoint. Preserve the negotiated cache hints and avoid advertising push notifications without a subscription channel. Check the actual callable tool inventory separately from the server's advertised list.

## Search and analysis

- Return distinct notes in ID order. Match cards using the advanced search language with deck and template scoping. A second matching card on a note does not add another note to the count or page.
- Support explicit note ID bounds, named field selection, bounded field regexes and field comparisons. Allow filtering on fields that are absent from the returned columns. Return up to 5,000 lightweight rows per page within the existing result byte ceiling. Give the complete count and a continuation tied to the selection and revision.
- Audit individual cards using the static template renderer. Support rendered text queries and checks for empty sides, missing fields and possible answer exposure. An answer among multiple options counts as a possible exposure. Omit the repeated question when deriving an answer from the back. Allow an explicit answer field for templates with explanations. Treat an empty answer as insufficient evidence.
- Distinguish skipped or unsupported cards from successful checks. Return counts, compact examples and matching card IDs. Do not fetch media, execute scripts, or claim to reproduce browser layout. Findings are candidates for review.
- Use bounded read work. Report a limit error when an exact total cannot be established. Never extrapolate a total from an incomplete page.

## Downloads

Offer JSONL and CSV for projected notes from a single consistent read. Respect the same filters and sibling handling as bulk note search. Reuse the single-use download authorization flow. Recheck authority before release and generate the file outside the publication lock. An invalid or expired note export must never yield a collection database. Preserve field data in JSONL and protect spreadsheet users against formula interpretation in CSV.

## Verification

Use generated collections including thousands of notes, sibling cards, repeated lesson content, multiple-choice prompts, and templates that repeat the front. Check count and page boundaries, invalid predicates, rendering limitations, result size, authentication, and single-use download behavior. Exercise discovery and dispatch on both supported native protocol revisions. Keep the Worker inventory and existing SQLite download behavior intact.
