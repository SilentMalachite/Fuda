//! `settings` テーブルの読み書き（SPEC §5.12, §8.4）。
//!
//! すべての設定キー定数・型安全な列挙型・SPEC §5.12 の既定値をここに集約する。

use std::collections::BTreeMap;
use std::fmt;
use std::str::FromStr;

use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};

use crate::dates::{parse_date_iso, parse_time_hhmm};
use crate::error::{CoreError, CoreResult};

// SPEC §8.4 settings の全 20 キー
pub const KEY_UI_FONT_SIZE: &str = "ui.font_size";
pub const KEY_UI_THEME: &str = "ui.theme";
pub const KEY_UI_REDUCE_MOTION: &str = "ui.reduce_motion";
pub const KEY_UI_WEEK_START: &str = "ui.week_start";
pub const KEY_NOTICE_CORNER: &str = "notice.corner";
pub const KEY_NOTICE_OS_NOTIFICATION: &str = "notice.os_notification";
pub const KEY_NOTICE_MORNING_TIME: &str = "notice.morning_time";
pub const KEY_NOTICE_EVENING_TIME: &str = "notice.evening_time";
pub const KEY_NOTICE_FIRST_HINT_SHOWN: &str = "notice.first_hint_shown";
pub const KEY_APP_CLOSE_BEHAVIOR: &str = "app.close_behavior";
pub const KEY_APP_LAUNCH_AT_LOGIN: &str = "app.launch_at_login";
pub const KEY_RESUME_VIEW: &str = "resume.view";
pub const KEY_RESUME_CARD_ID: &str = "resume.card_id";
pub const KEY_RESUME_BOARD_ID: &str = "resume.board_id";
pub const KEY_RESUME_SCHEDULE_VIEW: &str = "resume.schedule_view";
pub const KEY_RESUME_SCHEDULE_DATE: &str = "resume.schedule_date";
pub const KEY_RESUME_WINDOW: &str = "resume.window";
pub const KEY_RESUME_DETAIL_MORE_OPEN: &str = "resume.detail_more_open";
pub const KEY_FOCUS_CARD_ID: &str = "focus.card_id";
pub const KEY_BACKUP_LAST_DATE: &str = "backup.last_date";

/// 「その日の」知らせの既定時刻（SPEC §5.12, §8.4）。
pub const DEFAULT_MORNING_TIME: &str = "08:00";

/// 「前の日の」知らせの既定時刻（SPEC §5.12, §8.4）。
pub const DEFAULT_EVENING_TIME: &str = "20:00";

/// 文字の大きさ（SPEC §5.12, §7.1, §8.4）。
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FontSize {
    /// 標準（16px）
    #[default]
    Standard,
    /// 大（18px）
    Large,
    /// 特大（22px）
    Xlarge,
    /// 最大（26px）
    Max,
}

impl FontSize {
    pub const ALL: [Self; 4] = [Self::Standard, Self::Large, Self::Xlarge, Self::Max];

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Standard => "standard",
            Self::Large => "large",
            Self::Xlarge => "xlarge",
            Self::Max => "max",
        }
    }

    pub const fn label_ja(self) -> &'static str {
        match self {
            Self::Standard => "標準",
            Self::Large => "大",
            Self::Xlarge => "特大",
            Self::Max => "最大",
        }
    }

    /// `Theme.font-base` に渡す論理ピクセル値（SPEC §7.1）。
    pub const fn px(self) -> u16 {
        match self {
            Self::Standard => 16,
            Self::Large => 18,
            Self::Xlarge => 22,
            Self::Max => 26,
        }
    }
}

impl fmt::Display for FontSize {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for FontSize {
    type Err = CoreError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s {
            "standard" => Ok(Self::Standard),
            "large" => Ok(Self::Large),
            "xlarge" => Ok(Self::Xlarge),
            "max" => Ok(Self::Max),
            _ => Err(CoreError::InvalidEnumValue {
                kind: "ui.font_size",
                value: s.to_owned(),
            }),
        }
    }
}

/// 配色（SPEC §5.12, §7.2, §8.4）。
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ThemeKind {
    /// やさしい（既定）
    #[default]
    Yasashii,
    /// くらい
    Kurai,
    /// はっきり
    Hakkiri,
}

