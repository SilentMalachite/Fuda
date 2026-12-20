//! `reminders` および `reminder_log` テーブルの読み書き。

use rusqlite::{Connection, named_params, params};

use crate::error::{CoreError, CoreResult};
use crate::model::{Card, Reminder, ReminderKind, ReminderLog};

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
    Ok(take_active_logs_by_card(conn, card_id)?.len())
}

/// 「できた」・ゴミ箱・しまうで片付けた記録を Undo 用に返す。
pub(crate) fn take_active_logs_by_card(
    conn: &Connection,
    card_id: i64,
) -> CoreResult<Vec<ReminderLog>> {
    let mut stmt = conn.prepare(
        "DELETE FROM reminder_log
         WHERE state IN ('showing', 'again')
           AND reminder_id IN (SELECT id FROM reminders WHERE card_id = ?1)
         RETURNING id, reminder_id, occurrence_date, fire_at, state, show_again_at, updated_at",
    )?;
    read_logs(stmt.query([card_id])?)
}

/// 移動で失われる記録だけを取り出す。繰り返し解除時も、単発の予定に引き継ぐ
/// 起点日の記録は残す。前日までに確認した知らせを再度出さないため（§10.5）。
pub(crate) fn take_logs_for_move(
    conn: &Connection,
    card: &Card,
    recurrence_removed_on: Option<&str>,
) -> CoreResult<Vec<ReminderLog>> {
    let remove_all = !card.place.supports_reminder();
    if !remove_all && !card.is_done() && recurrence_removed_on.is_none() {
        return Ok(Vec::new());
    }
    let mut stmt = conn.prepare(
        "DELETE FROM reminder_log
         WHERE reminder_id IN (SELECT id FROM reminders WHERE card_id = :card_id)
           AND (:remove_all
                OR (:done AND state IN ('showing', 'again'))
                OR (:today IS NOT NULL AND occurrence_date IS NOT :card_date
                    AND (occurrence_date >= :today OR state IN ('showing', 'again'))))
         RETURNING id, reminder_id, occurrence_date, fire_at, state, show_again_at, updated_at",
    )?;
    read_logs(stmt.query(named_params! {
        ":card_id": card.id,
        ":remove_all": remove_all,
        ":done": card.is_done(),
        ":today": recurrence_removed_on,
        ":card_date": card.date,
    })?)
}

fn read_logs(mut rows: rusqlite::Rows<'_>) -> CoreResult<Vec<ReminderLog>> {
    let mut logs = Vec::new();
    while let Some(row) = rows.next()? {
        logs.push(ReminderLog {
            id: row.get(0)?,
            reminder_id: row.get(1)?,
            occurrence_date: row.get(2)?,
            fire_at: row.get(3)?,
            state: row.get::<_, String>(4)?.parse()?,
            show_again_at: row.get(5)?,
            updated_at: row.get(6)?,
        });
    }
    Ok(logs)
}

/// ログ ID は別の知らせに再利用され得る。回をキーにし、操作後に記録された状態を優先する。
pub(crate) fn restore_missing_logs(conn: &Connection, logs: &[ReminderLog]) -> CoreResult<()> {
    for log in logs {
        conn.execute(
            "INSERT INTO reminder_log
                (reminder_id, occurrence_date, fire_at, state, show_again_at, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)
             ON CONFLICT(reminder_id, occurrence_date) DO NOTHING",
            params![
                log.reminder_id,
                log.occurrence_date,
                log.fire_at,
                log.state.as_str(),
                log.show_again_at,
                log.updated_at,
            ],
        )?;
    }
    Ok(())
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
