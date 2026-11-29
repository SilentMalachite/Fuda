use std::collections::VecDeque;

use slint::{Image, Rgba8Pixel, SharedPixelBuffer};

const MAX_INBOX_ITEMS: usize = 10;
const MAX_TRAY_LOGS: usize = 12;
const TRAY_ICON_SIZE: u32 = 36;

/// メインウィンドウを閉じたときの動作（SPEC §5.12）
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum CloseBehavior {
    #[default]
    KeepInTray,
    QuitApp,
}

impl CloseBehavior {
    /// UI 上のインデックスから変換する
    pub const fn from_index(index: i32) -> Option<Self> {
        match index {
            0 => Some(Self::KeepInTray),
            1 => Some(Self::QuitApp),
            _ => None,
        }
    }

    /// UI 上のインデックスを返す
    pub const fn to_index(self) -> i32 {
        match self {
            Self::KeepInTray => 0,
            Self::QuitApp => 1,
        }
    }

    /// ログ・表示用の日本語ラベルを返す
    pub const fn label(self) -> &'static str {
        match self {
            Self::KeepInTray => "うしろで動き続ける",
            Self::QuitApp => "fuda を終わる",
        }
    }
}

/// 外部画像ファイルに依存せずトレイアイコン用の RGBA8 ピクセル配列（「札」モチーフ）を生成する
pub fn build_tray_icon_rgba(size: u32) -> Vec<u8> {
    let mut pixels = vec![0u8; (size as usize) * (size as usize) * 4];
    if size < 8 {
        return pixels;
    }

    let pad = (size as f32 * 0.11).round() as i32;
    let left = pad;
    let right = size as i32 - pad;
    let top = pad;
    let bottom = size as i32 - pad;
    let border = ((size as f32 * 0.09).round() as i32).max(2);
    let header_bottom = top + ((bottom - top) as f32 * 0.28).round() as i32;
    let radius = ((size as f32 * 0.14).round() as i32).max(2);

    for y in 0..size as i32 {
        for x in 0..size as i32 {
            if x < left || x >= right || y < top || y >= bottom {
                continue;
            }
            // 四隅を軽く落として角丸の札形状にする
            let dx = if x < left + radius {
                left + radius - x
            } else if x >= right - radius {
                x - (right - radius - 1)
            } else {
                0
            };
            let dy = if y < top + radius {
                top + radius - y
            } else if y >= bottom - radius {
                y - (bottom - radius - 1)
            } else {
                0
            };
            if dx * dx + dy * dy > radius * radius {
                continue;
            }

            let is_border = x < left + border
                || x >= right - border
                || y < top + border
                || y >= bottom - border;
            let is_header = y < header_bottom;
            // 横線（カード内の文字行を示す簡潔な模様）
            let inner_x = x >= left + border + 3 && x < right - border - 3;
            let line1_y = top + ((bottom - top) as f32 * 0.50).round() as i32;
            let line2_y = top + ((bottom - top) as f32 * 0.70).round() as i32;
            let is_line = inner_x
                && ((y >= line1_y && y < line1_y + 2)
                    || (y >= line2_y && y < line2_y + 2 && x < right - border - 6));

            let rgba: [u8; 4] = if is_border || is_header || is_line {
                // Theme.accent (#2F6F6A)
                [0x2F, 0x6F, 0x6A, 0xFF]
            } else {
                // Theme.surface (#FBFAF7)
                [0xFB, 0xFA, 0xF7, 0xFF]
            };

            let idx = ((y as usize) * (size as usize) + (x as usize)) * 4;
            pixels[idx..idx + 4].copy_from_slice(&rgba);
        }
    }

    pixels
}

/// Slint の `SystemTrayIcon` へ渡すトレイアイコン `Image` を生成する
pub fn build_tray_icon_image() -> Image {
    let rgba = build_tray_icon_rgba(TRAY_ICON_SIZE);
    let buffer =
        SharedPixelBuffer::<Rgba8Pixel>::clone_from_slice(&rgba, TRAY_ICON_SIZE, TRAY_ICON_SIZE);
    Image::from_rgba8(buffer)
}

