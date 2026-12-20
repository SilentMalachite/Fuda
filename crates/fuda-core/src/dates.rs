//! 時計トレイト（`Clock`）と日付・時刻の文字列変換および画面表示用の言葉（SPEC §6.6, §8.3）。
//!
//! コア層では `chrono::Local::now()` を直接呼ばず、必ず [`Clock`] を受け取る。

use chrono::{Datelike, Local, NaiveDate, NaiveDateTime, NaiveTime, TimeDelta, Timelike, Utc};

use crate::error::{CoreError, CoreResult};
use crate::model::{Weekday, is_valid_time_hhmm};

/// 「今日」「いま」を提供する時計トレイト。
///
/// テストでは [`FixedClock`]、開発時の時刻ずらしでは [`OffsetClock`] へ差し替える。
pub trait Clock {
    /// 利用者の地域時計における現在日時。
    fn now_local(&self) -> NaiveDateTime;

    /// 記録用（`created_at` / `updated_at` 等）の UTC Unix ミリ秒。
    fn now_utc_ms(&self) -> i64;

    /// 利用者の地域時計における今日の日付。
    fn today(&self) -> NaiveDate {
        self.now_local().date()
    }

    /// 利用者の地域時計における現在時刻。
    fn now_time(&self) -> NaiveTime {
        self.now_local().time()
    }

    /// 今日の日付を `'YYYY-MM-DD'` 形式で返す。
    fn today_str(&self) -> String {
        format_date_iso(self.today())
    }

    /// 現在日時を `'YYYY-MM-DD HH:MM'` 形式で返す。
    fn now_minute_str(&self) -> String {
        format_datetime_minute(self.now_local())
    }
}

/// 実際の OS 時計を使う本番用 [`Clock`]。
#[derive(Debug, Default, Clone, Copy)]
pub struct SystemClock;

impl Clock for SystemClock {
    fn now_local(&self) -> NaiveDateTime {
        Local::now().naive_local()
    }

    fn now_utc_ms(&self) -> i64 {
        Utc::now().timestamp_millis()
    }
}

/// テスト用の固定・手動進行可能な [`Clock`]。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FixedClock {
    local: NaiveDateTime,
    utc_ms: i64,
}

impl FixedClock {
    /// 地域日時と UTC ミリ秒を明示指定して作る。
    pub const fn new(local: NaiveDateTime, utc_ms: i64) -> Self {
        Self { local, utc_ms }
    }

    /// 地域日時から作る（UTC ミリ秒は同じ日時を UTC として換算した値を使う）。
    pub fn from_local(local: NaiveDateTime) -> Self {
        Self {
            local,
            utc_ms: local.and_utc().timestamp_millis(),
        }
    }

    /// `'YYYY-MM-DD HH:MM'` または `'YYYY-MM-DD HH:MM:SS'` 形式から作る。
    pub fn parse_local(s: &str) -> CoreResult<Self> {
        let local = if s.len() == 16 {
            parse_datetime_minute(s)?
        } else {
            NaiveDateTime::parse_from_str(s, "%Y-%m-%d %H:%M:%S").map_err(|_| {
                CoreError::InvalidValue {
                    field: "datetime",
                    reason: format!(
                        "日時は YYYY-MM-DD HH:MM または YYYY-MM-DD HH:MM:SS 形式である必要があります: {s}"
                    ),
                }
            })?
        };
        Ok(Self::from_local(local))
    }

    /// 指定した分数だけ時計を進める（負数なら戻す）。
    pub fn advance_minutes(&mut self, minutes: i64) {
        self.local += TimeDelta::minutes(minutes);
        self.utc_ms = self.utc_ms.saturating_add(minutes.saturating_mul(60_000));
    }

    /// 指定した日数だけ時計を進める（負数なら戻す）。
    pub fn advance_days(&mut self, days: i64) {
        self.local += TimeDelta::days(days);
        self.utc_ms = self.utc_ms.saturating_add(days.saturating_mul(86_400_000));
    }
}

