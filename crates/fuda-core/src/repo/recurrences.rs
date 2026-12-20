//! `recurrences` および `recurrence_skips` テーブルの読み書き。

use std::str::FromStr;

use rusqlite::Connection;

use crate::error::CoreResult;
use crate::model::{Recurrence, RecurrenceFreq, Weekday};

/// 指定カードの繰り返し設定を取得する。
pub fn get_by_card(conn: &Connection, card_id: i64) -> CoreResult<Option<Recurrence>> {
    let mut stmt = conn.prepare(
        "SELECT card_id, freq, interval, weekdays, until_date
         FROM recurrences
         WHERE card_id = ?1",
    )?;
    let mut rows = stmt.query([card_id])?;
    let Some(row) = rows.next()? else {
        return Ok(None);
    };
    let freq_str: String = row.get(1)?;
    let freq = RecurrenceFreq::from_str(&freq_str)?;
    let interval_raw: i64 = row.get(2)?;
    let interval = u8::try_from(interval_raw).unwrap_or(0);
    let weekdays_raw: Option<String> = row.get(3)?;
    let weekdays = match weekdays_raw {
        Some(csv) => Weekday::parse_csv(&csv)?,
        None => Vec::new(),
    };
    let recurrence = Recurrence {
        card_id: row.get(0)?,
        freq,
        interval,
        weekdays,
        until_date: row.get(4)?,
    };
    recurrence.validate()?;
    Ok(Some(recurrence))
}

/// 指定カードの繰り返し設定を削除する（`recurrence_skips` も CASCADE で削除される）。
pub fn delete_by_card(conn: &Connection, card_id: i64) -> CoreResult<bool> {
    let affected = conn.execute("DELETE FROM recurrences WHERE card_id = ?1", [card_id])?;
    Ok(affected > 0)
}