/// RefCell 借用解放後に Slint 側へ反映するためのスナップショット
#[derive(Debug, Clone)]
pub struct TrayViewSnapshot {
    pub close_behavior: CloseBehavior,
    pub tray_visible: bool,
    pub timer_running: bool,
    pub total_ticks: i32,
    pub hidden_ticks: i32,
    pub next_reminder_text: String,
    pub status_summary_text: String,
    pub pending_message: String,
    pub inbox_text: String,
    pub log_text: String,
}

const NEXT_REMINDER_PRESETS: [&str; 3] = [
    "次の知らせ: 9:30 歯医者",
    "次の知らせ: 14:00 面談（あと30分）",
    "次の知らせはありません",
];

/// Phase 0-8 のトレイ・背景イベントループ確認用状態
#[derive(Debug)]
pub struct TraySpikeState {
    close_behavior: CloseBehavior,
    tray_visible: bool,
    timer_running: bool,
    total_ticks: i32,
    hidden_ticks: i32,
    next_reminder_index: usize,
    next_reminder_text: String,
    inbox_items: Vec<String>,
    pending_message: String,
    seq: usize,
    logs: VecDeque<String>,
}

impl Default for TraySpikeState {
    fn default() -> Self {
        Self::new()
    }
}

impl TraySpikeState {
    /// 初期状態を生成する
    pub fn new() -> Self {
        Self {
            close_behavior: CloseBehavior::KeepInTray,
            tray_visible: true,
            timer_running: true,
            total_ticks: 0,
            hidden_ticks: 0,
            next_reminder_index: 0,
            next_reminder_text: NEXT_REMINDER_PRESETS[0].to_string(),
            inbox_items: Vec::new(),
            pending_message: String::new(),
            seq: 0,
            logs: VecDeque::new(),
        }
    }

    fn push_log(&mut self, msg: impl FnOnce(usize) -> String) -> String {
        self.seq = self.seq.saturating_add(1);
        let line = msg(self.seq);
        self.logs.push_front(line.clone());
        self.logs.truncate(MAX_TRAY_LOGS);
        line
    }

    /// ウィンドウ閉鎖時の動き方を切り替える
    pub fn set_close_behavior(&mut self, behavior: CloseBehavior) -> String {
        self.close_behavior = behavior;
        self.push_log(|seq| {
            format!(
                "#{seq} ウィンドウ閉鎖時の動き方を変更: {}",
                behavior.label()
            )
        })
    }

    /// トレイアイコンの表示・非表示を切り替える
    pub fn set_tray_visible(&mut self, visible: bool) -> String {
        self.tray_visible = visible;
        let state_label = if visible { "表示中" } else { "非表示" };
        self.push_log(|seq| format!("#{seq} トレイアイコンを{state_label}へ変更"))
    }

    /// 背景タイマーの実行状態を更新する
    pub fn set_timer_running(&mut self, running: bool) -> String {
        self.timer_running = running;
        let state_label = if running { "再開" } else { "停止" };
        self.push_log(|seq| format!("#{seq} 背景 slint::Timer（3秒ごと）を{state_label}"))
    }

    /// 定期 `slint::Timer` の発火を記録する（メイン窓が閉じている間もカウントが進むか確認する）
    pub fn on_timer_tick(&mut self, main_window_visible: bool) -> String {
        self.total_ticks = self.total_ticks.saturating_add(1);
        if !main_window_visible {
            self.hidden_ticks = self.hidden_ticks.saturating_add(1);
        }
        let total = self.total_ticks;
        let hidden = self.hidden_ticks;
        let where_label = if main_window_visible {
            "表示中"
        } else {
            "メイン窓閉鎖中"
        };
        self.push_log(|seq| {
            format!("#{seq} [Timer] 発火 ({where_label}): 合計 {total} 回 / 閉鎖中 {hidden} 回")
        })
    }

