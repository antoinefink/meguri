use crate::sqlfns::hash;
use meguri_model::{card::Card, ids::DeckId};
use std::collections::HashMap;

fn deck_ranks(decks: &[DeckId]) -> HashMap<DeckId, usize> {
    let mut ranks = HashMap::with_capacity(decks.len());
    for (index, &deck) in decks.iter().enumerate() {
        ranks.entry(deck).or_insert(index);
    }
    ranks
}

pub fn gather(cards: &mut [Card], decks: &[DeckId], mode: i32, today: u32) {
    let salt = i64::from(today.wrapping_mul(2654435761));
    let signed = |id: i64| hash(&[id, salt]) as i64;
    match mode {
        1 => cards.sort_by(|a, b| {
            a.due
                .cmp(&b.due)
                .then(a.ord.cmp(&b.ord))
                .then(a.deck_id.cmp(&b.deck_id))
                .then(a.id.cmp(&b.id))
        }),
        2 => cards.sort_by(|a, b| {
            b.due
                .cmp(&a.due)
                .then(a.ord.cmp(&b.ord))
                .then(a.deck_id.cmp(&b.deck_id))
                .then(a.id.cmp(&b.id))
        }),
        3 => cards.sort_by_cached_key(|c| (signed(c.note_id.0), c.ord)),
        4 => cards.sort_by_cached_key(|c| signed(c.id.0)),
        5 => {
            let ranks = deck_ranks(decks);
            cards.sort_by_cached_key(|c| (ranks[&c.deck_id], signed(c.note_id.0), c.ord, c.id));
        }
        _ => {
            let ranks = deck_ranks(decks);
            cards.sort_by_cached_key(|c| (ranks[&c.deck_id], c.due, c.ord, c.id));
        }
    }
}
pub fn sort_new(cards: &mut [Card], mode: i32, today: u32) {
    let h = |id: i64| hash(&[id, i64::from(today)]);
    match mode {
        1 => {}
        2 => cards.sort_by_key(|c| (c.ord, h(c.id.0))),
        3 => cards.sort_by_key(|c| (h(c.note_id.0), c.ord)),
        4 => cards.sort_by_key(|c| h(c.id.0)),
        _ => cards.sort_by_key(|c| c.ord),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use meguri_model::{
        card::{CardQueue, CardType},
        card_data::CardData,
        ids::{CardId, NoteId},
        time::EpochSecs,
        usn::Usn,
    };

    fn card(id: i64, nid: i64, did: i64, ord: u16, due: i32) -> Card {
        Card {
            id: CardId(id),
            note_id: NoteId(nid),
            deck_id: DeckId(did),
            ord,
            mtime: EpochSecs(0),
            usn: Usn(0),
            card_type: CardType::New,
            queue: CardQueue::New,
            due,
            interval: 0,
            ease_factor: 0,
            reps: 0,
            lapses: 0,
            remaining_steps: 0,
            original_due: 0,
            original_deck_id: DeckId(0),
            flags: 0,
            data: CardData::default(),
        }
    }

    fn reference_gather(cards: &mut [Card], decks: &[DeckId], mode: i32, today: u32) {
        let salt = i64::from(today.wrapping_mul(2654435761));
        let place = |c: &Card| decks.iter().position(|d| *d == c.deck_id).unwrap();
        let signed = |id: i64| hash(&[id, salt]) as i64;
        cards.sort_by(|a, b| match mode {
            1 => a
                .due
                .cmp(&b.due)
                .then(a.ord.cmp(&b.ord))
                .then(a.deck_id.cmp(&b.deck_id))
                .then(a.id.cmp(&b.id)),
            2 => b
                .due
                .cmp(&a.due)
                .then(a.ord.cmp(&b.ord))
                .then(a.deck_id.cmp(&b.deck_id))
                .then(a.id.cmp(&b.id)),
            3 => signed(a.note_id.0).cmp(&signed(b.note_id.0)).then(a.ord.cmp(&b.ord)),
            4 => signed(a.id.0).cmp(&signed(b.id.0)),
            5 => place(a)
                .cmp(&place(b))
                .then(signed(a.note_id.0).cmp(&signed(b.note_id.0)))
                .then(a.ord.cmp(&b.ord))
                .then(a.id.cmp(&b.id)),
            _ => place(a)
                .cmp(&place(b))
                .then(a.due.cmp(&b.due))
                .then(a.ord.cmp(&b.ord))
                .then(a.id.cmp(&b.id)),
        });
    }

    #[test]
    fn gather_matches_reference_across_modes_duplicate_decks_and_ties() {
        let decks = vec![DeckId(30), DeckId(10), DeckId(20), DeckId(10)];
        let sample = vec![
            card(5, 100, 10, 1, 2),
            card(2, 100, 30, 0, 2),
            card(8, 200, 20, 0, 1),
            card(1, 200, 10, 0, 1),
            card(9, 100, 10, 1, 2),
            card(4, 300, 30, 2, 3),
            card(3, 300, 20, 2, 1),
        ];
        for mode in 0..=6 {
            let mut actual = sample.clone();
            let mut expected = sample.clone();
            gather(&mut actual, &decks, mode, 42);
            reference_gather(&mut expected, &decks, mode, 42);
            assert_eq!(
                actual.iter().map(|c| c.id).collect::<Vec<_>>(),
                expected.iter().map(|c| c.id).collect::<Vec<_>>(),
                "mismatch for gather mode {mode}"
            );
        }
    }
}
