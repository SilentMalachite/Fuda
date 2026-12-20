//! `steps` テーブルの読み書き。

use rusqlite::{Connection, params};

use crate::error::CoreResult;
use crate::model::Step;

/// 指定カードのステップ一覧を `position ASC, id ASC` 順で取得する。
pub fn list_by_card(conn: &Connection, card_id: i64) -> CoreResult<Vec<Step>> {
    let mut stmt = conn.prepare(
        "SELECT id, card_id, text, done_at, position, created_at, updated_at
         FROM steps
         WHERE card_id = ?1
         ORDER BY position ASC, id ASC",
    )?;
    let rows = stmt.query_map([card_id], |row| {
        Ok(Step {
            id: row.get(0)?,
            card_id: row.get(1)?,
            text: row.get(2)?,
            done_at: row.get(3)?,
            position: row.get(4)?,
            created_at: row.get(5)?,
            updated_at: row.get(6)?,
        })
    })?;
    let mut steps = Vec::new();
    for step in rows {
        steps.push(step?);
    }
    Ok(steps)
}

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

/// 指定カードのステップ群をスナップショットどおりに置き換える（Undo / Redo 復元用）。
pub fn replace_all_for_card(conn: &Connection, card_id: i64, steps: &[Step]) -> CoreResult<()> {
    let current = list_by_card(conn, card_id)?;
    if current == steps {
        return Ok(());
    }
    conn.execute("DELETE FROM steps WHERE card_id = ?1", [card_id])?;
    for step in steps {
        conn.execute(
            "INSERT INTO steps (id, card_id, text, done_at, position, created_at, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            params![
                step.id,
                step.card_id,
                step.text,
                step.done_at,
                step.position,
                step.created_at,
                step.updated_at,
            ],
        )?;
    }
    Ok(())
}
