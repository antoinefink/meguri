// SPDX-License-Identifier: MIT
use super::*;

fn read(c: &Connection) -> Result<Value> {
    Ok(json!({
        "show_play_buttons": !boolean(c, "hideAudioPlayButtons", false)?,
        "interrupt_audio": boolean(c, "interruptAudioWhenAnswering", true)?,
        "learn_ahead_minutes": timing::collapse_time(integer(c, "collapseTime")?) / 60,
        "rollover_hour": timing::rollover_hour(integer(c, "rollover")?).unwrap_or(4),
    }))
}
pub(super) fn run(c: &Connection, now: i64, west: i32, changes: &Value) -> Result<Value> {
    let changes = changes.as_object().ok_or_else(invalid)?;
    let before = read(c)?;
    // Validate the entire patch before publishing any key.
    let mut patches = Vec::new();
    for (key, value) in changes {
        let (stored, encoded) = match key.as_str() {
            "show_play_buttons" => (
                "hideAudioPlayButtons",
                json!(!value.as_bool().ok_or_else(invalid)?),
            ),
            "interrupt_audio" => (
                "interruptAudioWhenAnswering",
                json!(value.as_bool().ok_or_else(invalid)?),
            ),
            "learn_ahead_minutes" => {
                let minutes = value.as_u64().filter(|v| *v <= 999).ok_or_else(invalid)?;
                ("collapseTime", json!(minutes * 60))
            }
            "rollover_hour" => {
                let hour = value.as_u64().filter(|v| *v <= 23).ok_or_else(invalid)?;
                ("rollover", json!(hour))
            }
            _ => return Err(invalid()),
        };
        if before[key] != *value {
            patches.push((stored, encoded));
        }
    }
    if patches.is_empty() {
        return Ok(before);
    }
    writer(c)?;
    let stamps = write::Stamps::read(c, now)?;
    let mut changed = false;
    let rollover = patches.iter().any(|(key, _)| *key == "rollover");
    for (key, value) in patches {
        changed |= put_config(c, &stamps, key, &value)?;
    }
    if changed {
        stamps.save(c)?;
    }
    if rollover {
        maintain_day(c, now, day(c, now, west)?.today)?;
    }
    read(c)
}
