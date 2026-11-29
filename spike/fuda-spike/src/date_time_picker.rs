use std::collections::VecDeque;

const MAX_PICKER_LOGS: usize = 12;

/// SPEC §5.4 の基準日（2026年11月19日 木曜日）
pub const DEFAULT_DATE: SimpleDate = SimpleDate {
    year: 2026,
    month: 11,
    day: 19,
};

/// 既定の開始時刻（10:00）
pub const DEFAULT_TIME: SimpleTime = SimpleTime {
    hour: 10,
    minute: 0,
};

/// 年・月・日を検証付きで保持する日付型
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SimpleDate {
    pub year: i32,
    pub month: i32,
    pub day: i32,
}

impl SimpleDate {
    /// うるう年かどうかを判定する
    pub fn is_leap_year(year: i32) -> bool {
        year.rem_euclid(4) == 0 && (year.rem_euclid(100) != 0 || year.rem_euclid(400) == 0)
    }

    /// 指定した年月の日数を返す（月が 1..=12 外なら None）
    pub fn days_in_month(year: i32, month: i32) -> Option<i32> {
        match month {
            1 | 3 | 5 | 7 | 8 | 10 | 12 => Some(31),
            4 | 6 | 9 | 11 => Some(30),
            2 => Some(if Self::is_leap_year(year) { 29 } else { 28 }),
            _ => None,
        }
    }

    /// 範囲を検証して日付を生成する（不正な日付は None）
    pub fn new(year: i32, month: i32, day: i32) -> Option<Self> {
        if !(1..=9999).contains(&year) {
            return None;
        }
        let max_day = Self::days_in_month(year, month)?;
        if !(1..=max_day).contains(&day) {
            return None;
        }
        Some(Self { year, month, day })
    }

    /// Sakamoto のアルゴリズムで日本語の曜日（"日"〜"土"）を返す
    pub fn weekday_ja(self) -> &'static str {
        const TABLE: [i32; 12] = [0, 3, 2, 5, 0, 3, 5, 1, 4, 6, 2, 4];
        const NAMES: [&str; 7] = ["日", "月", "火", "水", "木", "金", "土"];

        let y = if self.month < 3 {
            self.year - 1
        } else {
            self.year
        };
        let month_offset = usize::try_from(self.month - 1)
            .ok()
            .and_then(|idx| TABLE.get(idx).copied())
            .unwrap_or(0);
        let idx = (y + y / 4 - y / 100 + y / 400 + month_offset + self.day).rem_euclid(7);
        usize::try_from(idx)
            .ok()
            .and_then(|i| NAMES.get(i).copied())
            .unwrap_or("日")
    }

    /// 日本語表記（例: "2026年11月19日（木）"）に整形する
    pub fn format_ja(self) -> String {
        format!(
            "{}年{}月{}日（{}）",
            self.year,
            self.month,
            self.day,
            self.weekday_ja()
        )
    }

    /// ISO 表記（例: "2026-11-19"）に整形する
    pub fn format_iso(self) -> String {
        format!("{:04}-{:02}-{:02}", self.year, self.month, self.day)
    }
}

/// 時・分を 24 時間形式で検証付きで保持する時刻型
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SimpleTime {
    pub hour: i32,
    pub minute: i32,
}

impl SimpleTime {
    /// 00:00〜23:59 の範囲を検証して時刻を生成する
    pub fn new(hour: i32, minute: i32) -> Option<Self> {
        if !(0..=23).contains(&hour) || !(0..=59).contains(&minute) {
            return None;
        }
        Some(Self { hour, minute })
    }

    /// "HH:MM" 形式に整形する
    pub fn format_hhmm(self) -> String {
        format!("{:02}:{:02}", self.hour, self.minute)
    }
}

/// 日付プリセット選択ボタンの識別子
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DatePreset {
    BaseToday = 0,
    BaseTomorrow = 1,
    NextMonday = 2,
    Clear = 3,
}

impl DatePreset {
    /// 整数インデックスからプリセット識別子へ変換する
    pub fn from_index(index: i32) -> Option<Self> {
        match index {
            0 => Some(Self::BaseToday),
            1 => Some(Self::BaseTomorrow),
            2 => Some(Self::NextMonday),
            3 => Some(Self::Clear),
            _ => None,
        }
    }
}

/// 時刻プリセット選択ボタンの識別子
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TimePreset {
    Morning = 0,
    Afternoon = 1,
    Clear = 2,
}

impl TimePreset {
    /// 整数インデックスからプリセット識別子へ変換する
    pub fn from_index(index: i32) -> Option<Self> {
        match index {
            0 => Some(Self::Morning),
            1 => Some(Self::Afternoon),
            2 => Some(Self::Clear),
            _ => None,
        }
    }
}

