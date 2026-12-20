//! fuda のドメインモデル定義（SPEC §3, §7.3, §8.3, §8.5, §8.7, §8.8）。
//!
//! 記録用の日時（`created_at`, `updated_at`, `done_at`, `archived_at`, `deleted_at`）は
//! UTC の Unix ミリ秒（`i64`）で表す。
//! カードの日付・時刻・知らせの時刻は、利用者の地域の時計どおりの文字列
//! （`'YYYY-MM-DD'`, `'HH:MM'`, `'YYYY-MM-DD HH:MM'`）で表す。

use std::fmt;
use std::str::FromStr;

use serde::{Deserialize, Serialize};

use crate::error::{CoreError, CoreResult};

/// 1 枚のカードに付けられる知らせの最大件数（SPEC §8.5 #5）。
pub const MAX_REMINDERS_PER_CARD: usize = 3;

/// `before_start` 知らせで許可する最大分数（SPEC §8.3: `0..=1440`）。
pub const MAX_MINUTES_BEFORE: u16 = 1440;

/// `day_time` 知らせで許可する最小日オフセット（SPEC §8.3: `-2`＝2日前）。
pub const MIN_DAY_OFFSET: i8 = -2;

/// `day_time` 知らせで許可する最大日オフセット（SPEC §8.3: `0`＝その日）。
pub const MAX_DAY_OFFSET: i8 = 0;

/// カードが置かれる 5 つの場所（SPEC §3, §8.3）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Place {
    /// とりあえず
    Inbox,
    /// やること
    Tasks,
    /// 予定
    Events,
    /// メモ
    Notes,
    /// ボード
    Board,
}

impl Place {
    /// すべての場所（定義順）。
    pub const ALL: [Self; 5] = [
        Self::Inbox,
        Self::Tasks,
        Self::Events,
        Self::Notes,
        Self::Board,
    ];

    /// DB および JSON で使う識別文字列を返す。
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Inbox => "inbox",
            Self::Tasks => "tasks",
            Self::Events => "events",
            Self::Notes => "notes",
            Self::Board => "board",
        }
    }

    /// 画面に出す日本語の言葉（SPEC §3 用語集）を返す。
    pub const fn label_ja(self) -> &'static str {
        match self {
            Self::Inbox => "とりあえず",
            Self::Tasks => "やること",
            Self::Events => "予定",
            Self::Notes => "メモ",
            Self::Board => "ボード",
        }
    }

    /// 「できた」（`done_at`）を持てる場所かどうか（SPEC §8.5 #2）。
    pub const fn supports_done(self) -> bool {
        matches!(self, Self::Tasks | Self::Board)
    }

    /// 日付・はじめの時刻・知らせを持てる場所かどうか（SPEC §8.5 #4）。
    pub const fn supports_date_and_time(self) -> bool {
        matches!(self, Self::Tasks | Self::Events | Self::Board)
    }

    /// 知らせを持てる場所かどうか（SPEC §8.5 #4）。
    pub const fn supports_reminder(self) -> bool {
        self.supports_date_and_time()
    }

    /// おわりの時刻・どこで・繰り返しを持てる場所かどうか（SPEC §8.5 #4）。
    pub const fn supports_event_fields(self) -> bool {
        matches!(self, Self::Events)
    }

    /// 固定（`pinned`）を持てる場所かどうか（SPEC §8.5 #11）。
    pub const fn supports_pinned(self) -> bool {
        matches!(self, Self::Notes)
    }
}

impl fmt::Display for Place {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for Place {
    type Err = CoreError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s {
            "inbox" => Ok(Self::Inbox),
            "tasks" => Ok(Self::Tasks),
            "events" => Ok(Self::Events),
            "notes" => Ok(Self::Notes),
            "board" => Ok(Self::Board),
            _ => Err(CoreError::InvalidEnumValue {
                kind: "place",
                value: s.to_owned(),
            }),
        }
    }
}

/// カードの目印の色（SPEC §3, §7.3, §8.3）。
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CardColor {
    /// なし（既定）
    #[default]
    None,
    /// そら
    Sora,
    /// みどり
    Midori,
    /// すな
    Suna,
    /// さくら
    Sakura,
    /// ふじ
    Fuji,
    /// いし
    Ishi,
}

