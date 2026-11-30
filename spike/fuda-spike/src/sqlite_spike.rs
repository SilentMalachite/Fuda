//! Phase 0-12: SQLite 技術確認モジュール。
//!
//! `docs/SPEC.md` §8.2 / §8.3 / §8.10 に従い、以下を実ファイル DB とインメモリ DB の両方で検証する:
//! - 接続ごとの `PRAGMA` 設定（`journal_mode = WAL`, `foreign_keys = ON`, `synchronous = NORMAL`, `busy_timeout = 3000`）
//! - `PRAGMA user_version` による 1 マイグレーション = 1 トランザクション管理（ロールバックと将来版拒否を含む）
//! - SPEC §8.3 `migrations/0001_init.sql`（9 テーブル・8 インデックス・厳格 CHECK 制約・部分ユニーク制約）の適用と検証
//! - 初期ボード「わたしのボード」および 3 列の初期作成
//! - `VACUUM INTO ?1` パラメータバインドによるバックアップ作成、衝突回避、7 世代ローテーション、安全復元手順

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use anyhow::Context;
use rusqlite::{Connection, OpenFlags};

/// SPEC §8.3 の初期マイグレーション SQL（一字一句そのまま埋め込む）
pub const MIGRATION_0001_INIT: &str = include_str!("../migrations/0001_init.sql");

/// 現在のスキーマバージョン（`PRAGMA user_version`）
pub const CURRENT_SCHEMA_VERSION: u32 = 1;

/// 必須テーブル 9 種（SPEC §8.3）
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

/// 必須インデックス 8 種（SPEC §8.3）
pub const REQUIRED_INDEXES: [&str; 8] = [
    "idx_columns_board",
    "idx_cards_place",
    "idx_cards_column",
    "idx_cards_date",
    "idx_steps_card",
    "idx_reminders_card",
    "idx_reminders_unique_before_start",
    "idx_reminders_unique_day_time",
];

/// バックアップの保持世代数（SPEC §8.10）
pub const MAX_BACKUP_GENERATIONS: usize = 7;

/// 接続時に適用した PRAGMA の読み戻し結果
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AppliedPragmas {
    pub journal_mode: String,
    pub foreign_keys: i64,
    pub synchronous: i64,
    pub busy_timeout: i64,
}

/// マイグレーション定義の 1 ステップ
#[derive(Debug, Clone, Copy)]
pub struct MigrationStep {
    pub version: u32,
    pub sql: &'static str,
}

/// 実ファイル DB を開いて SPEC §8.2 の PRAGMA を適用する
pub fn open_file_db(path: &Path) -> anyhow::Result<(Connection, AppliedPragmas)> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)
            .with_context(|| format!("DB 親ディレクトリの作成に失敗: {}", parent.display()))?;
    }
    let conn = Connection::open(path)
        .with_context(|| format!("SQLite ファイルのオープンに失敗: {}", path.display()))?;
    let pragmas = apply_pragmas(&conn)?;
    Ok((conn, pragmas))
}

/// インメモリ DB を開いて SPEC §8.2 の PRAGMA を適用する
pub fn open_in_memory_db() -> anyhow::Result<(Connection, AppliedPragmas)> {
    let conn = Connection::open_in_memory().context("インメモリ SQLite の作成に失敗")?;
    let pragmas = apply_pragmas(&conn)?;
    Ok((conn, pragmas))
}

/// 接続を開くたびに必ず実行する PRAGMA 群を適用し、反映後の値を読み戻す（SPEC §8.2）
pub fn apply_pragmas(conn: &Connection) -> anyhow::Result<AppliedPragmas> {
    let journal_mode: String = conn
        .query_row("PRAGMA journal_mode = WAL;", [], |row| row.get(0))
        .context("PRAGMA journal_mode = WAL の設定に失敗")?;

    conn.execute_batch(
        "PRAGMA foreign_keys = ON;
         PRAGMA synchronous = NORMAL;
         PRAGMA busy_timeout = 3000;",
    )
    .context("PRAGMA foreign_keys / synchronous / busy_timeout の設定に失敗")?;

    let foreign_keys: i64 = conn
        .query_row("PRAGMA foreign_keys;", [], |row| row.get(0))
        .context("PRAGMA foreign_keys の読み戻しに失敗")?;
    let synchronous: i64 = conn
        .query_row("PRAGMA synchronous;", [], |row| row.get(0))
        .context("PRAGMA synchronous の読み戻しに失敗")?;
    let busy_timeout: i64 = conn
        .query_row("PRAGMA busy_timeout;", [], |row| row.get(0))
        .context("PRAGMA busy_timeout の読み戻しに失敗")?;

    anyhow::ensure!(
        foreign_keys == 1,
        "foreign_keys が ON(1) になっていません: {foreign_keys}"
    );
    anyhow::ensure!(
        synchronous == 1,
        "synchronous が NORMAL(1) になっていません: {synchronous}"
    );
    anyhow::ensure!(
        busy_timeout == 3000,
        "busy_timeout が 3000ms になっていません: {busy_timeout}"
    );

    Ok(AppliedPragmas {
        journal_mode: journal_mode.to_ascii_lowercase(),
        foreign_keys,
        synchronous,
        busy_timeout,
    })
}

/// 現在の `PRAGMA user_version` を取得する
pub fn read_user_version(conn: &Connection) -> anyhow::Result<u32> {
    let version: u32 = conn
        .query_row("PRAGMA user_version;", [], |row| row.get(0))
        .context("PRAGMA user_version の取得に失敗")?;
    Ok(version)
}

