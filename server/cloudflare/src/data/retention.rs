// SPDX-License-Identifier: MIT
//! UTC calendar retention; promotions change metadata, never payload bytes.
use super::*;
use std::collections::{BTreeMap, BTreeSet};
use time::{Date, OffsetDateTime};
const DAY: i64 = 86_400_000;

fn month_index(date: Date) -> i32 {
    date.year() * 12 + i32::from(u8::from(date.month())) - 1
}
fn day_date(day: i64) -> Result<Date> {
    Ok(
        OffsetDateTime::from_unix_timestamp(day.checked_mul(86_400).ok_or_else(unavailable)?)
            .map_err(|_| unavailable())?
            .date(),
    )
}
/// Input is newest first, with a deterministic ID tie break. Protected safety
/// and selected points share the three-point safety allowance.
fn decisions(
    rows: &[(String, i64, String)],
    now: i64,
    protected: Option<(&str, &str)>,
) -> Result<BTreeMap<String, String>> {
    if now < 0 {
        return Err(unavailable());
    }
    let today = now / DAY;
    let date = day_date(today)?;
    let monday = today - i64::from(date.weekday().number_days_from_monday());
    let month = month_index(date);
    let mut daily = BTreeSet::new();
    let mut weekly = BTreeSet::new();
    let mut monthly = BTreeSet::new();
    let mut keep = BTreeMap::new();
    let newest = rows
        .iter()
        .find(|r| r.2 != "before_restore")
        .map(|r| r.0.as_str());
    let mut safety: BTreeSet<&str> = rows
        .iter()
        .filter(|r| r.2 == "before_restore" && protected.is_some_and(|(a, b)| r.0 == a || r.0 == b))
        .map(|r| r.0.as_str())
        .collect();
    for (id, created, kind) in rows {
        if *created > now {
            keep.insert(id.clone(), kind.clone());
            continue;
        }
        if kind == "before_restore" {
            if safety.contains(id.as_str()) || safety.len() < 3 {
                safety.insert(id);
                keep.insert(id.clone(), kind.clone());
            }
            continue;
        }
        let day = created.div_euclid(DAY);
        let point_date = day_date(day)?;
        let week = day - i64::from(point_date.weekday().number_days_from_monday());
        let point_month = month_index(point_date);
        let promotion = if day >= today - 6 && daily.insert(day) {
            Some("daily")
        } else if day < today - 6 && week >= monday - 28 && week < monday && weekly.insert(week) {
            Some("weekly")
        } else if day < today - 6
            && week < monday - 28
            && point_month >= month - 12
            && point_month < month
            && monthly.insert(point_month)
        {
            Some("monthly")
        } else {
            None
        };
        if let Some(kind) = promotion {
            keep.insert(id.clone(), kind.into());
        } else if Some(id.as_str()) == newest {
            keep.insert(id.clone(), kind.clone());
        }
    }
    Ok(keep)
}
pub(super) fn prune(
    c: &Connection,
    account: &str,
    now: i64,
    protected: Option<(&str, &str)>,
) -> Result<()> {
    let mut q = c.prepare(
        "SELECT id,created,kind FROM data_points WHERE account=?1 ORDER BY created DESC,id DESC",
    )?;
    let rows = q
        .query_map([account], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, i64>(1)?,
                r.get::<_, String>(2)?,
            ))
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    drop(q);
    let keep = decisions(&rows, now, protected)?;
    for (id, _, _) in rows {
        if let Some(kind) = keep.get(&id) {
            c.execute(
                "UPDATE data_points SET kind=?1 WHERE id=?2 AND account=?3",
                params![kind, id, account],
            )?;
        } else {
            c.execute("DELETE FROM data_point_media WHERE point=?1", [&id])?;
            c.execute(
                "DELETE FROM data_points WHERE id=?1 AND account=?2",
                params![id, account],
            )?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    fn instant(year: i32, month: u8, day: u8) -> i64 {
        Date::from_calendar_date(year, time::Month::try_from(month).unwrap(), day)
            .unwrap()
            .midnight()
            .assume_utc()
            .unix_timestamp()
            * 1000
    }
    #[test]
    fn daily_weekly_calendar_months_future_and_newest_are_preserved() {
        let now = instant(2026, 12, 17) + DAY / 2;
        let rows = vec![
            ("future".into(), now + DAY, "daily".into()),
            ("today".into(), now, "daily".into()),
            ("same-day".into(), now - 1, "daily".into()),
            ("week".into(), instant(2026, 12, 6), "daily".into()),
            ("same-week".into(), instant(2026, 12, 5), "daily".into()),
            ("month".into(), instant(2026, 10, 20), "daily".into()),
            ("same-month".into(), instant(2026, 10, 1), "daily".into()),
            ("expired".into(), instant(2024, 1, 1), "daily".into()),
        ];
        let keep = decisions(&rows, now, None).unwrap();
        assert_eq!(keep.len(), 4);
        assert_eq!(keep["week"], "weekly");
        assert_eq!(keep["month"], "monthly");
        assert!(!keep.contains_key("same-week"));
        assert!(!keep.contains_key("expired"));
        let rows = vec![("old".into(), instant(2020, 1, 1), "daily".into())];
        assert!(decisions(&rows, now, None).unwrap().contains_key("old"));
    }
    #[test]
    fn selected_and_safety_points_count_toward_three() {
        let rows = (1..=5)
            .rev()
            .map(|n| (n.to_string(), n * DAY, "before_restore".into()))
            .collect::<Vec<_>>();
        let keep = decisions(&rows, 10 * DAY, Some(("1", "5"))).unwrap();
        assert_eq!(
            keep.keys().map(String::as_str).collect::<Vec<_>>(),
            ["1", "4", "5"]
        );
    }
}
