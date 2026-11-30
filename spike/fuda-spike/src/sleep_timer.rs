//! Phase 0-11: スリープ復帰時の `slint::Timer` 挙動確認モジュール。
//!
//! Slint 1.19.0（`i-slint-core/timers.rs`）と `std::time::Instant` / 壁時計の組み合わせについて、
//! 以下を計測・確認する:
//! - スリープ中に未発火だった回が復帰時にまとめて連打（バースト）されないか
//! - スリープ中に停止する単調時計（macOS `CLOCK_UPTIME_RAW` 等）と壁時計（`SystemTime`）の乖離
//! - 復帰から次の `slint::Timer` 発火までの実測遅延と、OS スリープ復帰通知（macOS `NSWorkspaceDidWakeNotification`）の連動
//! - SPEC §8.8（`last_checked_at` 差分でスリープ判定し、「閉じているあいだの知らせ」を過去24時間分・1回だけ出す）

use std::collections::VecDeque;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

/// 観測ログの最大保持件数
const MAX_SLEEP_LOGS: usize = 14;
/// 予約済み仮想知らせの最大保持件数
const MAX_SCHEDULED_REMINDERS: usize = 16;
/// SPEC §5.9 / §8.8: 閉じているあいだの知らせを出す最大過去時間（24時間）
pub const MISSED_WINDOW_SECS: i64 = 24 * 60 * 60;

/// 現在の UNIX エポック秒（壁時計）を返す
pub fn current_unix_secs() -> i64 {
    current_unix_ms() / 1000
}

/// 現在の UNIX エポックミリ秒（壁時計）を返す
pub fn current_unix_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| i64::try_from(d.as_millis()).unwrap_or(i64::MAX))
        .unwrap_or(0)
}

/// 確認用 `slint::Timer` の定期チェック間隔
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SleepTimerInterval {
    /// 5秒（実機スリープ確認で遅延・連打をすぐ観察する既定値）
    Sec5,
    /// 10秒
    Sec10,
    /// 30秒（本番の SPEC §5.9 / §9.5 と同じ間隔）
    Sec30,
}

impl SleepTimerInterval {
    /// UI 側のインデックスから変換する
    pub const fn from_index(index: i32) -> Option<Self> {
        match index {
            0 => Some(Self::Sec5),
            1 => Some(Self::Sec10),
            2 => Some(Self::Sec30),
            _ => None,
        }
    }

    /// UI 側のインデックスへ変換する
    pub const fn to_index(self) -> i32 {
        match self {
            Self::Sec5 => 0,
            Self::Sec10 => 1,
            Self::Sec30 => 2,
        }
    }

    /// タイマー周期（`Duration`）を返す
    pub const fn duration(self) -> Duration {
        match self {
            Self::Sec5 => Duration::from_secs(5),
            Self::Sec10 => Duration::from_secs(10),
            Self::Sec30 => Duration::from_secs(30),
        }
    }

    /// タイマー周期（ミリ秒）を返す
    pub const fn millis(self) -> i64 {
        match self {
            Self::Sec5 => 5_000,
            Self::Sec10 => 10_000,
            Self::Sec30 => 30_000,
        }
    }

    /// 表示用の日本語ラベルを返す
    pub const fn label(self) -> &'static str {
        match self {
            Self::Sec5 => "5秒（確認用）",
            Self::Sec10 => "10秒",
            Self::Sec30 => "30秒（本番と同じ）",
        }
    }
}

/// SPEC §8.8 のスリープ判定しきい値モード
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SleepThresholdMode {
    /// 15秒（短い実機スリープですぐ再現確認するための設定）
    Short15s,
    /// 120秒＝2分（SPEC §8.8 の本番基準）
    Spec120s,
}

impl SleepThresholdMode {
    /// UI 側のインデックスから変換する
    pub const fn from_index(index: i32) -> Option<Self> {
        match index {
            0 => Some(Self::Short15s),
            1 => Some(Self::Spec120s),
            _ => None,
        }
    }

    /// UI 側のインデックスへ変換する
    pub const fn to_index(self) -> i32 {
        match self {
            Self::Short15s => 0,
            Self::Spec120s => 1,
        }
    }

    /// スリープ判定しきい値（秒）を返す
    pub const fn secs(self) -> i64 {
        match self {
            Self::Short15s => 15,
            Self::Spec120s => 120,
        }
    }

    /// 表示用の日本語ラベルを返す
    pub const fn label(self) -> &'static str {
        match self {
            Self::Short15s => "15秒（短時間確認用）",
            Self::Spec120s => "2分（SPEC §8.8 本番基準）",
        }
    }
}

/// OS から受け取るスリープ／復帰通知の種別
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WakeNotificationKind {
    WillSleep,
    DidWake,
}

impl WakeNotificationKind {
    /// Slint コールバック受け渡し用の整数コードから変換する
    pub const fn from_code(code: i32) -> Option<Self> {
        match code {
            0 => Some(Self::WillSleep),
            1 => Some(Self::DidWake),
            _ => None,
        }
    }

    /// Slint コールバック受け渡し用の整数コードを返す
    pub const fn to_code(self) -> i32 {
        match self {
            Self::WillSleep => 0,
            Self::DidWake => 1,
        }
    }

    /// 表示用の日本語ラベルを返す
    pub const fn label(self) -> &'static str {
        match self {
            Self::WillSleep => "OS スリープ開始（WillSleep）",
            Self::DidWake => "OS スリープ復帰（DidWake）",
        }
    }
}