    /// トレイメニューの「次の知らせ」表示を切り替える（メニューの動的再構築確認）
    pub fn cycle_next_reminder(&mut self) -> String {
        self.next_reminder_index = (self.next_reminder_index + 1) % NEXT_REMINDER_PRESETS.len();
        let next = NEXT_REMINDER_PRESETS[self.next_reminder_index].to_string();
        self.next_reminder_text = next.clone();
        self.push_log(|seq| format!("#{seq} トレイメニューを更新: {next}"))
    }

    /// メインウィンドウの閉じる要求に対し、アプリ終了すべきか（`true`）または隠して継続するか（`false`）を返す
    pub fn on_main_window_close_requested(&mut self) -> (bool, String) {
        let should_quit = self.close_behavior == CloseBehavior::QuitApp || !self.tray_visible;
        if should_quit {
            let reason = if !self.tray_visible {
                "トレイ非表示のため"
            } else {
                "設定「fuda を終わる」のため"
            };
            let log = self.push_log(|seq| format!("#{seq} メイン窓を閉じて終了 ({reason})"));
            (true, log)
        } else {
            self.pending_message =
                "メインウィンドウを閉じました。トレイから「fuda を開く」で戻せます。".to_string();
            let log = self.push_log(|seq| {
                format!("#{seq} メイン窓を隠しました（トレイと背景 Timer は継続）")
            });
            (false, log)
        }
    }

    /// トレイメニューまたはトレイアイコンからメインウィンドウを開く記録を残す
    pub fn on_tray_open_app(&mut self) -> String {
        self.pending_message.clear();
        self.push_log(|seq| format!("#{seq} [トレイ] 「fuda を開く」でメイン窓を表示"))
    }

    /// トレイメニューから「とりあえずに書く」へ移動した記録を残す
    pub fn on_tray_quick_add(&mut self) -> String {
        self.pending_message.clear();
        self.push_log(|seq| {
            format!("#{seq} [トレイ] 「とりあえずに書く」でメイン窓を開き入力欄へ移動")
        })
    }

    /// 「とりあえずに書く」入力欄の Enter 確定を処理する
    pub fn add_quick_inbox_card(&mut self, text: &str) -> (bool, String) {
        let trimmed = text.trim();
        if trimmed.is_empty() {
            let log = self.push_log(|seq| format!("#{seq} 空文字のため追加しませんでした"));
            return (false, log);
        }
        let item = trimmed.to_string();
        self.inbox_items.insert(0, item.clone());
        self.inbox_items.truncate(MAX_INBOX_ITEMS);
        let log = self.push_log(|seq| format!("#{seq} とりあえずに追加: 「{item}」"));
        (true, log)
    }

    /// 案内メッセージを更新する
    pub fn set_pending_message(&mut self, msg: impl Into<String>) {
        self.pending_message = msg.into();
    }

    /// 任意の操作ログを記録する
    pub fn record_log(&mut self, msg: impl Into<String>) -> String {
        let text = msg.into();
        self.push_log(|seq| format!("#{seq} {text}"))
    }

    /// トレイメニューへ表示する背景タイマー要約文字列を返す
    pub fn status_summary_text(&self) -> String {
        let state = if self.timer_running {
            "動作中"
        } else {
            "停止中"
        };
        format!(
            "背景 Timer({state}): 合計 {} 回（閉鎖中 {} 回）",
            self.total_ticks, self.hidden_ticks
        )
    }

    /// 状態を初期化する
    pub fn reset(&mut self) -> String {
        self.close_behavior = CloseBehavior::KeepInTray;
        self.tray_visible = true;
        self.timer_running = true;
        self.total_ticks = 0;
        self.hidden_ticks = 0;
        self.next_reminder_index = 0;
        self.next_reminder_text = NEXT_REMINDER_PRESETS[0].to_string();
        self.inbox_items.clear();
        self.pending_message.clear();
        self.seq = 0;
        self.logs.clear();
        self.push_log(|seq| format!("#{seq} トレイ確認状態をリセットしました"))
    }