impl ThemeKind {
    pub const ALL: [Self; 3] = [Self::Yasashii, Self::Kurai, Self::Hakkiri];

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Yasashii => "yasashii",
            Self::Kurai => "kurai",
            Self::Hakkiri => "hakkiri",
        }
    }

    pub const fn label_ja(self) -> &'static str {
        match self {
            Self::Yasashii => "やさしい",
            Self::Kurai => "くらい",
            Self::Hakkiri => "はっきり",
        }
    }
}

impl fmt::Display for ThemeKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for ThemeKind {
    type Err = CoreError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s {
            "yasashii" => Ok(Self::Yasashii),
            "kurai" => Ok(Self::Kurai),
            "hakkiri" => Ok(Self::Hakkiri),
            _ => Err(CoreError::InvalidEnumValue {
                kind: "ui.theme",
                value: s.to_owned(),
            }),
        }
    }
}

/// 週の始まり（SPEC §5.12, §8.4）。
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WeekStart {
    /// 月曜（既定）
    #[default]
    Monday,
    /// 日曜
    Sunday,
}

impl WeekStart {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Monday => "monday",
            Self::Sunday => "sunday",
        }
    }

    pub const fn label_ja(self) -> &'static str {
        match self {
            Self::Monday => "月曜",
            Self::Sunday => "日曜",
        }
    }

    pub const fn is_sunday(self) -> bool {
        matches!(self, Self::Sunday)
    }
}

impl fmt::Display for WeekStart {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for WeekStart {
    type Err = CoreError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s {
            "monday" => Ok(Self::Monday),
            "sunday" => Ok(Self::Sunday),
            _ => Err(CoreError::InvalidEnumValue {
                kind: "ui.week_start",
                value: s.to_owned(),
            }),
        }
    }
}

/// 知らせの窓を出す場所（SPEC §5.12, §8.4）。
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NoticeCorner {
    /// 右上（既定）
    #[default]
    TopRight,
    /// 右下
    BottomRight,
    /// 左上
    TopLeft,
    /// 左下
    BottomLeft,
}

impl NoticeCorner {
    pub const ALL: [Self; 4] = [
        Self::TopRight,
        Self::BottomRight,
        Self::TopLeft,
        Self::BottomLeft,
    ];

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::TopRight => "top_right",
            Self::BottomRight => "bottom_right",
            Self::TopLeft => "top_left",
            Self::BottomLeft => "bottom_left",
        }
    }

    pub const fn label_ja(self) -> &'static str {
        match self {
            Self::TopRight => "右上",
            Self::BottomRight => "右下",
            Self::TopLeft => "左上",
            Self::BottomLeft => "左下",
        }
    }
}

impl fmt::Display for NoticeCorner {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for NoticeCorner {
    type Err = CoreError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s {
            "top_right" => Ok(Self::TopRight),
            "bottom_right" => Ok(Self::BottomRight),
            "top_left" => Ok(Self::TopLeft),
            "bottom_left" => Ok(Self::BottomLeft),
            _ => Err(CoreError::InvalidEnumValue {
                kind: "notice.corner",
                value: s.to_owned(),
            }),
        }
    }
}

/// ウィンドウを閉じたときの動き方（SPEC §5.12, §8.4）。
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CloseBehavior {
    /// うしろで動き続ける（既定）
    #[default]
    Background,
    /// fuda を終わる
    Quit,
}

impl CloseBehavior {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Background => "background",
            Self::Quit => "quit",
        }
    }

    pub const fn label_ja(self) -> &'static str {
        match self {
            Self::Background => "うしろで動き続ける",
            Self::Quit => "fuda を終わる",
        }
    }
}

impl fmt::Display for CloseBehavior {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for CloseBehavior {
    type Err = CoreError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s {
            "background" => Ok(Self::Background),
            "quit" => Ok(Self::Quit),
            _ => Err(CoreError::InvalidEnumValue {
                kind: "app.close_behavior",
                value: s.to_owned(),
            }),
        }
    }
}

/// 前回開いていた画面（SPEC §5.1, §8.4 `resume.view`）。
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ResumeView {
    #[default]
    Inbox,
    Tasks,
    Events,
    Notes,
    Board,
    Focus,
    Search,
    Tidy,
    Settings,
}

impl ResumeView {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Inbox => "inbox",
            Self::Tasks => "tasks",
            Self::Events => "events",
            Self::Notes => "notes",
            Self::Board => "board",
            Self::Focus => "focus",
            Self::Search => "search",
            Self::Tidy => "tidy",
            Self::Settings => "settings",
        }
    }
}