/// `PRAGMA user_version` を用いて未適用マイグレーションを 1 ステップ = 1 トランザクションで適用する
pub fn run_migrations(conn: &mut Connection, steps: &[MigrationStep]) -> anyhow::Result<u32> {
    let mut current = read_user_version(conn)?;
    let max_version = steps.iter().map(|s| s.version).max().unwrap_or(0);

    if current > max_version {
        anyhow::bail!(
            "このデータベース（スキーマ版 {current}）は現在のアプリが対応している版（{max_version}）より新しいため開けません"
        );
    }

    for step in steps {
        if step.version <= current {
            continue;
        }
        let tx = conn.transaction().with_context(|| {
            format!(
                "マイグレーション v{} のトランザクション開始に失敗",
                step.version
            )
        })?;
        tx.execute_batch(step.sql)
            .with_context(|| format!("マイグレーション v{} の SQL 実行に失敗", step.version))?;
        // PRAGMA user_version は SQLite 仕様上パラメータバインド不可のため u32 整数を明示整形する
        tx.execute_batch(&format!("PRAGMA user_version = {};", step.version))
            .with_context(|| format!("PRAGMA user_version = {} の更新に失敗", step.version))?;
        tx.commit()
            .with_context(|| format!("マイグレーション v{} のコミットに失敗", step.version))?;
        current = step.version;
    }

    Ok(current)
}

/// SPEC §8.3 の初期マイグレーション（`0001_init.sql`）を適用する
pub fn migrate_spec_schema(conn: &mut Connection) -> anyhow::Result<u32> {
    let steps = [MigrationStep {
        version: CURRENT_SCHEMA_VERSION,
        sql: MIGRATION_0001_INIT,
    }];
    run_migrations(conn, &steps)
}

/// 初回起動時に「わたしのボード」と 3 列（まだ／やっている［上限3］／できた［できた列］）を作成する
///
/// すでにボードが 1 つ以上ある場合は何もせず `Ok(false)` を返す（SPEC §8.3）。
pub fn ensure_default_board(conn: &mut Connection, now_ms: i64) -> anyhow::Result<bool> {
    let tx = conn
        .transaction()
        .context("初期ボード作成トランザクションの開始に失敗")?;
    let count: i64 = tx
        .query_row("SELECT COUNT(*) FROM boards", [], |row| row.get(0))
        .context("boards 件数の取得に失敗")?;
    if count > 0 {
        return Ok(false);
    }

    tx.execute(
        "INSERT INTO boards (name, position, created_at, updated_at) VALUES (?1, ?2, ?3, ?4)",
        rusqlite::params!["わたしのボード", 0, now_ms, now_ms],
    )
    .context("初期ボード「わたしのボード」の挿入に失敗")?;
    let board_id = tx.last_insert_rowid();

    let columns: [(&str, i64, Option<i64>, i64); 3] = [
        ("まだ", 0, None, 0),
        ("やっている", 1, Some(3), 0),
        ("できた", 2, None, 1),
    ];
    for (name, position, wip_limit, is_done_column) in columns {
        tx.execute(
            "INSERT INTO columns (board_id, name, position, wip_limit, is_done_column, created_at, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            rusqlite::params![board_id, name, position, wip_limit, is_done_column, now_ms, now_ms],
        )
        .with_context(|| format!("初期列「{name}」の挿入に失敗"))?;
    }

    tx.commit()
        .context("初期ボード作成トランザクションのコミットに失敗")?;
    Ok(true)
}

/// 同秒衝突時に `-1`, `-2` … を末尾に付けて一意なバックアップ保存先パスを決める（SPEC §8.10）
pub fn resolve_backup_path(backups_dir: &Path, stamp: &str) -> PathBuf {
    let first = backups_dir.join(format!("fuda-{stamp}.sqlite3"));
    if !first.exists() {
        return first;
    }
    let mut suffix: usize = 1;
    loop {
        let candidate = backups_dir.join(format!("fuda-{stamp}-{suffix}.sqlite3"));
        if !candidate.exists() {
            return candidate;
        }
        suffix = suffix.saturating_add(1);
    }
}

/// `VACUUM INTO ?1` のパラメータバインドのみでバックアップを作成する（SPEC §8.10）
pub fn backup_with_vacuum_into(conn: &Connection, dest_path: &Path) -> anyhow::Result<()> {
    if let Some(parent) = dest_path.parent() {
        std::fs::create_dir_all(parent).with_context(|| {
            format!(
                "バックアップ先ディレクトリの作成に失敗: {}",
                parent.display()
            )
        })?;
    }
    let dest_str = dest_path.to_str().ok_or_else(|| {
        anyhow::anyhow!(
            "バックアップ先パスを UTF-8 文字列に変換できません: {}",
            dest_path.display()
        )
    })?;
    conn.execute("VACUUM INTO ?1", [dest_str])
        .with_context(|| format!("VACUUM INTO バックアップに失敗: {}", dest_path.display()))?;
    Ok(())
}

/// パス末尾へ非 UTF-8 を損なわずサフィックス（`-wal` / `-shm` / `.restoring` 等）を連結する
fn append_path_suffix(path: &Path, suffix: &str) -> PathBuf {
    let mut os = path.as_os_str().to_os_string();
    os.push(suffix);
    PathBuf::from(os)
}

/// バックアップ名のタイムスタンプ部分が厳密に `YYYY-MM-DD-HHMMSS`（17文字）であるか判定する
fn is_valid_backup_stamp(stamp: &str) -> bool {
    let bytes = stamp.as_bytes();
    if bytes.len() != 17 {
        return false;
    }
    bytes[4] == b'-'
        && bytes[7] == b'-'
        && bytes[10] == b'-'
        && bytes[0..4].iter().all(u8::is_ascii_digit)
        && bytes[5..7].iter().all(u8::is_ascii_digit)
        && bytes[8..10].iter().all(u8::is_ascii_digit)
        && bytes[11..17].iter().all(u8::is_ascii_digit)
}

/// アプリが生成したバックアップ名からのみ `(時刻スタンプ, 同秒連番)` の比較キーを取り出す
///
/// SPEC §8.10 に従い、`fuda-YYYY-MM-DD-HHMMSS.sqlite3` または
/// `fuda-YYYY-MM-DD-HHMMSS-<1以上の連番>.sqlite3` 以外のファイルは `None` を返して保護する。
fn parse_backup_sort_key(name: &str) -> Option<(String, usize)> {
    let stem = name.strip_prefix("fuda-")?.strip_suffix(".sqlite3")?;
    if is_valid_backup_stamp(stem) {
        return Some((stem.to_string(), 0));
    }
    if let Some((stamp, seq_str)) = stem.rsplit_once('-')
        && is_valid_backup_stamp(stamp)
        && !seq_str.is_empty()
        && !seq_str.starts_with('0')
        && seq_str.bytes().all(|b| b.is_ascii_digit())
        && let Ok(seq) = seq_str.parse::<usize>()
    {
        return Some((stamp.to_string(), seq));
    }
    None
}

