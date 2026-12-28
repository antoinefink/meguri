// SPDX-License-Identifier: MIT
use super::*;
use crate::collection::mcp::browse::CardState;
use meguri_model::{card::CardType, revlog::RevlogEntry};
use meguri_storage::Record;

pub(super) fn run(c: &Connection, now: i64, west: i32, id: i64) -> Result<Value> {
    let rows = meguri_storage::paging::BorrowedRows(c);
    let card = card(c, id)?;
    let note = rows
        .note(card.note_id)
        .map_err(storage)?
        .ok_or_else(missing)?;
    let nt = rows
        .notetype(note.notetype_id)
        .map_err(storage)?
        .ok_or_else(missing)?;
    let deck = deck(c, card.deck_id.0)?;
    let ord = if nt.config.kind == 1 {
        0
    } else {
        u32::from(card.ord)
    };
    let template = nt
        .templates
        .iter()
        .find(|t| t.ord == ord)
        .ok_or_else(unsupported)?;
    let state = CardState::from_parts(card.card_type, card.queue);
    let due = if card.card_type == CardType::New {
        None
    } else {
        let value = if card.original_due != 0 {
            card.original_due
        } else {
            card.due
        };
        let instant = if value > 1_000_000_000 {
            i64::from(value)
        } else {
            now.div_euclid(1000).saturating_add(
                (i64::from(value) - i64::from(day(c, now, west)?.today)).saturating_mul(86_400),
            )
        };
        Some(date(instant, west))
    };
    let mut history = Vec::new();
    for image in rows
        .card_revlog_images(card.id)
        .map_err(storage)?
        .into_iter()
        .rev()
    {
        let log = RevlogEntry::from_cells(&image).map_err(|_| unsupported())?;
        let rating = match log.button {
            1 => Some("again"),
            2 => Some("hard"),
            3 => Some("good"),
            4 => Some("easy"),
            _ => None,
        };
        let seconds = if log.interval < 0 {
            -i64::from(log.interval)
        } else {
            i64::from(log.interval) * 86_400
        };
        history.push(json!({"at":log.id.0,"rating":rating,"interval":span(seconds),"milliseconds":log.answer_millis}));
    }
    Ok(
        json!({"deck":deck.human_name(),"note_type":nt.name,"card_type":template.name,
        "state":state,"added_at":card.id.0,"due":due,
        "interval":(card.interval != 0).then(|| span(i64::from(card.interval) * 86_400)),
        "reviews":card.reps,"lapses":card.lapses,"history":history}),
    )
}

fn date(instant: i64, west: i32) -> String {
    if instant.unsigned_abs() > 8_640_000_000_000 {
        return "NaN-aN-aN".into();
    }
    // Gregorian civil date from days since epoch. Unlike a host time-zone
    // lookup, this supports the whole specified date range with a fixed offset.
    let days = (instant - i64::from(west) * 60).div_euclid(86_400) + 719_468;
    let era = days.div_euclid(146_097);
    let within = days - era * 146_097;
    let year = (within - within / 1460 + within / 36_524 - within / 146_096) / 365;
    let day = within - (365 * year + year / 4 - year / 100);
    let month = (5 * day + 2) / 153;
    let date = day - (153 * month + 2) / 5 + 1;
    let month = month + if month < 10 { 3 } else { -9 };
    let year = year + era * 400 + i64::from(month <= 2);
    format!("{year}-{month:02}-{date:02}")
}

/// C5.2 long interval form. Inputs here are whole seconds or whole days;
/// compute decimal rounding with integers so ties do not depend on f64 text.
fn span(seconds: i64) -> String {
    let magnitude = seconds.unsigned_abs();
    let (unit, name) = match magnitude {
        0..60 => (1, "second"),
        60..3600 => (60, "minute"),
        3600..86400 => (3600, "hour"),
        86400..2_628_000 => (86400, "day"),
        2_628_000..31_536_000 => (2_628_000, "month"),
        _ => (31_536_000, "year"),
    };
    let hundredths = (u128::from(magnitude) * 200 + unit) / (2 * unit);
    let whole = (hundredths / 100).to_string();
    let mut amount = String::new();
    for (index, character) in whole.chars().enumerate() {
        if index != 0 && (whole.len() - index) % 3 == 0 {
            amount.push(',');
        }
        amount.push(character);
    }
    let fraction = hundredths % 100;
    if fraction != 0 {
        amount.push_str(&format!(".{fraction:02}").trim_end_matches('0'));
    }
    if seconds < 0 {
        amount.insert(0, '-');
    }
    let suffix = if hundredths == 100 { "" } else { "s" };
    format!("{amount} {name}{suffix}")
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn dates_use_browser_offset_and_intervals_use_card_info_units() {
        assert_eq!(date(1_894_748_400, -60), "2030-01-16");
        assert_eq!(date(1_894_748_400, 480), "2030-01-15");
        assert_eq!(date(0, 0), "1970-01-01");
        assert_eq!(date(-1, 0), "1969-12-31");
        assert_eq!(date(8_640_000_000_001, 0), "NaN-aN-aN");
        assert_eq!(span(70), "1.17 minutes");
        assert_eq!(span(3_599), "59.98 minutes");
        assert_eq!(span(129_600), "1.5 days");
        assert_eq!(span(86_400), "1 day");
        assert_eq!(span(31_536_000), "1 year");
        assert_eq!(span(0), "0 seconds");
    }
}