/// スリープ跨ぎ検証用の仮想知らせ
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScheduledSleepReminder {
    pub id: i32,
    pub title: String,
    pub fire_at_unix_secs: i64,
    pub is_triggered: bool,
    pub skipped_too_old: bool,
}

/// 判定結果として UI へ出す知らせ内容
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TriggeredSleepNotice {
    pub header_text: String,
    pub title: String,
    pub detail_text: String,
    pub is_missed: bool,
}

/// 定期チェックまたは復帰即時チェックの 1 回分の結果
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SleepCheckOutcome {
    pub tick_log: String,
    pub sleep_detected: bool,
    pub burst_detected: bool,
    pub triggered_notices: Vec<TriggeredSleepNotice>,
}

/// RefCell 借用解放後に Slint 側へ反映するためのスナップショット
#[derive(Debug, Clone)]
pub struct SleepTimerViewSnapshot {
    pub running: bool,
    pub interval: SleepTimerInterval,
    pub threshold_mode: SleepThresholdMode,
    pub immediate_check_on_wake: bool,
    pub supports_os_wake_notification: bool,
    pub os_wake_observer_summary: String,
    pub tick_count: i32,
    pub sleep_detected_count: i32,
    pub burst_count: i32,
    pub os_sleep_event_count: i32,
    pub os_wake_event_count: i32,
    pub missed_notice_count: i32,
    pub normal_notice_count: i32,
    pub last_tick_metrics_text: String,
    pub wake_delay_summary_text: String,
    pub scheduled_reminders_text: String,
    pub pending_message: String,
    pub log_text: String,
}

/// Phase 0-11 のスリープ復帰挙動を観測・検証する状態
#[derive(Debug)]
pub struct SleepTimerSpikeState {
    running: bool,
    interval: SleepTimerInterval,
    threshold_mode: SleepThresholdMode,
    immediate_check_on_wake: bool,
    os_wake_observer_summary: String,
    started_wall_secs: i64,
    last_checked_wall_ms: i64,
    last_checked_mono: Instant,
    last_raw_tick_wall_ms: Option<i64>,
    ignore_next_burst_check: bool,
    last_will_sleep_wall_ms: Option<i64>,
    last_did_wake_wall_ms: Option<i64>,
    awaiting_first_tick_after_wake: bool,
    next_reminder_id: i32,
    reminders: Vec<ScheduledSleepReminder>,
    tick_count: i32,
    sleep_detected_count: i32,
    burst_count: i32,
    os_sleep_event_count: i32,
    os_wake_event_count: i32,
    missed_notice_count: i32,
    normal_notice_count: i32,
    last_tick_metrics_text: String,
    wake_delay_summary_text: String,
    pending_message: String,
    seq: usize,
    logs: VecDeque<String>,
}

impl SleepTimerSpikeState {
    /// 現在時刻を用いて初期状態を生成する
    pub fn new(os_wake_observer_summary: impl Into<String>) -> Self {
        Self::new_at(os_wake_observer_summary, current_unix_ms(), Instant::now())
    }

    /// テスト用に基準時刻を指定して初期状態を生成する
    pub fn new_at(
        os_wake_observer_summary: impl Into<String>,
        now_wall_ms: i64,
        now_mono: Instant,
    ) -> Self {
        Self {
            running: true,
            interval: SleepTimerInterval::Sec5,
            threshold_mode: SleepThresholdMode::Short15s,
            immediate_check_on_wake: false,
            os_wake_observer_summary: os_wake_observer_summary.into(),
            started_wall_secs: now_wall_ms / 1000,
            last_checked_wall_ms: now_wall_ms,
            last_checked_mono: now_mono,
            last_raw_tick_wall_ms: None,
            ignore_next_burst_check: true,
            last_will_sleep_wall_ms: None,
            last_did_wake_wall_ms: None,
            awaiting_first_tick_after_wake: false,
            next_reminder_id: 1,
            reminders: Vec::new(),
            tick_count: 0,
            sleep_detected_count: 0,
            burst_count: 0,
            os_sleep_event_count: 0,
            os_wake_event_count: 0,
            missed_notice_count: 0,
            normal_notice_count: 0,
            last_tick_metrics_text: "まだタイマーが発火していません（起動直後の待機中）"
                .to_string(),
            wake_delay_summary_text: "まだスリープ復帰を観測していません".to_string(),
            pending_message: String::new(),
            seq: 0,
            logs: VecDeque::new(),
        }
    }

    fn push_log(&mut self, msg: impl FnOnce(usize) -> String) -> String {
        self.seq = self.seq.saturating_add(1);
        let line = msg(self.seq);
        self.logs.push_front(line.clone());
        self.logs.truncate(MAX_SLEEP_LOGS);
        line
    }

    /// タイマー周期を切り替える
    pub fn set_interval(&mut self, interval: SleepTimerInterval) -> String {
        self.interval = interval;
        self.ignore_next_burst_check = true;
        self.push_log(|seq| format!("#{seq} 確認周期を変更: {}", interval.label()))
    }

    /// スリープ判定しきい値を切り替える
    pub fn set_threshold_mode(&mut self, mode: SleepThresholdMode) -> String {
        self.threshold_mode = mode;
        self.push_log(|seq| format!("#{seq} スリープ判定しきい値を変更: {}", mode.label()))
    }

