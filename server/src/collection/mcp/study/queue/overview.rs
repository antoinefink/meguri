// SPDX-License-Identifier: MIT
use super::*;
use meguri_model::card::CardQueue;
use meguri_sched::{
    counts::deck_tree::{self, Node},
    queue::{self, Environment},
};
use meguri_storage::queries::activity::ActivityScope;
use std::collections::BTreeMap;

#[derive(Clone, Copy, Default)]
struct Inventory {
    total: i64,
    suspended: i64,
    buried: i64,
}

pub(super) fn read(c: &Connection, now: i64, west: i32, generation: &str) -> Result<Value> {
    let rows = BorrowedRows(c);
    let day = day::read(c, now, west)?;
    let env = Environment::read(&rows, day.today, now.div_euclid(1000), day.next_day_at)
        .map_err(storage)?;
    let restored = day::restorations(c, day.today)?;
    let mut groups = rows
        .sched_deck_aggregates(
            day.today,
            env.now,
            day.next_day_at,
            env.ahead,
            &env.filtered_decks(),
        )
        .map_err(storage)?;
    // Apply D7's read-only postimages to U41's grouped values. Only restored
    // queues are added; stored buried counters remain available for inventory.
    for card in &restored {
        let Some(group) = groups.iter_mut().find(|g| g.deck == card.deck_id) else {
            continue;
        };
        let due = i64::from(card.due);
        let filtered = env.index(card.deck_id).is_some_and(|i| env.filtered(i));
        match card.queue {
            CardQueue::New => group.today.new += 1,
            CardQueue::Review if due <= i64::from(day.today) || filtered => group.today.review += 1,
            CardQueue::InterdayLearning if due <= i64::from(day.today) => group.today.interday += 1,
            CardQueue::Learning => {
                if due < env.now + i64::from(env.ahead) {
                    group.today.intraday += 1;
                }
                if due > env.now && due <= day.next_day_at {
                    group.next_learning_due =
                        Some(group.next_learning_due.map_or(due, |at| at.min(due)));
                }
            }
            _ => {}
        }
    }
    let tree = deck_tree::build(&env, &groups, false);
    let mut inventory = BTreeMap::<DeckId, Inventory>::new();
    let mut query = c
        .prepare("SELECT did,count(*),sum(queue=-1),sum(queue IN (-2,-3)) FROM cards GROUP BY did")
        .map_err(storage)?;
    for row in query
        .query_map([], |r| {
            Ok((
                DeckId(r.get(0)?),
                Inventory {
                    total: r.get(1)?,
                    suspended: r.get(2)?,
                    buried: r.get(3)?,
                },
            ))
        })
        .map_err(storage)?
    {
        let (id, counts) = row.map_err(storage)?;
        inventory.insert(id, counts);
    }
    for card in &restored {
        if let Some(value) = inventory.get_mut(&card.deck_id) {
            value.buried = value.buried.saturating_sub(1);
        }
    }
    fn node(value: &Node, inventory: &BTreeMap<DeckId, Inventory>) -> (Value, Inventory) {
        let mut total = inventory.get(&value.id).copied().unwrap_or_default();
        let mut children = Vec::new();
        for child in &value.children {
            let (child, counts) = node(child, inventory);
            total.total += counts.total;
            total.suspended += counts.suspended;
            total.buried += counts.buried;
            children.push(child);
        }
        (
            json!({"deck_id":value.id.0.to_string(),"name":value.name,"filtered":value.filtered,
            "counts":counts(value.counts),"total_cards":total.total,"suspended":total.suspended,
            "buried":total.buried,"children":children}),
            total,
        )
    }
    let decks = tree
        .nodes
        .iter()
        .map(|n| node(n, &inventory).0)
        .collect::<Vec<_>>();
    // Waiting describes the exact Study All walk, including gather-time
    // sibling exclusion; deck-list counts deliberately do not bury siblings.
    let mut waiting = Counts::default();
    let mut next_learning = None::<i64>;
    for (i, deck) in env.decks.iter().enumerate() {
        if env.parents[i].is_some() || !env.attached[i] || env.filtered(i) {
            continue;
        }
        let q = queue::build_overlay(&rows, &env, deck.id, &restored).map_err(storage)?;
        waiting.new = waiting.new.saturating_add(q.counts.new);
        waiting.learning = waiting.learning.saturating_add(q.counts.learning);
        waiting.review = waiting.review.saturating_add(q.counts.review);
        for entry in &q.learning {
            if entry.due > env.now + i64::from(env.ahead) {
                let ready = entry.due - i64::from(env.ahead);
                next_learning = Some(next_learning.map_or(ready, |at| at.min(ready)));
            }
        }
    }
    let activity=rows.activity_day_counts(ActivityScope::Collection,day.next_day_at).map_err(storage)?
        .into_iter().take(26*7).enumerate().filter(|(_,v)|v.reviews>0).map(|(day,v)|json!({
            "day":-(day as i64),"new":v.new,"learning":v.learning,"review":v.reviews-v.new-v.learning
        })).collect::<Vec<_>>();
    let start = day.next_day_at.saturating_sub(86_400).saturating_mul(1000);
    let studied = rows.studied_since(start).map_err(storage)?;
    // Estimate from real recent answer times only. With no observations there
    // is no measured duration, represented by zero rather than invented data.
    let average:Option<f64>=c.query_row("SELECT avg(time) FROM revlog WHERE id>?1 AND ease BETWEEN 1 AND 4 AND type NOT IN (4,5) AND time>=0",
        [start.saturating_sub(30*86_400_000)],|r|r.get(0)).map_err(storage)?;
    let total = u64::from(waiting.new) + u64::from(waiting.learning) + u64::from(waiting.review);
    let estimate = (average.unwrap_or(0.0) * total as f64 / 1000.0).ceil() as u64;
    Ok(
        json!({"generation":generation,"decks":decks,"waiting":counts(waiting),"estimated_seconds":estimate,
        "next_learning_at":next_learning.map(|at|at.saturating_mul(1000)),
        "next_day_at":day.next_day_at.saturating_mul(1000),"server_now":now,
        "studied_today":{"cards":studied.cards,"milliseconds":studied.time_ms},"activity":activity}),
    )
}
