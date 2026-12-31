// SPDX-License-Identifier: MIT
//! Reviews submitted by other applications (M18): receipts, transactions and
//! recovery. `queue::submitted` schedules one answer.
use super::queue::submitted::{self, Answer, Call};
use super::recovery::{self, Journal, SavedReview};
use super::*;
use crate::collection::mcp::Authority;
use meguri_model::ids::CardId;
use meguri_sched::answer::Rating;
use std::{
    collections::{BTreeMap, BTreeSet},
    path::Path,
};

/// Checked arguments, in the order given.
pub(crate) struct Review {
    pub review_id: String,
    pub card: i64,
    pub rating: Rating,
    pub answered_at: i64,
    pub taken: u64,
}
pub(crate) struct Submission {
    pub minutes_west: i32,
    pub reviews: Vec<Review>,
}
impl Review {
    /// Receipts hold digests only: an application may put anything in an ID.
    fn digests(&self) -> Result<([u8; 32], [u8; 32])> {
        let content = serde_json::to_vec(&json!([
            self.card,
            self.rating as u8,
            self.answered_at,
            self.taken
        ]))
        .map_err(|_| Error::new("internal_error"))?;
        Ok((
            crate::crypto::digest(self.review_id.as_bytes()),
            crate::crypto::digest(&content),
        ))
    }
}
/// Whether the captured rows still fit one recovery intent (4 MiB of JSON):
/// two images of each row, up to four characters for a byte, and its layout.
fn fits((rows, bytes): (i64, i64)) -> bool {
    rows * 1500 + bytes * 8 < 3_500_000
}

fn result(review: &Review, status: &str, outcome: Option<&Value>) -> Value {
    let mut value = json!({"review_id":review.review_id,"status":status});
    if let (Some(to), Some(from)) = (
        value.as_object_mut(),
        outcome.and_then(Value::as_object).cloned(),
    ) {
        to.extend(from);
    }
    value
}

/// The caller holds the account's publication and has settled older intents.
pub(crate) fn run<A: Authority>(
    collection: &Path,
    receipts: &Path,
    generation: &str,
    authority: &A,
    submission: &Submission,
    now: i64,
) -> Result<Value> {
    let account = authority.context().account.as_str();
    let guard = authority.admit(true)?;
    let journal = Journal::open(receipts)?;
    let reviews = &submission.reviews;
    let digests = reviews.iter().map(Review::digests).collect::<Result<Vec<_>>>()?;
    let ids = digests.iter().map(|d| d.0).collect::<BTreeSet<_>>();
    let fresh = journal.admit_reviews(account, now, ids)?;
    let mut results = Vec::with_capacity(reviews.len());
    let mut call = None;
    if !fresh.is_empty() {
        let mut c = crate::collection::schema::open_mcp(collection, true)?;
        submitted::ready(&c)?;
        let tx = c
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
            .map_err(crate::collection::mcp::sql_error)?;
        let mut opened = Call::open(&tx, now, submission.minutes_west)?;
        for (review, (id, _)) in reviews.iter().zip(&digests) {
            // A call that saves nothing changes nothing, not even the day.
            if fresh.contains(id) && opened.check(&tx, CardId(review.card))?.is_ok() {
                opened.maintain(&tx)?;
                authority.recheck(&guard)?;
                tx.commit().map_err(|_| Error::new("storage_unavailable"))?;
                break;
            }
        }
        call = Some(opened);
    }
    let mut saved = false;
    while results.len() < reviews.len() {
        // `busy` promises that nothing was saved, which an earlier commit ends.
        let begun = |e: Error| {
            if saved && e.code == "busy" {
                Error::new("storage_unavailable")
            } else {
                e
            }
        };
        let mut c = crate::collection::schema::open_mcp(collection, true).map_err(begun)?;
        submitted::ready(&c)?;
        let capture = Capture::install(&c)?;
        let tx = c
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
            .map_err(|e| begun(crate::collection::mcp::sql_error(e)))?;
        let mut recorded = BTreeMap::<[u8; 32], SavedReview>::new();
        while let Some(review) = reviews.get(results.len()) {
            let (id, content) = digests[results.len()];
            let earlier = match recorded.get(&id) {
                Some(r) => Some((r.content.to_vec(), r.outcome.clone())),
                None => journal.review(account, &id)?,
            };
            if let Some((before, outcome)) = earlier {
                results.push(if crate::crypto::same_digest(&before, &content) {
                    result(review, "already_recorded", Some(&outcome))
                } else {
                    result(review, "conflict", None)
                });
                continue;
            }
            // Every ID without a receipt was fresh, so the call is open.
            let call = call.as_mut().ok_or_else(|| Error::new("internal_error"))?;
            tx.execute_batch("SAVEPOINT submitted_review")?;
            let answered = call.answer(
                &tx,
                &Answer {
                    card: CardId(review.card),
                    rating: review.rating,
                    answered_at: review.answered_at,
                    taken: review.taken,
                },
            )
            .map_err(begun)?;
            let full = answered.is_ok() && !fits(capture.used(&tx)?);
            if full && !recorded.is_empty() {
                // Save the others first; this one starts the next commit.
                tx.execute_batch("ROLLBACK TO submitted_review; RELEASE submitted_review")?;
                break;
            }
            let answered = if full { Err("unsupported_card") } else { answered };
            match answered {
                Ok(accepted) => {
                    tx.execute_batch("RELEASE submitted_review")?;
                    let outcome = call.keep(accepted);
                    results.push(result(review, "accepted", Some(&outcome)));
                    recorded.insert(
                        id,
                        SavedReview {
                            id,
                            content,
                            at: now,
                            outcome,
                        },
                    );
                }
                Err(status) => {
                    tx.execute_batch("ROLLBACK TO submitted_review; RELEASE submitted_review")?;
                    results.push(result(review, status, None));
                }
            }
        }
        if recorded.is_empty() {
            continue;
        }
        let changes = capture.changes(&tx)?;
        let mut outcome = json!({});
        outcome[recovery::REVIEWS] = serde_json::to_value(recorded.into_values().collect::<Vec<_>>())
            .map_err(|_| Error::new("internal_error"))?;
        let intent = format!("reviews:{}", crate::crypto::random_token()?);
        authority.recheck(&guard)?;
        let sealed = journal
            .prepare(
                account,
                generation,
                &intent,
                &[],
                now,
                changes,
                outcome.clone(),
            )
            .and_then(|()| crate::accounts::phase("submit_reviews_before_commit"))
            // The key or grant can end while the durable intent lands.
            .and_then(|()| authority.recheck(&guard));
        if let Err(error) = sealed {
            let _ = tx.rollback();
            let _ = journal.reconcile(&c, account, generation);
            return Err(begun(error));
        }
        if tx.commit().is_err() {
            let _ = journal.reconcile(&c, account, generation);
            return Err(Error::new("storage_unavailable"));
        }
        saved = true;
        crate::accounts::phase("submit_reviews_after_commit")?;
        if journal
            .complete(account, generation, &intent, &outcome)
            .is_err()
        {
            journal.reconcile(&c, account, generation)?;
        }
    }
    Ok(json!({"results":results}))
}