/// バックアップディレクトリ内の `fuda-*.sqlite3` を新しい順に `keep` 件残して削除する（SPEC §8.10）
pub fn prune_old_backups(backups_dir: &Path, keep: usize) -> anyhow::Result<Vec<PathBuf>> {
    if !backups_dir.exists() {
        return Ok(Vec::new());
    }
    let mut managed: Vec<((String, usize), PathBuf)> = Vec::new();
    for entry in std::fs::read_dir(backups_dir)
        .with_context(|| format!("バックアップ一覧の取得に失敗: {}", backups_dir.display()))?
    {
        let entry = entry?;
        let path = entry.path();
        if !path.is_file() {
            continue;
        }
        let Some(name) = path.file_name().and_then(|s| s.to_str()) else {
            continue;
        };
        if let Some(key) = parse_backup_sort_key(name) {
            managed.push((key, path));
        }
    }

    // 新しいタイムスタンプ・大きい同秒連番が降順先頭に来るように並べる
    managed.sort_by(|a, b| b.0.cmp(&a.0));

    let mut deleted = Vec::new();
    for (_key, path) in managed.into_iter().skip(keep) {
        std::fs::remove_file(&path)
            .with_context(|| format!("古いバックアップの削除に失敗: {}", path.display()))?;
        deleted.push(path);
    }
    Ok(deleted)
}

/// バックアップファイルが壊れておらず、必須テーブルと版数が揃っているか事前検証する（SPEC §8.10）
pub fn inspect_backup_file(backup_path: &Path) -> anyhow::Result<u32> {
    anyhow::ensure!(
        backup_path.is_file(),
        "バックアップファイルが見つかりません: {}",
        backup_path.display()
    );

    let conn = Connection::open_with_flags(
        backup_path,
        OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )
    .with_context(|| {
        format!(
            "バックアップファイルの検査オープンに失敗: {}",
            backup_path.display()
        )
    })?;

    let quick_check: String = conn
        .query_row("PRAGMA quick_check;", [], |row| row.get(0))
        .context("バックアップの PRAGMA quick_check に失敗")?;
    anyhow::ensure!(
        quick_check.eq_ignore_ascii_case("ok"),
        "バックアップの整合性チェックが ok ではありません: {quick_check}"
    );

    let version = read_user_version(&conn)?;
    anyhow::ensure!(
        (1..=CURRENT_SCHEMA_VERSION).contains(&version),
        "バックアップのスキーマ版（{version}）は復元対象外です（対応範囲: 1..={CURRENT_SCHEMA_VERSION}）"
    );

    let mut stmt = conn
        .prepare("SELECT name FROM sqlite_master WHERE type = 'table'")
        .context("バックアップのテーブル一覧取得に失敗")?;
    let found_tables: BTreeSet<String> = stmt
        .query_map([], |row| row.get::<_, String>(0))?
        .collect::<Result<BTreeSet<_>, _>>()?;
    for table in REQUIRED_TABLES {
        anyhow::ensure!(
            found_tables.contains(table),
            "バックアップに必須テーブル「{table}」が存在しません"
        );
    }

    Ok(version)
}

/// SPEC §8.10 の安全な 5 段階復元手順を実行する
///
/// (1) 検査接続で事前確認（失敗時は `current_conn` を閉じず無傷のまま戻す）→
/// (2) 稼働中の `current_conn` で復元前バックアップを保存し接続を完全クローズ →
/// (3) `-wal` / `-shm` を削除 → (4) 一時ファイル経由で置換 →
/// (5) 再接続・整合性確認・マイグレーション適用後に新しい接続を `current_conn` へ戻す。
pub fn restore_from_backup(
    current_conn: &mut Option<Connection>,
    db_path: &Path,
    backup_path: &Path,
    backups_dir: &Path,
    pre_restore_stamp: &str,
) -> anyhow::Result<PathBuf> {
    // (1) 復元対象のバックアップファイルを検査接続で確認
    inspect_backup_file(backup_path)?;

    // (2) いまの DB を復元前バックアップとして保存してから既存接続を完全に閉じる
    let pre_restore_backup = resolve_backup_path(backups_dir, pre_restore_stamp);
    if let Some(conn) = current_conn.as_ref() {
        backup_with_vacuum_into(conn, &pre_restore_backup)?;
        // Windows でのファイルロック競合（ERROR_SHARING_VIOLATION）を防ぐため確実にドロップする
        drop(current_conn.take());
    } else {
        let (temp_conn, _pragmas) = open_file_db(db_path)?;
        backup_with_vacuum_into(&temp_conn, &pre_restore_backup)?;
    }

    // (3) 既存の `-wal` と `-shm` を非 UTF-8 パスも含め確実に削除する
    for suffix in ["-wal", "-shm"] {
        let sidecar = append_path_suffix(db_path, suffix);
        if sidecar.exists() {
            std::fs::remove_file(&sidecar)
                .with_context(|| format!("WAL 関連ファイルの削除に失敗: {}", sidecar.display()))?;
        }
    }

    // (4) 同一ディレクトリ内の一時ファイル経由で本体を置き換える
    let temp_restore_path = append_path_suffix(db_path, ".restoring");
    if let Err(err) = std::fs::copy(backup_path, &temp_restore_path) {
        let _ = std::fs::remove_file(&temp_restore_path);
        return Err(err).with_context(|| {
            format!(
                "バックアップから一時ファイルへのコピーに失敗: {} -> {}",
                backup_path.display(),
                temp_restore_path.display()
            )
        });
    }
    if let Err(err) = std::fs::rename(&temp_restore_path, db_path) {
        let _ = std::fs::remove_file(&temp_restore_path);
        return Err(err).with_context(|| {
            format!(
                "復元ファイルの置き換えに失敗: {} -> {}",
                temp_restore_path.display(),
                db_path.display()
            )
        });
    }

    // (5) 再接続して PRAGMA・quick_check・現行版マイグレーションを検証する
    let (mut reopened, _pragmas) = open_file_db(db_path)?;
    let quick_check: String = reopened
        .query_row("PRAGMA quick_check;", [], |row| row.get(0))
        .context("復元後 DB の PRAGMA quick_check に失敗")?;
    anyhow::ensure!(
        quick_check.eq_ignore_ascii_case("ok"),
        "復元後 DB の整合性チェックが ok ではありません: {quick_check}"
    );
    let version = migrate_spec_schema(&mut reopened)?;
    anyhow::ensure!(
        version == CURRENT_SCHEMA_VERSION,
        "復元後 DB のスキーマ版（{version}）が不正です"
    );
    *current_conn = Some(reopened);

    Ok(pre_restore_backup)
}