    /// 確認用タイマーの実行状態を更新する
    pub fn set_running(&mut self, running: bool) -> String {
        self.running = running;
        self.ignore_next_burst_check = true;
        if running {
            self.last_checked_wall_ms = current_unix_ms();
            self.last_checked_mono = Instant::now();
        }
        let state_label = if running { "再開" } else { "一時停止" };
        self.push_log(|seq| format!("#{seq} slint::Timer を{state_label}"))
    }

    /// OS 復帰通知受信時の即時チェック有無を切り替える
    pub fn toggle_immediate_check_on_wake(&mut self) -> (bool, String) {
        self.immediate_check_on_wake = !self.immediate_check_on_wake;
        let label = if self.immediate_check_on_wake {
            "オン（OS復帰通知で即チェック）"
        } else {
            "オフ（slint::Timer 単体の復帰挙動を観測）"
        };
        let log = self.push_log(|seq| format!("#{seq} 復帰時即時チェックを{label}へ変更"));
        (self.immediate_check_on_wake, log)
    }

    /// 現在時刻から `delay_secs` 秒後に確認用の仮想知らせを予約する
    pub fn schedule_test_reminder_in(&mut self, delay_secs: i64) -> String {
        self.schedule_test_reminder_at(delay_secs, current_unix_ms())
    }

    /// テスト用時刻基準で `delay_secs` 秒後に仮想知らせを予約する
    pub fn schedule_test_reminder_at(&mut self, delay_secs: i64, now_wall_ms: i64) -> String {
        let now_secs = now_wall_ms / 1000;
        let id = self.next_reminder_id;
        self.next_reminder_id = self.next_reminder_id.saturating_add(1);
        let fire_at_unix_secs = now_secs.saturating_add(delay_secs);
        let title = format!("スリープ確認の予定 #{id}");
        self.reminders.insert(
            0,
            ScheduledSleepReminder {
                id,
                title: title.clone(),
                fire_at_unix_secs,
                is_triggered: false,
                skipped_too_old: false,
            },
        );
        self.reminders.truncate(MAX_SCHEDULED_REMINDERS);
        self.pending_message = format!(
            "「{title}」を {delay_secs} 秒後に予約しました（このままスリープすると復帰後に判定されます）。"
        );
        self.push_log(|seq| format!("#{seq} 仮想知らせを予約: 「{title}」（+{delay_secs}秒後）"))
    }

    /// 確認用の仮想知らせ（過去時刻指定可）を直接追加する
    pub fn push_reminder_for_test(
        &mut self,
        title: impl Into<String>,
        fire_at_unix_secs: i64,
    ) -> i32 {
        let id = self.next_reminder_id;
        self.next_reminder_id = self.next_reminder_id.saturating_add(1);
        self.reminders.insert(
            0,
            ScheduledSleepReminder {
                id,
                title: title.into(),
                fire_at_unix_secs,
                is_triggered: false,
                skipped_too_old: false,
            },
        );
        self.reminders.truncate(MAX_SCHEDULED_REMINDERS);
        id
    }

    /// `slint::Timer` の定期発火を現在時刻で記録・評価する
    pub fn on_timer_tick(&mut self) -> SleepCheckOutcome {
        self.on_timer_tick_at(current_unix_ms(), Instant::now())
    }

