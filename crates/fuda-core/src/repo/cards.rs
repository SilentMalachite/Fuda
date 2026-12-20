//! `cards` テーブルの読み書き。

use std::str::FromStr;

use rusqlite::{Connection, Row, params};

use crate::error::{CoreError, CoreResult};
use crate::model::{Card, CardColor, Place};

const CARD_COLUMNS: &str = "id, place, column_id, position, title, body, date, start_time, end_time, \
    location, done_at, color, pinned, search_text, created_at, updated_at, archived_at, deleted_at";

fn map_card(row: &Row<'_>) -> CoreResult<Card> {
    let place_str: String = row.get(1)?;
    let place = Place::from_str(&place_str)?;

    let color_str: String = row.get(11)?;
    let color = CardColor::from_str(&color_str)?;

    let pinned_raw: i64 = row.get(12)?;
    let pinned = match pinned_raw {
        0 => false,
        1 => true,
        _ => {
            return Err(CoreError::InvalidValue {
                field: "pinned",
                reason: format!("pinned は 0 または 1 である必要があります: {pinned_raw}"),
            });
        }
    };

    Ok(Card {
        id: row.get(0)?,
        place,
        column_id: row.get(2)?,
        position: row.get(3)?,
        title: row.get(4)?,
        body: row.get(5)?,
        date: row.get(6)?,
        start_time: row.get(7)?,
        end_time: row.get(8)?,
        location: row.get(9)?,
        done_at: row.get(10)?,
        color,
        pinned,
        search_text: row.get(13)?,
        created_at: row.get(14)?,
        updated_at: row.get(15)?,
        archived_at: row.get(16)?,
        deleted_at: row.get(17)?,
    })
}

/// 指定 ID のカードを取得する。
pub fn get_card(conn: &Connection, card_id: i64) -> CoreResult<Option<Card>> {
    let sql = format!("SELECT {CARD_COLUMNS} FROM cards WHERE id = ?1");
    let mut stmt = conn.prepare(&sql)?;
    let mut rows = stmt.query([card_id])?;
    match rows.next()? {
        Some(row) => Ok(Some(map_card(row)?)),
        None => Ok(None),
    }
}

/// 指定場所のアクティブなカード（ゴミ箱・しまったものを除く）を `position ASC, id ASC` 順で返す。
pub fn list_active_by_place(conn: &Connection, place: Place) -> CoreResult<Vec<Card>> {
    let sql = format!(
        "SELECT {CARD_COLUMNS}
         FROM cards
         WHERE place = ?1 AND deleted_at IS NULL AND archived_at IS NULL
         ORDER BY position ASC, id ASC"
    );
    let mut stmt = conn.prepare(&sql)?;
    let mut rows = stmt.query([place.as_str()])?;
    let mut cards = Vec::new();
    while let Some(row) = rows.next()? {
        cards.push(map_card(row)?);
    }
    Ok(cards)
}

/// 指定ボード列のアクティブなカード（ゴミ箱・しまったものを除く）を `position ASC, id ASC` 順で返す。
pub fn list_active_by_column(conn: &Connection, column_id: i64) -> CoreResult<Vec<Card>> {
    let sql = format!(
        "SELECT {CARD_COLUMNS}
         FROM cards
         WHERE column_id = ?1 AND deleted_at IS NULL AND archived_at IS NULL
         ORDER BY position ASC, id ASC"
    );
    let mut stmt = conn.prepare(&sql)?;
    let mut rows = stmt.query([column_id])?;
    let mut cards = Vec::new();
    while let Some(row) = rows.next()? {
        cards.push(map_card(row)?);
    }
    Ok(cards)
}

/// ゴミ箱にあるカードを新しい順（`deleted_at DESC, id DESC`）で返す。
pub fn list_trashed(conn: &Connection) -> CoreResult<Vec<Card>> {
    let sql = format!(
        "SELECT {CARD_COLUMNS}
         FROM cards
         WHERE deleted_at IS NOT NULL
         ORDER BY deleted_at DESC, id DESC"
    );
    let mut stmt = conn.prepare(&sql)?;
    let mut rows = stmt.query([])?;
    let mut cards = Vec::new();
    while let Some(row) = rows.next()? {
        cards.push(map_card(row)?);
    }
    Ok(cards)
}

/// しまったカードを新しい順（`archived_at DESC, id DESC`）で返す。
pub fn list_archived(conn: &Connection) -> CoreResult<Vec<Card>> {
    let sql = format!(
        "SELECT {CARD_COLUMNS}
         FROM cards
         WHERE archived_at IS NOT NULL AND deleted_at IS NULL
         ORDER BY archived_at DESC, id DESC"
    );
    let mut stmt = conn.prepare(&sql)?;
    let mut rows = stmt.query([])?;
    let mut cards = Vec::new();
    while let Some(row) = rows.next()? {
        cards.push(map_card(row)?);
    }
    Ok(cards)
}

/// 同じ場所のいちばん上に置くための `position`（最小値 − 1、空なら 0）を返す（SPEC §8.5 #8）。
pub fn next_top_position_for_place(conn: &Connection, place: Place) -> CoreResult<i64> {
    let min_pos: Option<i64> = conn.query_row(
        "SELECT MIN(position)
         FROM cards
         WHERE place = ?1 AND deleted_at IS NULL AND archived_at IS NULL",
        [place.as_str()],
        |row| row.get(0),
    )?;
    Ok(min_pos.map_or(0, |min| min - 1))
}