/// Phase 0-12 の自己診断 CLI（`--check-sqlite`）を一時ディレクトリで実行してクリーンアップする
pub fn run_cli_verification() -> anyhow::Result<()> {
    struct TempDirGuard(PathBuf);
    impl Drop for TempDirGuard {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    let tmp_root = std::env::temp_dir().join(format!("fuda-sqlite-spike-{}", std::process::id()));
    let _cleanup = TempDirGuard(tmp_root.clone());
    let db_path = tmp_root.join("fuda.sqlite3");
    let backups_dir = tmp_root.join("backups 日本語 'quote' フォルダ");

    println!("=== Phase 0-12 SQLite 実ファイル検証 ===");
    println!("一時検証ディレクトリ: {}", tmp_root.display());

    // 1. 接続と PRAGMA（インメモリ＋実ファイル）
    let (_mem_conn, mem_pragmas) = open_in_memory_db()?;
    anyhow::ensure!(
        mem_pragmas.journal_mode == "memory",
        "インメモリ DB の journal_mode が想定外です: {}",
        mem_pragmas.journal_mode
    );
    let (mut conn, pragmas) = open_file_db(&db_path)?;
    let sqlite_ver: String = conn.query_row("SELECT sqlite_version()", [], |r| r.get(0))?;
    println!(
        "[PASS] SQLite {sqlite_ver}: journal_mode={}, foreign_keys={}, synchronous={}, busy_timeout={}",
        pragmas.journal_mode, pragmas.foreign_keys, pragmas.synchronous, pragmas.busy_timeout
    );
    anyhow::ensure!(
        pragmas.journal_mode == "wal",
        "ファイル DB の journal_mode が wal ではありません: {}",
        pragmas.journal_mode
    );

    // 2. マイグレーション（0 → 1 と冪等性）と全テーブル・全インデックス確認
    let ver1 = migrate_spec_schema(&mut conn)?;
    let ver2 = migrate_spec_schema(&mut conn)?;
    anyhow::ensure!(
        ver1 == 1 && ver2 == 1,
        "user_version が想定外: {ver1} / {ver2}"
    );
    let mut obj_stmt =
        conn.prepare("SELECT type, name FROM sqlite_master WHERE type IN ('table', 'index')")?;
    let objects: BTreeSet<(String, String)> = obj_stmt
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?
        .collect::<Result<_, _>>()?;
    for table in REQUIRED_TABLES {
        anyhow::ensure!(
            objects.contains(&("table".to_string(), table.to_string())),
            "テーブル不足: {table}"
        );
    }
    for index in REQUIRED_INDEXES {
        anyhow::ensure!(
            objects.contains(&("index".to_string(), index.to_string())),
            "インデックス不足: {index}"
        );
    }
    drop(obj_stmt);
    println!(
        "[PASS] PRAGMA user_version マイグレーション: 0 -> {ver1}（再実行 {ver2}、{}テーブル・{}インデックス確認）",
        REQUIRED_TABLES.len(),
        REQUIRED_INDEXES.len()
    );

    // 3. 初期ボード作成＋全 9 テーブルへのサンプル挿入と CHECK 制約拒否
    let created = ensure_default_board(&mut conn, 1_795_000_000_000)?;
    let created_again = ensure_default_board(&mut conn, 1_795_000_000_000)?;
    anyhow::ensure!(created && !created_again, "初期ボード作成の冪等性に失敗");

    conn.execute(
        "INSERT INTO cards (place, position, title, date, start_time, end_time, location, created_at, updated_at)
         VALUES ('events', 0, '歯医者', '2026-11-30', '10:00', '11:00', '○○歯科', 1000, 1000)",
        [],
    )?;
    let card_id = conn.last_insert_rowid();
    conn.execute(
        "INSERT INTO steps (card_id, text, position, created_at, updated_at) VALUES (?1, '保険証', 0, 1000, 1000)",
        [card_id],
    )?;
    conn.execute(
        "INSERT INTO recurrences (card_id, freq, interval, weekdays, until_date) VALUES (?1, 'weekly', 1, '1,3', '2026-12-31')",
        [card_id],
    )?;
    conn.execute(
        "INSERT INTO recurrence_skips (card_id, date) VALUES (?1, '2026-12-02')",
        [card_id],
    )?;
    conn.execute(
        "INSERT INTO reminders (card_id, kind, minutes_before, created_at, updated_at) VALUES (?1, 'before_start', 30, 1000, 1000)",
        [card_id],
    )?;
    let reminder_id = conn.last_insert_rowid();
    conn.execute(
        "INSERT INTO reminder_log (reminder_id, occurrence_date, fire_at, state, updated_at)
         VALUES (?1, '2026-11-30', '2026-11-30 09:30', 'showing', 1000)",
        [reminder_id],
    )?;
    conn.execute(
        "INSERT INTO settings (key, value) VALUES ('ui.theme', 'yasashii')",
        [],
    )?;

    // 不正データの CHECK 拒否確認
    let invalid_date = conn.execute(
        "INSERT INTO cards (place, position, title, date, created_at, updated_at)
         VALUES ('tasks', 0, '不正日付', '2026-02-30', 1000, 1000)",
        [],
    );
    anyhow::ensure!(
        invalid_date.is_err(),
        "不正日付 2026-02-30 が通ってしまいました"
    );
    println!("[PASS] SPEC §8.3 全 9 テーブル挿入＋不正日付 CHECK 拒否を確認");

    // 4. WAL 書き込み直後の VACUUM INTO ?1（特殊文字パス含む）
    let backup1 = resolve_backup_path(&backups_dir, "2026-11-30-221800");
    backup_with_vacuum_into(&conn, &backup1)?;
    anyhow::ensure!(
        !backup1.with_extension("sqlite3-wal").exists()
            && !PathBuf::from(format!("{}-wal", backup1.display())).exists(),
        "VACUUM INTO 先に -wal が生成されています"
    );
    inspect_backup_file(&backup1)?;
    println!(
        "[PASS] VACUUM INTO ?1 バックアップ作成＆検査: {}",
        backup1.display()
    );

    // 5. バックアップ後にデータを変更し、稼働中の接続を渡して安全復元で元に戻す
    conn.execute(
        "UPDATE cards SET title = '復元前の変更タイトル' WHERE id = ?1",
        [card_id],
    )?;

    let mut active_conn = Some(conn);
    let pre_restore = restore_from_backup(
        &mut active_conn,
        &db_path,
        &backup1,
        &backups_dir,
        "2026-11-30-221801",
    )?;
    let reopened = active_conn
        .as_ref()
        .ok_or_else(|| anyhow::anyhow!("復元後の再接続ハンドルが返されませんでした"))?;
    let restored_title: String =
        reopened.query_row("SELECT title FROM cards WHERE id = ?1", [card_id], |row| {
            row.get(0)
        })?;
    anyhow::ensure!(
        restored_title == "歯医者",
        "復元後のタイトルが元に戻っていません: {restored_title}"
    );
    anyhow::ensure!(pre_restore.is_file(), "復元前バックアップが残っていません");
    println!("[PASS] バックアップからの安全復元（復元前バックアップ保持含む）を確認");

    // 6. 7 世代ローテーション確認（合計 9 件を作って古い 2 件を落とす）
    for i in 2..=8 {
        let p = resolve_backup_path(&backups_dir, &format!("2026-11-30-22180{i}"));
        backup_with_vacuum_into(reopened, &p)?;
    }
    let deleted = prune_old_backups(&backups_dir, MAX_BACKUP_GENERATIONS)?;
    anyhow::ensure!(
        deleted.len() == 2,
        "ローテーション削除件数が 2 件ではありません: {}",
        deleted.len()
    );
    println!(
        "[PASS] 7 世代ローテーション確認（削除 {} 件）",
        deleted.len()
    );

    drop(active_conn);
    println!("=== Phase 0-12 SQLite 実ファイル検証完了 ===");
    Ok(())
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use std::sync::atomic::{AtomicUsize, Ordering};

    use super::*;

    static TEST_TEMP_DIR_SEQ: AtomicUsize = AtomicUsize::new(1);

    struct TempDir(PathBuf);
    impl TempDir {
        fn new(name: &str) -> Self {
            let seq = TEST_TEMP_DIR_SEQ.fetch_add(1, Ordering::Relaxed);
            let dir = std::env::temp_dir().join(format!(
                "fuda-sqlite-test-{name}-{}-{seq}",
                std::process::id(),
            ));
            std::fs::create_dir_all(&dir).unwrap();
            Self(dir)
        }
    }
    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn pragma_application_works_for_file_and_memory_dbs() {
        let (_mem_conn, mem_pragmas) = open_in_memory_db().unwrap();
        assert_eq!(mem_pragmas.journal_mode, "memory");
        assert_eq!(mem_pragmas.foreign_keys, 1);
        assert_eq!(mem_pragmas.synchronous, 1);
        assert_eq!(mem_pragmas.busy_timeout, 3000);

        let dir = TempDir::new("pragmas");
        let db_path = dir.0.join("fuda.sqlite3");
        let (_file_conn, file_pragmas) = open_file_db(&db_path).unwrap();
        assert_eq!(file_pragmas.journal_mode, "wal");
        assert_eq!(file_pragmas.foreign_keys, 1);
        assert_eq!(file_pragmas.synchronous, 1);
        assert_eq!(file_pragmas.busy_timeout, 3000);
    }

    #[test]
    fn spec_0001_migration_creates_all_tables_indexes_and_is_idempotent() {
        let (mut conn, _) = open_in_memory_db().unwrap();
        assert_eq!(read_user_version(&conn).unwrap(), 0);

        assert_eq!(migrate_spec_schema(&mut conn).unwrap(), 1);
        assert_eq!(read_user_version(&conn).unwrap(), 1);
        // 2 回目の実行は何も壊さず 1 のまま
        assert_eq!(migrate_spec_schema(&mut conn).unwrap(), 1);

        let mut stmt = conn
            .prepare("SELECT type, name FROM sqlite_master WHERE type IN ('table', 'index')")
            .unwrap();
        let objects: BTreeSet<(String, String)> = stmt
            .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap();

        for table in REQUIRED_TABLES {
            assert!(
                objects.contains(&("table".to_string(), table.to_string())),
                "テーブル不足: {table}"
            );
        }
        for index in REQUIRED_INDEXES {
            assert!(
                objects.contains(&("index".to_string(), index.to_string())),
                "インデックス不足: {index}"
            );
        }
    }

    #[test]
    fn migration_rolls_back_on_error_and_rejects_future_user_version() {
        let (mut conn, _) = open_in_memory_db().unwrap();
        let bad_steps = [
            MigrationStep {
                version: 1,
                sql: "CREATE TABLE sample_ok (id INTEGER PRIMARY KEY);",
            },
            MigrationStep {
                version: 2,
                sql: "CREATE TABLE sample_bad (id INTEGER PRIMARY KEY); INVALID SQL SYNTAX;",
            },
        ];
        let err = run_migrations(&mut conn, &bad_steps);
        assert!(err.is_err());
        // v1 はコミット済み、v2 はロールバックされて user_version = 1 のまま、sample_bad も作られない
        assert_eq!(read_user_version(&conn).unwrap(), 1);
        let bad_exists: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM sqlite_master WHERE type = 'table' AND name = 'sample_bad'",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(bad_exists, 0);

        // 将来の版（99）が入っている DB を古いアプリで開こうとした場合は拒否する
        conn.execute_batch("PRAGMA user_version = 99;").unwrap();
        let future_err = migrate_spec_schema(&mut conn);
        assert!(future_err.is_err());
    }

    #[test]
    fn default_board_initialization_creates_expected_columns_once() {
        let (mut conn, _) = open_in_memory_db().unwrap();
        migrate_spec_schema(&mut conn).unwrap();

        assert!(ensure_default_board(&mut conn, 1000).unwrap());
        assert!(!ensure_default_board(&mut conn, 2000).unwrap());

        let board_name: String = conn
            .query_row("SELECT name FROM boards", [], |row| row.get(0))
            .unwrap();
        assert_eq!(board_name, "わたしのボード");

        let mut stmt = conn
            .prepare("SELECT name, wip_limit, is_done_column FROM columns ORDER BY position ASC")
            .unwrap();
        let cols: Vec<(String, Option<i64>, i64)> = stmt
            .query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap();
        assert_eq!(
            cols,
            vec![
                ("まだ".to_string(), None, 0),
                ("やっている".to_string(), Some(3), 0),
                ("できた".to_string(), None, 1),
            ]
        );
    }

    #[test]
    fn cards_date_time_and_place_check_constraints_match_spec_8_3() {
        let (mut conn, _) = open_in_memory_db().unwrap();
        migrate_spec_schema(&mut conn).unwrap();
        ensure_default_board(&mut conn, 1000).unwrap();
        let col_id: i64 = conn
            .query_row("SELECT id FROM columns WHERE position = 0", [], |r| {
                r.get(0)
            })
            .unwrap();

        // 正常日付（うるう年含む）と正常時刻
        conn.execute(
            "INSERT INTO cards (place, position, title, date, start_time, end_time, location, created_at, updated_at)
             VALUES ('events', 0, 'うるう年予定', '2024-02-29', '00:00', '23:59', '病院', 1, 1)",
            [],
        )
        .unwrap();

        // 不正日付は date(col) IS col と length(date) = 10 で弾かれる
        for bad_date in [
            "2026-02-29",
            "2026-02-30",
            "2026-13-01",
            "2026-1-1",
            "abcd-ef-gh",
        ] {
            let res = conn.execute(
                "INSERT INTO cards (place, position, title, date, created_at, updated_at)
                 VALUES ('tasks', 0, 'x', ?1, 1, 1)",
                [bad_date],
            );
            assert!(res.is_err(), "不正日付が許可されました: {bad_date}");
        }

        // 不正時刻は GLOB と < '24:00' で弾かれる
        for bad_time in ["24:00", "25:00", "9:30", "12:60", "10:5"] {
            let res = conn.execute(
                "INSERT INTO cards (place, position, title, date, start_time, created_at, updated_at)
                 VALUES ('tasks', 0, 'x', '2026-11-19', ?1, 1, 1)",
                [bad_time],
            );
            assert!(res.is_err(), "不正時刻が許可されました: {bad_time}");
        }

        // 場所別チェック
        // 1. inbox に日付・done_at は禁止
        assert!(
            conn.execute(
                "INSERT INTO cards (place, position, title, date, created_at, updated_at) VALUES ('inbox', 0, 'x', '2026-11-19', 1, 1)",
                []
            )
            .is_err()
        );
        assert!(
            conn.execute(
                "INSERT INTO cards (place, position, title, done_at, created_at, updated_at) VALUES ('inbox', 0, 'x', 100, 1, 1)",
                []
            )
            .is_err()
        );
        // 2. board は column_id 必須、非 board は column_id NULL 必須
        assert!(
            conn.execute(
                "INSERT INTO cards (place, position, title, created_at, updated_at) VALUES ('board', 0, 'x', 1, 1)",
                []
            )
            .is_err()
        );
        assert!(
            conn.execute(
                "INSERT INTO cards (place, column_id, position, title, created_at, updated_at) VALUES ('tasks', ?1, 0, 'x', 1, 1)",
                [col_id]
            )
            .is_err()
        );
        // 3. pinned=1 は notes のみ
        assert!(
            conn.execute(
                "INSERT INTO cards (place, position, title, pinned, created_at, updated_at) VALUES ('tasks', 0, 'x', 1, 1, 1)",
                []
            )
            .is_err()
        );
        // 4. end_time は events かつ start_time あり かつ end_time > start_time
        assert!(
            conn.execute(
                "INSERT INTO cards (place, position, title, date, start_time, end_time, created_at, updated_at)
                 VALUES ('events', 0, 'x', '2026-11-19', '10:00', '10:00', 1, 1)",
                []
            )
            .is_err()
        );
        assert!(
            conn.execute(
                "INSERT INTO cards (place, position, title, date, start_time, end_time, created_at, updated_at)
                 VALUES ('tasks', 0, 'x', '2026-11-19', '10:00', '11:00', 1, 1)",
                []
            )
            .is_err()
        );
        // 5. location は events のみ
        assert!(
            conn.execute(
                "INSERT INTO cards (place, position, title, location, created_at, updated_at)
                 VALUES ('notes', 0, 'x', '自宅', 1, 1)",
                []
            )
            .is_err()
        );
        // 6. archived_at と deleted_at は同時設定禁止
        assert!(
            conn.execute(
                "INSERT INTO cards (place, position, title, archived_at, deleted_at, created_at, updated_at)
                 VALUES ('notes', 0, 'x', 10, 20, 1, 1)",
                []
            )
            .is_err()
        );
    }

    #[test]
    fn recurrences_weekdays_and_reminders_partial_unique_and_log_checks() {
        let (mut conn, _) = open_in_memory_db().unwrap();
        migrate_spec_schema(&mut conn).unwrap();
        ensure_default_board(&mut conn, 1000).unwrap();

        let col_id: i64 = conn
            .query_row("SELECT id FROM columns WHERE position = 0", [], |r| {
                r.get(0)
            })
            .unwrap();
        conn.execute(
            "INSERT INTO cards (place, column_id, position, title, created_at, updated_at)
             VALUES ('board', ?1, 0, 'ボードカード', 1, 1)",
            [col_id],
        )
        .unwrap();
        // ON DELETE RESTRICT によりカードが入っていれば列を消せない
        assert!(
            conn.execute("DELETE FROM columns WHERE id = ?1", [col_id])
                .is_err()
        );

        conn.execute(
            "INSERT INTO cards (place, position, title, date, start_time, created_at, updated_at)
             VALUES ('events', 0, '定例', '2026-11-19', '09:00', 1, 1)",
            [],
        )
        .unwrap();
        let event_id = conn.last_insert_rowid();

        // 正常な weekdays は通る
        for good in ["1", "2,4", "1,3,5,7"] {
            conn.execute(
                "INSERT OR REPLACE INTO recurrences (card_id, freq, interval, weekdays) VALUES (?1, 'weekly', 2, ?2)",
                rusqlite::params![event_id, good],
            )
            .unwrap();
        }
        // 不正な weekdays は弾かれる
        for bad in ["", "0", "8", "12", "1,,2", ",1", "1,", "1,a"] {
            let res = conn.execute(
                "INSERT OR REPLACE INTO recurrences (card_id, freq, interval, weekdays) VALUES (?1, 'weekly', 1, ?2)",
                rusqlite::params![event_id, bad],
            );
            assert!(res.is_err(), "不正 weekdays が許可されました: {bad}");
        }
        // weekly 以外は interval=1 かつ weekdays IS NULL
        assert!(
            conn.execute(
                "INSERT OR REPLACE INTO recurrences (card_id, freq, interval, weekdays) VALUES (?1, 'daily', 2, NULL)",
                [event_id]
            )
            .is_err()
        );

        // reminders の部分ユニーク制約
        conn.execute(
            "INSERT INTO reminders (card_id, kind, minutes_before, created_at, updated_at)
             VALUES (?1, 'before_start', 30, 1, 1)",
            [event_id],
        )
        .unwrap();
        let rem_id = conn.last_insert_rowid();
        assert!(
            conn.execute(
                "INSERT INTO reminders (card_id, kind, minutes_before, created_at, updated_at)
                 VALUES (?1, 'before_start', 30, 2, 2)",
                [event_id],
            )
            .is_err()
        );
        conn.execute(
            "INSERT INTO reminders (card_id, kind, day_offset, at_time, created_at, updated_at)
             VALUES (?1, 'day_time', -1, '20:00', 1, 1)",
            [event_id],
        )
        .unwrap();
        assert!(
            conn.execute(
                "INSERT INTO reminders (card_id, kind, day_offset, at_time, created_at, updated_at)
                 VALUES (?1, 'day_time', -1, '20:00', 2, 2)",
                [event_id],
            )
            .is_err()
        );

        // reminder_log の厳格日時書式チェックと state='again' 制約
        for bad_fire_at in ["2026-11-19 24:00", "2026-02-30 09:30", "2026-11-19 9:30"] {
            assert!(
                conn.execute(
                    "INSERT INTO reminder_log (reminder_id, occurrence_date, fire_at, state, updated_at)
                     VALUES (?1, '2026-11-19', ?2, 'showing', 1)",
                    rusqlite::params![rem_id, bad_fire_at],
                )
                .is_err(),
                "不正 fire_at が通りました: {bad_fire_at}"
            );
        }
        assert!(
            conn.execute(
                "INSERT INTO reminder_log (reminder_id, occurrence_date, fire_at, state, show_again_at, updated_at)
                 VALUES (?1, '2026-11-19', '2026-11-19 08:30', 'again', NULL, 1)",
                [rem_id],
            )
            .is_err()
        );
        conn.execute(
            "INSERT INTO reminder_log (reminder_id, occurrence_date, fire_at, state, show_again_at, updated_at)
             VALUES (?1, '2026-11-19', '2026-11-19 08:30', 'again', '2026-11-19 08:40', 1)",
            [rem_id],
        )
        .unwrap();

        // カードを削除すると ON DELETE CASCADE で関連テーブルも掃除される
        conn.execute("DELETE FROM cards WHERE id = ?1", [event_id])
            .unwrap();
        let rem_cnt: i64 = conn
            .query_row("SELECT COUNT(*) FROM reminders", [], |r| r.get(0))
            .unwrap();
        assert_eq!(rem_cnt, 0);
    }

    #[test]
    fn vacuum_into_backup_handles_special_chars_collision_and_rotation() {
        let dir = TempDir::new("backup");
        let db_path = dir.0.join("fuda.sqlite3");
        let backups_dir = dir.0.join("backups 日本語 'quote' space");
        let (mut conn, _) = open_file_db(&db_path).unwrap();
        migrate_spec_schema(&mut conn).unwrap();
        ensure_default_board(&mut conn, 1000).unwrap();

        // WAL へ書き込んだ直後にバックアップを作成しても内容が含まれること
        conn.execute(
            "INSERT INTO cards (place, position, title, created_at, updated_at)
             VALUES ('inbox', 0, 'WAL直後のカード', 1, 1)",
            [],
        )
        .unwrap();

        let p0 = resolve_backup_path(&backups_dir, "2026-11-30-100000");
        backup_with_vacuum_into(&conn, &p0).unwrap();
        assert_eq!(
            p0.file_name().unwrap().to_str().unwrap(),
            "fuda-2026-11-30-100000.sqlite3"
        );

        // 同秒衝突時は -1, -2 が採番されること
        let p1 = resolve_backup_path(&backups_dir, "2026-11-30-100000");
        backup_with_vacuum_into(&conn, &p1).unwrap();
        assert_eq!(
            p1.file_name().unwrap().to_str().unwrap(),
            "fuda-2026-11-30-100000-1.sqlite3"
        );
        let p2 = resolve_backup_path(&backups_dir, "2026-11-30-100000");
        backup_with_vacuum_into(&conn, &p2).unwrap();
        assert_eq!(
            p2.file_name().unwrap().to_str().unwrap(),
            "fuda-2026-11-30-100000-2.sqlite3"
        );

        // 別のタイムスタンプを 6 つ足して計 9 件 + 無関係ファイルを作る
        for sec in 1..=6 {
            let p = resolve_backup_path(&backups_dir, &format!("2026-11-30-10000{sec}"));
            backup_with_vacuum_into(&conn, &p).unwrap();
        }
        let unrelated = backups_dir.join("memo.txt");
        std::fs::write(&unrelated, "keep me").unwrap();
        // ユーザーが手動で置いた fuda-*.sqlite3 や不正連番形式は自動削除対象外とする（SPEC §8.10）
        let manual_backup = backups_dir.join("fuda-manual.sqlite3");
        std::fs::write(&manual_backup, "manual").unwrap();
        let bad_seq_backup = backups_dir.join("fuda-2026-11-30-100000-01.sqlite3");
        std::fs::write(&bad_seq_backup, "bad-seq").unwrap();

        let deleted = prune_old_backups(&backups_dir, MAX_BACKUP_GENERATIONS).unwrap();
        assert_eq!(deleted.len(), 2);
        assert!(
            unrelated.is_file(),
            "無関係なファイルが削除されてはいけません"
        );
        assert!(
            manual_backup.is_file(),
            "手動作成の fuda-manual.sqlite3 が削除されてはいけません"
        );
        assert!(
            bad_seq_backup.is_file(),
            "形式外の fuda-*.sqlite3 が削除されてはいけません"
        );
        assert!(!p0.exists(), "最古のバックアップは削除されるはずです");
        assert!(p2.exists(), "比較的古い衝突連番の扱いが一貫していること");

        // バックアップ先の DB に WAL 直後のカードが存在すること
        let backup_conn = Connection::open(&p2).unwrap();
        let title: String = backup_conn
            .query_row("SELECT title FROM cards", [], |r| r.get(0))
            .unwrap();
        assert_eq!(title, "WAL直後のカード");
    }

    #[test]
    fn restore_from_backup_verifies_and_restores_safely() {
        let dir = TempDir::new("restore");
        let db_path = dir.0.join("fuda.sqlite3");
        let backups_dir = dir.0.join("backups");

        let (mut conn, _) = open_file_db(&db_path).unwrap();
        migrate_spec_schema(&mut conn).unwrap();
        ensure_default_board(&mut conn, 1000).unwrap();
        conn.execute(
            "INSERT INTO cards (place, position, title, created_at, updated_at)
             VALUES ('inbox', 0, '元のデータ', 1, 1)",
            [],
        )
        .unwrap();

        let good_backup = resolve_backup_path(&backups_dir, "2026-11-30-120000");
        backup_with_vacuum_into(&conn, &good_backup).unwrap();

        // 本体を書き換えた稼働中接続を保持したまま復元検証する
        conn.execute("UPDATE cards SET title = '壊す前の変更'", [])
            .unwrap();
        let mut active_conn = Some(conn);

        // 破損ファイル・テーブル不足・未初期化(v0)・将来版(v99) は事前拒否し、既存接続は無傷のまま残る
        let corrupt_file = backups_dir.join("corrupt.sqlite3");
        std::fs::write(&corrupt_file, b"not a sqlite file").unwrap();
        assert!(
            restore_from_backup(
                &mut active_conn,
                &db_path,
                &corrupt_file,
                &backups_dir,
                "2026-11-30-120001"
            )
            .is_err()
        );
        assert!(active_conn.is_some(), "事前拒否時は既存接続を閉じないこと");

        let empty_schema_db = backups_dir.join("empty.sqlite3");
        {
            let empty_conn = Connection::open(&empty_schema_db).unwrap();
            empty_conn
                .execute_batch("PRAGMA user_version = 1;")
                .unwrap();
        }
        assert!(
            restore_from_backup(
                &mut active_conn,
                &db_path,
                &empty_schema_db,
                &backups_dir,
                "2026-11-30-120002"
            )
            .is_err()
        );

        let v0_db = backups_dir.join("v0.sqlite3");
        {
            let (mut c, _) = open_file_db(&v0_db).unwrap();
            migrate_spec_schema(&mut c).unwrap();
            c.execute_batch("PRAGMA user_version = 0;").unwrap();
        }
        assert!(
            restore_from_backup(
                &mut active_conn,
                &db_path,
                &v0_db,
                &backups_dir,
                "2026-11-30-120003"
            )
            .is_err()
        );

        let future_db = backups_dir.join("future.sqlite3");
        {
            let (mut c, _) = open_file_db(&future_db).unwrap();
            migrate_spec_schema(&mut c).unwrap();
            c.execute_batch("PRAGMA user_version = 99;").unwrap();
        }
        assert!(
            restore_from_backup(
                &mut active_conn,
                &db_path,
                &future_db,
                &backups_dir,
                "2026-11-30-120004"
            )
            .is_err()
        );
        assert!(active_conn.is_some());

        // 正常バックアップからの復元が成功し、新しい接続と復元前バックアップが返る
        let pre_restore = restore_from_backup(
            &mut active_conn,
            &db_path,
            &good_backup,
            &backups_dir,
            "2026-11-30-120005",
        )
        .unwrap();
        assert!(pre_restore.is_file());

        let reopened = active_conn.as_ref().unwrap();
        let title: String = reopened
            .query_row("SELECT title FROM cards", [], |r| r.get(0))
            .unwrap();
        assert_eq!(title, "元のデータ");

        let pre_conn = Connection::open(&pre_restore).unwrap();
        let pre_title: String = pre_conn
            .query_row("SELECT title FROM cards", [], |r| r.get(0))
            .unwrap();
        assert_eq!(pre_title, "壊す前の変更");
    }
}
