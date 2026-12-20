//! `reminders` および `reminder_log` テーブルの読み書き。

use rusqlite::{Connection, params};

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

/// 指定カードの知らせ一覧をスナップショットどおりに置き換える（Undo / Redo 復元用）。
///
/// 現在の知らせ一覧と完全に一致している場合はテーブルを書き換えず、`reminder_log` の
/// 既存履歴を無駄に CASCADE 削除しない。
pub fn replace_all_for_card(
    conn: &Connection,
    card_id: i64,
    reminders: &[Reminder],
) -> CoreResult<()> {
    let current = list_by_card(conn, card_id)?;
    if current == reminders {
        return Ok(());
    }
    delete_all_by_card(conn, card_id)?;
    for reminder in reminders {
        reminder.kind.validate()?;
        let (minutes_before, day_offset, at_time) = match &reminder.kind {
            ReminderKind::BeforeStart { minutes_before } => {
                (Some(i64::from(*minutes_before)), None, None)
            }
            ReminderKind::DayTime {
                day_offset,
                at_time,
            } => (None, Some(i64::from(*day_offset)), Some(at_time.as_str())),
        };
        conn.execute(
            "INSERT INTO reminders (
                id, card_id, kind, minutes_before, day_offset, at_time, created_at, updated_at
             ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
            params![
                reminder.id,
                reminder.card_id,
                reminder.kind.as_kind_str(),
                minutes_before,
                day_offset,
                at_time,
                reminder.created_at,
                reminder.updated_at,
            ],
        )?;
    }
    Ok(())
}