impl Clock for FixedClock {
    fn now_local(&self) -> NaiveDateTime {
        self.local
    }

    fn now_utc_ms(&self) -> i64 {
        self.utc_ms
    }
}

/// 開発時の `FUDA_FAKE_NOW` 用に、指定日時から実時間に合わせて進む [`Clock`]。
#[derive(Debug, Clone, Copy)]
pub struct OffsetClock {
    offset: TimeDelta,
}

impl OffsetClock {
    /// 現在の地域時計と `fake_now` の差分を保持する時計を作る。
    pub fn from_fake_now(fake_now: NaiveDateTime) -> Self {
        let real_now = Local::now().naive_local();
        Self {
            offset: fake_now.signed_duration_since(real_now),
        }
    }

    /// `'YYYY-MM-DD HH:MM'` 形式の文字列から作る（`FUDA_FAKE_NOW` 向け）。
    pub fn parse_fake_now(s: &str) -> CoreResult<Self> {
        let fake_now = parse_datetime_minute(s)?;
        Ok(Self::from_fake_now(fake_now))
    }
}

impl Clock for OffsetClock {
    fn now_local(&self) -> NaiveDateTime {
        Local::now().naive_local() + self.offset
    }

    fn now_utc_ms(&self) -> i64 {
        (Utc::now() + self.offset).timestamp_millis()
    }
}

/// `chrono::Weekday` を fuda の [`Weekday`]（1=月 … 7=日）へ変換する。
pub const fn weekday_from_chrono(weekday: chrono::Weekday) -> Weekday {
    match weekday {
        chrono::Weekday::Mon => Weekday::Mon,
        chrono::Weekday::Tue => Weekday::Tue,
        chrono::Weekday::Wed => Weekday::Wed,
        chrono::Weekday::Thu => Weekday::Thu,
        chrono::Weekday::Fri => Weekday::Fri,
        chrono::Weekday::Sat => Weekday::Sat,
        chrono::Weekday::Sun => Weekday::Sun,
    }
}

/// 日付の日本語 1 文字曜日（`"月"`〜`"日"`）を返す。
pub fn weekday_ja_short(date: NaiveDate) -> &'static str {
    weekday_from_chrono(date.weekday()).label_ja_short()
}

/// 厳密な `'YYYY-MM-DD'` 形式（10 文字・実在日）をパースする（SPEC §8.3）。
pub fn parse_date_iso(s: &str) -> CoreResult<NaiveDate> {
    let bytes = s.as_bytes();
    let valid_shape = bytes.len() == 10
        && bytes[4] == b'-'
        && bytes[7] == b'-'
        && bytes[0..4].iter().all(u8::is_ascii_digit)
        && bytes[5..7].iter().all(u8::is_ascii_digit)
        && bytes[8..10].iter().all(u8::is_ascii_digit);

    if !valid_shape {
        return Err(CoreError::InvalidValue {
            field: "date",
            reason: format!("日付は YYYY-MM-DD 形式である必要があります: {s}"),
        });
    }

    NaiveDate::parse_from_str(s, "%Y-%m-%d").map_err(|_| CoreError::InvalidValue {
        field: "date",
        reason: format!("存在しない日付です: {s}"),
    })
}

/// 日付を DB 格納用の `'YYYY-MM-DD'` 文字列へ整形する。
pub fn format_date_iso(date: NaiveDate) -> String {
    format!("{:04}-{:02}-{:02}", date.year(), date.month(), date.day())
}

