//! Synthetic H10.1 layout checks. This file and its module declaration can
//! be applied unchanged to the parent implementation for the same measurement.

use std::collections::{BTreeMap, HashSet};

use meguri_testkit::wallclock::Stopwatch;

use super::{DeckEntry, DeckId, Scope, layout};

type Layout = (Vec<(DeckId, bool)>, BTreeMap<i64, usize>);

/// The prior simple definition: select rows in input order, scanning all
/// members for each selected row. Later matching rows overwrite earlier ones.
fn simple_layout(scope: &Scope, decks: &[DeckEntry]) -> Layout {
    let normal: HashSet<_> = decks.iter().filter(|d| !d.filtered).map(|d| d.folded.as_str()).collect();
    let mut rows = Vec::new();
    let mut members = BTreeMap::new();
    let mut add_level = |parent: Option<&str>, rows: &mut Vec<(DeckId, bool)>| {
        for deck in decks.iter().filter(|d| !d.filtered) {
            let rest = match parent {
                None => Some(deck.folded.as_str()),
                Some(parent) => deck.folded.strip_prefix(parent).and_then(|r| r.strip_prefix('\u{1f}')),
            };
            let Some(rest) = rest else { continue };
            let base = deck.folded.len() - rest.len();
            if rest.match_indices('\u{1f}').any(|(at, _)| normal.contains(&deck.folded[..base + at])) {
                continue;
            }
            let prefix = format!("{}\u{1f}", deck.folded);
            for member in decks.iter().filter(|d| d.folded == deck.folded || d.folded.starts_with(&prefix)) {
                members.insert(member.id, rows.len());
            }
            rows.push((DeckId(deck.id), false));
        }
    };
    match scope {
        Scope::Deck(id) => {
            if let Some(deck) = decks.iter().find(|d| d.id == id.0) {
                rows.push((*id, true));
                add_level(Some(&deck.folded), &mut rows);
                members.insert(id.0, 0);
            }
        }
        Scope::Collection | Scope::Search(_) => add_level(None, &mut rows),
    }
    (rows, members)
}

/// Reproduce deck_entries' stored-name unicase order, then store simple folds.
fn entries(names: &[(i64, &str, bool)]) -> Vec<DeckEntry> {
    let mut names = names.to_vec();
    names.sort_by(|a, b| meguri_text::fold::compare_folded(a.1, b.1).then(a.0.cmp(&b.0)));
    names
        .into_iter()
        .map(|(id, name, filtered)| DeckEntry {
            id,
            folded: meguri_search::simple_fold(name),
            filtered,
        })
        .collect()
}

fn compare_scopes(decks: &[DeckEntry]) {
    let scopes = [Scope::Collection, Scope::Search(String::new()), Scope::Deck(DeckId(-1))];
    for scope in scopes.into_iter().chain(decks.iter().map(|d| Scope::Deck(DeckId(d.id)))) {
        assert_eq!(layout(&scope, decks), simple_layout(&scope, decks), "scope {scope:?}");
    }
}

#[test]
fn h10_1_layout_matches_simple_definition_for_damaged_and_unicode_trees() {
    let decks = entries(&[
        (1, "Root", false),
        (2, "rOOT", false),
        (3, "Root\u{1f}A", false),
        (4, "rOOT\u{1f}a", false),
        (5, "root\u{1f}A\u{1f}Leaf", true),
        (6, "root\u{1f}AB", false),
        (7, "root\u{1f}Filtered", true),
        (8, "root\u{1f}Filtered\u{1f}Deep", false),
        (9, "root\u{1f}Missing\u{1f}Deep", false),
        (10, "root\u{1f}Missing\u{1f}Deep\u{1f}Leaf", true),
        (11, "Rooted", false),
        (12, "ss", false),
        (13, "ß", false),
        (14, "ß\u{1f}Child", false),
        (15, "ss\u{1f}Child", false),
        (16, "Σ", false),
        (17, "ς", false),
        (18, "σ\u{1f}日本語", true),
        (19, "İ\u{1f}子", false),
        (20, "I\u{1f}子", false),
        (21, "é\u{1f}子", false),
        (22, "e\u{301}\u{1f}子", false),
        (23, "Filtered", true),
        (24, "Filtered\u{1f}Child", false),
        (25, "Missing\u{1f}Child", false),
        (26, "Missing\u{1f}Childish", true),
        (27, "Missing\u{1f}Child\u{1f}Leaf", true),
        (28, "root\u{1f}A\u{1f}", false),
        (29, "root\u{1f}\u{1f}Child", false),
        (30, "\u{1f}Child", false),
        (31, "root\u{1f}A::Leaf", true),
        (32, "ROOT", true),
    ]);
    compare_scopes(&decks);

    // Full folding interleaves these two simple-folded subtrees.
    let at = |id| decks.iter().position(|d| d.id == id).unwrap();
    assert!(at(12) < at(13) && at(13) < at(15));
    let (rows, members) = layout(&Scope::Collection, &decks);
    let row = |id| rows.iter().position(|r| *r == (DeckId(id), false)).unwrap();
    assert_eq!(members[&1], row(2));
    assert_eq!(members[&5], row(2));
    assert_eq!(members[&32], row(2));
    assert_eq!(members[&14], row(13));
    assert_eq!(members[&15], row(12));
    assert!(!members.contains_key(&26)); // Component prefixes are not ancestors.

    let (rows, members) = layout(&Scope::Deck(DeckId(1)), &decks);
    let row = |id| rows.iter().position(|r| *r == (DeckId(id), false)).unwrap();
    assert_eq!(rows[0], (DeckId(1), true));
    assert_eq!(members[&1], 0);
    assert!(!members.contains_key(&2)); // Own cards do not absorb folded aliases.
    assert!(!members.contains_key(&32));
    assert_eq!(members[&3], row(4));
    assert_eq!(members[&5], row(4));
    assert_eq!(members[&6], row(6));
    assert_eq!(members[&8], row(8));
    assert_eq!(members[&10], row(9));
    assert!(!members.contains_key(&7));
    assert!(!members.contains_key(&11));
    assert!(!members.contains_key(&31));

    // Also cover empty components, no normal rows and empty input, in every scope.
    compare_scopes(&entries(&[(1, "", false), (2, "\u{1f}", false), (3, "\u{1f}子", true)]));
    compare_scopes(&entries(&[(1, "Filtered", true), (2, "Filtered\u{1f}Child", true)]));
    compare_scopes(&[]);
    // Membership must not depend on contiguity or on parents preceding children.
    let mut reversed = decks.clone();
    reversed.reverse();
    compare_scopes(&reversed);
}

