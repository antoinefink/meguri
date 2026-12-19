// SPDX-License-Identifier: MIT
use super::*;

#[test]
fn loss_summary_counts_every_card_and_bounds_only_the_sample() {
    let mut losses=Losses::default();
    for first in (0..100).step_by(20) {
        losses.add(&json!((first..first+20).map(|id|json!({"card_id":id.to_string(),"replaced_scheduling":true,"review_history_deleted":false,"memory_state_removed":false})).collect::<Vec<_>>())).unwrap();
    }
    let value=losses.value();
    assert_eq!(value["total"],100);
    assert_eq!(value["totals"]["replaced_scheduling"],100);
    assert_eq!(value["totals"]["review_history_deleted"],0);
    assert_eq!(value["totals"]["memory_state_removed"],0);
    assert_eq!(value["sample"].as_array().unwrap().len(),20);
    assert_eq!(value["sample"][19]["card_id"],"19");
}

#[test]
fn organization_losses_keep_exact_scalar_and_identity_counts() {
    let mut losses=Losses::default();
    for first in (0..100).step_by(20) {
        losses.add(&json!({"repetitions":20,"lapses":3,"review_history":0,"scheduling_reset_card_ids":(first..first+20).map(|id|id.to_string()).collect::<Vec<_>>()})).unwrap();
    }
    let value=losses.value();
    assert_eq!(value["total"],215);
    assert_eq!(value["totals"]["repetitions"],100);
    assert_eq!(value["totals"]["lapses"],15);
    assert_eq!(value["totals"]["scheduling_reset_card_ids"],100);
    assert_eq!(value["sample"].as_array().unwrap().len(),20);
}