/// RefCell 借用解放後に Slint 側へ反映するための表示スナップショット
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DateTimePickerSnapshot {
    pub selected_date_label: String,
    pub picker_year: i32,
    pub picker_month: i32,
    pub picker_day: i32,
    pub has_date: bool,
    pub selected_time_label: String,
    pub picker_hour: i32,
    pub picker_minute: i32,
    pub has_time: bool,
    pub use_24_hour_format: bool,
    pub log_text: String,
}

/// Phase 0-6 の DatePickerPopup / TimePickerPopup 動作確認用の状態管理
#[derive(Debug)]
pub struct DateTimePickerSpikeState {
    selected_date: Option<SimpleDate>,
    selected_time: Option<SimpleTime>,
    use_24_hour_format: bool,
    seq: usize,
    logs: VecDeque<String>,
}

impl Default for DateTimePickerSpikeState {
    fn default() -> Self {
        Self::new()
    }
}

impl DateTimePickerSpikeState {
    /// 初期値（2026-11-19 10:00、24時間表示）で状態を構築する
    pub fn new() -> Self {
        Self {
            selected_date: Some(DEFAULT_DATE),
            selected_time: Some(DEFAULT_TIME),
            use_24_hour_format: true,
            seq: 0,
            logs: VecDeque::new(),
        }
    }

    fn push_log(&mut self, message: impl FnOnce(usize) -> String) -> String {
        self.seq = self.seq.saturating_add(1);
        let line = message(self.seq);
        self.logs.push_front(line.clone());
        self.logs.truncate(MAX_PICKER_LOGS);
        line
    }

    /// 日付プリセットを適用する（Clear の場合は不変条件に従い時刻もクリアする）
    pub fn apply_date_preset(&mut self, preset: DatePreset) -> String {
        match preset {
            DatePreset::BaseToday => {
                let d = SimpleDate {
                    year: 2026,
                    month: 11,
                    day: 19,
                };
                self.selected_date = Some(d);
                self.push_log(|seq| {
                    format!(
                        "#{seq} [日付プリセット] {} ({}) を設定",
                        d.format_ja(),
                        d.format_iso()
                    )
                })
            }
            DatePreset::BaseTomorrow => {
                let d = SimpleDate {
                    year: 2026,
                    month: 11,
                    day: 20,
                };
                self.selected_date = Some(d);
                self.push_log(|seq| {
                    format!(
                        "#{seq} [日付プリセット] {} ({}) を設定",
                        d.format_ja(),
                        d.format_iso()
                    )
                })
            }
            DatePreset::NextMonday => {
                let d = SimpleDate {
                    year: 2026,
                    month: 11,
                    day: 23,
                };
                self.selected_date = Some(d);
                self.push_log(|seq| {
                    format!(
                        "#{seq} [日付プリセット] {} ({}) を設定",
                        d.format_ja(),
                        d.format_iso()
                    )
                })
            }
            DatePreset::Clear => {
                let had_time = self.selected_time.is_some();
                self.selected_date = None;
                // SPEC §8.3 不変条件: 日付なし（start_time IS NULL OR date IS NOT NULL）に合わせて時刻も消す
                self.selected_time = None;
                self.push_log(|seq| {
                    if had_time {
                        format!(
                            "#{seq} [日付プリセット] 日付を「なし」に変更（不変条件により時刻も解除）"
                        )
                    } else {
                        format!("#{seq} [日付プリセット] 日付を「なし」に変更")
                    }
                })
            }
        }
    }

    /// `DatePickerPopup.accepted` で受け取った日付を検証・反映する
    pub fn on_date_accepted(&mut self, year: i32, month: i32, day: i32) -> String {
        let Some(date) = SimpleDate::new(year, month, day) else {
            return self.push_log(|seq| {
                format!(
                    "#{seq} [DatePickerPopup] 不正な日付を受信したため拒否: {year}-{month}-{day}"
                )
            });
        };
        self.selected_date = Some(date);
        self.push_log(|seq| {
            format!(
                "#{seq} [DatePickerPopup] accepted: {} ({})",
                date.format_ja(),
                date.format_iso()
            )
        })
    }

    /// `DatePickerPopup.canceled` の記録のみを残す
    pub fn on_date_canceled(&mut self) -> String {
        self.push_log(|seq| format!("#{seq} [DatePickerPopup] canceled（日付は変更しません）"))
    }

    /// 24時間表示／12時間表示の切り替えを記録する
    pub fn set_use_24_hour_format(&mut self, use_24h: bool) -> String {
        self.use_24_hour_format = use_24h;
        self.push_log(|seq| {
            let label = if use_24h {
                "24時間表示（use-24-hour-format: true）"
            } else {
                "12時間表示（use-24-hour-format: false）"
            };
            format!("#{seq} [時刻表示] {label} に切り替え")
        })
    }