    /// テスト用に時刻を差し替えて `slint::Timer` の発火を評価する
    pub fn on_timer_tick_at(&mut self, now_wall_ms: i64, now_mono: Instant) -> SleepCheckOutcome {
        self.tick_count = self.tick_count.saturating_add(1);

        let wall_delta_ms = now_wall_ms.saturating_sub(self.last_checked_wall_ms).max(0);
        let mono_delta_ms = i64::try_from(
            now_mono
                .saturating_duration_since(self.last_checked_mono)
                .as_millis(),
        )
        .unwrap_or(i64::MAX);
        let clock_gap_ms = wall_delta_ms.saturating_sub(mono_delta_ms);

        let raw_delta_ms = self
            .last_raw_tick_wall_ms
            .map(|prev| now_wall_ms.saturating_sub(prev).max(0));
        let half_interval_ms = self.interval.millis() / 2;
        let burst_detected = !self.ignore_next_burst_check
            && raw_delta_ms.is_some_and(|delta| delta < half_interval_ms);
        self.ignore_next_burst_check = false;
        self.last_raw_tick_wall_ms = Some(now_wall_ms);

        if burst_detected {
            self.burst_count = self.burst_count.saturating_add(1);
        }

        let threshold_secs = self.threshold_mode.secs();
        let sleep_detected = wall_delta_ms > threshold_secs.saturating_mul(1000);
        if sleep_detected {
            self.sleep_detected_count = self.sleep_detected_count.saturating_add(1);
        }

        if self.awaiting_first_tick_after_wake {
            self.awaiting_first_tick_after_wake = false;
            if let Some(wake_ms) = self.last_did_wake_wall_ms {
                let wake_to_tick_ms = now_wall_ms.saturating_sub(wake_ms).max(0);
                let sleep_duration_note = self
                    .last_will_sleep_wall_ms
                    .map(|sleep_ms| {
                        let slept_secs = wake_ms.saturating_sub(sleep_ms).max(0) / 1000;
                        format!("（実測スリープ約 {slept_secs} 秒）")
                    })
                    .unwrap_or_default();
                let burst_note = if self.burst_count == 0 {
                    "連打なし（1回だけ発火）"
                } else {
                    "短間隔の連続発火を観測"
                };
                self.wake_delay_summary_text = format!(
                    "OS復帰から次回の slint::Timer 発火まで {:.2} 秒（{wake_to_tick_ms} ms）{sleep_duration_note}／{burst_note}",
                    wake_to_tick_ms as f64 / 1000.0
                );
            }
        }

        let triggered_notices =
            self.evaluate_due_reminders(now_wall_ms, sleep_detected, threshold_secs);

        let kind_label = if burst_detected {
            "短間隔発火（連打疑い）"
        } else if sleep_detected {
            "スリープ復帰を壁時計差分で検知"
        } else {
            "通常周期"
        };
        self.last_tick_metrics_text = format!(
            "判定: {kind_label} ／ 壁時計経過 {:.2} 秒 vs 単調時計(Instant) {:.2} 秒（乖離 {:.2} 秒）",
            wall_delta_ms as f64 / 1000.0,
            mono_delta_ms as f64 / 1000.0,
            clock_gap_ms as f64 / 1000.0,
        );

        self.last_checked_wall_ms = now_wall_ms;
        self.last_checked_mono = now_mono;

        if sleep_detected {
            self.pending_message = format!(
                "スリープ復帰を検知しました（壁時計経過 {:.1} 秒、単調時計との乖離 {:.1} 秒、連打 {} 回）。",
                wall_delta_ms as f64 / 1000.0,
                clock_gap_ms as f64 / 1000.0,
                self.burst_count
            );
        }

        let tick_no = self.tick_count;
        let notice_count = triggered_notices.len();
        let tick_log = self.push_log(|seq| {
            format!(
                "#{seq} [Timer #{tick_no}] {kind_label} (wall={:.2}s, mono={:.2}s, gap={:.2}s, 発火={notice_count}件)",
                wall_delta_ms as f64 / 1000.0,
                mono_delta_ms as f64 / 1000.0,
                clock_gap_ms as f64 / 1000.0,
            )
        });

        SleepCheckOutcome {
            tick_log,
            sleep_detected,
            burst_detected,
            triggered_notices,
        }
    }

    /// OS スリープ／復帰イベント受信時の処理（現在時刻）
    pub fn on_os_wake_event(&mut self, kind: WakeNotificationKind) -> SleepCheckOutcome {
        self.on_os_wake_event_at(kind, current_unix_ms(), Instant::now())
    }

    /// OS スリープ／復帰イベント受信時の処理（テスト用に時刻指定可）
    pub fn on_os_wake_event_at(
        &mut self,
        kind: WakeNotificationKind,
        now_wall_ms: i64,
        now_mono: Instant,
    ) -> SleepCheckOutcome {
        match kind {
            WakeNotificationKind::WillSleep => {
                self.os_sleep_event_count = self.os_sleep_event_count.saturating_add(1);
                self.last_will_sleep_wall_ms = Some(now_wall_ms);
                let tick_log = self.push_log(|seq| format!("#{seq} [OS通知] {}", kind.label()));
                SleepCheckOutcome {
                    tick_log,
                    sleep_detected: false,
                    burst_detected: false,
                    triggered_notices: Vec::new(),
                }
            }
            WakeNotificationKind::DidWake => {
                self.os_wake_event_count = self.os_wake_event_count.saturating_add(1);
                self.last_did_wake_wall_ms = Some(now_wall_ms);
                self.awaiting_first_tick_after_wake = true;
                self.wake_delay_summary_text =
                    "OS 復帰通知を受信しました。次の slint::Timer 発火までの遅延を計測中です..."
                        .to_string();

                if !self.immediate_check_on_wake {
                    let tick_log = self.push_log(|seq| {
                        format!(
                            "#{seq} [OS通知] {}（即時チェックはオフ、次の slint::Timer を待機中）",
                            kind.label()
                        )
                    });
                    return SleepCheckOutcome {
                        tick_log,
                        sleep_detected: false,
                        burst_detected: false,
                        triggered_notices: Vec::new(),
                    };
                }

                // 即時チェックがオンの場合は壁時計差分で判定・知らせ確認を直ちに実行する
                let wall_delta_ms = now_wall_ms.saturating_sub(self.last_checked_wall_ms).max(0);
                let mono_delta_ms = i64::try_from(
                    now_mono
                        .saturating_duration_since(self.last_checked_mono)
                        .as_millis(),
                )
                .unwrap_or(i64::MAX);
                let threshold_secs = self.threshold_mode.secs();
                let sleep_detected = wall_delta_ms > threshold_secs.saturating_mul(1000);
                if sleep_detected {
                    self.sleep_detected_count = self.sleep_detected_count.saturating_add(1);
                }
                let triggered_notices =
                    self.evaluate_due_reminders(now_wall_ms, sleep_detected, threshold_secs);

                self.last_checked_wall_ms = now_wall_ms;
                self.last_checked_mono = now_mono;
                self.ignore_next_burst_check = true;

                let notice_count = triggered_notices.len();
                let tick_log = self.push_log(|seq| {
                    format!(
                        "#{seq} [OS通知] {} -> 即時チェック完了 (wall={:.2}s, mono={:.2}s, 発火={notice_count}件)",
                        kind.label(),
                        wall_delta_ms as f64 / 1000.0,
                        mono_delta_ms as f64 / 1000.0,
                    )
                });
                SleepCheckOutcome {
                    tick_log,
                    sleep_detected,
                    burst_detected: false,
                    triggered_notices,
                }
            }
        }
    }

