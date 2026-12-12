//! Part P uses hand-built queue values, independently of SQL gathering.
use meguri_model::{
    ids::{CardId, DeckId},
    time::EpochSecs,
};
use meguri_sched::{
    queue::{Counts, Entry, Kind, LearningEntry, Queue},
    session::{Requeue, RestoreError, SessionQueue},
};

fn entry(id: i64, due: i64, reps: u32) -> LearningEntry {
    LearningEntry {
        id: CardId(id),
        due,
        reps,
        mtime: EpochSecs(7),
    }
}
fn queue(main: &[i64], learning: Vec<LearningEntry>, learning_count: u32) -> SessionQueue {
    SessionQueue::new(
        Queue {
            deck: DeckId(1),
            main: main
                .iter()
                .map(|id| Entry {
                    id: CardId(*id),
                    kind: Kind::Review,
                    mtime: EpochSecs(7),
                })
                .collect(),
            learning,
            counts: Counts {
                new: 0,
                learning: learning_count,
                review: main.len() as u32,
            },
            learning_cutoff: 100,
            learn_ahead: 120,
            remaining_limits: Default::default(),
            today: 3,
            next_day_at: 1000,
            fsrs: true,
            review_limit_reached: false,
            new_limit_reached: false,
        },
        1,
    )
}
fn ids(q: &mut SessionQueue, now: i64) -> Vec<i64> {
    q.read(now, usize::MAX).iter().map(|e| e.id.0).collect()
}

#[test]
fn cutoff_stays_fixed_until_an_answer_or_an_empty_read() {
    let mut q = queue(&[1, 2], vec![entry(3, 110, 1), entry(4, 300, 1)], 1);
    assert_eq!(ids(&mut q, 200), [1, 2, 3]);
    q.answer(CardId(1), None, &[], 200).unwrap();
    assert_eq!(ids(&mut q, 200), [3, 2, 4]);
    assert_eq!(
        q.value().counts,
        Counts {
            new: 0,
            learning: 2,
            review: 1
        }
    );
}

#[test]
fn held_learning_becomes_available_at_exact_due_minus_ahead() {
    let mut q = queue(&[], vec![entry(1, 600, 1)], 0);
    assert!(ids(&mut q, 479).is_empty());
    assert_eq!(q.waiting_until(), Some(480));
    assert_eq!(ids(&mut q, 480), [1]);
    assert_eq!(q.value().counts.learning, 1);
}

#[test]
fn requeue_front_rule_changes_only_queue_due_and_respects_edge() {
    let mut q = queue(&[], vec![entry(1, 100, 2), entry(2, 150, 1)], 2);
    let record = q
        .answer(
            CardId(1),
            Some(Requeue {
                due: 140,
                reps: 3,
                mtime: EpochSecs(8),
            }),
            &[],
            100,
        )
        .unwrap();
    assert_eq!(q.value().learning[1].due, 151);
    assert_eq!(ids(&mut q, 100), [2, 1]);
    q.undo(&record).unwrap();
    assert_eq!(ids(&mut q, 100), [1, 2]);
    q.redo(&record).unwrap();
    assert_eq!(ids(&mut q, 100), [2, 1]);
    let mut edge = queue(&[], vec![entry(1, 100, 1), entry(2, 219, 1)], 2);
    edge.answer(
        CardId(1),
        Some(Requeue {
            due: 140,
            reps: 2,
            mtime: EpochSecs(8),
        }),
        &[],
        100,
    )
    .unwrap();
    assert_eq!(edge.value().learning[0].due, 140);
}

#[test]
fn unattempted_front_entry_does_not_override_attempted_sort_key() {
    let mut q = queue(&[], vec![entry(1, 100, 1), entry(2, 150, 0)], 2);
    q.answer(
        CardId(1),
        Some(Requeue {
            due: 140,
            reps: 2,
            mtime: EpochSecs(8),
        }),
        &[],
        100,
    )
    .unwrap();
    assert_eq!(q.value().learning[0].due, 151);
    assert_eq!(ids(&mut q, 100), [1, 2]);
}

#[test]
fn learning_anywhere_decrements_with_a_zero_lower_bound() {
    let mut q = queue(&[1, 2], vec![entry(3, 200, 1), entry(4, 500, 1)], 1);
    q.answer(CardId(4), None, &[], 100).unwrap();
    assert_eq!(q.value().counts.learning, 0);
    assert_eq!(ids(&mut q, 100), [1, 2, 3]);
    let before = q.value().counts;
    assert!(q.answer(CardId(2), None, &[], 100).is_err());
    assert_eq!(q.value().counts, before);
    assert_eq!(ids(&mut q, 100), [1, 2, 3]);
}

#[test]
fn redo_restores_pre_advance_cutoff_and_learning_snapshot() {
    let mut q = queue(&[1], vec![entry(2, 150, 1), entry(3, 280, 1)], 1);
    let record = q.answer(CardId(1), None, &[], 200).unwrap();
    assert_eq!(ids(&mut q, 200), [2, 3]);
    q.undo(&record).unwrap();
    assert_eq!(ids(&mut q, 200), [1, 2]);
    q.redo(&record).unwrap();
    assert_eq!(q.value().learning_cutoff, 100);
    assert_eq!(q.value().counts.learning, 1);
    assert_eq!(ids(&mut q, 200), [2]);
}