    /// 時刻プリセットを適用する（日付未設定時は Clear 以外を受け付けない）
    pub fn apply_time_preset(&mut self, preset: TimePreset) -> String {
        if self.selected_date.is_none() && preset != TimePreset::Clear {
            return self.push_log(|seq| {
                format!("#{seq} [時刻プリセット] 日付が未設定のため時刻を設定できません")
            });
        }
        match preset {
            TimePreset::Morning => {
                let t = SimpleTime {
                    hour: 9,
                    minute: 30,
                };
                self.selected_time = Some(t);
                self.push_log(|seq| format!("#{seq} [時刻プリセット] {} を設定", t.format_hhmm()))
            }
            TimePreset::Afternoon => {
                let t = SimpleTime {
                    hour: 15,
                    minute: 0,
                };
                self.selected_time = Some(t);
                self.push_log(|seq| format!("#{seq} [時刻プリセット] {} を設定", t.format_hhmm()))
            }
            TimePreset::Clear => {
                self.selected_time = None;
                self.push_log(|seq| format!("#{seq} [時刻プリセット] 終日（時刻なし）に設定"))
            }
        }
    }

    /// `TimePickerPopup.accepted` で受け取った時刻を検証・反映する
    pub fn on_time_accepted(&mut self, hour: i32, minute: i32, second: i32) -> String {
        if self.selected_date.is_none() {
            return self.push_log(|seq| {
                format!(
                    "#{seq} [TimePickerPopup] 日付が未設定のため時刻 ({hour}:{minute}:{second}) を拒否"
                )
            });
        }
        let Some(time) = SimpleTime::new(hour, minute) else {
            return self.push_log(|seq| {
                format!(
                    "#{seq} [TimePickerPopup] 範囲外の時刻を受信したため拒否: {hour}:{minute}:{second}"
                )
            });
        };
        self.selected_time = Some(time);
        self.push_log(|seq| {
            format!(
                "#{seq} [TimePickerPopup] accepted: {} (raw={hour}:{minute}:{second})",
                time.format_hhmm()
            )
        })
    }

    /// `TimePickerPopup.canceled` の記録のみを残す
    pub fn on_time_canceled(&mut self) -> String {
        self.push_log(|seq| format!("#{seq} [TimePickerPopup] canceled（時刻は変更しません）"))
    }

    /// 状態を初期値に戻し、ログを記録する
    pub fn reset(&mut self) -> String {
        self.selected_date = Some(DEFAULT_DATE);
        self.selected_time = Some(DEFAULT_TIME);
        self.use_24_hour_format = true;
        self.push_log(|seq| format!("#{seq} [リセット] 最初の状態に戻しました"))
    }