impl CardColor {
    /// すべての色（SPEC §7.3 の並び順）。
    pub const ALL: [Self; 7] = [
        Self::None,
        Self::Sora,
        Self::Midori,
        Self::Suna,
        Self::Sakura,
        Self::Fuji,
        Self::Ishi,
    ];

    /// DB および JSON で使うコード文字列を返す。
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::None => "none",
            Self::Sora => "sora",
            Self::Midori => "midori",
            Self::Suna => "suna",
            Self::Sakura => "sakura",
            Self::Fuji => "fuji",
            Self::Ishi => "ishi",
        }
    }

    /// 画面や読み上げに使う日本語の色名（SPEC §7.3）を返す。
    pub const fn label_ja(self) -> &'static str {
        match self {
            Self::None => "なし",
            Self::Sora => "そら",
            Self::Midori => "みどり",
            Self::Suna => "すな",
            Self::Sakura => "さくら",
            Self::Fuji => "ふじ",
            Self::Ishi => "いし",
        }
    }
}

impl fmt::Display for CardColor {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for CardColor {
    type Err = CoreError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s {
            "none" => Ok(Self::None),
            "sora" => Ok(Self::Sora),
            "midori" => Ok(Self::Midori),
            "suna" => Ok(Self::Suna),
            "sakura" => Ok(Self::Sakura),
            "fuji" => Ok(Self::Fuji),
            "ishi" => Ok(Self::Ishi),
            _ => Err(CoreError::InvalidEnumValue {
                kind: "color",
                value: s.to_owned(),
            }),
        }
    }
}

/// ボード（SPEC §3, §8.3 `boards`）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Board {
    pub id: i64,
    pub name: String,
    pub position: i64,
    pub created_at: i64,
    pub updated_at: i64,
}

/// ボードの列（SPEC §3, §8.3 `columns`）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Column {
    pub id: i64,
    pub board_id: i64,
    pub name: String,
    pub position: i64,
    /// 列の上限枚数（`None` なら上限なし。`Some` のときは 1 以上）。
    pub wip_limit: Option<u32>,
    /// できた列かどうか。
    pub is_done_column: bool,
    pub created_at: i64,
    pub updated_at: i64,
}

/// カード（SPEC §3, §8.3 `cards`）。
///
/// fuda で扱う項目はすべてカード 1 種類。いつも 5 つの [`Place`] のどれか 1 か所にある。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Card {
    pub id: i64,
    pub place: Place,
    /// `place == Place::Board` のときのみ `Some`（SPEC §8.5 #1）。
    pub column_id: Option<i64>,
    pub position: i64,
    pub title: String,
    pub body: String,
    /// 地域時計の日付 `'YYYY-MM-DD'`。
    pub date: Option<String>,
    /// 地域時計のはじめの時刻 `'HH:MM'`（予定で `None` のときは終日）。
    pub start_time: Option<String>,
    /// 地域時計のおわりの時刻 `'HH:MM'`（予定のみ、`start_time` より後）。
    pub end_time: Option<String>,
    /// どこで（予定のみ。予定以外は空文字）。
    pub location: String,
    /// できた日時（UTC Unix ミリ秒。やること・ボードのみ）。
    pub done_at: Option<i64>,
    pub color: CardColor,
    /// 固定（メモのみ）。
    pub pinned: bool,
    /// さがす 用の正規化済み文字列（SPEC §8.6）。
    pub search_text: String,
    pub created_at: i64,
    pub updated_at: i64,
    /// しまった日時（UTC Unix ミリ秒。`deleted_at` と同時には付かない）。
    pub archived_at: Option<i64>,
    /// ゴミ箱へ入れた日時（UTC Unix ミリ秒。`archived_at` と同時には付かない）。
    pub deleted_at: Option<i64>,
}

impl Card {
    /// 「できた」状態かどうか。
    pub const fn is_done(&self) -> bool {
        self.done_at.is_some()
    }

    /// しまった状態かどうか。
    pub const fn is_archived(&self) -> bool {
        self.archived_at.is_some()
    }

    /// ゴミ箱に入っているかどうか。
    pub const fn is_deleted(&self) -> bool {
        self.deleted_at.is_some()
    }

    /// しまわれておらず、ゴミ箱にも入っていない通常表示対象かどうか。
    pub const fn is_active(&self) -> bool {
        self.archived_at.is_none() && self.deleted_at.is_none()
    }

