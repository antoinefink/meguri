//! C1-C6. One grouped storage read supplies every node; sibling burying
//! never enters this computation.
use crate::queue::{Counts, Environment, limits::Remaining};
use meguri_model::ids::DeckId;
use meguri_storage::queries::sched_queue::{DeckAggregate, Totals};
use std::collections::BTreeMap;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Node {
    pub id: DeckId,
    pub name: String,
    pub filtered: bool,
    pub study_collapsed: bool,
    pub browser_collapsed: bool,
    pub counts: Counts,
    pub children: Vec<Node>,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DeckTree {
    pub nodes: Vec<Node>,
    pub next_change_at: i64,
    pub next_learning_ready_at: Option<i64>,
}
impl DeckTree {
    pub fn counts(&self, id: DeckId) -> Counts {
        fn find(nodes: &[Node], id: DeckId) -> Option<Counts> {
            nodes.iter().find_map(|n| {
                if n.id == id {
                    Some(n.counts)
                } else {
                    find(&n.children, id)
                }
            })
        }
        find(&self.nodes, id).unwrap_or_default()
    }
}
fn add(a: &mut Totals, b: Totals) {
    a.new += b.new;
    a.review += b.review;
    a.interday += b.interday;
    a.intraday += b.intraday;
}
fn cap(mut t: Totals, r: Remaining) -> Totals {
    t.interday = t.interday.min(r.review as u32);
    let left = r.review as u32 - t.interday;
    t.review = t.review.min(left);
    t.new = t.new.min(r.new as u32);
    if r.capped_by_reviews {
        t.new = t.new.min(left - t.review);
    }
    t
}
pub fn build(env: &Environment, groups: &[DeckAggregate], tomorrow: bool) -> DeckTree {
    let groups = groups.iter().map(|g| (g.deck, g)).collect::<BTreeMap<_, _>>();
    let mut effective = Vec::<Remaining>::with_capacity(env.decks.len());
    for (i, _) in env.decks.iter().enumerate() {
        let mut r = Remaining::for_deck(env, i, tomorrow);
        if env.all_parents && !env.filtered(i) {
            let parent = env.parents[i].map(|p| effective[p]).unwrap_or_else(Remaining::uncapped);
            r.new = r.new.min(parent.new);
            r.review = r.review.min(parent.review);
        }
        effective.push(r);
    }
    // U28's Default visibility uses current did membership, including cards
    // outside the due queues, and never odid membership.
    let other_root = env
        .decks
        .iter()
        .enumerate()
        .any(|(i, d)| d.id != DeckId(1) && env.parents[i].is_none() && env.attached[i]);
    let hide_default = other_root
        && groups.get(&DeckId(1)).is_none_or(|g| g.cards == 0)
        && env
            .index(DeckId(1))
            .is_some_and(|i| env.parents[i].is_none() && !env.parents.contains(&Some(i)));
    // The final slot holds roots. Appending in full-name order preserves the
    // folded sibling order without scanning every deck at each node.
    let root = env.decks.len();
    let mut descendants = vec![Vec::new(); root + 1];
    for (i, d) in env.decks.iter().enumerate() {
        if env.attached[i] && !(hide_default && d.id == DeckId(1)) {
            descendants[env.parents[i].unwrap_or(root)].push(i);
        }
    }
    fn children(
        env: &Environment,
        parent: usize,
        descendants: &[Vec<usize>],
        groups: &BTreeMap<DeckId, &DeckAggregate>,
        effective: &[Remaining],
        tomorrow: bool,
    ) -> Vec<(Node, Totals)> {
        descendants[parent]
            .iter()
            .map(|&i| {
                let d = &env.decks[i];
                let nested = children(env, i, descendants, groups, effective, tomorrow);
                let mut totals = groups
                    .get(&d.id)
                    .map_or(Totals::default(), |g| if tomorrow { g.tomorrow } else { g.today });
                for (_, t) in &nested {
                    add(&mut totals, *t);
                }
                let totals = if env.filtered(i) { totals } else { cap(totals, effective[i]) };
                (
                    Node {
                        id: d.id,
                        name: d.name.rsplit('\u{1f}').next().unwrap_or_default().into(),
                        filtered: env.filtered(i),
                        study_collapsed: d.common.study_collapsed,
                        browser_collapsed: d.common.browser_collapsed,
                        counts: Counts {
                            new: totals.new,
                            review: totals.review,
                            learning: totals.intraday + totals.interday,
                        },
                        children: nested.into_iter().map(|(n, _)| n).collect(),
                    },
                    totals,
                )
            })
            .collect()
    }
    // Match C7's normal-only subtree for every top-level normal deck.
    // Normal descendants below an imported filtered node still belong to
    // that root; filtered roots and detached chains never supply a deadline.
    let mut normal_root = Vec::with_capacity(env.decks.len());
    for i in 0..env.decks.len() {
        normal_root.push(env.parents[i].map_or_else(|| !env.filtered(i), |p| normal_root[p]));
    }
    let next_learning_ready_at = groups.values()
        .filter(|g| env.index(g.deck).is_some_and(|i| env.attached[i] && !env.filtered(i) && normal_root[i]))
        .filter_map(|g| g.next_learning_due)
        .min()
        .map(|due| due - i64::from(env.ahead));
    let next_change_at = groups
        .values()
        .filter(|g| env.index(g.deck).is_some_and(|i| env.attached[i]))
        .filter_map(|g| g.next_change_at)
        .filter(|t| *t > env.now)
        .min()
        .unwrap_or(env.next_day_at.max(env.now + 1))
        .min(env.next_day_at.max(env.now + 1));
    DeckTree {
        nodes: children(env, root, &descendants, &groups, &effective, tomorrow)
            .into_iter()
            .map(|(n, _)| n)
            .collect(),
        next_change_at,
        next_learning_ready_at,
    }
}