impl fmt::Display for ResumeView {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for ResumeView {
    type Err = CoreError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s {
            "inbox" => Ok(Self::Inbox),
            "tasks" => Ok(Self::Tasks),
            "events" => Ok(Self::Events),
            "notes" => Ok(Self::Notes),
            "board" => Ok(Self::Board),
            "focus" => Ok(Self::Focus),
            "search" => Ok(Self::Search),
            "tidy" => Ok(Self::Tidy),
            "settings" => Ok(Self::Settings),
            _ => Err(CoreError::InvalidEnumValue {
                kind: "resume.view",
                value: s.to_owned(),
            }),
        }
    }
}

/// 予定画面の見方（SPEC §5.4, §8.4 `resume.schedule_view`）。
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ScheduleView {
    /// 1週間（既定）
    #[default]
    Week,
    /// 1日
    Day,
    /// 1か月
    Month,
}

impl ScheduleView {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Week => "week",
            Self::Day => "day",
            Self::Month => "month",
        }
    }
}

impl fmt::Display for ScheduleView {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for ScheduleView {
    type Err = CoreError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s {
            "week" => Ok(Self::Week),
            "day" => Ok(Self::Day),
            "month" => Ok(Self::Month),
            _ => Err(CoreError::InvalidEnumValue {
                kind: "resume.schedule_view",
                value: s.to_owned(),
            }),
        }
    }
}

/// ウィンドウの大きさ（SPEC §8.4 `resume.window`: `{"w":1280,"h":800}`）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct WindowBounds {
    pub w: u32,
    pub h: u32,
}

/// SPEC §8.4 の全設定をまとめた構造体。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AppSettings {
    pub font_size: FontSize,
    pub theme: ThemeKind,
    pub reduce_motion: bool,
    pub week_start: WeekStart,
    pub notice_corner: NoticeCorner,
    pub notice_os_notification: bool,
    pub notice_morning_time: String,
    pub notice_evening_time: String,
    pub notice_first_hint_shown: bool,
    pub close_behavior: CloseBehavior,
    pub launch_at_login: bool,
    pub resume_view: ResumeView,
    pub resume_card_id: Option<i64>,
    pub resume_board_id: Option<i64>,
    pub resume_schedule_view: ScheduleView,
    pub resume_schedule_date: Option<String>,
    pub resume_window: Option<WindowBounds>,
    pub resume_detail_more_open: bool,
    pub focus_card_id: Option<i64>,
    pub backup_last_date: Option<String>,
}

impl Default for AppSettings {
    fn default() -> Self {
        Self {
            font_size: FontSize::Standard,
            theme: ThemeKind::Yasashii,
            reduce_motion: true,
            week_start: WeekStart::Monday,
            notice_corner: NoticeCorner::TopRight,
            notice_os_notification: true,
            notice_morning_time: DEFAULT_MORNING_TIME.to_owned(),
            notice_evening_time: DEFAULT_EVENING_TIME.to_owned(),
            notice_first_hint_shown: false,
            close_behavior: CloseBehavior::Background,
            launch_at_login: false,
            resume_view: ResumeView::Inbox,
            resume_card_id: None,
            resume_board_id: None,
            resume_schedule_view: ScheduleView::Week,
            resume_schedule_date: None,
            resume_window: None,
            resume_detail_more_open: false,
            focus_card_id: None,
            backup_last_date: None,
        }
    }
}

/// 指定キーの生文字列を取得する。
pub fn get_raw(conn: &Connection, key: &str) -> CoreResult<Option<String>> {
    let value = conn
        .query_row("SELECT value FROM settings WHERE key = ?1", [key], |row| {
            row.get(0)
        })
        .optional()?;
    Ok(value)
}

/// 指定キーへ生文字列を保存（存在すれば上書き）する。
pub fn set_raw(conn: &Connection, key: &str, value: &str) -> CoreResult<()> {
    conn.execute(
        "INSERT INTO settings (key, value) VALUES (?1, ?2)
         ON CONFLICT(key) DO UPDATE SET value = excluded.value",
        params![key, value],
    )?;
    Ok(())
}