    /// 日付のある終日の予定かどうか（SPEC §3）。
    pub const fn is_all_day_event(&self) -> bool {
        matches!(self.place, Place::Events) && self.date.is_some() && self.start_time.is_none()
    }
}

/// カードの中のステップ（SPEC §3, §8.3 `steps`）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Step {
    pub id: i64,
    pub card_id: i64,
    pub text: String,
    /// できた日時（UTC Unix ミリ秒）。
    pub done_at: Option<i64>,
    pub position: i64,
    pub created_at: i64,
    pub updated_at: i64,
}

impl Step {
    /// このステップが「できた」状態かどうか。
    pub const fn is_done(&self) -> bool {
        self.done_at.is_some()
    }
}

/// 予定の繰り返しの周期（SPEC §8.3 `recurrences.freq`, §8.7）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RecurrenceFreq {
    /// 毎日
    Daily,
    /// 毎週（`interval == 2` のときは 2 週間ごと）
    Weekly,
    /// 毎月
    Monthly,
    /// 毎年
    Yearly,
}

impl RecurrenceFreq {
    /// DB および JSON で使う文字列を返す。
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Daily => "daily",
            Self::Weekly => "weekly",
            Self::Monthly => "monthly",
            Self::Yearly => "yearly",
        }
    }
}

impl fmt::Display for RecurrenceFreq {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for RecurrenceFreq {
    type Err = CoreError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s {
            "daily" => Ok(Self::Daily),
            "weekly" => Ok(Self::Weekly),
            "monthly" => Ok(Self::Monthly),
            "yearly" => Ok(Self::Yearly),
            _ => Err(CoreError::InvalidEnumValue {
                kind: "recurrence_freq",
                value: s.to_owned(),
            }),
        }
    }
}

/// ISO 8601 の曜日（1=月 … 7=日、SPEC §8.3 `recurrences.weekdays`）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Weekday {
    Mon = 1,
    Tue = 2,
    Wed = 3,
    Thu = 4,
    Fri = 5,
    Sat = 6,
    Sun = 7,
}

impl Weekday {
    /// 月曜から日曜までの全曜日。
    pub const ALL: [Self; 7] = [
        Self::Mon,
        Self::Tue,
        Self::Wed,
        Self::Thu,
        Self::Fri,
        Self::Sat,
        Self::Sun,
    ];

    /// ISO 曜日番号（1=月 … 7=日）を返す。
    pub const fn iso_number(self) -> u8 {
        self as u8
    }

    /// ISO 曜日番号（1=月 … 7=日）から変換する。
    pub fn from_iso_number(n: u8) -> CoreResult<Self> {
        match n {
            1 => Ok(Self::Mon),
            2 => Ok(Self::Tue),
            3 => Ok(Self::Wed),
            4 => Ok(Self::Thu),
            5 => Ok(Self::Fri),
            6 => Ok(Self::Sat),
            7 => Ok(Self::Sun),
            _ => Err(CoreError::InvalidValue {
                field: "weekdays",
                reason: format!("曜日番号は 1〜7 である必要があります: {n}"),
            }),
        }
    }

