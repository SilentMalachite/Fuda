//! fuda のドメインモデル・業務ルール・永続化を担うコアライブラリ。
//!
//! Slint などの UI ライブラリには依存せず、単体でテスト可能に保つ（SPEC §9.1）。

#![deny(clippy::unwrap_used, clippy::expect_used)]

pub mod command;
pub mod dates;
pub mod db;
pub mod error;
pub mod model;
pub mod repo;
pub mod service;

pub use command::{ActionResult, Command};
pub use dates::{Clock, FixedClock, OffsetClock, SystemClock};
pub use rusqlite::Connection;

pub use error::{CoreError, CoreResult};
pub use model::{
    Board, Card, CardColor, Column, Place, Recurrence, RecurrenceFreq, RecurrenceSkip, Reminder,
    ReminderKind, ReminderLog, ReminderState, Step, Weekday,
};
pub use repo::settings::{
    AppSettings, CloseBehavior, FontSize, NoticeCorner, ResumeView, ScheduleView, ThemeKind,
    WeekStart, WindowBounds,
};