    /// 現在の選択状態とログの表示スナップショットを返す
    pub fn snapshot(&self) -> DateTimePickerSnapshot {
        let picker_date = self.selected_date.unwrap_or(DEFAULT_DATE);
        let picker_time = self.selected_time.unwrap_or(DEFAULT_TIME);
        DateTimePickerSnapshot {
            selected_date_label: self
                .selected_date
                .map_or_else(|| "なし".to_string(), SimpleDate::format_ja),
            picker_year: picker_date.year,
            picker_month: picker_date.month,
            picker_day: picker_date.day,
            has_date: self.selected_date.is_some(),
            selected_time_label: self
                .selected_time
                .map_or_else(|| "終日（時刻なし）".to_string(), SimpleTime::format_hhmm),
            picker_hour: picker_time.hour,
            picker_minute: picker_time.minute,
            has_time: self.selected_time.is_some(),
            use_24_hour_format: self.use_24_hour_format,
            log_text: self.logs.iter().cloned().collect::<Vec<_>>().join("\n"),
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;

    #[test]
    fn simple_date_validates_leap_years_and_computes_japanese_weekdays() {
        let leap = SimpleDate::new(2024, 2, 29).expect("2024年はうるう年のため 2/29 が有効");
        assert_eq!(leap.weekday_ja(), "木");
        assert_eq!(leap.format_ja(), "2024年2月29日（木）");
        assert_eq!(leap.format_iso(), "2024-02-29");

        let non_leap = SimpleDate::new(2026, 2, 28).expect("2026年2月28日は有効");
        assert_eq!(non_leap.weekday_ja(), "土");
        assert_eq!(SimpleDate::new(2026, 2, 29), None);

        assert_eq!(SimpleDate::new(2026, 11, 19).unwrap().weekday_ja(), "木");
        assert_eq!(SimpleDate::new(2026, 11, 23).unwrap().weekday_ja(), "月");
        assert_eq!(SimpleDate::new(2026, 11, 29).unwrap().weekday_ja(), "日");

        assert_eq!(SimpleDate::new(0, 1, 1), None);
        assert_eq!(SimpleDate::new(10000, 1, 1), None);
        assert_eq!(SimpleDate::new(2026, 0, 1), None);
        assert_eq!(SimpleDate::new(2026, 13, 1), None);
        assert_eq!(SimpleDate::new(2026, 4, 31), None);
    }

    #[test]
    fn date_accept_cancel_and_clear_enforces_time_invariant() {
        let mut state = DateTimePickerSpikeState::new();
        let initial = state.snapshot();
        assert_eq!(initial.selected_date_label, "2026年11月19日（木）");
        assert_eq!(initial.selected_time_label, "10:00");
        assert!(initial.has_date);
        assert!(initial.has_time);

        let log = state.on_date_accepted(2026, 12, 25);
        assert!(log.contains("2026年12月25日（金）"));
        assert_eq!(state.snapshot().selected_date_label, "2026年12月25日（金）");

        let cancel_log = state.on_date_canceled();
        assert!(cancel_log.contains("canceled"));
        assert_eq!(state.snapshot().selected_date_label, "2026年12月25日（金）");

        let invalid_log = state.on_date_accepted(2026, 2, 30);
        assert!(invalid_log.contains("拒否"));
        assert_eq!(state.snapshot().selected_date_label, "2026年12月25日（金）");

        let clear_log = state.apply_date_preset(DatePreset::Clear);
        assert!(clear_log.contains("時刻も解除"));
        let cleared = state.snapshot();
        assert!(!cleared.has_date);
        assert!(!cleared.has_time);
        assert_eq!(cleared.selected_date_label, "なし");
        assert_eq!(cleared.selected_time_label, "終日（時刻なし）");
        // 未設定時でもピッカー初期値には有効な基準日・時刻を渡す
        assert_eq!(cleared.picker_year, 2026);
        assert_eq!(cleared.picker_month, 11);
        assert_eq!(cleared.picker_day, 19);

        let preset_blocked = state.apply_time_preset(TimePreset::Morning);
        assert!(preset_blocked.contains("設定できません"));
        assert!(!state.snapshot().has_time);

        let accepted_blocked = state.on_time_accepted(9, 30, 0);
        assert!(accepted_blocked.contains("拒否"));
        assert!(!state.snapshot().has_time);
    }

    #[test]
    fn time_accept_rejects_negative_and_out_of_range_values() {
        let mut state = DateTimePickerSpikeState::new();

        let log_min = state.on_time_accepted(0, 0, 0);
        assert!(log_min.contains("00:00"));
        assert_eq!(state.snapshot().selected_time_label, "00:00");

        let log_max = state.on_time_accepted(23, 59, 0);
        assert!(log_max.contains("23:59"));
        assert_eq!(state.snapshot().selected_time_label, "23:59");

        for (h, m) in [(-1, 0), (24, 0), (10, -1), (10, 60)] {
            let err_log = state.on_time_accepted(h, m, 0);
            assert!(err_log.contains("拒否"), "拒否されるべき時刻: {h}:{m}");
            assert_eq!(state.snapshot().selected_time_label, "23:59");
        }

        let fmt_log = state.set_use_24_hour_format(false);
        assert!(fmt_log.contains("false"));
        assert!(!state.snapshot().use_24_hour_format);
    }

    #[test]
    fn logs_truncate_at_max_limit_and_reset_restores_defaults() {
        let mut state = DateTimePickerSpikeState::new();
        assert_eq!(DatePreset::from_index(-1), None);
        assert_eq!(DatePreset::from_index(4), None);
        assert_eq!(TimePreset::from_index(-1), None);
        assert_eq!(TimePreset::from_index(3), None);

        for i in 0..15 {
            let preset = if i % 2 == 0 {
                TimePreset::Morning
            } else {
                TimePreset::Afternoon
            };
            state.apply_time_preset(preset);
        }
        assert_eq!(state.snapshot().log_text.lines().count(), MAX_PICKER_LOGS);

        let _ = state.apply_date_preset(DatePreset::NextMonday);
        assert_eq!(state.snapshot().selected_date_label, "2026年11月23日（月）");
        let reset_log = state.reset();
        assert!(reset_log.contains("最初の状態"));
        let snap = state.snapshot();
        assert_eq!(snap.selected_date_label, "2026年11月19日（木）");
        assert_eq!(snap.selected_time_label, "10:00");
        assert!(snap.use_24_hour_format);
    }
}