    /// 実機スリープなしで SPEC §8.8 の復帰判定と「閉じているあいだの知らせ」を模擬検証する
    pub fn simulate_sleep_recovery(&mut self, sleep_secs: i64) -> SleepCheckOutcome {
        let now_wall_ms = current_unix_ms();
        let now_mono = Instant::now();
        self.simulate_sleep_recovery_at(sleep_secs, now_wall_ms, now_mono)
    }

    /// テスト用に時刻指定で模擬スリープ復帰を実行する
    pub fn simulate_sleep_recovery_at(
        &mut self,
        sleep_secs: i64,
        now_wall_ms: i64,
        now_mono: Instant,
    ) -> SleepCheckOutcome {
        let now_secs = now_wall_ms / 1000;
        self.last_checked_wall_ms = now_wall_ms.saturating_sub(sleep_secs.saturating_mul(1000));
        self.last_checked_mono = now_mono;
        self.ignore_next_burst_check = true;
        let missed_at_secs = now_secs.saturating_sub((sleep_secs / 3).max(1));
        self.push_reminder_for_test("模擬スリープ中の予定", missed_at_secs);
        self.push_log(|seq| {
            format!("#{seq} 模擬スリープ({sleep_secs}秒)を再現し、復帰チェックを実行します")
        });
        self.on_timer_tick_at(now_wall_ms, now_mono)
    }

    /// 測定状態とログを初期化する
    pub fn reset(&mut self) -> String {
        let observer_summary = self.os_wake_observer_summary.clone();
        let interval = self.interval;
        let threshold_mode = self.threshold_mode;
        let immediate = self.immediate_check_on_wake;
        let running = self.running;
        *self = Self::new(observer_summary);
        self.interval = interval;
        self.threshold_mode = threshold_mode;
        self.immediate_check_on_wake = immediate;
        self.running = running;
        self.push_log(|seq| format!("#{seq} Phase 0-11 の計測状態とログを初期化しました"))
    }

    /// 予約中の仮想知らせを評価し、出すべき知らせを 1 回だけ取り出す
    fn evaluate_due_reminders(
        &mut self,
        now_wall_ms: i64,
        sleep_detected: bool,
        threshold_secs: i64,
    ) -> Vec<TriggeredSleepNotice> {
        let now_secs = now_wall_ms / 1000;
        let prev_checked_secs = self.last_checked_wall_ms / 1000;
        let cutoff_secs = now_secs.saturating_sub(MISSED_WINDOW_SECS);
        let mut triggered = Vec::new();

        for reminder in &mut self.reminders {
            if reminder.is_triggered || reminder.skipped_too_old {
                continue;
            }
            if reminder.fire_at_unix_secs > now_secs {
                continue;
            }
            // SPEC §5.9 / §8.8: 過去 24 時間を超えた古い知らせは出さない
            if reminder.fire_at_unix_secs < cutoff_secs {
                reminder.skipped_too_old = true;
                continue;
            }

            reminder.is_triggered = true;
            let delay_secs = now_secs.saturating_sub(reminder.fire_at_unix_secs);
            let slept_through = self.last_will_sleep_wall_ms.map_or_else(
                || reminder.fire_at_unix_secs >= prev_checked_secs && delay_secs >= 5,
                |sleep_ms| reminder.fire_at_unix_secs >= sleep_ms / 1000 && delay_secs >= 2,
            );
            let is_missed = sleep_detected
                && (reminder.fire_at_unix_secs <= now_secs.saturating_sub(threshold_secs)
                    || slept_through);

            let (header_text, detail_text) = if is_missed {
                self.missed_notice_count = self.missed_notice_count.saturating_add(1);
                (
                    "閉じているあいだの知らせ（スリープ復帰）".to_string(),
                    format!("予定時刻を約 {delay_secs} 秒過ぎて復帰後に 1 回だけ表示されました"),
                )
            } else {
                self.normal_notice_count = self.normal_notice_count.saturating_add(1);
                (
                    "時刻の知らせ（スリープ確認）".to_string(),
                    format!("ほぼ定刻（遅れ {delay_secs} 秒）で表示されました"),
                )
            };

            triggered.push(TriggeredSleepNotice {
                header_text,
                title: reminder.title.clone(),
                detail_text,
                is_missed,
            });
        }

        triggered
    }

    fn scheduled_reminders_summary(&self) -> String {
        if self.reminders.is_empty() {
            return "予約中の確認用知らせはありません（「確認用の知らせを予約」で30秒後に設定できます）".to_string();
        }
        let now_secs = current_unix_secs();
        let pending = self
            .reminders
            .iter()
            .filter(|r| !r.is_triggered && !r.skipped_too_old)
            .count();
        let triggered = self.reminders.iter().filter(|r| r.is_triggered).count();
        let skipped = self.reminders.iter().filter(|r| r.skipped_too_old).count();

        let details = self
            .reminders
            .iter()
            .take(4)
            .map(|r| {
                let status = if r.is_triggered {
                    "表示済み"
                } else if r.skipped_too_old {
                    "24時間超過で対象外"
                } else {
                    let rem = r.fire_at_unix_secs.saturating_sub(now_secs);
                    if rem > 0 {
                        return format!("{}（あと約{}秒）", r.title, rem);
                    }
                    "待機中"
                };
                format!("{}（{status}）", r.title)
            })
            .collect::<Vec<_>>()
            .join(" ／ ");

        format!("待機 {pending} 件・表示済み {triggered} 件・対象外 {skipped} 件: {details}")
    }