/// 厳密な `'HH:MM'` 形式（`00:00`〜`23:59`）をパースする（SPEC §8.3）。
pub fn parse_time_hhmm(s: &str) -> CoreResult<NaiveTime> {
    if !is_valid_time_hhmm(s) {
        return Err(CoreError::InvalidValue {
            field: "time",
            reason: format!("時刻は HH:MM（00:00〜23:59）形式である必要があります: {s}"),
        });
    }
    let bytes = s.as_bytes();
    let hour = u32::from((bytes[0] - b'0') * 10 + (bytes[1] - b'0'));
    let minute = u32::from((bytes[3] - b'0') * 10 + (bytes[4] - b'0'));
    NaiveTime::from_hms_opt(hour, minute, 0).ok_or_else(|| CoreError::InvalidValue {
        field: "time",
        reason: format!("不正な時刻です: {s}"),
    })
}

/// 時刻を DB 格納用の `'HH:MM'` 文字列へ整形する。
pub fn format_time_hhmm(time: NaiveTime) -> String {
    format!("{:02}:{:02}", time.hour(), time.minute())
}

/// 厳密な `'YYYY-MM-DD HH:MM'` 形式（16 文字）をパースする（SPEC §8.3）。
pub fn parse_datetime_minute(s: &str) -> CoreResult<NaiveDateTime> {
    let bytes = s.as_bytes();
    if bytes.len() != 16 || bytes[10] != b' ' {
        return Err(CoreError::InvalidValue {
            field: "datetime",
            reason: format!("日時は YYYY-MM-DD HH:MM 形式である必要があります: {s}"),
        });
    }
    let date = parse_date_iso(&s[0..10])?;
    let time = parse_time_hhmm(&s[11..16])?;
    Ok(NaiveDateTime::new(date, time))
}

/// 日時を DB 格納用の `'YYYY-MM-DD HH:MM'` 文字列へ整形する。
pub fn format_datetime_minute(dt: NaiveDateTime) -> String {
    format!(
        "{} {}",
        format_date_iso(dt.date()),
        format_time_hhmm(dt.time())
    )
}

/// 画面に出す日付の言葉を作る（SPEC §6.6）。
///
/// - 今日 → `"今日"`
/// - 明日 → `"明日"`
/// - 昨日 → `"昨日"`
/// - 今年（`today` と同じ年）→ `"11月25日（水）"`
/// - 別の年 → `"2027年1月5日（火）"`
pub fn format_date_relative(date: NaiveDate, today: NaiveDate) -> String {
    let diff = date.signed_duration_since(today).num_days();
    match diff {
        0 => "今日".to_owned(),
        1 => "明日".to_owned(),
        -1 => "昨日".to_owned(),
        _ => format_date_absolute(date, today.year()),
    }
}

/// 相対表記に言い換えず、月日（別年なら年付き）と曜日で整形する（SPEC §5.8, §6.6）。
///
/// - `reference_year` と同じ年: `"11月25日（水）"`
/// - 別の年: `"2027年1月5日（火）"`
pub fn format_date_absolute(date: NaiveDate, reference_year: i32) -> String {
    let w = weekday_ja_short(date);
    if date.year() == reference_year {
        format!("{}月{}日（{w}）", date.month(), date.day())
    } else {
        format!("{}年{}月{}日（{w}）", date.year(), date.month(), date.day())
    }
}

/// 月内の日と曜日を整形する（予定 1 週間表示の行見出し、SPEC §5.4, §7.6: `"19日（木）"`）。
pub fn format_day_in_month(date: NaiveDate) -> String {
    format!("{}日（{}）", date.day(), weekday_ja_short(date))
}

/// 予定画面の上の段に出す期間表示を整形する（SPEC §5.4）。
///
/// - 単日: `"2026年11月19日（木）"`
/// - 同年同月: `"2026年11月16日（月）〜22日（日）"`
/// - 同年異月: `"2026年11月30日（月）〜12月6日（日）"`
/// - 異年: `"2026年12月28日（月）〜2027年1月3日（日）"`
pub fn format_date_range(start: NaiveDate, end: NaiveDate) -> String {
    let start_full = format!(
        "{}年{}月{}日（{}）",
        start.year(),
        start.month(),
        start.day(),
        weekday_ja_short(start)
    );
    if start == end {
        return start_full;
    }

    let end_w = weekday_ja_short(end);
    if start.year() == end.year() && start.month() == end.month() {
        format!("{start_full}〜{}日（{end_w}）", end.day())
    } else if start.year() == end.year() {
        format!("{start_full}〜{}月{}日（{end_w}）", end.month(), end.day())
    } else {
        format!(
            "{start_full}〜{}年{}月{}日（{end_w}）",
            end.year(),
            end.month(),
            end.day()
        )
    }
}