    /// RefCell 借用解放後に UI 同期するためのスナップショットを作成する
    pub fn snapshot(&self) -> TrayViewSnapshot {
        let inbox_text = self
            .inbox_items
            .iter()
            .enumerate()
            .map(|(idx, title)| format!("{}. {title}", idx + 1))
            .collect::<Vec<_>>()
            .join("\n");
        TrayViewSnapshot {
            close_behavior: self.close_behavior,
            tray_visible: self.tray_visible,
            timer_running: self.timer_running,
            total_ticks: self.total_ticks,
            hidden_ticks: self.hidden_ticks,
            next_reminder_text: self.next_reminder_text.clone(),
            status_summary_text: self.status_summary_text(),
            pending_message: self.pending_message.clone(),
            inbox_text,
            log_text: self.logs.iter().cloned().collect::<Vec<_>>().join("\n"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn build_tray_icon_rgba_renders_transparent_corners_and_opaque_center() {
        let size = 36u32;
        let bytes = build_tray_icon_rgba(size);
        assert_eq!(bytes.len(), (size as usize) * (size as usize) * 4);
        // 左上角 (0, 0) は透明
        assert_eq!(bytes[3], 0);
        // 中央付近は不透明
        let center = ((18usize * size as usize) + 18) * 4;
        assert_eq!(bytes[center + 3], 0xFF);
    }

    #[test]
    fn close_requested_respects_behavior_and_tray_visibility() {
        let mut state = TraySpikeState::new();
        // 既定は「うしろで動き続ける」かつトレイ表示中なので終了しない
        let (should_quit, _) = state.on_main_window_close_requested();
        assert!(!should_quit);

        // 「fuda を終わる」へ変更すると終了する
        state.set_close_behavior(CloseBehavior::QuitApp);
        let (should_quit, _) = state.on_main_window_close_requested();
        assert!(should_quit);

        // 「うしろで動き続ける」でもトレイ非表示時は終了漏れ防止のため終了する
        state.set_close_behavior(CloseBehavior::KeepInTray);
        state.set_tray_visible(false);
        let (should_quit, _) = state.on_main_window_close_requested();
        assert!(should_quit);
    }

    #[test]
    fn timer_ticks_count_total_and_hidden_separately() {
        let mut state = TraySpikeState::new();
        state.on_timer_tick(true);
        state.on_timer_tick(false);
        state.on_timer_tick(false);

        let snap = state.snapshot();
        assert_eq!(snap.total_ticks, 3);
        assert_eq!(snap.hidden_ticks, 2);
        assert!(
            snap.status_summary_text
                .contains("合計 3 回（閉鎖中 2 回）")
        );
    }

    #[test]
    fn cycle_next_reminder_rotates_all_presets() {
        let mut state = TraySpikeState::new();
        assert_eq!(
            state.snapshot().next_reminder_text,
            NEXT_REMINDER_PRESETS[0]
        );
        state.cycle_next_reminder();
        assert_eq!(
            state.snapshot().next_reminder_text,
            NEXT_REMINDER_PRESETS[1]
        );
        state.cycle_next_reminder();
        assert_eq!(
            state.snapshot().next_reminder_text,
            NEXT_REMINDER_PRESETS[2]
        );
        state.cycle_next_reminder();
        assert_eq!(
            state.snapshot().next_reminder_text,
            NEXT_REMINDER_PRESETS[0]
        );
    }

    #[test]
    fn quick_inbox_logs_and_reset_enforce_invariants() {
        let mut state = TraySpikeState::new();
        let (cleared_empty, _) = state.add_quick_inbox_card("   ");
        assert!(!cleared_empty);
        assert!(state.snapshot().inbox_text.is_empty());

        let (cleared, _) = state.add_quick_inbox_card("  牛乳を買う  ");
        assert!(cleared);
        assert_eq!(state.snapshot().inbox_text, "1. 牛乳を買う");

        for i in 1..=15 {
            state.record_log(format!("記録{i}"));
        }
        assert_eq!(state.logs.len(), MAX_TRAY_LOGS);

        state.reset();
        let snap = state.snapshot();
        assert_eq!(snap.total_ticks, 0);
        assert_eq!(snap.hidden_ticks, 0);
        assert!(snap.inbox_text.is_empty());
        assert_eq!(snap.close_behavior, CloseBehavior::KeepInTray);
        assert!(snap.tray_visible);
    }
}
