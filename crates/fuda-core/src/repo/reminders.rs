//! `reminders` および `reminder_log` テーブルの読み書き。

use rusqlite::Connection;

use crate::error::{CoreError, CoreResult};
use crate::model::{Reminder, ReminderKind};

/// 指定カードに付いた知らせ一覧を取得する。
pub fn list_by_card(conn: &Connection, card_id: i64) -> CoreResult<Vec<Reminder>> {
    let mut stmt = conn.prepare(
        "SELECT id, card_id, kind, minutes_before, day_offset, at_time, created_at, updated_at
         FROM reminders
         WHERE card_id = ?1
         ORDER BY id ASC",
    )?;
    let mut rows = stmt.query([card_id])?;
    let mut reminders = Vec::new();
    while let Some(row) = rows.next()? {
        let kind_str: String = row.get(2)?;
        let kind = match kind_str.as_str() {
            "before_start" => {
                let raw: i64 = row.get(3)?;
                let minutes_before = u16::try_from(raw).map_err(|_| CoreError::InvalidValue {
                    field: "minutes_before",
                    reason: format!("minutes_before が範囲外です: {raw}"),
                })?;
                ReminderKind::BeforeStart { minutes_before }
            }
            "day_time" => {
                let raw: i64 = row.get(4)?;
                let day_offset = i8::try_from(raw).map_err(|_| CoreError::InvalidValue {
                    field: "day_offset",
                    reason: format!("day_offset が範囲外です: {raw}"),
                })?;
                let at_time: String = row.get(5)?;
                ReminderKind::DayTime {
                    day_offset,
                    at_time,
                }
            }
            _ => {
                return Err(CoreError::InvalidEnumValue {
                    kind: "reminder_kind",
                    value: kind_str,
                });
            }
        };
        kind.validate()?;
        reminders.push(Reminder {
            id: row.get(0)?,
            card_id: row.get(1)?,
            kind,
            created_at: row.get(6)?,
            updated_at: row.get(7)?,
        });
    }
    Ok(reminders)
}

/// 指定カードの知らせをすべて削除する（`reminder_log` も CASCADE で削除される）。
pub fn delete_all_by_card(conn: &Connection, card_id: i64) -> CoreResult<usize> {
    let affected = conn.execute("DELETE FROM reminders WHERE card_id = ?1", [card_id])?;
    Ok(affected)
}

/// 指定カードの `before_start` 知らせだけを削除する（時刻を消したとき用、SPEC §8.5 #5）。
pub fn delete_before_start_by_card(conn: &Connection, card_id: i64) -> CoreResult<usize> {
    let affected = conn.execute(
        "DELETE FROM reminders WHERE card_id = ?1 AND kind = 'before_start'",
        [card_id],
    )?;
    Ok(affected)
}

/// 指定カードに紐づく表示中／再通知待ちの `reminder_log` 行を削除する（SPEC §8.5 #7）。
pub fn clear_active_logs_by_card(conn: &Connection, card_id: i64) -> CoreResult<usize> {
    let affected = conn.execute(
        "DELETE FROM reminder_log
         WHERE state IN ('showing', 'again')
           AND reminder_id IN (SELECT id FROM reminders WHERE card_id = ?1)",
        [card_id],
    )?;
    Ok(affected)
}
