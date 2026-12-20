//! fuda デスクトップアプリの画面とつなぎ層（SPEC §9.1）。
//!
//! ビジネスルールや不変条件は `fuda-core` に置き、このクレートは
//! Slint UI との橋渡し・外観同期・OS 連携だけを担当する。

#![deny(clippy::unwrap_used, clippy::expect_used)]

pub mod autosave;
pub mod bridge;
pub mod fonts;
pub mod history;
pub mod resume;

// Slint が生成するコード内部では `.unwrap()` 等が使われるため生成領域のみ許可する
#[allow(clippy::unwrap_used, clippy::expect_used)]
pub mod ui {
    slint::include_modules!();
}

#[cfg(test)]
mod ui_tests;
