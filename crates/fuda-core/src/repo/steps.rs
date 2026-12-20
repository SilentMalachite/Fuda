//! `steps` テーブルの読み書き。

use rusqlite::Connection;

use crate::error::CoreResult;

/// 指定カードのステップ本文を `position ASC, id ASC` 順で取得する（`search_text` 再構築用）。
pub fn list_step_texts(conn: &Connection, card_id: i64) -> CoreResult<Vec<String>> {
    let mut stmt =
        conn.prepare("SELECT text FROM steps WHERE card_id = ?1 ORDER BY position ASC, id ASC")?;
    let rows = stmt.query_map([card_id], |row| row.get::<_, String>(0))?;
    let mut texts = Vec::new();
    for text in rows {
        texts.push(text?);
    }
    Ok(texts)
}
