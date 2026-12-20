//! SQLite 接続・PRAGMA 設定・マイグレーション・初回起動初期化（SPEC §8.2, §8.3）。

use std::path::Path;

use rusqlite::{Connection, params};

use crate::error::{CoreError, CoreResult};

/// 現在のスキーマ版数（`PRAGMA user_version`）。
pub const CURRENT_SCHEMA_VERSION: u32 = 1;

/// 初期スキーマのマイグレーション SQL（SPEC §8.3）。
/// 過去のマイグレーションファイルは書き換えず、追加のみで進める。
const MIGRATION_0001_INIT: &str = include_str!("migrations/0001_init.sql");

/// 適用する全マイグレーション一覧（版数昇順）。
const MIGRATIONS: &[MigrationStep] = &[MigrationStep {
    version: 1,
    sql: MIGRATION_0001_INIT,
}];

/// 必須テーブル 9 種（SPEC §8.3）。
pub const REQUIRED_TABLES: [&str; 9] = [
    "boards",
    "columns",
    "cards",
    "steps",
    "recurrences",
    "recurrence_skips",
    "reminders",
    "reminder_log",
    "settings",
];

/// 必須インデックス 9 種（SPEC §8.3 + ボードあたりできた列最大 1 列の部分ユニーク制約）。
pub const REQUIRED_INDEXES: [&str; 9] = [
    "idx_columns_board",
    "idx_columns_one_done_per_board",
    "idx_cards_place",
    "idx_cards_column",
    "idx_cards_date",
    "idx_steps_card",
    "idx_reminders_card",
    "idx_reminders_unique_before_start",
    "idx_reminders_unique_day_time",
];

/// 初回起動時に作成する既定ボード名（SPEC §5.6, §8.3）。
pub const DEFAULT_BOARD_NAME: &str = "わたしのボード";

/// マイグレーション 1 ステップの定義。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MigrationStep {
    pub version: u32,
    pub sql: &'static str,
}

/// 接続時に適用・検証された PRAGMA 値。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AppliedPragmas {
    pub journal_mode: String,
    pub foreign_keys: bool,
    pub synchronous: i64,
    pub busy_timeout_ms: i64,
}

/// ファイル DB を開き、PRAGMA 設定・マイグレーション・初期ボード作成までを一括実行する。
///
/// `now_ms` は UTC の Unix ミリ秒（`Clock` から取得して渡す）。
pub fn open_file(path: &Path, now_ms: i64) -> CoreResult<Connection> {
    let (mut conn, _pragmas) = open_raw_file(path)?;
    migrate(&mut conn)?;
    ensure_default_board(&mut conn, now_ms)?;
    Ok(conn)
}

/// インメモリ DB を開き、PRAGMA 設定・マイグレーション・初期ボード作成までを一括実行する。
///
/// 主にテスト用途（`Connection::open_in_memory()`）。
pub fn open_in_memory(now_ms: i64) -> CoreResult<Connection> {
    let (mut conn, _pragmas) = open_raw_in_memory()?;
    migrate(&mut conn)?;
    ensure_default_board(&mut conn, now_ms)?;
    Ok(conn)
}

/// ファイル DB を開いて SPEC §8.2 の PRAGMA のみ適用する（WAL モード反映も検証）。
pub fn open_raw_file(path: &Path) -> CoreResult<(Connection, AppliedPragmas)> {
    if let Some(parent) = path.parent()
        && !parent.as_os_str().is_empty()
    {
        std::fs::create_dir_all(parent)?;
    }
    let conn = Connection::open(path)?;
    let pragmas = apply_pragmas(&conn)?;
    if pragmas.journal_mode != "wal" {
        return Err(CoreError::PragmaMismatch {
            pragma: "journal_mode",
            expected: "wal".to_owned(),
            actual: pragmas.journal_mode,
        });
    }
    Ok((conn, pragmas))
}

/// インメモリ DB を開いて SPEC §8.2 の PRAGMA のみ適用する。
pub fn open_raw_in_memory() -> CoreResult<(Connection, AppliedPragmas)> {
    let conn = Connection::open_in_memory()?;
    let pragmas = apply_pragmas(&conn)?;
    Ok((conn, pragmas))
}

