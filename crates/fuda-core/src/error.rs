//! `fuda-core` 共通のエラー型定義（SPEC §9.6）。

use thiserror::Error;

/// `fuda-core` が返すエラー。
#[derive(Debug, Error)]
pub enum CoreError {
    /// 列挙型の文字列表現として不正な値が渡された。
    #[error("不正な{kind}です: {value}")]
    InvalidEnumValue {
        /// 対象の種別名（例: `"place"`, `"color"`）。
        kind: &'static str,
        /// 渡された不正な値。
        value: String,
    },

    /// フィールドの形式や値域が仕様を満たさない。
    #[error("不正な値です（{field}）: {reason}")]
    InvalidValue {
        /// 対象のフィールド名。
        field: &'static str,
        /// 不正である理由。
        reason: String,
    },

    /// 指定されたエンティティが見つからない。
    #[error("{entity}が見つかりません（id={id}）")]
    NotFound { entity: &'static str, id: i64 },

    /// SPEC §8.5 などの不変条件・操作ルールに違反する操作。
    #[error("{0}")]
    InvariantViolation(String),

    /// SQLite の操作に失敗した。
    #[error("データベースの操作に失敗しました: {0}")]
    Db(#[from] rusqlite::Error),

    /// ファイルシステム操作に失敗した。
    #[error("ファイルの操作に失敗しました: {0}")]
    Io(#[from] std::io::Error),

    /// アプリが対応している版より新しいスキーマの DB を開こうとした。
    #[error(
        "このデータベース（版 {found}）は現在の fuda（対応版 {supported}）より新しいため開けません"
    )]
    UnsupportedSchemaVersion { found: u32, supported: u32 },

    /// DB 接続時の PRAGMA 設定が期待どおりに反映されなかった。
    #[error(
        "データベース設定（PRAGMA {pragma}）が反映されませんでした: 期待={expected}, 実際={actual}"
    )]
    PragmaMismatch {
        pragma: &'static str,
        expected: String,
        actual: String,
    },
}

/// `fuda-core` 共通の `Result` エイリアス。
pub type CoreResult<T> = Result<T, CoreError>;