/// 指定キーを削除する。削除された行があれば `true`。
pub fn delete_key(conn: &Connection, key: &str) -> CoreResult<bool> {
    let affected = conn.execute("DELETE FROM settings WHERE key = ?1", [key])?;
    Ok(affected > 0)
}

/// すべての設定キー・値を昇順マップで取得する。
pub fn list_all_raw(conn: &Connection) -> CoreResult<BTreeMap<String, String>> {
    let mut stmt = conn.prepare("SELECT key, value FROM settings ORDER BY key ASC")?;
    let rows = stmt.query_map([], |row| {
        Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
    })?;
    let mut map = BTreeMap::new();
    for item in rows {
        let (k, v) = item?;
        map.insert(k, v);
    }
    Ok(map)
}

fn parse_bool(key: &'static str, raw: &str) -> CoreResult<bool> {
    match raw {
        "true" => Ok(true),
        "false" => Ok(false),
        _ => Err(CoreError::InvalidValue {
            field: key,
            reason: format!("真偽値は true または false である必要があります: {raw}"),
        }),
    }
}

fn parse_i64(key: &'static str, raw: &str) -> CoreResult<i64> {
    raw.parse::<i64>().map_err(|_| CoreError::InvalidValue {
        field: key,
        reason: format!("整数である必要があります: {raw}"),
    })
}

fn get_enum_or_default<T: FromStr<Err = CoreError> + Default>(
    conn: &Connection,
    key: &str,
) -> CoreResult<T> {
    match get_raw(conn, key)? {
        Some(raw) => T::from_str(&raw),
        None => Ok(T::default()),
    }
}

fn get_bool_or(conn: &Connection, key: &'static str, default: bool) -> CoreResult<bool> {
    match get_raw(conn, key)? {
        Some(raw) => parse_bool(key, &raw),
        None => Ok(default),
    }
}

fn set_bool(conn: &Connection, key: &str, value: bool) -> CoreResult<()> {
    set_raw(conn, key, if value { "true" } else { "false" })
}

fn get_optional_i64(conn: &Connection, key: &'static str) -> CoreResult<Option<i64>> {
    match get_raw(conn, key)? {
        Some(raw) => Ok(Some(parse_i64(key, &raw)?)),
        None => Ok(None),
    }
}

fn set_optional_i64(conn: &Connection, key: &str, value: Option<i64>) -> CoreResult<()> {
    match value {
        Some(v) => set_raw(conn, key, &v.to_string()),
        None => {
            delete_key(conn, key)?;
            Ok(())
        }
    }
}

fn get_optional_date(conn: &Connection, key: &str) -> CoreResult<Option<String>> {
    match get_raw(conn, key)? {
        Some(raw) => {
            parse_date_iso(&raw)?;
            Ok(Some(raw))
        }
        None => Ok(None),
    }
}

fn set_optional_date(conn: &Connection, key: &str, value: Option<&str>) -> CoreResult<()> {
    match value {
        Some(date_str) => {
            parse_date_iso(date_str)?;
            set_raw(conn, key, date_str)
        }
        None => {
            delete_key(conn, key)?;
            Ok(())
        }
    }
}

// --- 個別 getter / setter ---

pub fn get_font_size(conn: &Connection) -> CoreResult<FontSize> {
    get_enum_or_default(conn, KEY_UI_FONT_SIZE)
}

pub fn set_font_size(conn: &Connection, value: FontSize) -> CoreResult<()> {
    set_raw(conn, KEY_UI_FONT_SIZE, value.as_str())
}

pub fn get_theme(conn: &Connection) -> CoreResult<ThemeKind> {
    get_enum_or_default(conn, KEY_UI_THEME)
}

pub fn set_theme(conn: &Connection, value: ThemeKind) -> CoreResult<()> {
    set_raw(conn, KEY_UI_THEME, value.as_str())
}

pub fn get_reduce_motion(conn: &Connection) -> CoreResult<bool> {
    get_bool_or(conn, KEY_UI_REDUCE_MOTION, true)
}

pub fn set_reduce_motion(conn: &Connection, value: bool) -> CoreResult<()> {
    set_bool(conn, KEY_UI_REDUCE_MOTION, value)
}

pub fn get_week_start(conn: &Connection) -> CoreResult<WeekStart> {
    get_enum_or_default(conn, KEY_UI_WEEK_START)
}

pub fn set_week_start(conn: &Connection, value: WeekStart) -> CoreResult<()> {
    set_raw(conn, KEY_UI_WEEK_START, value.as_str())
}