/// カード一覧向けの日時表示（`when_text`）を整形する（SPEC §5.3, §9.4）。
///
/// 例: `"今日"`, `"今日 14:00"`, `"明日 10:00〜11:00"`, `"11月25日（水）"`
pub fn format_when_text(
    date: NaiveDate,
    start_time: Option<&str>,
    end_time: Option<&str>,
    today: NaiveDate,
) -> String {
    let date_label = format_date_relative(date, today);
    match (start_time, end_time) {
        (Some(start), Some(end)) => format!("{date_label} {start}〜{end}"),
        (Some(start), None) => format!("{date_label} {start}"),
        (None, _) => date_label,
    }
}

/// 「来週の月曜」ボタン用の日付を計算する（SPEC §5.8）。
///
/// ISO 週基準で `today` より後の最も近い月曜日を返す（今日が月曜なら 7 日後、日曜なら 1 日後）。
pub fn next_monday(today: NaiveDate) -> NaiveDate {
    let days_from_mon = i64::from(today.weekday().num_days_from_monday());
    let delta = 7 - days_from_mon;
    today + TimeDelta::days(delta)
}

/// 指定日を含む週の開始日を返す（月曜始まりまたは日曜始まり、SPEC §5.4）。
pub fn week_start_date(date: NaiveDate, start_on_sunday: bool) -> NaiveDate {
    let offset = if start_on_sunday {
        i64::from(date.weekday().num_days_from_sunday())
    } else {
        i64::from(date.weekday().num_days_from_monday())
    };
    date - TimeDelta::days(offset)
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;

    #[test]
    fn format_date_relative_matches_spec_6_6() {
        let today = parse_date_iso("2026-11-19").unwrap(); // 木曜

        assert_eq!(format_date_relative(today, today), "今日");
        assert_eq!(
            format_date_relative(parse_date_iso("2026-11-20").unwrap(), today),
            "明日"
        );
        assert_eq!(
            format_date_relative(parse_date_iso("2026-11-18").unwrap(), today),
            "昨日"
        );
        assert_eq!(
            format_date_relative(parse_date_iso("2026-11-25").unwrap(), today),
            "11月25日（水）"
        );
        assert_eq!(
            format_date_relative(parse_date_iso("2027-01-05").unwrap(), today),
            "2027年1月5日（火）"
        );
        assert_eq!(
            format_date_relative(parse_date_iso("2025-12-31").unwrap(), today),
            "2025年12月31日（水）"
        );

        // 年またぎの「明日」「昨日」も正しく相対表記になる
        let dec31 = parse_date_iso("2026-12-31").unwrap();
        let jan01 = parse_date_iso("2027-01-01").unwrap();
        assert_eq!(format_date_relative(jan01, dec31), "明日");
        assert_eq!(format_date_relative(dec31, jan01), "昨日");
    }

    #[test]
    fn format_date_range_and_day_labels() {
        let d1 = parse_date_iso("2026-11-16").unwrap(); // 月
        let d2 = parse_date_iso("2026-11-22").unwrap(); // 日
        assert_eq!(
            format_date_range(d1, d2),
            "2026年11月16日（月）〜22日（日）"
        );

        // 同年・月またぎ
        let m1 = parse_date_iso("2026-11-30").unwrap();
        let m2 = parse_date_iso("2026-12-06").unwrap();
        assert_eq!(
            format_date_range(m1, m2),
            "2026年11月30日（月）〜12月6日（日）"
        );

        // 年またぎ
        let y1 = parse_date_iso("2026-12-28").unwrap();
        let y2 = parse_date_iso("2027-01-03").unwrap();
        assert_eq!(
            format_date_range(y1, y2),
            "2026年12月28日（月）〜2027年1月3日（日）"
        );

        // 単日
        let single = parse_date_iso("2026-11-19").unwrap();
        assert_eq!(format_date_range(single, single), "2026年11月19日（木）");
        assert_eq!(format_day_in_month(single), "19日（木）");
    }

    #[test]
    fn format_when_text_handles_all_combinations() {
        let today = parse_date_iso("2026-11-19").unwrap();
        let future = parse_date_iso("2026-11-25").unwrap();

        assert_eq!(format_when_text(today, None, None, today), "今日");
        assert_eq!(
            format_when_text(today, Some("14:00"), None, today),
            "今日 14:00"
        );
        assert_eq!(
            format_when_text(today, Some("10:00"), Some("11:00"), today),
            "今日 10:00〜11:00"
        );
        assert_eq!(
            format_when_text(future, None, None, today),
            "11月25日（水）"
        );
    }

    #[test]
    fn iso_date_time_and_datetime_strict_parsing() {
        let d = parse_date_iso("2026-02-28").unwrap();
        assert_eq!(format_date_iso(d), "2026-02-28");
        assert!(parse_date_iso("2026-2-28").is_err());
        assert!(parse_date_iso("2026-02-29").is_err()); // 平年
        assert!(parse_date_iso("2024-02-29").is_ok()); // うるう年

        let t = parse_time_hhmm("09:30").unwrap();
        assert_eq!(format_time_hhmm(t), "09:30");
        assert!(parse_time_hhmm("9:30").is_err());
        assert!(parse_time_hhmm("24:00").is_err());

        let dt = parse_datetime_minute("2026-11-19 09:29").unwrap();
        assert_eq!(format_datetime_minute(dt), "2026-11-19 09:29");
        assert!(parse_datetime_minute("2026-11-19T09:29").is_err());
        assert!(parse_datetime_minute("2026-11-19 24:00").is_err());
    }

    #[test]
    fn fixed_clock_and_week_calculations() {
        let mut clock = FixedClock::parse_local("2026-11-19 09:29").unwrap();
        assert_eq!(clock.today_str(), "2026-11-19");
        assert_eq!(clock.now_minute_str(), "2026-11-19 09:29");

        let before_ms = clock.now_utc_ms();
        clock.advance_minutes(31);
        assert_eq!(clock.now_minute_str(), "2026-11-19 10:00");
        assert_eq!(clock.now_utc_ms() - before_ms, 31 * 60_000);

        clock.advance_days(1);
        assert_eq!(clock.today_str(), "2026-11-20");

        // next_monday
        assert_eq!(
            next_monday(parse_date_iso("2026-11-16").unwrap()), // 月曜
            parse_date_iso("2026-11-23").unwrap()
        );
        assert_eq!(
            next_monday(parse_date_iso("2026-11-19").unwrap()), // 木曜
            parse_date_iso("2026-11-23").unwrap()
        );
        assert_eq!(
            next_monday(parse_date_iso("2026-11-22").unwrap()), // 日曜
            parse_date_iso("2026-11-23").unwrap()
        );

        // week_start_date（2026-11-19 は木曜）
        let thu = parse_date_iso("2026-11-19").unwrap();
        assert_eq!(
            week_start_date(thu, false),
            parse_date_iso("2026-11-16").unwrap()
        );
        assert_eq!(
            week_start_date(thu, true),
            parse_date_iso("2026-11-15").unwrap()
        );
        // 日曜自身（2026-11-22）
        let sun = parse_date_iso("2026-11-22").unwrap();
        assert_eq!(
            week_start_date(sun, false),
            parse_date_iso("2026-11-16").unwrap()
        );
        assert_eq!(
            week_start_date(sun, true),
            parse_date_iso("2026-11-22").unwrap()
        );
    }
}