#[test]
fn queued_siblings_are_removed_and_counted_down() {
    let mut q = queue(&[1, 2, 3], vec![], 0);
    let record = q.answer(CardId(1), None, &[CardId(2)], 100).unwrap();
    assert_eq!(ids(&mut q, 100), [3]);
    assert_eq!(q.value().counts.review, 1);
    q.undo(&record).unwrap();
    assert_eq!(ids(&mut q, 100), [1, 2, 3]);
    q.redo(&record).unwrap();
    assert_eq!(ids(&mut q, 100), [3]);
}

#[test]
fn current_ownership_is_explicit_and_rebuild_requires_a_fresh_restore() {
    let mut q = queue(&[1, 2], vec![], 0);
    q.set_current(Some(CardId(2)));
    assert_eq!(ids(&mut q, 100), [2, 1]);
    let record = q.answer(CardId(2), None, &[], 100).unwrap();
    q.rebuild(queue(&[1, 2], vec![], 0).value().clone(), 2);
    assert_eq!(q.undo(&record), Err(RestoreError::BuildChanged));
    q.set_current(Some(CardId(2)));
    assert_eq!(ids(&mut q, 100), [2, 1]);
}

#[test]
fn prediction_is_the_same_transition_for_ten_thousand_seeded_queues() {
    // A local deterministic integer stream describes queue inputs, not scheduler arithmetic.
    let mut seed = 0x43u64;
    for _ in 0..10_000 {
        seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1);
        let due = 101 + (seed % 400) as i64;
        let now = 100 + ((seed >> 12) % 200) as i64;
        let mut q = queue(&[1, 2], vec![entry(3, due, 1)], u32::from(due <= 220));
        let requeue = Some(Requeue {
            due: now + (seed % 180) as i64,
            reps: 2,
            mtime: EpochSecs(now),
        });
        let predicted = q.predict(CardId(1), requeue, &[], now).unwrap();
        q.answer(CardId(1), requeue, &[], now).unwrap();
        assert_eq!(q.read(now, 1).first().map(|e| e.id), predicted);
    }
}

#[test]
fn predictions_match_full_answer_and_read_for_adversarial_queues() {
    let learning_lists = [
        vec![],
        vec![entry(5, 150, 1)],
        vec![entry(5, 90, 1), entry(6, 220, 1), entry(7, 380, 0)],
        // P9 undo can leave a late or unattempted entry before earlier keys.
        vec![entry(5, 219, 1), entry(6, 90, 1), entry(7, 150, 0)],
        vec![entry(5, 190, 0), entry(6, 90, 1), entry(7, 150, 1)],
    ];
    let main_lists: &[&[i64]] = &[&[], &[1], &[1, 2], &[2, 1], &[2, 3, 1], &[2, 3, 4, 1]];
    let burials: &[&[i64]] = &[&[], &[1], &[2], &[2, 3], &[2, 3, 4, 1], &[5, 6, 99]];
    for main in main_lists {
        for learning in &learning_lists {
            let mut value = queue(main, learning.clone(), 0).value().clone();
            // Mix main kinds and include P4's possible learning undercount.
            value.counts.review = 0;
            for (index, entry) in value.main.iter_mut().enumerate() {
                entry.kind = [Kind::New, Kind::Review, Kind::InterdayLearning][index % 3];
                match entry.kind {
                    Kind::New => value.counts.new += 1,
                    Kind::Review => value.counts.review += 1,
                    _ => value.counts.learning += 1,
                }
            }
            for current in [None, Some(CardId(1)), Some(CardId(4)), Some(CardId(5))] {
                let mut q = SessionQueue::new(value.clone(), 1);
                q.set_current(current);
                for id in [1, 2, 4, 5, 6, 7, 99].map(CardId) {
                    for burial in burials {
                        let buried = burial.iter().copied().map(CardId).collect::<Vec<_>>();
                        for now in [90, 100, 150, 220, 380] {
                            let requeues = [None, Some(90), Some(150), Some(500)].map(|due| {
                                due.map(|due| Requeue {
                                    due,
                                    reps: 2,
                                    mtime: EpochSecs(8),
                                })
                            });
                            let mut shown_expected = Ok([None; 4]);
                            for (index, requeue) in requeues.into_iter().enumerate() {
                                let mut full = q.clone();
                                let expected = full
                                    .answer(id, requeue, &buried, now)
                                    .map(|_| full.read(now, 1).first().map(|e| e.id));
                                assert_eq!(q.predict(id, requeue, &buried, now), expected,
                                    "direct id={id:?} current={current:?} main={main:?} learning={learning:?} buried={buried:?} now={now} requeue={requeue:?}");

                                let mut full = q.clone();
                                full.set_current(Some(id));
                                match full.answer(id, requeue, &buried, now) {
                                    Ok(_) => {
                                        if let Ok(ref mut expected) = shown_expected {
                                            expected[index] = full.read(now, 1).first().map(|e| e.id);
                                        }
                                    }
                                    Err(error) => shown_expected = Err(error),
                                }
                            }
                            assert_eq!(q.predict_shown(id, requeues, &buried, now), shown_expected,
                                "shown id={id:?} current={current:?} main={main:?} learning={learning:?} buried={buried:?} now={now}");
                        }
                    }
                }
            }
        }
    }
}