    /// UI へ反映するためのスナップショットを生成する
    pub fn snapshot(&self) -> SleepTimerViewSnapshot {
        let log_text = self.logs.iter().cloned().collect::<Vec<_>>().join("\n");
        let _ = self.started_wall_secs;
        SleepTimerViewSnapshot {
            running: self.running,
            interval: self.interval,
            threshold_mode: self.threshold_mode,
            immediate_check_on_wake: self.immediate_check_on_wake,
            supports_os_wake_notification: cfg!(target_os = "macos"),
            os_wake_observer_summary: self.os_wake_observer_summary.clone(),
            tick_count: self.tick_count,
            sleep_detected_count: self.sleep_detected_count,
            burst_count: self.burst_count,
            os_sleep_event_count: self.os_sleep_event_count,
            os_wake_event_count: self.os_wake_event_count,
            missed_notice_count: self.missed_notice_count,
            normal_notice_count: self.normal_notice_count,
            last_tick_metrics_text: self.last_tick_metrics_text.clone(),
            wake_delay_summary_text: self.wake_delay_summary_text.clone(),
            scheduled_reminders_text: self.scheduled_reminders_summary(),
            pending_message: self.pending_message.clone(),
            log_text,
        }
    }
}

/// OS のスリープ／復帰通知オブザーバを保持し、`Drop` で確実に解除するラッパー
pub struct OsSleepWakeObserver {
    #[cfg(target_os = "macos")]
    _inner: Option<macos_wake::MacosWakeObserver>,
}

impl OsSleepWakeObserver {
    /// OS 固有のスリープ／復帰通知オブザーバを登録する
    pub fn install(
        on_event: impl Fn(WakeNotificationKind) + Send + Sync + 'static,
    ) -> (Self, String) {
        #[cfg(target_os = "macos")]
        {
            match macos_wake::MacosWakeObserver::install(on_event) {
                Ok((observer, summary)) => (
                    Self {
                        _inner: Some(observer),
                    },
                    summary,
                ),
                Err(err) => (
                    Self { _inner: None },
                    format!(
                        "macOS NSWorkspace 復帰通知の登録に失敗（壁時計 last_checked_at 判定のみで動作）: {err}"
                    ),
                ),
            }
        }

        #[cfg(not(target_os = "macos"))]
        {
            let _ = on_event;
            (
                Self {},
                "この OS では slint::Timer（30秒ごと）＋壁時計 last_checked_at 差分でスリープ復帰を判定します"
                    .to_string(),
            )
        }
    }
}

#[cfg(target_os = "macos")]
mod macos_wake {
    use std::ptr::NonNull;
    use std::sync::Arc;

    use block2::RcBlock;
    use objc2::rc::Retained;
    use objc2::runtime::{AnyObject, ProtocolObject};
    use objc2_app_kit::{
        NSWorkspace, NSWorkspaceDidWakeNotification, NSWorkspaceWillSleepNotification,
    };
    use objc2_foundation::{NSNotification, NSObjectProtocol};

    use super::WakeNotificationKind;

    pub struct MacosWakeObserver {
        sleep_token: Retained<ProtocolObject<dyn NSObjectProtocol>>,
        wake_token: Retained<ProtocolObject<dyn NSObjectProtocol>>,
        // `NSNotificationCenter` は登録したブロックを保持するが、明示的に生存期間を明快にする
        _sleep_block: RcBlock<dyn Fn(NonNull<NSNotification>)>,
        _wake_block: RcBlock<dyn Fn(NonNull<NSNotification>)>,
    }

    impl MacosWakeObserver {
        pub fn install(
            on_event: impl Fn(WakeNotificationKind) + Send + Sync + 'static,
        ) -> anyhow::Result<(Self, String)> {
            let callback: Arc<dyn Fn(WakeNotificationKind) + Send + Sync> = Arc::new(on_event);
            let workspace = NSWorkspace::sharedWorkspace();
            let center = workspace.notificationCenter();

            let cb_sleep = Arc::clone(&callback);
            let sleep_block = RcBlock::new(move |_notif: NonNull<NSNotification>| {
                cb_sleep(WakeNotificationKind::WillSleep);
            });

            let cb_wake = Arc::clone(&callback);
            let wake_block = RcBlock::new(move |_notif: NonNull<NSNotification>| {
                cb_wake(WakeNotificationKind::DidWake);
            });

            // SAFETY: `NSWorkspace.notificationCenter` が発行するシステム通知を購読し、
            // 返却されたオブザーバトークンを `Drop` で必ず `removeObserver` するため安全。
            let (sleep_token, wake_token) = unsafe {
                let sleep_name = NSWorkspaceWillSleepNotification;
                let wake_name = NSWorkspaceDidWakeNotification;
                let sleep_token = center.addObserverForName_object_queue_usingBlock(
                    Some(sleep_name),
                    None,
                    None,
                    &sleep_block,
                );
                let wake_token = center.addObserverForName_object_queue_usingBlock(
                    Some(wake_name),
                    None,
                    None,
                    &wake_block,
                );
                (sleep_token, wake_token)
            };

            Ok((
                Self {
                    sleep_token,
                    wake_token,
                    _sleep_block: sleep_block,
                    _wake_block: wake_block,
                },
                "macOS NSWorkspaceWillSleepNotification / NSWorkspaceDidWakeNotification を登録済み".to_string(),
            ))
        }
    }