pub fn get_notice_corner(conn: &Connection) -> CoreResult<NoticeCorner> {
    get_enum_or_default(conn, KEY_NOTICE_CORNER)
}

pub fn set_notice_corner(conn: &Connection, value: NoticeCorner) -> CoreResult<()> {
    set_raw(conn, KEY_NOTICE_CORNER, value.as_str())
}

pub fn get_notice_os_notification(conn: &Connection) -> CoreResult<bool> {
    get_bool_or(conn, KEY_NOTICE_OS_NOTIFICATION, true)
}

pub fn set_notice_os_notification(conn: &Connection, value: bool) -> CoreResult<()> {
    set_bool(conn, KEY_NOTICE_OS_NOTIFICATION, value)
}

pub fn get_notice_morning_time(conn: &Connection) -> CoreResult<String> {
    match get_raw(conn, KEY_NOTICE_MORNING_TIME)? {
        Some(raw) => {
            parse_time_hhmm(&raw)?;
            Ok(raw)
        }
        None => Ok(DEFAULT_MORNING_TIME.to_owned()),
    }
}

pub fn set_notice_morning_time(conn: &Connection, hhmm: &str) -> CoreResult<()> {
    parse_time_hhmm(hhmm)?;
    set_raw(conn, KEY_NOTICE_MORNING_TIME, hhmm)
}

pub fn get_notice_evening_time(conn: &Connection) -> CoreResult<String> {
    match get_raw(conn, KEY_NOTICE_EVENING_TIME)? {
        Some(raw) => {
            parse_time_hhmm(&raw)?;
            Ok(raw)
        }
        None => Ok(DEFAULT_EVENING_TIME.to_owned()),
    }
}

pub fn set_notice_evening_time(conn: &Connection, hhmm: &str) -> CoreResult<()> {
    parse_time_hhmm(hhmm)?;
    set_raw(conn, KEY_NOTICE_EVENING_TIME, hhmm)
}

pub fn get_notice_first_hint_shown(conn: &Connection) -> CoreResult<bool> {
    get_bool_or(conn, KEY_NOTICE_FIRST_HINT_SHOWN, false)
}

pub fn set_notice_first_hint_shown(conn: &Connection, value: bool) -> CoreResult<()> {
    set_bool(conn, KEY_NOTICE_FIRST_HINT_SHOWN, value)
}

pub fn get_close_behavior(conn: &Connection) -> CoreResult<CloseBehavior> {
    get_enum_or_default(conn, KEY_APP_CLOSE_BEHAVIOR)
}

pub fn set_close_behavior(conn: &Connection, value: CloseBehavior) -> CoreResult<()> {
    set_raw(conn, KEY_APP_CLOSE_BEHAVIOR, value.as_str())
}

pub fn get_launch_at_login(conn: &Connection) -> CoreResult<bool> {
    get_bool_or(conn, KEY_APP_LAUNCH_AT_LOGIN, false)
}

pub fn set_launch_at_login(conn: &Connection, value: bool) -> CoreResult<()> {
    set_bool(conn, KEY_APP_LAUNCH_AT_LOGIN, value)
}

pub fn get_resume_view(conn: &Connection) -> CoreResult<ResumeView> {
    get_enum_or_default(conn, KEY_RESUME_VIEW)
}

pub fn set_resume_view(conn: &Connection, value: ResumeView) -> CoreResult<()> {
    set_raw(conn, KEY_RESUME_VIEW, value.as_str())
}

pub fn get_resume_card_id(conn: &Connection) -> CoreResult<Option<i64>> {
    get_optional_i64(conn, KEY_RESUME_CARD_ID)
}

pub fn set_resume_card_id(conn: &Connection, value: Option<i64>) -> CoreResult<()> {
    set_optional_i64(conn, KEY_RESUME_CARD_ID, value)
}

pub fn get_resume_board_id(conn: &Connection) -> CoreResult<Option<i64>> {
    get_optional_i64(conn, KEY_RESUME_BOARD_ID)
}

pub fn set_resume_board_id(conn: &Connection, value: Option<i64>) -> CoreResult<()> {
    set_optional_i64(conn, KEY_RESUME_BOARD_ID, value)
}