    /// 1 文字の日本語曜日表記を返す。
    pub const fn label_ja_short(self) -> &'static str {
        match self {
            Self::Mon => "月",
            Self::Tue => "火",
            Self::Wed => "水",
            Self::Thu => "木",
            Self::Fri => "金",
            Self::Sat => "土",
            Self::Sun => "日",
        }
    }

    /// 曜日リストを ISO 昇順・重複なしへ正規化する（SPEC §8.5 #6）。
    pub fn normalize_list(days: &[Self]) -> Vec<Self> {
        let mut normalized = days.to_vec();
        normalized.sort_unstable();
        normalized.dedup();
        normalized
    }

    /// DB の `weekdays` カラム（例: `"2,4"`）をパースする。
    ///
    /// 1〜7 の昇順・重複なしのカンマ区切りを検証し、不正な形式はエラーを返す。
    pub fn parse_csv(s: &str) -> CoreResult<Vec<Self>> {
        if s.is_empty() {
            return Err(CoreError::InvalidValue {
                field: "weekdays",
                reason: "曜日は 1 つ以上必要です".to_owned(),
            });
        }

        let mut result = Vec::new();
        let mut prev: Option<Self> = None;

        for token in s.split(',') {
            if token.len() != 1 {
                return Err(CoreError::InvalidValue {
                    field: "weekdays",
                    reason: format!("不正な曜日トークンです: {token:?}"),
                });
            }
            let num = token.parse::<u8>().map_err(|_| CoreError::InvalidValue {
                field: "weekdays",
                reason: format!("不正な曜日番号です: {token:?}"),
            })?;
            let day = Self::from_iso_number(num)?;
            if let Some(p) = prev {
                if day == p {
                    return Err(CoreError::InvalidValue {
                        field: "weekdays",
                        reason: format!("曜日が重複しています: {s}"),
                    });
                }
                if day < p {
                    return Err(CoreError::InvalidValue {
                        field: "weekdays",
                        reason: format!("曜日は昇順である必要があります: {s}"),
                    });
                }
            }
            prev = Some(day);
            result.push(day);
        }

        Ok(result)
    }

    /// 曜日リストを昇順・重複なしへ正規化した上で DB 格納用の文字列（例: `"2,4"`）へ整形する。
    pub fn format_csv(days: &[Self]) -> CoreResult<String> {
        let normalized = Self::normalize_list(days);
        if normalized.is_empty() {
            return Err(CoreError::InvalidValue {
                field: "weekdays",
                reason: "曜日は 1 つ以上必要です".to_owned(),
            });
        }
        let mut out = String::with_capacity(normalized.len() * 2 - 1);
        for (idx, day) in normalized.iter().enumerate() {
            if idx > 0 {
                out.push(',');
            }
            out.push(char::from(b'0' + day.iso_number()));
        }
        Ok(out)
    }
}

/// 予定の繰り返し（SPEC §3, §8.3 `recurrences`, §8.7）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Recurrence {
    pub card_id: i64,
    pub freq: RecurrenceFreq,
    /// 間隔（1 または 2。`freq != RecurrenceFreq::Weekly` のときは 1 のみ）。
    pub interval: u8,
    /// `freq == RecurrenceFreq::Weekly` のときに 1 つ以上の曜日（昇順・重複なし）。
    /// `Weekly` 以外のときは空。
    pub weekdays: Vec<Weekday>,
    /// 終わりの日 `'YYYY-MM-DD'`（その日を含めて終了。`None` なら終わりなし）。
    pub until_date: Option<String>,
}

impl Recurrence {
    /// 繰り返しの不変条件（SPEC §8.3 / §8.5 #6 の構造制約）を検証する。
    pub fn validate(&self) -> CoreResult<()> {
        if !matches!(self.interval, 1 | 2) {
            return Err(CoreError::InvalidValue {
                field: "interval",
                reason: format!("繰り返し間隔は 1 または 2 のみ有効です: {}", self.interval),
            });
        }

        match self.freq {
            RecurrenceFreq::Weekly => {
                if self.weekdays.is_empty() {
                    return Err(CoreError::InvalidValue {
                        field: "weekdays",
                        reason: "毎週・2週間ごとの繰り返しには曜日が 1 つ以上必要です".to_owned(),
                    });
                }
                let normalized = Weekday::normalize_list(&self.weekdays);
                if normalized != self.weekdays {
                    return Err(CoreError::InvalidValue {
                        field: "weekdays",
                        reason: "曜日は昇順かつ重複なしである必要があります".to_owned(),
                    });
                }
            }
            RecurrenceFreq::Daily | RecurrenceFreq::Monthly | RecurrenceFreq::Yearly => {
                if self.interval != 1 {
                    return Err(CoreError::InvalidValue {
                        field: "interval",
                        reason: "毎週以外では繰り返し間隔は 1 のみ有効です".to_owned(),
                    });
                }
                if !self.weekdays.is_empty() {
                    return Err(CoreError::InvalidValue {
                        field: "weekdays",
                        reason: "毎週以外では曜日を指定できません".to_owned(),
                    });
                }
            }
        }

        Ok(())
    }
}

/// 繰り返しの「この回だけ休み」（SPEC §3, §8.3 `recurrence_skips`）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RecurrenceSkip {
    pub card_id: i64,
    /// 休みにする回の日付 `'YYYY-MM-DD'`。
    pub date: String,
}