/// 接続を開くたびに必ず実行する PRAGMA 群を適用し、反映後の値を検証する（SPEC §8.2）。
pub fn apply_pragmas(conn: &Connection) -> CoreResult<AppliedPragmas> {
    let journal_mode: String =
        conn.query_row("PRAGMA journal_mode = WAL;", [], |row| row.get(0))?;

    conn.execute_batch(
        "PRAGMA foreign_keys = ON;
         PRAGMA synchronous = NORMAL;
         PRAGMA busy_timeout = 3000;",
    )?;

    let foreign_keys: i64 = conn.query_row("PRAGMA foreign_keys;", [], |row| row.get(0))?;
    let synchronous: i64 = conn.query_row("PRAGMA synchronous;", [], |row| row.get(0))?;
    let busy_timeout_ms: i64 = conn.query_row("PRAGMA busy_timeout;", [], |row| row.get(0))?;

    if foreign_keys != 1 {
        return Err(CoreError::PragmaMismatch {
            pragma: "foreign_keys",
            expected: "1".to_owned(),
            actual: foreign_keys.to_string(),
        });
    }
    if synchronous != 1 {
        return Err(CoreError::PragmaMismatch {
            pragma: "synchronous",
            expected: "1".to_owned(),
            actual: synchronous.to_string(),
        });
    }
    if busy_timeout_ms != 3000 {
        return Err(CoreError::PragmaMismatch {
            pragma: "busy_timeout",
            expected: "3000".to_owned(),
            actual: busy_timeout_ms.to_string(),
        });
    }

    Ok(AppliedPragmas {
        journal_mode: journal_mode.to_ascii_lowercase(),
        foreign_keys: true,
        synchronous,
        busy_timeout_ms,
    })
}

/// 現在の `PRAGMA user_version` を取得する。
pub fn read_user_version(conn: &Connection) -> CoreResult<u32> {
    let version: u32 = conn.query_row("PRAGMA user_version;", [], |row| row.get(0))?;
    Ok(version)
}

/// 組み込みの全マイグレーションを適用し、最終版数を返す。
pub fn migrate(conn: &mut Connection) -> CoreResult<u32> {
    run_migrations(conn, MIGRATIONS)
}

/// `PRAGMA user_version` に基づいて未適用マイグレーションを 1 ステップ = 1 トランザクションで適用する。
pub fn run_migrations(conn: &mut Connection, steps: &[MigrationStep]) -> CoreResult<u32> {
    let mut current = read_user_version(conn)?;
    let max_version = steps.iter().map(|s| s.version).max().unwrap_or(0);

    if current > max_version {
        return Err(CoreError::UnsupportedSchemaVersion {
            found: current,
            supported: max_version,
        });
    }

    for step in steps {
        if step.version <= current {
            continue;
        }
        let tx = conn.transaction()?;
        tx.execute_batch(step.sql)?;
        // PRAGMA user_version は SQLite 仕様上パラメータバインド不可のため u32 を明示整形する
        tx.execute_batch(&format!("PRAGMA user_version = {};", step.version))?;
        tx.commit()?;
        current = step.version;
    }

    Ok(current)
}