pub fn get_resume_schedule_view(conn: &Connection) -> CoreResult<ScheduleView> {
    get_enum_or_default(conn, KEY_RESUME_SCHEDULE_VIEW)
}

pub fn set_resume_schedule_view(conn: &Connection, value: ScheduleView) -> CoreResult<()> {
    set_raw(conn, KEY_RESUME_SCHEDULE_VIEW, value.as_str())
}

pub fn get_resume_schedule_date(conn: &Connection) -> CoreResult<Option<String>> {
    get_optional_date(conn, KEY_RESUME_SCHEDULE_DATE)
}

pub fn set_resume_schedule_date(conn: &Connection, date: Option<&str>) -> CoreResult<()> {
    set_optional_date(conn, KEY_RESUME_SCHEDULE_DATE, date)
}

pub fn get_resume_window(conn: &Connection) -> CoreResult<Option<WindowBounds>> {
    match get_raw(conn, KEY_RESUME_WINDOW)? {
        Some(raw) => {
            let bounds: WindowBounds =
                serde_json::from_str(&raw).map_err(|_| CoreError::InvalidValue {
                    field: KEY_RESUME_WINDOW,
                    reason: format!("ウィンドウ寸法の JSON が不正です: {raw}"),
                })?;
            if bounds.w == 0 || bounds.h == 0 {
                return Err(CoreError::InvalidValue {
                    field: KEY_RESUME_WINDOW,
                    reason: format!("ウィンドウ幅・高さは 1 以上である必要があります: {raw}"),
                });
            }
            Ok(Some(bounds))
        }
        None => Ok(None),
    }
}

pub fn set_resume_window(conn: &Connection, bounds: Option<WindowBounds>) -> CoreResult<()> {
    match bounds {
        Some(b) => {
            if b.w == 0 || b.h == 0 {
                return Err(CoreError::InvalidValue {
                    field: KEY_RESUME_WINDOW,
                    reason: "ウィンドウ幅・高さは 1 以上である必要があります".to_owned(),
                });
            }
            let json = serde_json::to_string(&b).map_err(|err| CoreError::InvalidValue {
                field: KEY_RESUME_WINDOW,
                reason: format!("ウィンドウ寸法の直列化に失敗しました: {err}"),
            })?;
            set_raw(conn, KEY_RESUME_WINDOW, &json)
        }
        None => {
            delete_key(conn, KEY_RESUME_WINDOW)?;
            Ok(())
        }
    }
}

pub fn get_resume_detail_more_open(conn: &Connection) -> CoreResult<bool> {
    get_bool_or(conn, KEY_RESUME_DETAIL_MORE_OPEN, false)
}

pub fn set_resume_detail_more_open(conn: &Connection, value: bool) -> CoreResult<()> {
    set_bool(conn, KEY_RESUME_DETAIL_MORE_OPEN, value)
}

pub fn get_focus_card_id(conn: &Connection) -> CoreResult<Option<i64>> {
    get_optional_i64(conn, KEY_FOCUS_CARD_ID)
}

pub fn set_focus_card_id(conn: &Connection, value: Option<i64>) -> CoreResult<()> {
    set_optional_i64(conn, KEY_FOCUS_CARD_ID, value)
}

pub fn get_backup_last_date(conn: &Connection) -> CoreResult<Option<String>> {
    get_optional_date(conn, KEY_BACKUP_LAST_DATE)
}

pub fn set_backup_last_date(conn: &Connection, date: Option<&str>) -> CoreResult<()> {
    set_optional_date(conn, KEY_BACKUP_LAST_DATE, date)
}

/// SPEC §8.4 の全設定を一括で読み込む（未設定キーは SPEC §5.12 の既定値を補う）。
pub fn load_all(conn: &Connection) -> CoreResult<AppSettings> {
    let (loaded, errors) = load_for_startup(conn);
    match errors.into_iter().next() {
        Some(err) => Err(err),
        None => Ok(loaded),
    }
}

