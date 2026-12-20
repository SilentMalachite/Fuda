//! `boards` および `columns` テーブルの読み書き。

use rusqlite::{Connection, OptionalExtension, Row};

use crate::error::{CoreError, CoreResult};
use crate::model::{Board, Column};

fn map_board(row: &Row<'_>) -> rusqlite::Result<Board> {
    Ok(Board {
        id: row.get(0)?,
        name: row.get(1)?,
        position: row.get(2)?,
        created_at: row.get(3)?,
        updated_at: row.get(4)?,
    })
}

fn map_column(row: &Row<'_>) -> CoreResult<Column> {
    let wip_limit_raw: Option<i64> = row.get(4)?;
    let wip_limit = match wip_limit_raw {
        Some(v) => {
            let parsed = u32::try_from(v).map_err(|_| CoreError::InvalidValue {
                field: "wip_limit",
                reason: format!("列の上限枚数が範囲外です: {v}"),
            })?;
            if parsed == 0 {
                return Err(CoreError::InvalidValue {
                    field: "wip_limit",
                    reason: "列の上限枚数は 1 以上である必要があります".to_owned(),
                });
            }
            Some(parsed)
        }
        None => None,
    };

    let is_done_raw: i64 = row.get(5)?;
    let is_done_column = match is_done_raw {
        0 => false,
        1 => true,
        _ => {
            return Err(CoreError::InvalidValue {
                field: "is_done_column",
                reason: format!("is_done_column は 0 または 1 である必要があります: {is_done_raw}"),
            });
        }
    };

    Ok(Column {
        id: row.get(0)?,
        board_id: row.get(1)?,
        name: row.get(2)?,
        position: row.get(3)?,
        wip_limit,
        is_done_column,
        created_at: row.get(6)?,
        updated_at: row.get(7)?,
    })
}

/// すべてのボードを `position ASC, id ASC` 順で返す。
pub fn list_boards(conn: &Connection) -> CoreResult<Vec<Board>> {
    let mut stmt = conn.prepare(
        "SELECT id, name, position, created_at, updated_at
         FROM boards
         ORDER BY position ASC, id ASC",
    )?;
    let rows = stmt.query_map([], map_board)?;
    let mut boards = Vec::new();
    for board in rows {
        boards.push(board?);
    }
    Ok(boards)
}

/// 指定 ID のボードを取得する。
pub fn get_board(conn: &Connection, board_id: i64) -> CoreResult<Option<Board>> {
    let board = conn
        .query_row(
            "SELECT id, name, position, created_at, updated_at
             FROM boards WHERE id = ?1",
            [board_id],
            map_board,
        )
        .optional()?;
    Ok(board)
}

/// 先頭の既定ボード ID を取得する。
pub fn find_default_board_id(conn: &Connection) -> CoreResult<Option<i64>> {
    let id = conn
        .query_row(
            "SELECT id FROM boards ORDER BY position ASC, id ASC LIMIT 1",
            [],
            |row| row.get(0),
        )
        .optional()?;
    Ok(id)
}

/// 指定ボードの全列を `position ASC, id ASC` 順で返す。
pub fn list_columns_by_board(conn: &Connection, board_id: i64) -> CoreResult<Vec<Column>> {
    let mut stmt = conn.prepare(
        "SELECT id, board_id, name, position, wip_limit, is_done_column, created_at, updated_at
         FROM columns
         WHERE board_id = ?1
         ORDER BY position ASC, id ASC",
    )?;
    let mut rows = stmt.query([board_id])?;
    let mut columns = Vec::new();
    while let Some(row) = rows.next()? {
        columns.push(map_column(row)?);
    }
    Ok(columns)
}

/// 指定 ID の列を取得する。
pub fn get_column(conn: &Connection, column_id: i64) -> CoreResult<Option<Column>> {
    let mut stmt = conn.prepare(
        "SELECT id, board_id, name, position, wip_limit, is_done_column, created_at, updated_at
         FROM columns
         WHERE id = ?1",
    )?;
    let mut rows = stmt.query([column_id])?;
    match rows.next()? {
        Some(row) => Ok(Some(map_column(row)?)),
        None => Ok(None),
    }
}

/// 指定ボードのいちばん左の列を取得する。
pub fn find_leftmost_column(conn: &Connection, board_id: i64) -> CoreResult<Option<Column>> {
    let mut stmt = conn.prepare(
        "SELECT id, board_id, name, position, wip_limit, is_done_column, created_at, updated_at
         FROM columns
         WHERE board_id = ?1
         ORDER BY position ASC, id ASC
         LIMIT 1",
    )?;
    let mut rows = stmt.query([board_id])?;
    match rows.next()? {
        Some(row) => Ok(Some(map_column(row)?)),
        None => Ok(None),
    }
}

/// 指定ボードの「できた列でない」最左列を取得する。
pub fn find_leftmost_non_done_column(
    conn: &Connection,
    board_id: i64,
) -> CoreResult<Option<Column>> {
    let mut stmt = conn.prepare(
        "SELECT id, board_id, name, position, wip_limit, is_done_column, created_at, updated_at
         FROM columns
         WHERE board_id = ?1 AND is_done_column = 0
         ORDER BY position ASC, id ASC
         LIMIT 1",
    )?;
    let mut rows = stmt.query([board_id])?;
    match rows.next()? {
        Some(row) => Ok(Some(map_column(row)?)),
        None => Ok(None),
    }
}

/// 指定ボードの「できた列」を取得する（0 個または 1 個）。
pub fn find_done_column(conn: &Connection, board_id: i64) -> CoreResult<Option<Column>> {
    let mut stmt = conn.prepare(
        "SELECT id, board_id, name, position, wip_limit, is_done_column, created_at, updated_at
         FROM columns
         WHERE board_id = ?1 AND is_done_column = 1
         LIMIT 1",
    )?;
    let mut rows = stmt.query([board_id])?;
    match rows.next()? {
        Some(row) => Ok(Some(map_column(row)?)),
        None => Ok(None),
    }
}
