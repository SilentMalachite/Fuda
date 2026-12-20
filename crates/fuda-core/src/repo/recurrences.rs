//! `recurrences` および `recurrence_skips` テーブルの読み書き。

use std::str::FromStr;

use rusqlite::{Connection, params};

use crate::error::CoreResult;
use crate::model::{Recurrence, RecurrenceFreq, RecurrenceSkip, Weekday};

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

/// 指定カードの「この回だけ休み」一覧を日付昇順で取得する。
pub fn list_skips_by_card(conn: &Connection, card_id: i64) -> CoreResult<Vec<RecurrenceSkip>> {
    let mut stmt = conn.prepare(
        "SELECT card_id, date
         FROM recurrence_skips
         WHERE card_id = ?1
         ORDER BY date ASC",
    )?;
    let rows = stmt.query_map([card_id], |row| {
        Ok(RecurrenceSkip {
            card_id: row.get(0)?,
            date: row.get(1)?,
        })
    })?;
    let mut skips = Vec::new();
    for skip in rows {
        skips.push(skip?);
    }
    Ok(skips)
}

/// 指定カードの繰り返し設定を削除する（`recurrence_skips` も CASCADE で削除される）。
pub fn delete_by_card(conn: &Connection, card_id: i64) -> CoreResult<bool> {
    let affected = conn.execute("DELETE FROM recurrences WHERE card_id = ?1", [card_id])?;
    Ok(affected > 0)
}

/// 指定カードの繰り返し設定と休み一覧をスナップショットどおりに置き換える（Undo / Redo 復元用）。
pub fn replace_for_card(
    conn: &Connection,
    card_id: i64,
    recurrence: Option<&Recurrence>,
    skips: &[RecurrenceSkip],
) -> CoreResult<()> {
    let current_rec = get_by_card(conn, card_id)?;
    let current_skips = list_skips_by_card(conn, card_id)?;
    if current_rec.as_ref() == recurrence && current_skips == skips {
        return Ok(());
    }

    delete_by_card(conn, card_id)?;
    if let Some(rec) = recurrence {
        rec.validate()?;
        let weekdays_csv = if rec.freq == RecurrenceFreq::Weekly {
            Some(Weekday::format_csv(&rec.weekdays)?)
        } else {
            None
        };
        conn.execute(
            "INSERT INTO recurrences (card_id, freq, interval, weekdays, until_date)
             VALUES (?1, ?2, ?3, ?4, ?5)",
            params![
                rec.card_id,
                rec.freq.as_str(),
                i64::from(rec.interval),
                weekdays_csv,
                rec.until_date,
            ],
        )?;
        for skip in skips {
            conn.execute(
                "INSERT INTO recurrence_skips (card_id, date) VALUES (?1, ?2)",
                params![skip.card_id, skip.date],
            )?;
        }
    }
    Ok(())
}