/// 知らせの種類と条件（SPEC §8.3 `reminders`, §8.8）。
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ReminderKind {
    /// はじめの時刻の何分前か（0〜1440 分）。
    BeforeStart { minutes_before: u16 },
    /// 対象日の何日前の何時何分か（`day_offset`: -2..=0、`at_time`: `'HH:MM'`）。
    DayTime { day_offset: i8, at_time: String },
}

impl ReminderKind {
    /// DB の `reminders.kind` カラム文字列を返す。
    pub const fn as_kind_str(&self) -> &'static str {
        match self {
            Self::BeforeStart { .. } => "before_start",
            Self::DayTime { .. } => "day_time",
        }
    }

    /// 知らせ条件の形式・値域（SPEC §8.3 CHECK 相当）を検証する。
    pub fn validate(&self) -> CoreResult<()> {
        match self {
            Self::BeforeStart { minutes_before } => {
                if *minutes_before > MAX_MINUTES_BEFORE {
                    return Err(CoreError::InvalidValue {
                        field: "minutes_before",
                        reason: format!(
                            "開始前の分数は 0〜{MAX_MINUTES_BEFORE} の範囲である必要があります: {minutes_before}"
                        ),
                    });
                }
                Ok(())
            }
            Self::DayTime {
                day_offset,
                at_time,
            } => {
                if !(MIN_DAY_OFFSET..=MAX_DAY_OFFSET).contains(day_offset) {
                    return Err(CoreError::InvalidValue {
                        field: "day_offset",
                        reason: format!(
                            "日オフセットは {MIN_DAY_OFFSET}〜{MAX_DAY_OFFSET} の範囲である必要があります: {day_offset}"
                        ),
                    });
                }
                if !is_valid_time_hhmm(at_time) {
                    return Err(CoreError::InvalidValue {
                        field: "at_time",
                        reason: format!(
                            "時刻は HH:MM（00:00〜23:59）形式である必要があります: {at_time}"
                        ),
                    });
                }
                Ok(())
            }
        }
    }
}

/// カードに付いた知らせの決まり（SPEC §3, §8.3 `reminders`）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Reminder {
    pub id: i64,
    pub card_id: i64,
    pub kind: ReminderKind,
    pub created_at: i64,
    pub updated_at: i64,
}

/// 出した知らせの状態（SPEC §8.3 `reminder_log.state`）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ReminderState {
    /// 表示中
    Showing,
    /// 「10分後にもう一度」待ち
    Again,
    /// 「わかった」または「開く」で終了済み
    Done,
}

impl ReminderState {
    /// DB および JSON で使う文字列を返す。
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Showing => "showing",
            Self::Again => "again",
            Self::Done => "done",
        }
    }
}

impl fmt::Display for ReminderState {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for ReminderState {
    type Err = CoreError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s {
            "showing" => Ok(Self::Showing),
            "again" => Ok(Self::Again),
            "done" => Ok(Self::Done),
            _ => Err(CoreError::InvalidEnumValue {
                kind: "reminder_state",
                value: s.to_owned(),
            }),
        }
    }
}

/// 出した知らせの記録（SPEC §8.3 `reminder_log`, §8.8）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReminderLog {
    pub id: i64,
    pub reminder_id: i64,
    /// どの回か `'YYYY-MM-DD'`（繰り返しでない予定は `cards.date` と同じ）。
    pub occurrence_date: String,
    /// 知らせを出す日時 `'YYYY-MM-DD HH:MM'`。
    pub fire_at: String,
    pub state: ReminderState,
    /// `state == ReminderState::Again` のとき、次に出す日時 `'YYYY-MM-DD HH:MM'`。
    pub show_again_at: Option<String>,
    pub updated_at: i64,
}

