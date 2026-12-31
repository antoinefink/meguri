# Graded reviews from other applications

Started 2026-12-31 from `2d843b68`. Antoine approved graded reviews over the API and
the MCP. This replaces "No graded reviews for now" of 2026-12-28. Native server only.

## Change

- New tool `submit_reviews`, at `/api/v1/submit_reviews` and in the MCP, with ordinary
  write access. Contract: `specs/servers/meguri-collection-mcp.md` M18.
- One answer uses the web study effects. The prediction no longer needs a queue, only
  the study day and the load balancer.
- A call commits in as few transactions as fit the recovery intent. The intent is the
  one of web study. When it completes, it becomes one lasting receipt per review.

## Decisions

- Antoine (2026-12-31): a review before the due day follows Grade Now: history type 1,
  counted in the card's own deck. Web study can reach such a card only through a
  filtered deck, which writes type 3 and takes the count. All other values are equal.
- Added status `unsupported_card`, for a card that cannot be scheduled or recorded
  safely. Without it, one damaged card would fail the whole batch every time.
- With FSRS off the call fails with `unsupported_collection`, as web study refuses.
- Receipts survive a data reset. Otherwise a device that uploads its collection again
  after the reset could make a repeat count twice. They hold digests and the outcome.
- Process: Antoine accepted the two exceptions of pull request #399 for this change
  (`docs/process/standing-decisions.md`).

## Independent review

Two separate agents read the change without running it. Neither found a lost or
doubled review.

- Scheduling and data safety. Two inputs failed the whole call on every retry, now
  fixed with tests. Day maintenance of thousands of stale buried cards did not fit one
  recovery intent; it now commits first and by itself, as a web session start does.
  Large leech notes could do the same; a review that no longer fits starts the next
  commit, and one that never fits is `unsupported_card`. A full receipt store refused
  repeats of recorded reviews. An unreadable history row failed the batch.
- Interface and tests. The published text did not name every status. The consent page
  did not mention reviews. A suspended card without its deck had the wrong status.
  Three assertions depended on the clock. Eight concurrent repeats replace two.
- The first reviewer read the fixes at `ab49e6c9` and found no defect. Repeats still get
  their outcome with FSRS off, which the contract now says. The same review classified
  the files changed there as public.
- Privacy: the second reviewer read every changed file at `21350f30` in full and
  classified all of them as public. The pinned hashes of the private-token scan are not
  refreshed here, because this machine has no token set.

CodeRabbit found seven minor points, all fixed: an unreadable sibling or parent deck
failed the batch; a data reset dropped the receipts of a batch that had committed but not
completed; more than 1,000 taken history IDs in a row could move an answer to the end of
the history; one late `busy` could follow a save; and three texts or assertions.

Accepted: consent text for older limited connections stays as it is. The Worker shares
it, and does not record reviews.

## Verification

This cloud machine uses a tool image built from the repository's Dockerfile with its own
certificate authority added.

- The new tests compare a real web study session with the API over HTTP on two equal
  collections, kill the server on both sides of the commit, and sync as a device.
- 442 of 443 focused server tests passed on the first version; the last one counted the
  published tools. The study, review and transport tests passed on the final code.
- Server lint and static checks passed. The full suites run in GitHub Actions.
- Not run here: the browser suite. Only a consent text and its assertion changed there.