    impl Drop for MacosWakeObserver {
        fn drop(&mut self) {
            let center = NSWorkspace::sharedWorkspace().notificationCenter();
            // SAFETY: `addObserverForName_object_queue_usingBlock` が返した有効なトークンを解除する
            unsafe {
                let sleep_obj = &*(Retained::as_ptr(&self.sleep_token).cast::<AnyObject>());
                let wake_obj = &*(Retained::as_ptr(&self.wake_token).cast::<AnyObject>());
                center.removeObserver(sleep_obj);
                center.removeObserver(wake_obj);
            }
        }
    }
}

/// Phase 0-11 の自己診断 CLI（`--check-sleep-timer`）を実行する
pub fn run_cli_verification() -> anyhow::Result<()> {
    println!("=== Phase 0-11 スリープ復帰時 slint::Timer 自己診断 ===");
    println!("OS: {}", std::env::consts::OS);
    println!(
        "std::time::Instant の仕様: {}",
        if cfg!(target_os = "macos") {
            "macOS は CLOCK_UPTIME_RAW 相当（スリープ中は進まない）"
        } else if cfg!(target_os = "windows") {
            "Windows は QueryPerformanceCounter ベース（ハードウェア依存）"
        } else {
            "Linux/Unix は CLOCK_MONOTONIC（スリープ中は進まない）"
        }
    );
    println!(
        "Slint 1.19.0 TimerList の設計: 期限切れの TimerMode::Repeated は 1 回だけ発火し now + duration で再登録されるため、スリープ未発火分の連打は起きない。"
    );

    let (observer, summary) = OsSleepWakeObserver::install(|_kind| {});
    println!("OS スリープ復帰通知登録: {summary}");

    let base_ms = 1_795_000_000_000_i64;
    let mono0 = Instant::now();
    let mut state = SleepTimerSpikeState::new_at(summary, base_ms, mono0);

    // 1. 通常の 5 秒間隔チェックではスリープ・連打とも検知しないこと
    let normal = state.on_timer_tick_at(base_ms + 5_000, mono0 + Duration::from_secs(5));
    anyhow::ensure!(
        !normal.sleep_detected,
        "通常周期で誤ってスリープ検知されました"
    );
    anyhow::ensure!(!normal.burst_detected, "通常周期で誤って連打検知されました");
    println!("[PASS] 通常周期 tick: {}", normal.tick_log);

    // 2. 模擬スリープ（180秒、うち60秒前に到来していた知らせ）と 25時間前の古い知らせ（24時間打ち切り）
    state.push_reminder_for_test("25時間前の古い知らせ", (base_ms / 1000) + 185 - 90_000);
    let sim =
        state.simulate_sleep_recovery_at(180, base_ms + 185_000, mono0 + Duration::from_secs(6));
    anyhow::ensure!(
        sim.sleep_detected,
        "模擬スリープでスリープ復帰が検知されませんでした"
    );
    anyhow::ensure!(
        sim.triggered_notices.len() == 1 && sim.triggered_notices[0].is_missed,
        "スリープ中の知らせが1件だけ閉じているあいだの知らせとして発火するはずが不一致でした: {:?}",
        sim.triggered_notices
    );
    println!(
        "[PASS] 模擬スリープ復帰（24時間打ち切り含む）: {}",
        sim.tick_log
    );

    drop(observer);
    println!("=== 自己診断完了（実機スリープの観測は GUI タブ「0-11 スリープ復帰」で行えます）===");
    Ok(())
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;

    #[test]
    fn normal_ticks_do_not_trigger_sleep_or_burst_detection() {
        let mono0 = Instant::now();
        let base_ms = 1_795_000_000_000_i64;
        let mut st = SleepTimerSpikeState::new_at("test", base_ms, mono0);

        let first = st.on_timer_tick_at(base_ms + 5_000, mono0 + Duration::from_secs(5));
        assert!(!first.sleep_detected);
        assert!(!first.burst_detected);

        let second = st.on_timer_tick_at(base_ms + 10_000, mono0 + Duration::from_secs(10));
        assert!(!second.sleep_detected);
        assert!(!second.burst_detected);
        assert_eq!(st.snapshot().tick_count, 2);
        assert_eq!(st.snapshot().sleep_detected_count, 0);
        assert_eq!(st.snapshot().burst_count, 0);
    }

    #[test]
    fn wall_clock_jump_detects_sleep_and_clock_gap() {
        let mono0 = Instant::now();
        let base_ms = 1_795_000_000_000_i64;
        let mut st = SleepTimerSpikeState::new_at("test", base_ms, mono0);

        // 1回目の通常発火
        st.on_timer_tick_at(base_ms + 5_000, mono0 + Duration::from_secs(5));

        // 壁時計が 40 秒進み、Instant は 5 秒しか進まなかった（35秒スリープ相当）
        let after_sleep = st.on_timer_tick_at(base_ms + 45_000, mono0 + Duration::from_secs(10));
        assert!(after_sleep.sleep_detected);
        assert!(!after_sleep.burst_detected);

        let snap = st.snapshot();
        assert_eq!(snap.sleep_detected_count, 1);
        assert!(snap.last_tick_metrics_text.contains("乖離 35.00 秒"));
    }

    #[test]
    fn short_interval_tick_is_recorded_as_burst() {
        let mono0 = Instant::now();
        let base_ms = 1_795_000_000_000_i64;
        let mut st = SleepTimerSpikeState::new_at("test", base_ms, mono0);

        st.on_timer_tick_at(base_ms + 5_000, mono0 + Duration::from_secs(5));
        // 5秒周期なのに 200ms で再発火した場合
        let burst = st.on_timer_tick_at(base_ms + 5_200, mono0 + Duration::from_millis(5_200));
        assert!(burst.burst_detected);
        assert_eq!(st.snapshot().burst_count, 1);
    }

    #[test]
    fn sleep_missed_and_24h_cutoff_follow_spec_8_8() {
        let mono0 = Instant::now();
        let base_ms = 1_795_000_000_000_i64;
        let base_secs = base_ms / 1000;
        let mut st = SleepTimerSpikeState::new_at("test", base_ms, mono0);
        st.set_threshold_mode(SleepThresholdMode::Spec120s);

        // スリープ中に到来した知らせ（180秒前）と、24時間より古い知らせ（90,000秒前）
        st.push_reminder_for_test("通院の知らせ", base_secs + 120);
        st.push_reminder_for_test("25時間前の古い知らせ", base_secs + 300 - 90_000);

        // 300秒スリープして復帰
        let out = st.on_timer_tick_at(base_ms + 300_000, mono0 + Duration::from_secs(5));
        assert!(out.sleep_detected);
        assert_eq!(out.triggered_notices.len(), 1);
        assert_eq!(out.triggered_notices[0].title, "通院の知らせ");
        assert!(out.triggered_notices[0].is_missed);

        // 次の tick では重複発火しない
        let next = st.on_timer_tick_at(base_ms + 305_000, mono0 + Duration::from_secs(10));
        assert!(next.triggered_notices.is_empty());
    }

    #[test]
    fn os_wake_event_measures_delay_and_supports_immediate_check() {
        let mono0 = Instant::now();
        let base_ms = 1_795_000_000_000_i64;
        let mut st = SleepTimerSpikeState::new_at("test", base_ms, mono0);

        // 既定（即時チェックオフ）: DidWake だけでは発火せず、次の Timer tick で遅延を測る
        st.push_reminder_for_test("復帰確認", (base_ms / 1000) + 20);
        st.on_os_wake_event_at(WakeNotificationKind::WillSleep, base_ms + 1_000, mono0);
        let wake_only =
            st.on_os_wake_event_at(WakeNotificationKind::DidWake, base_ms + 31_000, mono0);
        assert!(wake_only.triggered_notices.is_empty());

        let first_tick = st.on_timer_tick_at(base_ms + 34_200, mono0 + Duration::from_secs(4));
        assert!(first_tick.sleep_detected);
        assert_eq!(first_tick.triggered_notices.len(), 1);
        assert!(st.snapshot().wake_delay_summary_text.contains("3.20 秒"));

        // 即時チェックオン: DidWake 受信時点で直ちに missed 知らせを出す
        st.reset();
        let (enabled, _) = st.toggle_immediate_check_on_wake();
        assert!(enabled);
        let now_ms = current_unix_ms();
        let now_mono = Instant::now();
        st.push_reminder_for_test("即時確認", (now_ms / 1000) + 10);
        let immediate =
            st.on_os_wake_event_at(WakeNotificationKind::DidWake, now_ms + 30_000, now_mono);
        assert!(immediate.sleep_detected);
        assert_eq!(immediate.triggered_notices.len(), 1);
        assert!(immediate.triggered_notices[0].is_missed);
    }

    #[test]
    fn simulate_sleep_recovery_and_reset_preserve_settings_and_clear_counters() {
        let mono0 = Instant::now();
        let base_ms = 1_795_000_000_000_i64;
        let mut st = SleepTimerSpikeState::new_at("test", base_ms, mono0);
        st.set_interval(SleepTimerInterval::Sec30);
        st.set_threshold_mode(SleepThresholdMode::Spec120s);

        let sim = st.simulate_sleep_recovery_at(180, base_ms + 180_000, mono0);
        assert!(sim.sleep_detected);
        assert!(!sim.burst_detected);
        assert_eq!(sim.triggered_notices.len(), 1);
        assert!(sim.triggered_notices[0].is_missed);

        let snap_before_reset = st.snapshot();
        assert_eq!(snap_before_reset.tick_count, 1);
        assert_eq!(snap_before_reset.sleep_detected_count, 1);
        assert_eq!(snap_before_reset.missed_notice_count, 1);

        st.reset();
        let snap_after_reset = st.snapshot();
        assert_eq!(snap_after_reset.interval, SleepTimerInterval::Sec30);
        assert_eq!(
            snap_after_reset.threshold_mode,
            SleepThresholdMode::Spec120s
        );
        assert_eq!(snap_after_reset.tick_count, 0);
        assert_eq!(snap_after_reset.sleep_detected_count, 0);
        assert_eq!(snap_after_reset.missed_notice_count, 0);
    }
}