#[test]
fn h10_1_layout_wide_tree_measurement() {
    const ROWS: usize = 4096;
    let mut decks = Vec::with_capacity(ROWS * 4);
    let mut expected_rows = Vec::with_capacity(ROWS);
    let mut expected_members = BTreeMap::new();
    for row in 0..ROWS {
        let id = (row * 4 + 1) as i64;
        let name = format!("branch{row:04}");
        for (offset, suffix, filtered) in [
            (0, "", false),
            (1, "\u{1f}child", false),
            (2, "\u{1f}child\u{1f}leaf", false),
            (3, "\u{1f}filtered", true),
        ] {
            decks.push(DeckEntry {
                id: id + offset,
                folded: format!("{name}{suffix}"),
                filtered,
            });
            expected_members.insert(id + offset, row);
        }
        expected_rows.push((DeckId(id), false));
    }
    // Only layout is timed; fixture construction and assertions are outside it.
    let started = Stopwatch::start();
    let actual = layout(&Scope::Collection, &decks);
    let elapsed = started.elapsed();
    assert_eq!(actual, (expected_rows, expected_members));
    eprintln!("H10.1 collection: {ROWS} rows, {} decks, {elapsed:?}", decks.len());

    let id = (ROWS / 2 * 4 + 1) as i64;
    let started = Stopwatch::start();
    let actual = layout(&Scope::Deck(DeckId(id)), &decks);
    let elapsed = started.elapsed();
    assert_eq!(
        actual,
        (
            vec![(DeckId(id), true), (DeckId(id + 1), false)],
            BTreeMap::from([(id, 0), (id + 1, 1), (id + 2, 1)]),
        )
    );
    eprintln!("H10.1 individual deck: {} decks, {elapsed:?}", decks.len());

    let started = Stopwatch::start();
    let actual = layout(&Scope::Deck(DeckId(id + 2)), &decks);
    let elapsed = started.elapsed();
    assert_eq!(actual, (vec![(DeckId(id + 2), true)], BTreeMap::from([(id + 2, 0)])));
    eprintln!("H10.1 leaf deck: {} decks, {elapsed:?}", decks.len());
}

#[test]
fn h10_1_layout_deep_chain_measurement() {
    const DEPTH: i64 = 1024;
    let mut decks = Vec::new();
    let mut name = String::from("a");
    for id in 1..=DEPTH {
        decks.push(DeckEntry { id, folded: name.clone(), filtered: false });
        name.push_str("\u{1f}a");
    }
    let cases = [
        (
            Scope::Collection,
            vec![(DeckId(1), false)],
            (1..=DEPTH).map(|id| (id, 0)).collect::<BTreeMap<_, _>>(),
        ),
        (
            Scope::Deck(DeckId(1)),
            vec![(DeckId(1), true), (DeckId(2), false)],
            (1..=DEPTH).map(|id| (id, usize::from(id != 1))).collect(),
        ),
        (
            Scope::Deck(DeckId(DEPTH)),
            vec![(DeckId(DEPTH), true)],
            BTreeMap::from([(DEPTH, 0)]),
        ),
    ];
    for (scope, expected_rows, expected_members) in cases {
        // Only layout is timed, for the same parent/current comparison.
        let started = Stopwatch::start();
        let actual = layout(&scope, &decks);
        let elapsed = started.elapsed();
        assert_eq!(actual, (expected_rows, expected_members), "scope {scope:?}");
        eprintln!("H10.1 deep chain: {DEPTH} levels, {scope:?}, {elapsed:?}");
    }
}