/// 起動時は読み込めなかったキーだけ既定値のまま残す。DB の値は書き換えない。
pub fn load_for_startup(conn: &Connection) -> (AppSettings, Vec<CoreError>) {
    let mut loaded = AppSettings::default();
    let mut errors = Vec::new();
    macro_rules! load {
        ($field:ident, $getter:ident) => {
            match $getter(conn) {
                Ok(value) => loaded.$field = value,
                Err(err) => errors.push(err),
            }
        };
    }
    load!(font_size, get_font_size);
    load!(theme, get_theme);
    load!(reduce_motion, get_reduce_motion);
    load!(week_start, get_week_start);
    load!(notice_corner, get_notice_corner);
    load!(notice_os_notification, get_notice_os_notification);
    load!(notice_morning_time, get_notice_morning_time);
    load!(notice_evening_time, get_notice_evening_time);
    load!(notice_first_hint_shown, get_notice_first_hint_shown);
    load!(close_behavior, get_close_behavior);
    load!(launch_at_login, get_launch_at_login);
    load!(resume_view, get_resume_view);
    load!(resume_card_id, get_resume_card_id);
    load!(resume_board_id, get_resume_board_id);
    load!(resume_schedule_view, get_resume_schedule_view);
    load!(resume_schedule_date, get_resume_schedule_date);
    load!(resume_window, get_resume_window);
    load!(resume_detail_more_open, get_resume_detail_more_open);
    load!(focus_card_id, get_focus_card_id);
    load!(backup_last_date, get_backup_last_date);
    (loaded, errors)
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;
    use crate::db;

    const TEST_NOW_MS: i64 = 1_763_542_800_000;

    #[test]
    fn defaults_match_spec_5_12() {
        let conn = db::open_in_memory(TEST_NOW_MS).unwrap();
        let settings = load_all(&conn).unwrap();

        assert_eq!(settings, AppSettings::default());
        assert_eq!(settings.font_size, FontSize::Standard);
        assert_eq!(settings.font_size.px(), 16);
        assert_eq!(settings.theme, ThemeKind::Yasashii);
        assert!(settings.reduce_motion);
        assert_eq!(settings.week_start, WeekStart::Monday);
        assert_eq!(settings.notice_corner, NoticeCorner::TopRight);
        assert!(settings.notice_os_notification);
        assert_eq!(settings.notice_morning_time, "08:00");
        assert_eq!(settings.notice_evening_time, "20:00");
        assert!(!settings.notice_first_hint_shown);
        assert_eq!(settings.close_behavior, CloseBehavior::Background);
        assert!(!settings.launch_at_login);
        assert_eq!(settings.resume_view, ResumeView::Inbox);
        assert_eq!(settings.resume_card_id, None);
        assert_eq!(settings.resume_board_id, None);
        assert_eq!(settings.resume_schedule_view, ScheduleView::Week);
        assert_eq!(settings.resume_schedule_date, None);
        assert_eq!(settings.resume_window, None);
        assert!(!settings.resume_detail_more_open);
        assert_eq!(settings.focus_card_id, None);
        assert_eq!(settings.backup_last_date, None);
    }

    #[test]
    fn all_20_keys_round_trip_and_clear() {
        let conn = db::open_in_memory(TEST_NOW_MS).unwrap();

        set_font_size(&conn, FontSize::Max).unwrap();
        set_theme(&conn, ThemeKind::Hakkiri).unwrap();
        set_reduce_motion(&conn, false).unwrap();
        set_week_start(&conn, WeekStart::Sunday).unwrap();
        set_notice_corner(&conn, NoticeCorner::BottomLeft).unwrap();
        set_notice_os_notification(&conn, false).unwrap();
        set_notice_morning_time(&conn, "07:30").unwrap();
        set_notice_evening_time(&conn, "21:15").unwrap();
        set_notice_first_hint_shown(&conn, true).unwrap();
        set_close_behavior(&conn, CloseBehavior::Quit).unwrap();
        set_launch_at_login(&conn, true).unwrap();
        set_resume_view(&conn, ResumeView::Events).unwrap();
        set_resume_card_id(&conn, Some(42)).unwrap();
        set_resume_board_id(&conn, Some(1)).unwrap();
        set_resume_schedule_view(&conn, ScheduleView::Month).unwrap();
        set_resume_schedule_date(&conn, Some("2026-11-19")).unwrap();
        set_resume_window(&conn, Some(WindowBounds { w: 1280, h: 800 })).unwrap();
        set_resume_detail_more_open(&conn, true).unwrap();
        set_focus_card_id(&conn, Some(42)).unwrap();
        set_backup_last_date(&conn, Some("2026-11-19")).unwrap();

        assert_eq!(list_all_raw(&conn).unwrap().len(), 20);
        assert_eq!(
            get_raw(&conn, KEY_RESUME_WINDOW).unwrap().as_deref(),
            Some(r#"{"w":1280,"h":800}"#)
        );

        let loaded = load_all(&conn).unwrap();
        assert_eq!(loaded.font_size, FontSize::Max);
        assert_eq!(loaded.font_size.px(), 26);
        assert_eq!(loaded.theme, ThemeKind::Hakkiri);
        assert!(!loaded.reduce_motion);
        assert_eq!(loaded.week_start, WeekStart::Sunday);
        assert!(loaded.week_start.is_sunday());
        assert_eq!(loaded.notice_corner, NoticeCorner::BottomLeft);
        assert!(!loaded.notice_os_notification);
        assert_eq!(loaded.notice_morning_time, "07:30");
        assert_eq!(loaded.notice_evening_time, "21:15");
        assert!(loaded.notice_first_hint_shown);
        assert_eq!(loaded.close_behavior, CloseBehavior::Quit);
        assert!(loaded.launch_at_login);
        assert_eq!(loaded.resume_view, ResumeView::Events);
        assert_eq!(loaded.resume_card_id, Some(42));
        assert_eq!(loaded.resume_board_id, Some(1));
        assert_eq!(loaded.resume_schedule_view, ScheduleView::Month);
        assert_eq!(loaded.resume_schedule_date.as_deref(), Some("2026-11-19"));
        assert_eq!(loaded.resume_window, Some(WindowBounds { w: 1280, h: 800 }));
        assert!(loaded.resume_detail_more_open);
        assert_eq!(loaded.focus_card_id, Some(42));
        assert_eq!(loaded.backup_last_date.as_deref(), Some("2026-11-19"));

        // Optional キーを None でクリアすると DB 行が消える
        set_resume_card_id(&conn, None).unwrap();
        set_resume_board_id(&conn, None).unwrap();
        set_resume_schedule_date(&conn, None).unwrap();
        set_resume_window(&conn, None).unwrap();
        set_focus_card_id(&conn, None).unwrap();
        set_backup_last_date(&conn, None).unwrap();

        assert_eq!(get_resume_card_id(&conn).unwrap(), None);
        assert_eq!(get_resume_board_id(&conn).unwrap(), None);
        assert_eq!(get_resume_schedule_date(&conn).unwrap(), None);
        assert_eq!(get_resume_window(&conn).unwrap(), None);
        assert_eq!(get_focus_card_id(&conn).unwrap(), None);
        assert_eq!(get_backup_last_date(&conn).unwrap(), None);
        assert_eq!(list_all_raw(&conn).unwrap().len(), 14);
    }

    #[test]
    fn invalid_values_and_corrupted_db_entries_return_error() {
        let conn = db::open_in_memory(TEST_NOW_MS).unwrap();

        // 書き込み時バリデーション
        assert!(set_notice_morning_time(&conn, "24:00").is_err());
        assert!(set_notice_evening_time(&conn, "8:00").is_err());
        assert!(set_resume_schedule_date(&conn, Some("2026-02-30")).is_err());
        assert!(set_backup_last_date(&conn, Some("2026/11/19")).is_err());
        assert!(set_resume_window(&conn, Some(WindowBounds { w: 0, h: 800 })).is_err());

        // DB に直接不正文字列が入った場合も panic せずエラーを返す
        set_raw(&conn, KEY_UI_THEME, "unknown").unwrap();
        assert!(get_theme(&conn).is_err());

        set_raw(&conn, KEY_UI_REDUCE_MOTION, "yes").unwrap();
        assert!(get_reduce_motion(&conn).is_err());

        set_raw(&conn, KEY_FOCUS_CARD_ID, "not-a-number").unwrap();
        assert!(get_focus_card_id(&conn).is_err());

        set_raw(&conn, KEY_RESUME_WINDOW, "not-json").unwrap();
        assert!(get_resume_window(&conn).is_err());

        // 上書きと削除
        set_raw(&conn, KEY_UI_THEME, "kurai").unwrap();
        assert_eq!(get_theme(&conn).unwrap(), ThemeKind::Kurai);
        assert!(delete_key(&conn, KEY_UI_THEME).unwrap());
        assert!(!delete_key(&conn, KEY_UI_THEME).unwrap());
        assert_eq!(get_theme(&conn).unwrap(), ThemeKind::Yasashii);
    }
}
