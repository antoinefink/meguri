use super::{Requeue, SessionQueue, prediction_main};
use crate::queue::{
    Counts, Entry, Kind, LearningEntry, Queue,
    limits::{LimitNode, Remaining},
};
use meguri_model::{
    ids::{CardId, DeckId},
    time::EpochSecs,
};
use std::cell::Cell;

#[test]
fn large_main_prediction_work_stops_at_the_required_entries() {
    let q = SessionQueue::new(
        Queue {
            deck: DeckId(1),
            main: (1..=150_000)
                .map(|id| Entry {
                    id: CardId(id),
                    kind: Kind::Review,
                    mtime: EpochSecs(7),
                })
                .collect(),
            learning: vec![LearningEntry {
                id: CardId(200_000),
                due: 300,
                reps: 1,
                mtime: EpochSecs(7),
            }],
            learning_cutoff: 100,
            learn_ahead: 120,
            counts: Counts {
                new: 0,
                learning: 0,
                review: 150_000,
            },
            remaining_limits: [(
                DeckId(1),
                LimitNode {
                    parent: None,
                    remaining: Remaining::uncapped(),
                },
            )]
            .into_iter()
            .collect(),
            today: 3,
            next_day_at: 1000,
            fsrs: true,
            review_limit_reached: false,
            new_limit_reached: false,
        },
        1,
    );
    // Cover each of the ordinary three head projections without timing noise.
    for (id, bound) in [(1, 2), (2, 2), (3, 3)] {
        let visited = Cell::new(0);
        let main = prediction_main(
            q.value.main.iter().inspect(|_| visited.set(visited.get() + 1)),
            CardId(id),
            false,
            &[],
        );
        assert_eq!(visited.get(), bound);
        assert_eq!(main.len(), 2);
        let compact = q.prediction_queue(CardId(id), &[]);
        assert_eq!(compact.value.main, main);
        assert_eq!(compact.value.learning, q.value.learning);
        assert!(compact.value.remaining_limits.is_empty());
        let requeues = [None, Some(90), Some(150), Some(500)].map(|due| {
            due.map(|due| Requeue {
                due,
                reps: 2,
                mtime: EpochSecs(8),
            })
        });
        let survivor = Some(CardId(if id == 1 { 2 } else { 1 }));
        assert_eq!(
            q.predict_shown(CardId(id), requeues, &[], 100).unwrap(),
            [survivor, Some(CardId(id)), survivor, survivor]
        );
    }
}