/// 文字列が 24 時間表記 `'HH:MM'`（`00:00`〜`23:59`）であるかを判定する（SPEC §8.3）。
pub fn is_valid_time_hhmm(s: &str) -> bool {
    let bytes = s.as_bytes();
    if bytes.len() != 5 || bytes[2] != b':' {
        return false;
    }
    if !bytes[0].is_ascii_digit()
        || !bytes[1].is_ascii_digit()
        || !bytes[3].is_ascii_digit()
        || !bytes[4].is_ascii_digit()
    {
        return false;
    }
    let hour = (bytes[0] - b'0') * 10 + (bytes[1] - b'0');
    let minute = (bytes[3] - b'0') * 10 + (bytes[4] - b'0');
    hour < 24 && minute < 60
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;

    #[test]
    fn place_round_trip_and_capabilities() {
        let expected = [
            (
                Place::Inbox,
                "inbox",
                "とりあえず",
                false,
                false,
                false,
                false,
            ),
            (Place::Tasks, "tasks", "やること", true, true, false, false),
            (Place::Events, "events", "予定", false, true, true, false),
            (Place::Notes, "notes", "メモ", false, false, false, true),
            (Place::Board, "board", "ボード", true, true, false, false),
        ];

        assert_eq!(Place::ALL.len(), expected.len());
        for (place, code, label, done, date_time, event_fields, pinned) in expected {
            assert_eq!(place.as_str(), code);
            assert_eq!(place.to_string(), code);
            assert_eq!(place.label_ja(), label);
            assert_eq!(Place::from_str(code).unwrap(), place);
            assert_eq!(place.supports_done(), done);
            assert_eq!(place.supports_date_and_time(), date_time);
            assert_eq!(place.supports_reminder(), date_time);
            assert_eq!(place.supports_event_fields(), event_fields);
            assert_eq!(place.supports_pinned(), pinned);
        }

        assert!(Place::from_str("unknown").is_err());
        assert!(Place::from_str("Inbox").is_err());
    }

    #[test]
    fn card_color_round_trip_and_default() {
        assert_eq!(CardColor::default(), CardColor::None);

        let expected = [
            (CardColor::None, "none", "なし"),
            (CardColor::Sora, "sora", "そら"),
            (CardColor::Midori, "midori", "みどり"),
            (CardColor::Suna, "suna", "すな"),
            (CardColor::Sakura, "sakura", "さくら"),
            (CardColor::Fuji, "fuji", "ふじ"),
            (CardColor::Ishi, "ishi", "いし"),
        ];

        assert_eq!(CardColor::ALL.len(), expected.len());
        for (color, code, label) in expected {
            assert_eq!(color.as_str(), code);
            assert_eq!(color.to_string(), code);
            assert_eq!(color.label_ja(), label);
            assert_eq!(CardColor::from_str(code).unwrap(), color);
        }

        assert!(CardColor::from_str("red").is_err());
    }

    #[test]
    fn card_and_step_state_helpers() {
        let mut card = Card {
            id: 1,
            place: Place::Events,
            column_id: None,
            position: 0,
            title: "歯医者".to_owned(),
            body: String::new(),
            date: Some("2026-11-19".to_owned()),
            start_time: None,
            end_time: None,
            location: "○○歯科".to_owned(),
            done_at: None,
            color: CardColor::Sora,
            pinned: false,
            search_text: "歯医者".to_owned(),
            created_at: 1_700_000_000_000,
            updated_at: 1_700_000_000_000,
            archived_at: None,
            deleted_at: None,
        };

        assert!(!card.is_done());
        assert!(!card.is_archived());
        assert!(!card.is_deleted());
        assert!(card.is_active());
        assert!(card.is_all_day_event());

        card.start_time = Some("10:00".to_owned());
        assert!(!card.is_all_day_event());

        card.archived_at = Some(1_700_000_001_000);
        assert!(card.is_archived());
        assert!(!card.is_active());

        card.archived_at = None;
        card.deleted_at = Some(1_700_000_002_000);
        assert!(card.is_deleted());
        assert!(!card.is_active());

        let mut step = Step {
            id: 10,
            card_id: 1,
            text: "診察券を持つ".to_owned(),
            done_at: None,
            position: 0,
            created_at: 1_700_000_000_000,
            updated_at: 1_700_000_000_000,
        };
        assert!(!step.is_done());
        step.done_at = Some(1_700_000_003_000);
        assert!(step.is_done());
    }

    #[test]
    fn weekday_csv_parse_and_format() {
        assert_eq!(
            Weekday::parse_csv("2,4").unwrap(),
            vec![Weekday::Tue, Weekday::Thu]
        );
        assert_eq!(
            Weekday::parse_csv("1,2,3,4,5,6,7").unwrap(),
            Weekday::ALL.to_vec()
        );
        assert_eq!(
            Weekday::format_csv(&[Weekday::Thu, Weekday::Tue, Weekday::Tue]).unwrap(),
            "2,4"
        );

        // 不正パターン
        assert!(Weekday::parse_csv("").is_err());
        assert!(Weekday::parse_csv("0").is_err());
        assert!(Weekday::parse_csv("8").is_err());
        assert!(Weekday::parse_csv("2,2").is_err());
        assert!(Weekday::parse_csv("4,2").is_err());
        assert!(Weekday::parse_csv("2,,4").is_err());
        assert!(Weekday::parse_csv("12").is_err());
        assert!(Weekday::parse_csv(",2").is_err());
        assert!(Weekday::parse_csv("2,").is_err());
        assert!(Weekday::format_csv(&[]).is_err());
    }

    #[test]
    fn recurrence_validation_matches_spec() {
        let valid_weekly = Recurrence {
            card_id: 1,
            freq: RecurrenceFreq::Weekly,
            interval: 2,
            weekdays: vec![Weekday::Tue, Weekday::Thu],
            until_date: Some("2026-12-31".to_owned()),
        };
        assert!(valid_weekly.validate().is_ok());

        let valid_monthly = Recurrence {
            card_id: 1,
            freq: RecurrenceFreq::Monthly,
            interval: 1,
            weekdays: vec![],
            until_date: None,
        };
        assert!(valid_monthly.validate().is_ok());

        // weekly で曜日が空は不可
        let empty_weekly = Recurrence {
            weekdays: vec![],
            ..valid_weekly.clone()
        };
        assert!(empty_weekly.validate().is_err());

        // weekly で未ソート・重複は不可
        let unsorted_weekly = Recurrence {
            weekdays: vec![Weekday::Thu, Weekday::Tue],
            ..valid_weekly.clone()
        };
        assert!(unsorted_weekly.validate().is_err());

        let dup_weekly = Recurrence {
            weekdays: vec![Weekday::Tue, Weekday::Tue],
            ..valid_weekly.clone()
        };
        assert!(dup_weekly.validate().is_err());

        // weekly 以外で interval=2 は不可
        let bi_daily = Recurrence {
            card_id: 1,
            freq: RecurrenceFreq::Daily,
            interval: 2,
            weekdays: vec![],
            until_date: None,
        };
        assert!(bi_daily.validate().is_err());

        // weekly 以外で weekdays 指定は不可
        let monthly_with_days = Recurrence {
            weekdays: vec![Weekday::Mon],
            ..valid_monthly.clone()
        };
        assert!(monthly_with_days.validate().is_err());

        // interval=0, 3 は不可
        let bad_interval = Recurrence {
            interval: 3,
            ..valid_weekly
        };
        assert!(bad_interval.validate().is_err());
    }

    #[test]
    fn reminder_kind_validation_and_time_format() {
        assert!(is_valid_time_hhmm("00:00"));
        assert!(is_valid_time_hhmm("09:30"));
        assert!(is_valid_time_hhmm("23:59"));
        assert!(!is_valid_time_hhmm("24:00"));
        assert!(!is_valid_time_hhmm("9:30"));
        assert!(!is_valid_time_hhmm("12:60"));
        assert!(!is_valid_time_hhmm("ab:cd"));
        assert!(!is_valid_time_hhmm("12:30:00"));

        assert!(
            ReminderKind::BeforeStart { minutes_before: 0 }
                .validate()
                .is_ok()
        );
        assert!(
            ReminderKind::BeforeStart {
                minutes_before: 1440
            }
            .validate()
            .is_ok()
        );
        assert!(
            ReminderKind::BeforeStart {
                minutes_before: 1441
            }
            .validate()
            .is_err()
        );

        assert!(
            ReminderKind::DayTime {
                day_offset: -2,
                at_time: "20:00".to_owned(),
            }
            .validate()
            .is_ok()
        );
        assert!(
            ReminderKind::DayTime {
                day_offset: 0,
                at_time: "08:00".to_owned(),
            }
            .validate()
            .is_ok()
        );
        assert!(
            ReminderKind::DayTime {
                day_offset: -3,
                at_time: "20:00".to_owned(),
            }
            .validate()
            .is_err()
        );
        assert!(
            ReminderKind::DayTime {
                day_offset: 1,
                at_time: "08:00".to_owned(),
            }
            .validate()
            .is_err()
        );
        assert!(
            ReminderKind::DayTime {
                day_offset: 0,
                at_time: "24:00".to_owned(),
            }
            .validate()
            .is_err()
        );
    }

    #[test]
    fn reminder_state_and_freq_round_trip() {
        for (state, code) in [
            (ReminderState::Showing, "showing"),
            (ReminderState::Again, "again"),
            (ReminderState::Done, "done"),
        ] {
            assert_eq!(state.as_str(), code);
            assert_eq!(state.to_string(), code);
            assert_eq!(ReminderState::from_str(code).unwrap(), state);
        }
        assert!(ReminderState::from_str("pending").is_err());

        for (freq, code) in [
            (RecurrenceFreq::Daily, "daily"),
            (RecurrenceFreq::Weekly, "weekly"),
            (RecurrenceFreq::Monthly, "monthly"),
            (RecurrenceFreq::Yearly, "yearly"),
        ] {
            assert_eq!(freq.as_str(), code);
            assert_eq!(freq.to_string(), code);
            assert_eq!(RecurrenceFreq::from_str(code).unwrap(), freq);
        }
        assert!(RecurrenceFreq::from_str("hourly").is_err());
    }

    #[test]
    fn serde_json_round_trip_for_all_models() {
        let board = Board {
            id: 1,
            name: "わたしのボード".to_owned(),
            position: 0,
            created_at: 100,
            updated_at: 200,
        };
        let column = Column {
            id: 10,
            board_id: 1,
            name: "やっている".to_owned(),
            position: 1,
            wip_limit: Some(3),
            is_done_column: false,
            created_at: 100,
            updated_at: 200,
        };
        let card = Card {
            id: 42,
            place: Place::Board,
            column_id: Some(10),
            position: -1,
            title: "資料をまとめる".to_owned(),
            body: "箇条書きにする".to_owned(),
            date: Some("2026-11-20".to_owned()),
            start_time: Some("14:00".to_owned()),
            end_time: None,
            location: String::new(),
            done_at: None,
            color: CardColor::Midori,
            pinned: false,
            search_text: "資料をまとめる\n箇条書きにする".to_owned(),
            created_at: 100,
            updated_at: 300,
            archived_at: None,
            deleted_at: None,
        };
        let step = Step {
            id: 7,
            card_id: 42,
            text: "目次を書く".to_owned(),
            done_at: Some(250),
            position: 0,
            created_at: 150,
            updated_at: 250,
        };
        let recurrence = Recurrence {
            card_id: 42,
            freq: RecurrenceFreq::Weekly,
            interval: 1,
            weekdays: vec![Weekday::Mon, Weekday::Wed],
            until_date: None,
        };
        let skip = RecurrenceSkip {
            card_id: 42,
            date: "2026-11-23".to_owned(),
        };
        let reminder = Reminder {
            id: 9,
            card_id: 42,
            kind: ReminderKind::BeforeStart { minutes_before: 30 },
            created_at: 100,
            updated_at: 100,
        };
        let log = ReminderLog {
            id: 99,
            reminder_id: 9,
            occurrence_date: "2026-11-20".to_owned(),
            fire_at: "2026-11-20 13:30".to_owned(),
            state: ReminderState::Again,
            show_again_at: Some("2026-11-20 13:40".to_owned()),
            updated_at: 400,
        };

        assert_eq!(
            serde_json::from_str::<Board>(&serde_json::to_string(&board).unwrap()).unwrap(),
            board
        );
        assert_eq!(
            serde_json::from_str::<Column>(&serde_json::to_string(&column).unwrap()).unwrap(),
            column
        );
        assert_eq!(
            serde_json::from_str::<Card>(&serde_json::to_string(&card).unwrap()).unwrap(),
            card
        );
        assert_eq!(
            serde_json::from_str::<Step>(&serde_json::to_string(&step).unwrap()).unwrap(),
            step
        );
        assert_eq!(
            serde_json::from_str::<Recurrence>(&serde_json::to_string(&recurrence).unwrap())
                .unwrap(),
            recurrence
        );
        assert_eq!(
            serde_json::from_str::<RecurrenceSkip>(&serde_json::to_string(&skip).unwrap()).unwrap(),
            skip
        );
        assert_eq!(
            serde_json::from_str::<Reminder>(&serde_json::to_string(&reminder).unwrap()).unwrap(),
            reminder
        );
        assert_eq!(
            serde_json::from_str::<ReminderLog>(&serde_json::to_string(&log).unwrap()).unwrap(),
            log
        );
    }
}