/// 同じボード列のいちばん上に置くための `position`（最小値 − 1、空なら 0）を返す（SPEC §8.5 #8）。
pub fn next_top_position_for_column(conn: &Connection, column_id: i64) -> CoreResult<i64> {
    let min_pos: Option<i64> = conn.query_row(
        "SELECT MIN(position)
         FROM cards
         WHERE column_id = ?1 AND deleted_at IS NULL AND archived_at IS NULL",
        [column_id],
        |row| row.get(0),
    )?;
    Ok(min_pos.map_or(0, |min| min - 1))
}

/// しまった間やゴミ箱にある間に元の位置が使われた場合だけ、同じ入れ物の先頭へ戻す。
pub(crate) fn position_for_restore(conn: &Connection, card: &Card) -> CoreResult<i64> {
    let occupied: bool = conn.query_row(
        "SELECT EXISTS(
            SELECT 1 FROM cards
            WHERE place = ?1 AND column_id IS ?2 AND position = ?3
              AND deleted_at IS NULL AND archived_at IS NULL
        )",
        params![card.place.as_str(), card.column_id, card.position],
        |row| row.get(0),
    )?;
    if !occupied {
        return Ok(card.position);
    }
    match card.column_id {
        Some(column_id) => next_top_position_for_column(conn, column_id),
        None => next_top_position_for_place(conn, card.place),
    }
}

/// 新しいカードを挿入し、採番された ID を返す。
pub fn insert_card(conn: &Connection, card: &Card) -> CoreResult<i64> {
    conn.execute(
        "INSERT INTO cards (
            place, column_id, position, title, body, date, start_time, end_time,
            location, done_at, color, pinned, search_text,
            created_at, updated_at, archived_at, deleted_at
         ) VALUES (
            ?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8,
            ?9, ?10, ?11, ?12, ?13,
            ?14, ?15, ?16, ?17
         )",
        params![
            card.place.as_str(),
            card.column_id,
            card.position,
            card.title,
            card.body,
            card.date,
            card.start_time,
            card.end_time,
            card.location,
            card.done_at,
            card.color.as_str(),
            i64::from(card.pinned),
            card.search_text,
            card.created_at,
            card.updated_at,
            card.archived_at,
            card.deleted_at,
        ],
    )?;
    Ok(conn.last_insert_rowid())
}

/// 既存の ID を指定してカードを挿入する（Undo / Redo 復元用）。
pub fn insert_card_with_id(conn: &Connection, card: &Card) -> CoreResult<()> {
    conn.execute(
        "INSERT INTO cards (
            id, place, column_id, position, title, body, date, start_time, end_time,
            location, done_at, color, pinned, search_text,
            created_at, updated_at, archived_at, deleted_at
         ) VALUES (
            ?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9,
            ?10, ?11, ?12, ?13, ?14,
            ?15, ?16, ?17, ?18
         )",
        params![
            card.id,
            card.place.as_str(),
            card.column_id,
            card.position,
            card.title,
            card.body,
            card.date,
            card.start_time,
            card.end_time,
            card.location,
            card.done_at,
            card.color.as_str(),
            i64::from(card.pinned),
            card.search_text,
            card.created_at,
            card.updated_at,
            card.archived_at,
            card.deleted_at,
        ],
    )?;
    Ok(())
}

/// 既存カードの全列を更新する。
pub fn update_card(conn: &Connection, card: &Card) -> CoreResult<usize> {
    let affected = conn.execute(
        "UPDATE cards
         SET place = ?1,
             column_id = ?2,
             position = ?3,
             title = ?4,
             body = ?5,
             date = ?6,
             start_time = ?7,
             end_time = ?8,
             location = ?9,
             done_at = ?10,
             color = ?11,
             pinned = ?12,
             search_text = ?13,
             updated_at = ?14,
             archived_at = ?15,
             deleted_at = ?16
         WHERE id = ?17",
        params![
            card.place.as_str(),
            card.column_id,
            card.position,
            card.title,
            card.body,
            card.date,
            card.start_time,
            card.end_time,
            card.location,
            card.done_at,
            card.color.as_str(),
            i64::from(card.pinned),
            card.search_text,
            card.updated_at,
            card.archived_at,
            card.deleted_at,
            card.id,
        ],
    )?;
    Ok(affected)
}

/// カードの `position` と `updated_at` だけを更新する（並べ替え用）。
pub fn update_position(
    conn: &Connection,
    card_id: i64,
    position: i64,
    updated_at: i64,
) -> CoreResult<usize> {
    let affected = conn.execute(
        "UPDATE cards SET position = ?1, updated_at = ?2 WHERE id = ?3",
        params![position, updated_at, card_id],
    )?;
    Ok(affected)
}

/// カードを物理削除する（ゴミ箱を空にする／作成 Undo 用）。
pub fn delete_card_permanently(conn: &Connection, card_id: i64) -> CoreResult<bool> {
    let affected = conn.execute("DELETE FROM cards WHERE id = ?1", [card_id])?;
    Ok(affected > 0)
}
