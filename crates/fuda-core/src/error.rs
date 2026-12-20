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
}

/// `fuda-core` 共通の `Result` エイリアス。
pub type CoreResult<T> = Result<T, CoreError>;
