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