/// 初回起動時に既定のボードと 3 列を作成する（SPEC §5.6, §8.3）。
///
/// - ボード: 「わたしのボード」
/// - 列: 「まだ」「やっている（上限 3）」「できた（できた列）」
///
/// すでにボードが 1 つ以上存在する場合は何もせず `Ok(false)` を返す。
pub fn ensure_default_board(conn: &mut Connection, now_ms: i64) -> CoreResult<bool> {
    let tx = conn.transaction()?;
    let board_count: i64 = tx.query_row("SELECT COUNT(*) FROM boards", [], |row| row.get(0))?;
    if board_count > 0 {
        return Ok(false);
    }

    tx.execute(
        "INSERT INTO boards (name, position, created_at, updated_at) VALUES (?1, ?2, ?3, ?4)",
        params![DEFAULT_BOARD_NAME, 0_i64, now_ms, now_ms],
    )?;
    let board_id = tx.last_insert_rowid();

    let default_columns: [(&str, i64, Option<i64>, i64); 3] = [
        ("まだ", 0, None, 0),
        ("やっている", 1, Some(3), 0),
        ("できた", 2, None, 1),
    ];

    for (name, position, wip_limit, is_done_column) in default_columns {
        tx.execute(
            "INSERT INTO columns (board_id, name, position, wip_limit, is_done_column, created_at, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            params![
                board_id,
                name,
                position,
                wip_limit,
                is_done_column,
                now_ms,
                now_ms
            ],
        )?;
    }

    tx.commit()?;
    Ok(true)
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use std::collections::BTreeSet;
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicU64, Ordering};

    use super::*;

    const TEST_NOW_MS: i64 = 1_763_542_800_000;

    fn unique_temp_dir(label: &str) -> PathBuf {
        static COUNTER: AtomicU64 = AtomicU64::new(0);
        let seq = COUNTER.fetch_add(1, Ordering::Relaxed);
        std::env::temp_dir().join(format!(
            "fuda-core-db-test-{}-{}-{}",
            std::process::id(),
            label,
            seq
        ))
    }

    struct TempDirGuard(PathBuf);
    impl Drop for TempDirGuard {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn in_memory_open_applies_pragmas_migrates_and_creates_default_board() {
        let conn = open_in_memory(TEST_NOW_MS).unwrap();

        assert_eq!(read_user_version(&conn).unwrap(), CURRENT_SCHEMA_VERSION);

        let foreign_keys: i64 = conn
            .query_row("PRAGMA foreign_keys;", [], |row| row.get(0))
            .unwrap();
        assert_eq!(foreign_keys, 1);

        // 必須テーブル 9 種
        let mut stmt = conn
            .prepare("SELECT name FROM sqlite_master WHERE type = 'table'")
            .unwrap();
        let tables: BTreeSet<String> = stmt
            .query_map([], |row| row.get::<_, String>(0))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap();
        for expected in REQUIRED_TABLES {
            assert!(
                tables.contains(expected),
                "必須テーブルがありません: {expected}"
            );
        }

        // 必須インデックス 9 種
        let mut idx_stmt = conn
            .prepare("SELECT name FROM sqlite_master WHERE type = 'index'")
            .unwrap();
        let indexes: BTreeSet<String> = idx_stmt
            .query_map([], |row| row.get::<_, String>(0))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap();
        for expected in REQUIRED_INDEXES {
            assert!(
                indexes.contains(expected),
                "必須インデックスがありません: {expected}"
            );
        }

        // 初期ボードと 3 列
        let (board_id, board_name, board_pos): (i64, String, i64) = conn
            .query_row(
                "SELECT id, name, position FROM boards ORDER BY position ASC",
                [],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
            )
            .unwrap();
        assert_eq!(board_name, DEFAULT_BOARD_NAME);
        assert_eq!(board_pos, 0);

        let mut col_stmt = conn
            .prepare(
                "SELECT name, position, wip_limit, is_done_column
                 FROM columns WHERE board_id = ?1 ORDER BY position ASC",
            )
            .unwrap();
        let cols: Vec<(String, i64, Option<i64>, i64)> = col_stmt
            .query_map([board_id], |row| {
                Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?))
            })
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap();

        assert_eq!(
            cols,
            vec![
                ("まだ".to_owned(), 0, None, 0),
                ("やっている".to_owned(), 1, Some(3), 0),
                ("できた".to_owned(), 2, None, 1),
            ]
        );
    }

    #[test]
    fn file_open_sets_wal_mode_and_is_idempotent_on_reopen() {
        let dir = unique_temp_dir("wal");
        let _guard = TempDirGuard(dir.clone());
        let db_path = dir.join("nested").join("fuda.sqlite3");

        {
            let conn = open_file(&db_path, TEST_NOW_MS).unwrap();
            let journal_mode: String = conn
                .query_row("PRAGMA journal_mode;", [], |row| row.get(0))
                .unwrap();
            assert_eq!(journal_mode.to_ascii_lowercase(), "wal");
            let busy_timeout: i64 = conn
                .query_row("PRAGMA busy_timeout;", [], |row| row.get(0))
                .unwrap();
            assert_eq!(busy_timeout, 3000);
        }

        // 再オープンしてもマイグレーション・初期ボード作成は冪等
        {
            let mut conn = open_file(&db_path, TEST_NOW_MS + 10_000).unwrap();
            assert!(!ensure_default_board(&mut conn, TEST_NOW_MS + 20_000).unwrap());
            let board_count: i64 = conn
                .query_row("SELECT COUNT(*) FROM boards", [], |row| row.get(0))
                .unwrap();
            let column_count: i64 = conn
                .query_row("SELECT COUNT(*) FROM columns", [], |row| row.get(0))
                .unwrap();
            assert_eq!(board_count, 1);
            assert_eq!(column_count, 3);
        }
    }

    #[test]
    fn migration_rolls_back_on_error_and_rejects_future_version() {
        let (mut conn, _) = open_raw_in_memory().unwrap();
        assert_eq!(migrate(&mut conn).unwrap(), CURRENT_SCHEMA_VERSION);
        // 2 回目は no-op
        assert_eq!(migrate(&mut conn).unwrap(), CURRENT_SCHEMA_VERSION);

        // 途中で失敗する v2 マイグレーションはロールバックされる
        let failing_steps = [
            MigrationStep {
                version: 1,
                sql: MIGRATION_0001_INIT,
            },
            MigrationStep {
                version: 2,
                sql: "CREATE TABLE tmp_should_rollback (id INTEGER PRIMARY KEY);
                      INSERT INTO non_existent_table VALUES (1);",
            },
        ];
        assert!(run_migrations(&mut conn, &failing_steps).is_err());
        assert_eq!(read_user_version(&conn).unwrap(), 1);
        let exists: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM sqlite_master WHERE type = 'table' AND name = 'tmp_should_rollback'",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(exists, 0);

        // 将来版の DB は UnsupportedSchemaVersion で拒否する
        conn.execute_batch("PRAGMA user_version = 99;").unwrap();
        let err = migrate(&mut conn).unwrap_err();
        assert!(matches!(
            err,
            CoreError::UnsupportedSchemaVersion {
                found: 99,
                supported: 1
            }
        ));
    }

    #[test]
    fn schema_enforces_done_column_uniqueness_and_restrict_constraints() {
        let conn = open_in_memory(TEST_NOW_MS).unwrap();
        let board_id: i64 = conn
            .query_row("SELECT id FROM boards LIMIT 1", [], |row| row.get(0))
            .unwrap();
        let first_col_id: i64 = conn
            .query_row(
                "SELECT id FROM columns WHERE board_id = ?1 ORDER BY position ASC LIMIT 1",
                [board_id],
                |row| row.get(0),
            )
            .unwrap();

        // 同じボードに 2 つ目の「できた列」は作れない（C-4 部分ユニーク制約）
        let dup_done = conn.execute(
            "INSERT INTO columns (board_id, name, position, wip_limit, is_done_column, created_at, updated_at)
             VALUES (?1, 'もう1つのできた', 3, NULL, 1, ?2, ?2)",
            params![board_id, TEST_NOW_MS],
        );
        assert!(dup_done.is_err());

        // 別ボードなら「できた列」を作れる
        conn.execute(
            "INSERT INTO boards (name, position, created_at, updated_at) VALUES ('別ボード', 1, ?1, ?1)",
            params![TEST_NOW_MS],
        )
        .unwrap();
        let second_board_id = conn.last_insert_rowid();
        conn.execute(
            "INSERT INTO columns (board_id, name, position, wip_limit, is_done_column, created_at, updated_at)
             VALUES (?1, 'できた', 0, NULL, 1, ?2, ?2)",
            params![second_board_id, TEST_NOW_MS],
        )
        .unwrap();

        // wip_limit <= 0 は拒否
        assert!(
            conn.execute(
                "INSERT INTO columns (board_id, name, position, wip_limit, is_done_column, created_at, updated_at)
                 VALUES (?1, '上限0', 1, 0, 0, ?2, ?2)",
                params![second_board_id, TEST_NOW_MS],
            )
            .is_err()
        );

        // カードが残っている列は ON DELETE RESTRICT で削除できない
        conn.execute(
            "INSERT INTO cards (place, column_id, position, title, created_at, updated_at)
             VALUES ('board', ?1, 0, 'ボードのカード', ?2, ?2)",
            params![first_col_id, TEST_NOW_MS],
        )
        .unwrap();
        assert!(
            conn.execute("DELETE FROM columns WHERE id = ?1", [first_col_id])
                .is_err()
        );
    }

    #[test]
    fn schema_enforces_card_recurrence_and_reminder_checks() {
        let conn = open_in_memory(TEST_NOW_MS).unwrap();

        // 不正な日付（存在しない 2/30）は拒否
        assert!(
            conn.execute(
                "INSERT INTO cards (place, position, title, date, created_at, updated_at)
                 VALUES ('events', 0, '不正日付', '2026-02-30', ?1, ?1)",
                params![TEST_NOW_MS],
            )
            .is_err()
        );

        // 24:00 時刻や end_time <= start_time は拒否
        assert!(
            conn.execute(
                "INSERT INTO cards (place, position, title, date, start_time, created_at, updated_at)
                 VALUES ('events', 0, '24時', '2026-11-19', '24:00', ?1, ?1)",
                params![TEST_NOW_MS],
            )
            .is_err()
        );
        assert!(
            conn.execute(
                "INSERT INTO cards (place, position, title, date, start_time, end_time, created_at, updated_at)
                 VALUES ('events', 0, '逆転', '2026-11-19', '14:00', '13:00', ?1, ?1)",
                params![TEST_NOW_MS],
            )
            .is_err()
        );

        // メモ以外で pinned = 1 は拒否
        assert!(
            conn.execute(
                "INSERT INTO cards (place, position, title, pinned, created_at, updated_at)
                 VALUES ('inbox', 0, '固定不可', 1, ?1, ?1)",
                params![TEST_NOW_MS],
            )
            .is_err()
        );

        // archived_at と deleted_at の同時設定は拒否
        assert!(
            conn.execute(
                "INSERT INTO cards (place, position, title, archived_at, deleted_at, created_at, updated_at)
                 VALUES ('notes', 0, '同時不可', ?1, ?1, ?1, ?1)",
                params![TEST_NOW_MS],
            )
            .is_err()
        );

        // 正常な予定カード + 繰り返し + 知らせ + reminder_log の CHECK 確認
        conn.execute(
            "INSERT INTO cards (place, position, title, date, start_time, end_time, location, created_at, updated_at)
             VALUES ('events', 0, '歯医者', '2026-11-19', '10:00', '11:00', '○○歯科', ?1, ?1)",
            params![TEST_NOW_MS],
        )
        .unwrap();
        let event_id = conn.last_insert_rowid();

        conn.execute(
            "INSERT INTO recurrences (card_id, freq, interval, weekdays) VALUES (?1, 'weekly', 2, '2,4')",
            params![event_id],
        )
        .unwrap();

        conn.execute(
            "INSERT INTO reminders (card_id, kind, minutes_before, created_at, updated_at)
             VALUES (?1, 'before_start', 30, ?2, ?2)",
            params![event_id, TEST_NOW_MS],
        )
        .unwrap();
        let reminder_id = conn.last_insert_rowid();

        // 同じ条件の知らせは部分ユニーク制約で拒否
        assert!(
            conn.execute(
                "INSERT INTO reminders (card_id, kind, minutes_before, created_at, updated_at)
                 VALUES (?1, 'before_start', 30, ?2, ?2)",
                params![event_id, TEST_NOW_MS],
            )
            .is_err()
        );

        // reminder_log で state = 'again' なのに show_again_at が NULL は拒否
        assert!(
            conn.execute(
                "INSERT INTO reminder_log (reminder_id, occurrence_date, fire_at, state, show_again_at, updated_at)
                 VALUES (?1, '2026-11-19', '2026-11-19 09:30', 'again', NULL, ?2)",
                params![reminder_id, TEST_NOW_MS],
            )
            .is_err()
        );
    }
}
