#![deny(clippy::unwrap_used, clippy::expect_used)]

mod board_drag;
mod date_time_picker;
mod fonts;
mod login_item;
mod notice;
mod notice_platform;
mod os_notify;
mod single_instance;
mod sleep_timer;
mod sqlite_spike;
mod tray;
#[cfg(test)]
mod ui_testing_spike;

use std::cell::RefCell;
use std::collections::VecDeque;
use std::rc::Rc;
use std::time::Duration;

// Slint が生成するモジュールコード内部では .unwrap() が使われるため生成領域のみ許可する
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod ui {
    slint::include_modules!();
}

use slint::{ComponentHandle, ModelRc, VecModel};
use ui::{FudaTrayIcon, NoticeWindow, SpikeBoardCard, SpikeNoticeItem, SpikeWindow, Theme};

const MAX_ADDED_CARDS: usize = 10;
const MAX_EVENT_LOGS: usize = 12;

/// Phase 0-3 の日本語入力確認でイベント回数・追加一覧・観測ログを保持する状態
#[derive(Debug, Default)]
struct ImeSpikeState {
    seq: usize,
    accepted_count: i32,
    line_edited_count: i32,
    added_cards: Vec<String>,
    logs: VecDeque<String>,
}

impl ImeSpikeState {
    /// シーケンス番号を進めて先頭にログを追記し、最大件数に丸める
    fn push_log(&mut self, message: impl FnOnce(usize) -> String) -> String {
        self.seq = self.seq.saturating_add(1);
        let line = message(self.seq);
        self.logs.push_front(line.clone());
        self.logs.truncate(MAX_EVENT_LOGS);
        line
    }

    /// 1行入力の accepted コールバックを記録し、空白でなければカードを追加する
    fn on_line_accepted(&mut self, text: &str) -> (String, bool) {
        self.accepted_count = self.accepted_count.saturating_add(1);
        let trimmed = text.trim();
        let should_clear = if trimmed.is_empty() {
            false
        } else {
            self.added_cards.insert(0, trimmed.to_string());
            self.added_cards.truncate(MAX_ADDED_CARDS);
            true
        };
        let log = self.push_log(|seq| format!("#{seq} [LineEdit] accepted: \"{text}\""));
        (log, should_clear)
    }

    /// 1行入力の edited コールバックを記録する
    fn on_line_edited(&mut self, text: &str) -> String {
        self.line_edited_count = self.line_edited_count.saturating_add(1);
        self.push_log(|seq| format!("#{seq} [LineEdit] edited: \"{text}\""))
    }

    /// キー押下イベントを記録する
    fn on_key_pressed(&mut self, source: &str, key: &str, has_modifier: bool) -> String {
        self.push_log(|seq| {
            format!("#{seq} [{source}] key-pressed: {key} (modifier={has_modifier})")
        })
    }

    /// 複数行入力の edited コールバックから行数・文字数を計算し記録する
    fn on_multi_edited(&mut self, text: &str) -> (i32, i32, String) {
        // Windows の CRLF 改行で `\r` を 1 文字と数えないよう正規化する
        let normalized = text.replace("\r\n", "\n");
        let lines = i32::try_from(normalized.split('\n').count()).unwrap_or(i32::MAX);
        let chars = i32::try_from(normalized.chars().count()).unwrap_or(i32::MAX);
        let log =
            self.push_log(|seq| format!("#{seq} [TextEdit] edited (lines={lines}, chars={chars})"));
        (lines, chars, log)
    }

    /// カウンタ・カード一覧・ログをすべて初期化する
    fn clear(&mut self) {
        self.seq = 0;
        self.accepted_count = 0;
        self.line_edited_count = 0;
        self.added_cards.clear();
        self.logs.clear();
    }

    /// 追加されたカード一覧を番号付き文字列へ整形する
    fn added_cards_text(&self) -> String {
        self.added_cards
            .iter()
            .enumerate()
            .map(|(idx, title)| format!("{}. {title}", idx + 1))
            .collect::<Vec<_>>()
            .join("\n")
    }

    /// イベントログを改行区切り文字列へ整形する
    fn event_log_text(&self) -> String {
        self.logs.iter().cloned().collect::<Vec<_>>().join("\n")
    }

    /// RefCell の借用解放後に UI へ反映するためのスナップショットを作成する
    fn snapshot(&self) -> ImeViewSnapshot {
        ImeViewSnapshot {
            accepted_count: self.accepted_count,
            line_edited_count: self.line_edited_count,
            added_cards_text: self.added_cards_text(),
            event_log_text: self.event_log_text(),
        }
    }
}

/// RefCell 借用ガードを持たないまま Slint プロパティを更新するための表示用スナップショット
struct ImeViewSnapshot {
    accepted_count: i32,
    line_edited_count: i32,
    added_cards_text: String,
    event_log_text: String,
}

/// メモリ上の SQLite 接続を開いて SQLite のバージョンを取得する
fn sqlite_version() -> anyhow::Result<String> {
    let conn = rusqlite::Connection::open_in_memory()?;
    let version: String = conn.query_row("SELECT sqlite_version()", [], |row| row.get(0))?;
    Ok(version)
}

/// `ImeViewSnapshot` の表示用プロパティをウィンドウへ反映する
fn sync_ime_view(ui: &SpikeWindow, snapshot: &ImeViewSnapshot) {
    ui.set_accepted_count(snapshot.accepted_count);
    ui.set_line_edited_count(snapshot.line_edited_count);
    ui.set_added_cards_text(snapshot.added_cards_text.as_str().into());
    ui.set_event_log_text(snapshot.event_log_text.as_str().into());
}

/// モデル再構築後にフォーカスを復元する対象
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct PendingFocus {
    card_id: i32,
    role: i32,
}

impl PendingFocus {
    const fn none() -> Self {
        Self {
            card_id: -1,
            role: 0,
        }
    }
}

/// 移動成否と要求されたフォーカス役割から再構築後のフォーカス復元先を決める
fn resolve_pending_focus(moved: bool, card_id: i32, requested_role: i32) -> PendingFocus {
    if !moved {
        return PendingFocus::none();
    }
    let role = if (0..=3).contains(&requested_role) {
        requested_role
    } else {
        0
    };
    PendingFocus { card_id, role }
}

/// ドロップ引数（列番号・挿入位置）を安全に検証して変換する
fn parse_drop_args(col_idx: i32, insert_idx: i32) -> Option<(board_drag::BoardColumn, usize)> {
    let target_col = board_drag::BoardColumn::from_index(col_idx)?;
    let insert_at = usize::try_from(insert_idx).ok()?;
    Some((target_col, insert_at))
}

/// モデル再構築ありのボード移動を実行し、成功時のみフォーカス復元先を設定して UI を同期する
fn apply_board_move_with_focus(
    board_state: &Rc<RefCell<board_drag::BoardDragSpikeState>>,
    weak: &slint::Weak<SpikeWindow>,
    card_id: i32,
    focus_role: i32,
    action: impl FnOnce(&mut board_drag::BoardDragSpikeState) -> bool,
) {
    let snapshot = {
        let mut st = board_state.borrow_mut();
        action(&mut st).then(|| st.snapshot())
    };
    if let (Some(snapshot), Some(window)) = (snapshot, weak.upgrade()) {
        sync_board_view(
            &window,
            &snapshot,
            resolve_pending_focus(true, card_id, focus_role),
        );
    }
}

/// Rust 側のボードカード配列を Slint 表示用モデルへ変換する
fn to_ui_cards(cards: &[board_drag::BoardCard]) -> ModelRc<SpikeBoardCard> {
    let len = cards.len();
    let items: Vec<SpikeBoardCard> = cards
        .iter()
        .enumerate()
        .map(|(idx, card)| SpikeBoardCard {
            card_id: card.id,
            title: card.title.as_str().into(),
            meta: card.meta.as_str().into(),
            can_move_up: idx > 0,
            can_move_down: idx + 1 < len,
        })
        .collect();
    ModelRc::new(VecModel::from(items))
}

/// `BoardViewSnapshot` の表示用モデルと操作ログをウィンドウへ反映する
fn sync_board_view(
    ui: &SpikeWindow,
    snapshot: &board_drag::BoardViewSnapshot,
    pending_focus: PendingFocus,
) {
    ui.set_pending_focus_card_id(pending_focus.card_id);
    ui.set_pending_focus_role(pending_focus.role);
    ui.set_board_todo_cards(to_ui_cards(&snapshot.todo_cards));
    ui.set_board_doing_cards(to_ui_cards(&snapshot.doing_cards));
    ui.set_board_log_text(snapshot.log_text.as_str().into());
}

/// `DateTimePickerSnapshot` の表示状態とログをウィンドウへ反映する
fn sync_date_time_view(ui: &SpikeWindow, snapshot: &date_time_picker::DateTimePickerSnapshot) {
    ui.set_picker_selected_date_label(snapshot.selected_date_label.as_str().into());
    ui.set_picker_year(snapshot.picker_year);
    ui.set_picker_month(snapshot.picker_month);
    ui.set_picker_day(snapshot.picker_day);
    ui.set_picker_has_date(snapshot.has_date);
    ui.set_picker_selected_time_label(snapshot.selected_time_label.as_str().into());
    ui.set_picker_hour(snapshot.picker_hour);
    ui.set_picker_minute(snapshot.picker_minute);
    ui.set_picker_has_time(snapshot.has_time);
    ui.set_picker_use_24_hour_format(snapshot.use_24_hour_format);
    ui.set_picker_log_text(snapshot.log_text.as_str().into());
}

/// Rust 側の知らせ配列を Slint 表示用モデルへ変換する
fn to_ui_notices(items: &[notice::NoticeItem]) -> ModelRc<SpikeNoticeItem> {
    let converted: Vec<SpikeNoticeItem> = items
        .iter()
        .map(|item| SpikeNoticeItem {
            id: item.id,
            header_text: item.header_text.as_str().into(),
            title: item.title.as_str().into(),
            detail_text: item.detail_text.as_str().into(),
            is_task: item.is_task,
            is_missed: item.is_missed,
        })
        .collect();
    ModelRc::new(VecModel::from(converted))
}

/// `NoticeViewSnapshot` の診断表示・ログをメインウィンドウへ反映する
fn sync_notice_diagnostics_to_main(ui: &SpikeWindow, snapshot: &notice::NoticeViewSnapshot) {
    ui.set_notice_corner(snapshot.corner.to_index());
    ui.set_notice_pending_timer_message(snapshot.pending_timer_message.as_str().into());
    ui.set_notice_last_opened_text(snapshot.last_opened_text.as_str().into());
    ui.set_notice_last_focus_check_text(snapshot.last_focus_check_text.as_str().into());
    ui.set_notice_display_info_text(snapshot.display_info_text.as_str().into());
    ui.set_notice_geometry_info_text(snapshot.geometry_info_text.as_str().into());
    ui.set_notice_log_text(snapshot.log_text.as_str().into());
}

/// メインウィンドウ上部「いま出ている知らせ」欄と 2 つ目の「知らせの窓」を完全同期させる
fn sync_notice_all(
    main_ui: &SpikeWindow,
    notice_ui: &NoticeWindow,
    notice_state: &Rc<RefCell<notice::NoticeSpikeState>>,
) {
    let snapshot = notice_state.borrow().snapshot();

    main_ui.global::<Theme>().set_font_base(snapshot.font_base);
    notice_ui
        .global::<Theme>()
        .set_font_base(snapshot.font_base);

    let main_model = to_ui_notices(&snapshot.items);
    let notice_model = to_ui_notices(&snapshot.items);
    main_ui.set_active_notices(main_model);
    main_ui.set_notice_has_missed(snapshot.has_missed);
    notice_ui.set_items(notice_model);
    notice_ui.set_has_missed(snapshot.has_missed);

    if snapshot.items.is_empty() {
        let _ = notice_ui.hide();
        sync_notice_diagnostics_to_main(main_ui, &snapshot);
        return;
    }

    let work_area = notice_platform::resolve_target_work_area(main_ui.window(), notice_ui.window());
    let initial_geom = notice::compute_notice_geometry(
        &work_area,
        snapshot.corner,
        snapshot.font_base,
        snapshot.items.len(),
        snapshot.has_missed,
        None,
    );

    // まず確定した横幅を Slint 窓へ与えて折り返し後の実測コンテンツ高さを取得する
    notice_ui.window().set_size(slint::LogicalSize::new(
        initial_geom.width,
        initial_geom.max_height,
    ));

    let header_h = notice_ui.get_header_preferred_height();
    let list_h = notice_ui.get_list_preferred_height();
    let footer_h = notice_ui.get_footer_preferred_height();
    // 外枠 border(3px*2) + VerticalLayout padding(12px*2) = 30px と見出し・フッター間隔
    let extra_chrome = 30.0
        + if snapshot.has_missed { 8.0 } else { 0.0 }
        + if snapshot.items.len() >= 2 { 8.0 } else { 0.0 };
    let measured_total = (header_h + list_h + footer_h + extra_chrome).max(1.0);

    let geom = notice::compute_notice_geometry(
        &work_area,
        snapshot.corner,
        snapshot.font_base,
        snapshot.items.len(),
        snapshot.has_missed,
        Some(measured_total),
    );

    let focus_report = if !notice_ui.window().is_visible() {
        match notice_platform::show_notice_without_activating(notice_ui.window(), &geom) {
            Ok(report) => Some(report),
            Err(err) => Some(format!("知らせの窓の表示に失敗しました: {err}")),
        }
    } else {
        notice_platform::reposition_visible_notice(notice_ui.window(), &geom);
        None
    };

    let updated_snapshot = {
        let mut st = notice_state.borrow_mut();
        st.record_placement(&work_area, &geom, focus_report.as_deref());
        st.snapshot()
    };
    sync_notice_diagnostics_to_main(main_ui, &updated_snapshot);
}

/// 知らせの「わかった」処理を実行して両ウィンドウを同期する
fn handle_notice_acknowledge(
    id: i32,
    source: &str,
    main_weak: &slint::Weak<SpikeWindow>,
    notice_weak: &slint::Weak<NoticeWindow>,
    notice_state: &Rc<RefCell<notice::NoticeSpikeState>>,
) {
    let log = notice_state.borrow_mut().acknowledge(id, source);
    if let Some(line) = log {
        println!("{line}");
    }
    if let (Some(main_ui), Some(notice_ui)) = (main_weak.upgrade(), notice_weak.upgrade()) {
        sync_notice_all(&main_ui, &notice_ui, notice_state);
    }
}

/// 知らせの「10分後にもう一度」（デモ用 5 秒後再表示）処理を実行する
fn handle_notice_remind_again(
    id: i32,
    source: &str,
    main_weak: &slint::Weak<SpikeWindow>,
    notice_weak: &slint::Weak<NoticeWindow>,
    notice_state: &Rc<RefCell<notice::NoticeSpikeState>>,
    rescheduled_timers: &Rc<RefCell<Vec<slint::Timer>>>,
) {
    let result = notice_state.borrow_mut().remind_again(id, source);
    let Some((item, log)) = result else {
        return;
    };
    println!("{log}");

    {
        let mut st = notice_state.borrow_mut();
        st.set_pending_timer_message(format!(
            "「{}」を「10分後にもう一度」にしました（確認用に 5 秒後に再表示します）。",
            item.title
        ));
    }
    if let (Some(main_ui), Some(notice_ui)) = (main_weak.upgrade(), notice_weak.upgrade()) {
        sync_notice_all(&main_ui, &notice_ui, notice_state);
    }

    let timer = slint::Timer::default();
    let main_weak_t = main_weak.clone();
    let notice_weak_t = notice_weak.clone();
    let notice_state_t = Rc::clone(notice_state);
    let item_for_timer = RefCell::new(Some(item));
    timer.start(
        slint::TimerMode::SingleShot,
        Duration::from_secs(5),
        move || {
            let Some(item) = item_for_timer.borrow_mut().take() else {
                return;
            };
            let log = {
                let mut st = notice_state_t.borrow_mut();
                st.set_pending_timer_message("");
                st.re_show_reminded_item(item)
            };
            println!("{log}");
            if let (Some(main_ui), Some(notice_ui)) =
                (main_weak_t.upgrade(), notice_weak_t.upgrade())
            {
                sync_notice_all(&main_ui, &notice_ui, &notice_state_t);
            }
        },
    );
    rescheduled_timers.borrow_mut().push(timer);
}

/// 知らせの「開く」処理を実行し、メインウィンドウを前面に出して両ウィンドウを同期する
fn handle_notice_open_card(
    id: i32,
    source: &str,
    main_weak: &slint::Weak<SpikeWindow>,
    notice_weak: &slint::Weak<NoticeWindow>,
    notice_state: &Rc<RefCell<notice::NoticeSpikeState>>,
) {
    let result = notice_state.borrow_mut().open_card(id, source);
    let Some((_title, log)) = result else {
        return;
    };
    println!("{log}");
    if let (Some(main_ui), Some(notice_ui)) = (main_weak.upgrade(), notice_weak.upgrade()) {
        if let Err(err) = notice_platform::bring_main_window_to_front(main_ui.window()) {
            eprintln!("警告: メインウィンドウの前面表示に失敗しました: {err}");
        }
        sync_notice_all(&main_ui, &notice_ui, notice_state);
    }
}

/// やることカードの「あとで（明日）」処理を実行して両ウィンドウを同期する
fn handle_notice_postpone_tomorrow(
    id: i32,
    source: &str,
    main_weak: &slint::Weak<SpikeWindow>,
    notice_weak: &slint::Weak<NoticeWindow>,
    notice_state: &Rc<RefCell<notice::NoticeSpikeState>>,
) {
    let log = notice_state.borrow_mut().postpone_tomorrow(id, source);
    if let Some(line) = log {
        println!("{line}");
    }
    if let (Some(main_ui), Some(notice_ui)) = (main_weak.upgrade(), notice_weak.upgrade()) {
        sync_notice_all(&main_ui, &notice_ui, notice_state);
    }
}

/// 知らせの「全部わかった」処理を実行して両ウィンドウを同期する
fn handle_notice_acknowledge_all(
    source: &str,
    main_weak: &slint::Weak<SpikeWindow>,
    notice_weak: &slint::Weak<NoticeWindow>,
    notice_state: &Rc<RefCell<notice::NoticeSpikeState>>,
) {
    let log = notice_state.borrow_mut().acknowledge_all(source);
    if let Some(line) = log {
        println!("{line}");
    }
    if let (Some(main_ui), Some(notice_ui)) = (main_weak.upgrade(), notice_weak.upgrade()) {
        sync_notice_all(&main_ui, &notice_ui, notice_state);
    }
}

/// `TrayViewSnapshot` をメインウィンドウとトレイメニューへ同時に反映する
fn sync_tray_all(main_ui: &SpikeWindow, tray_ui: &FudaTrayIcon, snapshot: &tray::TrayViewSnapshot) {
    main_ui.set_tray_close_behavior(snapshot.close_behavior.to_index());
    main_ui.set_tray_visible(snapshot.tray_visible);
    main_ui.set_tray_timer_running(snapshot.timer_running);
    main_ui.set_tray_total_ticks(snapshot.total_ticks);
    main_ui.set_tray_hidden_ticks(snapshot.hidden_ticks);
    main_ui.set_tray_next_reminder_text(snapshot.next_reminder_text.as_str().into());
    main_ui.set_tray_pending_message(snapshot.pending_message.as_str().into());
    main_ui.set_tray_inbox_text(snapshot.inbox_text.as_str().into());
    main_ui.set_tray_log_text(snapshot.log_text.as_str().into());

    tray_ui.set_next_reminder_text(snapshot.next_reminder_text.as_str().into());
    tray_ui.set_status_summary(snapshot.status_summary_text.as_str().into());
}

/// `SingleInstanceViewSnapshot` の状態・ログをメインウィンドウへ反映する
fn sync_single_instance_view(
    ui: &SpikeWindow,
    snapshot: &single_instance::SingleInstanceViewSnapshot,
) {
    ui.set_si_current_pid(snapshot.current_pid);
    ui.set_si_lock_path_text(snapshot.lock_path_text.as_str().into());
    ui.set_si_ipc_path_text(snapshot.ipc_path_text.as_str().into());
    ui.set_si_activation_count(snapshot.activation_count);
    ui.set_si_last_sender_text(snapshot.last_sender_text.as_str().into());
    ui.set_si_pending_message(snapshot.pending_message.as_str().into());
    ui.set_si_log_text(snapshot.log_text.as_str().into());
}

/// `OsNotifyViewSnapshot` の状態・ログをメインウィンドウへ反映する
fn sync_os_notify_view(ui: &SpikeWindow, snapshot: &os_notify::OsNotifyViewSnapshot) {
    ui.set_os_notify_enabled(snapshot.enabled);
    ui.set_os_notify_backend_label(snapshot.backend_label.as_str().into());
    ui.set_os_notify_packaging_summary(snapshot.packaging_summary.as_str().into());
    ui.set_os_notify_app_id_note(snapshot.app_id_note.as_str().into());
    ui.set_os_notify_sample_title(snapshot.sample_title.as_str().into());
    ui.set_os_notify_sample_time(snapshot.sample_time.as_str().into());
    ui.set_os_notify_sent_count(snapshot.sent_count);
    ui.set_os_notify_skipped_count(snapshot.skipped_count);
    ui.set_os_notify_failed_count(snapshot.failed_count);
    ui.set_os_notify_last_status_text(snapshot.last_status_text.as_str().into());
    ui.set_os_notify_pending_message(snapshot.pending_message.as_str().into());
    ui.set_os_notify_log_text(snapshot.log_text.as_str().into());
}

/// `LoginItemViewSnapshot` の状態・ログをメインウィンドウへ反映する
fn sync_login_item_view(ui: &SpikeWindow, snapshot: &login_item::LoginItemViewSnapshot) {
    ui.set_login_item_mode_index(snapshot.mode_index);
    ui.set_login_item_supports_mode_switch(snapshot.supports_mode_switch);
    ui.set_login_item_backend_label(snapshot.backend_label.as_str().into());
    ui.set_login_item_packaging_summary(snapshot.packaging_summary.as_str().into());
    ui.set_login_item_registration_target_note(snapshot.registration_target_note.as_str().into());
    ui.set_login_item_current_enabled(snapshot.current_enabled);
    ui.set_login_item_status_label(snapshot.status_label.as_str().into());
    ui.set_login_item_artifact_preview(snapshot.artifact_preview.as_str().into());
    ui.set_login_item_enable_success_count(snapshot.enable_success_count);
    ui.set_login_item_disable_success_count(snapshot.disable_success_count);
    ui.set_login_item_failed_count(snapshot.failed_count);
    ui.set_login_item_refresh_count(snapshot.refresh_count);
    ui.set_login_item_last_status_text(snapshot.last_status_text.as_str().into());
    ui.set_login_item_pending_message(snapshot.pending_message.as_str().into());
    ui.set_login_item_log_text(snapshot.log_text.as_str().into());
}

/// `SleepTimerViewSnapshot` の状態・計測値・ログをメインウィンドウへ反映する
fn sync_sleep_timer_view(ui: &SpikeWindow, snapshot: &sleep_timer::SleepTimerViewSnapshot) {
    ui.set_sleep_timer_running(snapshot.running);
    ui.set_sleep_interval_index(snapshot.interval.to_index());
    ui.set_sleep_threshold_index(snapshot.threshold_mode.to_index());
    ui.set_sleep_immediate_check_on_wake(snapshot.immediate_check_on_wake);
    ui.set_sleep_supports_os_wake_notification(snapshot.supports_os_wake_notification);
    ui.set_sleep_os_wake_observer_summary(snapshot.os_wake_observer_summary.as_str().into());
    ui.set_sleep_tick_count(snapshot.tick_count);
    ui.set_sleep_detected_count(snapshot.sleep_detected_count);
    ui.set_sleep_burst_count(snapshot.burst_count);
    ui.set_sleep_os_sleep_event_count(snapshot.os_sleep_event_count);
    ui.set_sleep_os_wake_event_count(snapshot.os_wake_event_count);
    ui.set_sleep_missed_notice_count(snapshot.missed_notice_count);
    ui.set_sleep_normal_notice_count(snapshot.normal_notice_count);
    ui.set_sleep_last_tick_metrics_text(snapshot.last_tick_metrics_text.as_str().into());
    ui.set_sleep_wake_delay_summary_text(snapshot.wake_delay_summary_text.as_str().into());
    ui.set_sleep_scheduled_reminders_text(snapshot.scheduled_reminders_text.as_str().into());
    ui.set_sleep_pending_message(snapshot.pending_message.as_str().into());
    ui.set_sleep_log_text(snapshot.log_text.as_str().into());
}

/// Phase 0-11 で発火した仮想知らせを既存の `NoticeWindow` とメイン窓上部欄へ表示する
fn apply_sleep_check_outcome(
    outcome: &sleep_timer::SleepCheckOutcome,
    sleep_snapshot: &sleep_timer::SleepTimerViewSnapshot,
    main_weak: &slint::Weak<SpikeWindow>,
    notice_weak: &slint::Weak<NoticeWindow>,
    notice_state: &Rc<RefCell<notice::NoticeSpikeState>>,
) {
    println!("{}", outcome.tick_log);
    if !outcome.triggered_notices.is_empty() {
        let mut logs = Vec::with_capacity(outcome.triggered_notices.len());
        {
            let mut n_st = notice_state.borrow_mut();
            for item in &outcome.triggered_notices {
                let (_notice_item, log) = n_st.push_custom_notice(
                    item.header_text.as_str(),
                    item.title.as_str(),
                    item.detail_text.as_str(),
                    false,
                    item.is_missed,
                );
                logs.push(log);
            }
        }
        for log in logs {
            println!("{log}");
        }
        if let (Some(main_ui), Some(notice_ui)) = (main_weak.upgrade(), notice_weak.upgrade()) {
            sync_notice_all(&main_ui, &notice_ui, notice_state);
        }
    }
    if let Some(main_ui) = main_weak.upgrade() {
        sync_sleep_timer_view(&main_ui, sleep_snapshot);
    }
}

/// ワーカースレッドでログイン項目操作を実行し、完了後にイベントループへ結果を戻す
fn dispatch_login_item_async(
    main_weak: slint::Weak<SpikeWindow>,
    env: login_item::LoginItemEnvironment,
    operation: login_item::LoginItemOperation,
) {
    std::thread::spawn(move || {
        let backend = login_item::PlatformLoginItemBackend::new(env);
        let outcome = login_item::execute_login_item_operation(&backend, operation);
        let op_kind = match operation {
            login_item::LoginItemOperation::Refresh => 0,
            login_item::LoginItemOperation::Enable => 1,
            login_item::LoginItemOperation::Disable => 2,
            login_item::LoginItemOperation::Cleanup => 3,
            login_item::LoginItemOperation::SimulateFailure => 4,
        };
        let (succeeded, status_kind, elapsed_ms, detail_or_reason, artifact_preview, unknown_raw) =
            match outcome {
                login_item::LoginItemOutcome::Succeeded {
                    status,
                    elapsed_ms,
                    detail,
                    artifact_preview,
                    ..
                } => {
                    let (kind, raw) = match status {
                        login_item::LoginItemStatus::Disabled => (0, String::new()),
                        login_item::LoginItemStatus::Enabled => (1, String::new()),
                        login_item::LoginItemStatus::RequiresApproval => (2, String::new()),
                        login_item::LoginItemStatus::NotFound => (3, String::new()),
                        login_item::LoginItemStatus::Unknown(s) => (4, s),
                    };
                    (
                        true,
                        kind,
                        i32::try_from(elapsed_ms).unwrap_or(i32::MAX),
                        detail,
                        artifact_preview,
                        raw,
                    )
                }
                login_item::LoginItemOutcome::Failed {
                    elapsed_ms, reason, ..
                } => (
                    false,
                    0,
                    i32::try_from(elapsed_ms).unwrap_or(i32::MAX),
                    reason,
                    String::new(),
                    String::new(),
                ),
            };

        let _ = slint::invoke_from_event_loop(move || {
            if let Some(main_ui) = main_weak.upgrade() {
                main_ui.invoke_login_item_external_result(
                    succeeded,
                    op_kind,
                    status_kind,
                    elapsed_ms,
                    detail_or_reason.into(),
                    artifact_preview.into(),
                    unknown_raw.into(),
                );
            }
        });
    });
}

/// ワーカースレッドでパソコンの通知を送信し、完了後にイベントループへ結果を戻す
fn dispatch_os_notification_async(
    main_weak: slint::Weak<SpikeWindow>,
    payload: os_notify::OsNotificationPayload,
    enabled: bool,
    mode: os_notify::DeliveryMode,
    with_notice_window: bool,
    env: os_notify::OsNotifyEnvironment,
) {
    std::thread::spawn(move || {
        let outcome = os_notify::deliver_os_notification(&payload, enabled, mode, &env);
        let (status_kind, elapsed_ms, detail) = match outcome {
            os_notify::DeliveryOutcome::Sent { elapsed_ms, detail } => {
                (0, i32::try_from(elapsed_ms).unwrap_or(i32::MAX), detail)
            }
            os_notify::DeliveryOutcome::SkippedDisabled => (1, 0, String::new()),
            os_notify::DeliveryOutcome::Failed { elapsed_ms, reason } => {
                (2, i32::try_from(elapsed_ms).unwrap_or(i32::MAX), reason)
            }
        };
        let title = payload.title;
        let time_text = payload.time_text;
        let _ = slint::invoke_from_event_loop(move || {
            if let Some(main_ui) = main_weak.upgrade() {
                main_ui.invoke_os_notify_external_result(
                    status_kind,
                    title.into(),
                    time_text.into(),
                    with_notice_window,
                    elapsed_ms,
                    detail.into(),
                );
            }
        });
    });
}

/// 確認用に 2 つ目の `fuda-spike` プロセスを別スレッドで起動し、終了結果を UI ログへ返す
fn spawn_second_instance_async(main_weak: slint::Weak<SpikeWindow>) {
    std::thread::spawn(move || {
        let message = match std::env::current_exe() {
            Ok(exe) => match std::process::Command::new(&exe).output() {
                Ok(output) => {
                    let stdout = String::from_utf8_lossy(&output.stdout).trim().to_string();
                    let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
                    let detail = if !stdout.is_empty() {
                        stdout
                    } else if !stderr.is_empty() {
                        stderr
                    } else {
                        "(出力なし)".to_string()
                    };
                    format!("2つ目の起動結果 (exit={}): {detail}", output.status)
                }
                Err(err) => format!("2つ目の起動に失敗しました: {err}"),
            },
            Err(err) => format!("実行ファイルパスの取得に失敗しました: {err}"),
        };

        let _ = slint::invoke_from_event_loop(move || {
            if let Some(main_ui) = main_weak.upgrade() {
                main_ui.invoke_si_external_log(message.into());
            }
        });
    });
}

/// Phase 0-7/0-8 の単発 5 秒後知らせテスト用タイマーを起動する
fn start_delayed_notice_timer(
    delayed_notice_timer: &Rc<RefCell<Option<slint::Timer>>>,
    main_weak: &slint::Weak<SpikeWindow>,
    notice_weak: &slint::Weak<NoticeWindow>,
    notice_state: &Rc<RefCell<notice::NoticeSpikeState>>,
) {
    let timer = slint::Timer::default();
    let main_weak_t = main_weak.clone();
    let notice_weak_t = notice_weak.clone();
    let notice_state_t = Rc::clone(notice_state);
    timer.start(
        slint::TimerMode::SingleShot,
        Duration::from_secs(5),
        move || {
            let log = {
                let mut st = notice_state_t.borrow_mut();
                st.set_pending_timer_message("");
                let (_item, log) = st.push_single_event();
                log
            };
            println!("{log}");
            if let (Some(main_ui), Some(notice_ui)) =
                (main_weak_t.upgrade(), notice_weak_t.upgrade())
            {
                sync_notice_all(&main_ui, &notice_ui, &notice_state_t);
            }
        },
    );
    *delayed_notice_timer.borrow_mut() = Some(timer);
}

fn main() -> anyhow::Result<()> {
    // Phase 0-10 / 0-11 / 0-12 実機検証モードは既存アプリ起動中にも独立実行できるよう排他ロック取得前に処理する
    if std::env::args().any(|arg| arg == "--check-login-item") {
        return login_item::run_cli_verification();
    }
    if std::env::args().any(|arg| arg == "--check-sleep-timer") {
        return sleep_timer::run_cli_verification();
    }
    if std::env::args().any(|arg| arg == "--check-sqlite") {
        return sqlite_spike::run_cli_verification();
    }

    // DB や UI を開く前に必ず `fuda.lock` を取得し、二重起動時は既存ウィンドウを手前に出して終了する（SPEC §9.5）
    let data_dir = single_instance::resolve_spike_data_dir();
    let instance_lock = match single_instance::SingleInstanceLock::acquire(&data_dir)? {
        single_instance::AcquireOutcome::Primary(lock) => {
            println!(
                "Single instance lock acquired: {} (IPC: {})",
                lock.lock_path().display(),
                lock.ipc_endpoint()
            );
            lock
        }
        single_instance::AcquireOutcome::AlreadyRunning { notified, detail } => {
            println!("二重起動を検知して終了します (notified={notified}): {detail}");
            return Ok(());
        }
    };

    let version = sqlite_version()?;
    println!("SQLite version: {version}");

    // `shared_collection()` が暗黙に既定プラットフォームを初期化するため、先に winit バックエンドを選択する
    notice_platform::configure_winit_backend()?;

    match fonts::register_bundled_fonts() {
        Ok(dir) => println!("Bundled fonts loaded from: {}", dir.display()),
        Err(err) => {
            eprintln!("警告: 同梱フォントを読み込めず既定フォントにフォールバックします: {err}")
        }
    }

    let ui = SpikeWindow::new()?;
    let notice_ui = notice_platform::with_notice_window_creation(NoticeWindow::new)?;
    let tray_ui = FudaTrayIcon::new()?;
    tray_ui.set_tray_icon(tray::build_tray_icon_image());
    let state = Rc::new(RefCell::new(ImeSpikeState::default()));

    {
        let weak = ui.as_weak();
        let state = Rc::clone(&state);
        ui.on_line_accepted(move |text| {
            // Slint 側コールバックの再入による BorrowMutError を防ぐため、UI 更新前に借用を解放する
            let (log, should_clear, snapshot) = {
                let mut st = state.borrow_mut();
                let (log, should_clear) = st.on_line_accepted(text.as_str());
                (log, should_clear, st.snapshot())
            };
            println!("{log}");
            if let Some(window) = weak.upgrade() {
                if should_clear {
                    window.set_line_text("".into());
                }
                sync_ime_view(&window, &snapshot);
            }
        });
    }

    {
        let weak = ui.as_weak();
        let state = Rc::clone(&state);
        ui.on_line_edited(move |text| {
            let (log, snapshot) = {
                let mut st = state.borrow_mut();
                let log = st.on_line_edited(text.as_str());
                (log, st.snapshot())
            };
            println!("{log}");
            if let Some(window) = weak.upgrade() {
                sync_ime_view(&window, &snapshot);
            }
        });
    }

    {
        let weak = ui.as_weak();
        let state = Rc::clone(&state);
        ui.on_line_key_pressed(move |key, has_modifier| {
            let (log, snapshot) = {
                let mut st = state.borrow_mut();
                let log = st.on_key_pressed("LineEdit", key.as_str(), has_modifier);
                (log, st.snapshot())
            };
            println!("{log}");
            if let Some(window) = weak.upgrade() {
                sync_ime_view(&window, &snapshot);
            }
        });
    }

    {
        let weak = ui.as_weak();
        let state = Rc::clone(&state);
        ui.on_multi_edited(move |text| {
            let (lines, chars, log, snapshot) = {
                let mut st = state.borrow_mut();
                let (lines, chars, log) = st.on_multi_edited(text.as_str());
                (lines, chars, log, st.snapshot())
            };
            println!("{log}");
            if let Some(window) = weak.upgrade() {
                window.set_multi_line_count(lines);
                window.set_multi_char_count(chars);
                sync_ime_view(&window, &snapshot);
            }
        });
    }

    {
        let weak = ui.as_weak();
        let state = Rc::clone(&state);
        ui.on_multi_key_pressed(move |key, has_modifier| {
            let (log, snapshot) = {
                let mut st = state.borrow_mut();
                let log = st.on_key_pressed("TextEdit", key.as_str(), has_modifier);
                (log, st.snapshot())
            };
            println!("{log}");
            if let Some(window) = weak.upgrade() {
                sync_ime_view(&window, &snapshot);
            }
        });
    }

    {
        let weak = ui.as_weak();
        let state = Rc::clone(&state);
        ui.on_clear_all(move || {
            let snapshot = {
                let mut st = state.borrow_mut();
                st.clear();
                st.snapshot()
            };
            println!("[clear] ログと一覧を初期化しました");
            if let Some(window) = weak.upgrade() {
                sync_ime_view(&window, &snapshot);
            }
        });
    }

    // Phase 0-5: DragArea / DropArea と代替操作の配線
    let board_state = Rc::new(RefCell::new(board_drag::BoardDragSpikeState::new()));
    {
        let snapshot = board_state.borrow().snapshot();
        sync_board_view(&ui, &snapshot, PendingFocus::none());
    }

    ui.on_make_card_drag_data(board_drag::make_card_drag_data);

    {
        let board_state = Rc::clone(&board_state);
        ui.on_can_drop_card(move |data, col_idx, insert_idx| {
            let Some(card_id) = board_drag::extract_dragged_card_id(&data) else {
                return false;
            };
            let Some((target_col, insert_at)) = parse_drop_args(col_idx, insert_idx) else {
                return false;
            };
            board_state
                .borrow()
                .can_drop(card_id, target_col, insert_at)
        });
    }

    {
        let weak = ui.as_weak();
        let board_state = Rc::clone(&board_state);
        ui.on_drop_card(move |data, col_idx, insert_idx| {
            let Some(card_id) = board_drag::extract_dragged_card_id(&data) else {
                return false;
            };
            let Some((target_col, insert_at)) = parse_drop_args(col_idx, insert_idx) else {
                return false;
            };
            let (moved, snapshot) = {
                let mut st = board_state.borrow_mut();
                let moved = st.move_card(card_id, target_col, insert_at, "ドラッグ");
                let snapshot = moved.then(|| st.snapshot());
                (moved, snapshot)
            };
            if let (Some(snapshot), Some(window)) = (snapshot, weak.upgrade()) {
                sync_board_view(&window, &snapshot, PendingFocus::none());
            }
            moved
        });
    }

    {
        let weak = ui.as_weak();
        let board_state = Rc::clone(&board_state);
        ui.on_move_card_up(move |card_id, focus_role| {
            apply_board_move_with_focus(&board_state, &weak, card_id, focus_role, |st| {
                st.move_up(card_id, "キーボード/ボタン")
            });
        });
    }

    {
        let weak = ui.as_weak();
        let board_state = Rc::clone(&board_state);
        ui.on_move_card_down(move |card_id, focus_role| {
            apply_board_move_with_focus(&board_state, &weak, card_id, focus_role, |st| {
                st.move_down(card_id, "キーボード/ボタン")
            });
        });
    }

    {
        let weak = ui.as_weak();
        let board_state = Rc::clone(&board_state);
        ui.on_move_card_to_col(move |card_id, col_idx, focus_role| {
            let Some(target_col) = board_drag::BoardColumn::from_index(col_idx) else {
                return;
            };
            apply_board_move_with_focus(&board_state, &weak, card_id, focus_role, |st| {
                st.move_to_column(card_id, target_col, "キーボード")
            });
        });
    }

    {
        let weak = ui.as_weak();
        let board_state = Rc::clone(&board_state);
        ui.on_move_card_other_col(move |card_id, focus_role| {
            apply_board_move_with_focus(&board_state, &weak, card_id, focus_role, |st| {
                st.move_to_other_column(card_id, "ボタン")
            });
        });
    }

    {
        let weak = ui.as_weak();
        let board_state = Rc::clone(&board_state);
        ui.on_reset_board(move || {
            let (log, snapshot) = {
                let mut st = board_state.borrow_mut();
                let log = st.reset();
                (log, st.snapshot())
            };
            println!("{log}");
            if let Some(window) = weak.upgrade() {
                sync_board_view(&window, &snapshot, PendingFocus::none());
            }
        });
    }

    // Phase 0-6: DatePickerPopup / TimePickerPopup の配線
    let date_time_state = Rc::new(RefCell::new(
        date_time_picker::DateTimePickerSpikeState::new(),
    ));
    {
        let snapshot = date_time_state.borrow().snapshot();
        sync_date_time_view(&ui, &snapshot);
    }

    {
        let weak = ui.as_weak();
        let date_time_state = Rc::clone(&date_time_state);
        ui.on_select_date_preset(move |idx| {
            let Some(preset) = date_time_picker::DatePreset::from_index(idx) else {
                return;
            };
            let (log, snapshot) = {
                let mut st = date_time_state.borrow_mut();
                let log = st.apply_date_preset(preset);
                (log, st.snapshot())
            };
            println!("{log}");
            if let Some(window) = weak.upgrade() {
                sync_date_time_view(&window, &snapshot);
            }
        });
    }

    {
        let weak = ui.as_weak();
        let date_time_state = Rc::clone(&date_time_state);
        ui.on_date_accepted(move |year, month, day| {
            let (log, snapshot) = {
                let mut st = date_time_state.borrow_mut();
                let log = st.on_date_accepted(year, month, day);
                (log, st.snapshot())
            };
            println!("{log}");
            if let Some(window) = weak.upgrade() {
                sync_date_time_view(&window, &snapshot);
            }
        });
    }

    {
        let weak = ui.as_weak();
        let date_time_state = Rc::clone(&date_time_state);
        ui.on_date_canceled(move || {
            let (log, snapshot) = {
                let mut st = date_time_state.borrow_mut();
                let log = st.on_date_canceled();
                (log, st.snapshot())
            };
            println!("{log}");
            if let Some(window) = weak.upgrade() {
                sync_date_time_view(&window, &snapshot);
            }
        });
    }

    {
        let weak = ui.as_weak();
        let date_time_state = Rc::clone(&date_time_state);
        ui.on_set_use_24_hour_format(move |use_24h| {
            let (log, snapshot) = {
                let mut st = date_time_state.borrow_mut();
                let log = st.set_use_24_hour_format(use_24h);
                (log, st.snapshot())
            };
            println!("{log}");
            if let Some(window) = weak.upgrade() {
                sync_date_time_view(&window, &snapshot);
            }
        });
    }

    {
        let weak = ui.as_weak();
        let date_time_state = Rc::clone(&date_time_state);
        ui.on_select_time_preset(move |idx| {
            let Some(preset) = date_time_picker::TimePreset::from_index(idx) else {
                return;
            };
            let (log, snapshot) = {
                let mut st = date_time_state.borrow_mut();
                let log = st.apply_time_preset(preset);
                (log, st.snapshot())
            };
            println!("{log}");
            if let Some(window) = weak.upgrade() {
                sync_date_time_view(&window, &snapshot);
            }
        });
    }

    {
        let weak = ui.as_weak();
        let date_time_state = Rc::clone(&date_time_state);
        ui.on_time_accepted(move |hour, minute, second| {
            let (log, snapshot) = {
                let mut st = date_time_state.borrow_mut();
                let log = st.on_time_accepted(hour, minute, second);
                (log, st.snapshot())
            };
            println!("{log}");
            if let Some(window) = weak.upgrade() {
                sync_date_time_view(&window, &snapshot);
            }
        });
    }

    {
        let weak = ui.as_weak();
        let date_time_state = Rc::clone(&date_time_state);
        ui.on_time_canceled(move || {
            let (log, snapshot) = {
                let mut st = date_time_state.borrow_mut();
                let log = st.on_time_canceled();
                (log, st.snapshot())
            };
            println!("{log}");
            if let Some(window) = weak.upgrade() {
                sync_date_time_view(&window, &snapshot);
            }
        });
    }

    {
        let weak = ui.as_weak();
        let date_time_state = Rc::clone(&date_time_state);
        ui.on_reset_date_time(move || {
            let (log, snapshot) = {
                let mut st = date_time_state.borrow_mut();
                let log = st.reset();
                (log, st.snapshot())
            };
            println!("{log}");
            if let Some(window) = weak.upgrade() {
                sync_date_time_view(&window, &snapshot);
            }
        });
    }

    // Phase 0-7: 2つ目の「知らせの窓」とメインウィンドウ上部欄同期の配線
    let notice_state = Rc::new(RefCell::new(notice::NoticeSpikeState::new()));
    let delayed_notice_timer: Rc<RefCell<Option<slint::Timer>>> = Rc::new(RefCell::new(None));
    let rescheduled_timers: Rc<RefCell<Vec<slint::Timer>>> = Rc::new(RefCell::new(Vec::new()));

    // Phase 0-8: SystemTrayIcon と閉鎖後のイベントループ・slint::Timer 継続配線
    let tray_state = Rc::new(RefCell::new(tray::TraySpikeState::new()));
    let tray_bg_timer = Rc::new(slint::Timer::default());

    {
        let snapshot = notice_state.borrow().snapshot();
        sync_notice_diagnostics_to_main(&ui, &snapshot);
    }
    {
        let snapshot = tray_state.borrow().snapshot();
        sync_tray_all(&ui, &tray_ui, &snapshot);
    }

    {
        let main_weak = ui.as_weak();
        let notice_weak = notice_ui.as_weak();
        let tray_weak = tray_ui.as_weak();
        let tray_state = Rc::clone(&tray_state);
        ui.window().on_close_requested(move || {
            let (should_quit, log, snapshot) = {
                let mut st = tray_state.borrow_mut();
                let (should_quit, log) = st.on_main_window_close_requested();
                (should_quit, log, st.snapshot())
            };
            println!("{log}");
            if let (Some(main_ui), Some(tray_ui)) = (main_weak.upgrade(), tray_weak.upgrade()) {
                sync_tray_all(&main_ui, &tray_ui, &snapshot);
            }
            if should_quit {
                if let Some(notice_window) = notice_weak.upgrade() {
                    let _ = notice_window.hide();
                }
                if let Some(tray_window) = tray_weak.upgrade() {
                    let _ = tray_window.hide();
                }
                let _ = slint::quit_event_loop();
            }
            slint::CloseRequestResponse::HideWindow
        });
    }

    {
        let main_weak = ui.as_weak();
        let notice_weak = notice_ui.as_weak();
        let notice_state = Rc::clone(&notice_state);
        ui.on_set_notice_corner(move |idx| {
            let Some(corner) = notice::NoticeCorner::from_index(idx) else {
                return;
            };
            let log = notice_state.borrow_mut().set_corner(corner);
            println!("{log}");
            if let (Some(main_ui), Some(notice_ui)) = (main_weak.upgrade(), notice_weak.upgrade()) {
                sync_notice_all(&main_ui, &notice_ui, &notice_state);
            }
        });
    }

    {
        let main_weak = ui.as_weak();
        let notice_weak = notice_ui.as_weak();
        let notice_state = Rc::clone(&notice_state);
        ui.on_set_font_base(move |px| {
            let log = notice_state.borrow_mut().set_font_base(px);
            println!("{log}");
            if let (Some(main_ui), Some(notice_ui)) = (main_weak.upgrade(), notice_weak.upgrade()) {
                sync_notice_all(&main_ui, &notice_ui, &notice_state);
            }
        });
    }

    {
        let main_weak = ui.as_weak();
        let notice_weak = notice_ui.as_weak();
        let notice_state = Rc::clone(&notice_state);
        ui.on_trigger_single_notice(move || {
            let (_item, log) = notice_state.borrow_mut().push_single_event();
            println!("{log}");
            if let (Some(main_ui), Some(notice_ui)) = (main_weak.upgrade(), notice_weak.upgrade()) {
                sync_notice_all(&main_ui, &notice_ui, &notice_state);
            }
        });
    }

    {
        let main_weak = ui.as_weak();
        let notice_weak = notice_ui.as_weak();
        let notice_state = Rc::clone(&notice_state);
        let delayed_notice_timer = Rc::clone(&delayed_notice_timer);
        ui.on_trigger_delayed_notice(move |minimize_main| {
            let msg = if minimize_main {
                "メインウィンドウを最小化しました。5秒後に知らせの窓を出します（他アプリへ切り替えても前面に出ます）。"
            } else {
                "5秒後に知らせの窓を出します。いまのうちに別のアプリや下の入力欄で文字を打ち続けてください。"
            };
            let log = {
                let mut st = notice_state.borrow_mut();
                st.set_pending_timer_message(msg);
                st.record_event_log(msg)
            };
            println!("{log}");

            if let Some(main_ui) = main_weak.upgrade() {
                let snapshot = notice_state.borrow().snapshot();
                sync_notice_diagnostics_to_main(&main_ui, &snapshot);
                if minimize_main {
                    let _ = notice_platform::minimize_main_window(main_ui.window());
                }
            }

            start_delayed_notice_timer(
                &delayed_notice_timer,
                &main_weak,
                &notice_weak,
                &notice_state,
            );
        });
    }

    {
        let main_weak = ui.as_weak();
        let notice_weak = notice_ui.as_weak();
        let notice_state = Rc::clone(&notice_state);
        ui.on_trigger_batch_six(move || {
            let log = notice_state.borrow_mut().push_batch_six();
            println!("{log}");
            if let (Some(main_ui), Some(notice_ui)) = (main_weak.upgrade(), notice_weak.upgrade()) {
                sync_notice_all(&main_ui, &notice_ui, &notice_state);
            }
        });
    }

    {
        let main_weak = ui.as_weak();
        let notice_weak = notice_ui.as_weak();
        let notice_state = Rc::clone(&notice_state);
        ui.on_trigger_missed_notice(move || {
            let (_item, log) = notice_state.borrow_mut().push_missed_notice();
            println!("{log}");
            if let (Some(main_ui), Some(notice_ui)) = (main_weak.upgrade(), notice_weak.upgrade()) {
                sync_notice_all(&main_ui, &notice_ui, &notice_state);
            }
        });
    }

    {
        let main_weak = ui.as_weak();
        let notice_weak = notice_ui.as_weak();
        let notice_state = Rc::clone(&notice_state);
        ui.on_focus_notice_window(move || {
            let Some(notice_ui) = notice_weak.upgrade() else {
                return;
            };
            let report = notice_platform::focus_notice_window_explicitly(notice_ui.window());
            notice_ui.invoke_focus_first_action();
            let snapshot = {
                let mut st = notice_state.borrow_mut();
                st.set_focus_check_text(report.clone());
                let log = st.record_event_log(report);
                println!("{log}");
                st.snapshot()
            };
            if let Some(main_ui) = main_weak.upgrade() {
                sync_notice_diagnostics_to_main(&main_ui, &snapshot);
            }
        });
    }

    {
        let main_weak = ui.as_weak();
        let notice_weak = notice_ui.as_weak();
        let notice_state = Rc::clone(&notice_state);
        ui.on_refresh_focus_info(move || {
            let (Some(main_ui), Some(notice_ui)) = (main_weak.upgrade(), notice_weak.upgrade())
            else {
                return;
            };
            let summary =
                notice_platform::current_focus_summary(main_ui.window(), notice_ui.window());
            let snapshot = {
                let mut st = notice_state.borrow_mut();
                st.set_focus_check_text(summary);
                st.snapshot()
            };
            sync_notice_diagnostics_to_main(&main_ui, &snapshot);
        });
    }

    {
        let main_weak = ui.as_weak();
        let notice_weak = notice_ui.as_weak();
        let notice_state = Rc::clone(&notice_state);
        let delayed_notice_timer = Rc::clone(&delayed_notice_timer);
        let rescheduled_timers = Rc::clone(&rescheduled_timers);
        ui.on_reset_notices(move || {
            delayed_notice_timer.borrow_mut().take();
            rescheduled_timers.borrow_mut().clear();
            let log = notice_state.borrow_mut().reset();
            println!("{log}");
            if let (Some(main_ui), Some(notice_ui)) = (main_weak.upgrade(), notice_weak.upgrade()) {
                sync_notice_all(&main_ui, &notice_ui, &notice_state);
            }
        });
    }

    // メインウィンドウ上部欄（MainNoticeBar）の操作コールバック
    {
        let main_weak = ui.as_weak();
        let notice_weak = notice_ui.as_weak();
        let notice_state = Rc::clone(&notice_state);
        ui.on_notice_acknowledge(move |id| {
            handle_notice_acknowledge(id, "メイン上部", &main_weak, &notice_weak, &notice_state);
        });
    }
    {
        let main_weak = ui.as_weak();
        let notice_weak = notice_ui.as_weak();
        let notice_state = Rc::clone(&notice_state);
        let rescheduled_timers = Rc::clone(&rescheduled_timers);
        ui.on_notice_remind_again(move |id| {
            handle_notice_remind_again(
                id,
                "メイン上部",
                &main_weak,
                &notice_weak,
                &notice_state,
                &rescheduled_timers,
            );
        });
    }
    {
        let main_weak = ui.as_weak();
        let notice_weak = notice_ui.as_weak();
        let notice_state = Rc::clone(&notice_state);
        ui.on_notice_open_card(move |id| {
            handle_notice_open_card(id, "メイン上部", &main_weak, &notice_weak, &notice_state);
        });
    }
    {
        let main_weak = ui.as_weak();
        let notice_weak = notice_ui.as_weak();
        let notice_state = Rc::clone(&notice_state);
        ui.on_notice_postpone_tomorrow(move |id| {
            handle_notice_postpone_tomorrow(
                id,
                "メイン上部",
                &main_weak,
                &notice_weak,
                &notice_state,
            );
        });
    }
    {
        let main_weak = ui.as_weak();
        let notice_weak = notice_ui.as_weak();
        let notice_state = Rc::clone(&notice_state);
        ui.on_notice_acknowledge_all(move || {
            handle_notice_acknowledge_all("メイン上部", &main_weak, &notice_weak, &notice_state);
        });
    }

    // 2つ目の「知らせの窓」（NoticeWindow）の操作コールバック
    {
        let main_weak = ui.as_weak();
        let notice_weak = notice_ui.as_weak();
        let notice_state = Rc::clone(&notice_state);
        notice_ui.on_acknowledge(move |id| {
            handle_notice_acknowledge(id, "知らせの窓", &main_weak, &notice_weak, &notice_state);
        });
    }
    {
        let main_weak = ui.as_weak();
        let notice_weak = notice_ui.as_weak();
        let notice_state = Rc::clone(&notice_state);
        let rescheduled_timers = Rc::clone(&rescheduled_timers);
        notice_ui.on_remind_again(move |id| {
            handle_notice_remind_again(
                id,
                "知らせの窓",
                &main_weak,
                &notice_weak,
                &notice_state,
                &rescheduled_timers,
            );
        });
    }
    {
        let main_weak = ui.as_weak();
        let notice_weak = notice_ui.as_weak();
        let notice_state = Rc::clone(&notice_state);
        notice_ui.on_open_card(move |id| {
            handle_notice_open_card(id, "知らせの窓", &main_weak, &notice_weak, &notice_state);
        });
    }
    {
        let main_weak = ui.as_weak();
        let notice_weak = notice_ui.as_weak();
        let notice_state = Rc::clone(&notice_state);
        notice_ui.on_postpone_tomorrow(move |id| {
            handle_notice_postpone_tomorrow(
                id,
                "知らせの窓",
                &main_weak,
                &notice_weak,
                &notice_state,
            );
        });
    }
    {
        let main_weak = ui.as_weak();
        let notice_weak = notice_ui.as_weak();
        let notice_state = Rc::clone(&notice_state);
        notice_ui.on_acknowledge_all(move || {
            handle_notice_acknowledge_all("知らせの窓", &main_weak, &notice_weak, &notice_state);
        });
    }

    // Phase 0-8: 3秒ごとの背景 slint::Timer（メインウィンドウ閉鎖中も動作し続けるか確認）
    {
        let main_weak = ui.as_weak();
        let tray_weak = tray_ui.as_weak();
        let tray_state = Rc::clone(&tray_state);
        tray_bg_timer.start(
            slint::TimerMode::Repeated,
            Duration::from_secs(3),
            move || {
                let main_visible = main_weak.upgrade().is_some_and(|w| w.window().is_visible());
                let (log, snapshot) = {
                    let mut st = tray_state.borrow_mut();
                    let log = st.on_timer_tick(main_visible);
                    (log, st.snapshot())
                };
                println!("{log}");
                if let (Some(main_ui), Some(tray_ui)) = (main_weak.upgrade(), tray_weak.upgrade()) {
                    sync_tray_all(&main_ui, &tray_ui, &snapshot);
                }
            },
        );
    }

    // トレイメニューとアイコンクリックの配線（アイコンクリックは tray.slint 側で open-app へ接続済み）
    {
        let main_weak = ui.as_weak();
        let tray_weak = tray_ui.as_weak();
        let tray_state = Rc::clone(&tray_state);
        tray_ui.on_open_app(move || {
            let (log, snapshot) = {
                let mut st = tray_state.borrow_mut();
                let log = st.on_tray_open_app();
                (log, st.snapshot())
            };
            println!("{log}");
            if let (Some(main_ui), Some(tray_ui)) = (main_weak.upgrade(), tray_weak.upgrade()) {
                if let Err(err) = notice_platform::bring_main_window_to_front(main_ui.window()) {
                    eprintln!("警告: メインウィンドウの表示に失敗しました: {err}");
                }
                sync_tray_all(&main_ui, &tray_ui, &snapshot);
            }
        });
    }

    {
        let main_weak = ui.as_weak();
        let tray_weak = tray_ui.as_weak();
        let tray_state = Rc::clone(&tray_state);
        tray_ui.on_quick_add_inbox(move || {
            let (log, snapshot) = {
                let mut st = tray_state.borrow_mut();
                let log = st.on_tray_quick_add();
                (log, st.snapshot())
            };
            println!("{log}");
            if let (Some(main_ui), Some(tray_ui)) = (main_weak.upgrade(), tray_weak.upgrade()) {
                if let Err(err) = notice_platform::bring_main_window_to_front(main_ui.window()) {
                    eprintln!("警告: メインウィンドウの表示に失敗しました: {err}");
                }
                main_ui.set_active_tab(6);
                main_ui.set_tray_pending_focus_inbox(true);
                sync_tray_all(&main_ui, &tray_ui, &snapshot);
            }
        });
    }

    {
        let main_weak = ui.as_weak();
        let notice_weak = notice_ui.as_weak();
        let tray_weak = tray_ui.as_weak();
        let tray_state = Rc::clone(&tray_state);
        tray_ui.on_quit_app(move || {
            let log = tray_state
                .borrow_mut()
                .record_log("[トレイ] 「fuda を終わる」でアプリを終了");
            println!("{log}");
            if let Some(notice_window) = notice_weak.upgrade() {
                let _ = notice_window.hide();
            }
            if let Some(main_window) = main_weak.upgrade() {
                let _ = main_window.hide();
            }
            if let Some(tray_icon) = tray_weak.upgrade() {
                let _ = tray_icon.hide();
            }
            let _ = slint::quit_event_loop();
        });
    }

    // Phase 0-8 タブ画面の操作配線
    {
        let main_weak = ui.as_weak();
        let tray_weak = tray_ui.as_weak();
        let tray_state = Rc::clone(&tray_state);
        ui.on_tray_set_close_behavior(move |idx| {
            let Some(behavior) = tray::CloseBehavior::from_index(idx) else {
                return;
            };
            let (log, snapshot) = {
                let mut st = tray_state.borrow_mut();
                let log = st.set_close_behavior(behavior);
                (log, st.snapshot())
            };
            println!("{log}");
            if let (Some(main_ui), Some(tray_ui)) = (main_weak.upgrade(), tray_weak.upgrade()) {
                sync_tray_all(&main_ui, &tray_ui, &snapshot);
            }
        });
    }

    {
        let main_weak = ui.as_weak();
        let tray_weak = tray_ui.as_weak();
        let tray_state = Rc::clone(&tray_state);
        ui.on_tray_toggle_visible(move || {
            let (next_visible, log, snapshot) = {
                let mut st = tray_state.borrow_mut();
                let next_visible = !st.snapshot().tray_visible;
                let log = st.set_tray_visible(next_visible);
                (next_visible, log, st.snapshot())
            };
            println!("{log}");
            if let (Some(main_ui), Some(tray_ui)) = (main_weak.upgrade(), tray_weak.upgrade()) {
                let res = if next_visible {
                    tray_ui.show()
                } else {
                    tray_ui.hide()
                };
                if let Err(err) = res {
                    eprintln!("警告: トレイ表示切替に失敗しました: {err}");
                }
                sync_tray_all(&main_ui, &tray_ui, &snapshot);
            }
        });
    }

    {
        let main_weak = ui.as_weak();
        let tray_weak = tray_ui.as_weak();
        let tray_state = Rc::clone(&tray_state);
        let tray_bg_timer = Rc::clone(&tray_bg_timer);
        ui.on_tray_toggle_bg_timer(move || {
            let (next_running, log, snapshot) = {
                let mut st = tray_state.borrow_mut();
                let next_running = !st.snapshot().timer_running;
                let log = st.set_timer_running(next_running);
                (next_running, log, st.snapshot())
            };
            println!("{log}");
            if next_running {
                tray_bg_timer.restart();
            } else {
                tray_bg_timer.stop();
            }
            if let (Some(main_ui), Some(tray_ui)) = (main_weak.upgrade(), tray_weak.upgrade()) {
                sync_tray_all(&main_ui, &tray_ui, &snapshot);
            }
        });
    }

    {
        let main_weak = ui.as_weak();
        let tray_weak = tray_ui.as_weak();
        let tray_state = Rc::clone(&tray_state);
        ui.on_tray_cycle_next_reminder(move || {
            let (log, snapshot) = {
                let mut st = tray_state.borrow_mut();
                let log = st.cycle_next_reminder();
                (log, st.snapshot())
            };
            println!("{log}");
            if let (Some(main_ui), Some(tray_ui)) = (main_weak.upgrade(), tray_weak.upgrade()) {
                sync_tray_all(&main_ui, &tray_ui, &snapshot);
            }
        });
    }

    {
        let main_weak = ui.as_weak();
        let tray_weak = tray_ui.as_weak();
        let tray_state = Rc::clone(&tray_state);
        ui.on_tray_hide_main_window(move || {
            let (ensured_tray_visible, log, snapshot) = {
                let mut st = tray_state.borrow_mut();
                let ensured = !st.snapshot().tray_visible;
                if ensured {
                    st.set_tray_visible(true);
                }
                st.set_pending_message(
                    "メインウィンドウを閉じました。トレイメニュー「fuda を開く」から戻せます。",
                );
                let log =
                    st.record_log("ボタン操作でメイン窓を閉じました（トレイと背景 Timer 継続中）");
                (ensured, log, st.snapshot())
            };
            println!("{log}");
            if let (Some(main_ui), Some(tray_ui)) = (main_weak.upgrade(), tray_weak.upgrade()) {
                if ensured_tray_visible {
                    let _ = tray_ui.show();
                }
                sync_tray_all(&main_ui, &tray_ui, &snapshot);
                let _ = main_ui.hide();
            }
        });
    }

    {
        let main_weak = ui.as_weak();
        let notice_weak = notice_ui.as_weak();
        let tray_weak = tray_ui.as_weak();
        let notice_state = Rc::clone(&notice_state);
        let tray_state = Rc::clone(&tray_state);
        let delayed_notice_timer = Rc::clone(&delayed_notice_timer);
        ui.on_tray_close_and_trigger_notice(move || {
            let msg =
                "メイン窓を閉じました。5秒後に知らせの窓が出ます（トレイから再表示できます）。";
            let (ensured_tray_visible, log, tray_snap, notice_snap) = {
                let mut n_st = notice_state.borrow_mut();
                n_st.set_pending_timer_message(msg);
                n_st.record_event_log(msg);

                let mut t_st = tray_state.borrow_mut();
                let ensured = !t_st.snapshot().tray_visible;
                if ensured {
                    t_st.set_tray_visible(true);
                }
                t_st.set_pending_message(msg);
                let log = t_st.record_log(msg);
                (ensured, log, t_st.snapshot(), n_st.snapshot())
            };
            println!("{log}");

            if let (Some(main_ui), Some(tray_ui)) = (main_weak.upgrade(), tray_weak.upgrade()) {
                if ensured_tray_visible {
                    let _ = tray_ui.show();
                }
                sync_notice_diagnostics_to_main(&main_ui, &notice_snap);
                sync_tray_all(&main_ui, &tray_ui, &tray_snap);
                let _ = main_ui.hide();
            }

            start_delayed_notice_timer(
                &delayed_notice_timer,
                &main_weak,
                &notice_weak,
                &notice_state,
            );
        });
    }

    {
        let main_weak = ui.as_weak();
        let tray_weak = tray_ui.as_weak();
        let tray_state = Rc::clone(&tray_state);
        ui.on_tray_quick_inbox_accepted(move |text| {
            let (should_clear, log, snapshot) = {
                let mut st = tray_state.borrow_mut();
                let (should_clear, log) = st.add_quick_inbox_card(text.as_str());
                (should_clear, log, st.snapshot())
            };
            println!("{log}");
            if let (Some(main_ui), Some(tray_ui)) = (main_weak.upgrade(), tray_weak.upgrade()) {
                if should_clear {
                    main_ui.set_tray_quick_inbox_text("".into());
                }
                sync_tray_all(&main_ui, &tray_ui, &snapshot);
            }
        });
    }

    {
        let main_weak = ui.as_weak();
        let tray_weak = tray_ui.as_weak();
        let tray_state = Rc::clone(&tray_state);
        let tray_bg_timer = Rc::clone(&tray_bg_timer);
        ui.on_tray_reset(move || {
            let (log, snapshot) = {
                let mut st = tray_state.borrow_mut();
                let log = st.reset();
                (log, st.snapshot())
            };
            println!("{log}");
            tray_bg_timer.restart();
            if let (Some(main_ui), Some(tray_ui)) = (main_weak.upgrade(), tray_weak.upgrade()) {
                let _ = tray_ui.show();
                main_ui.set_tray_quick_inbox_text("".into());
                sync_tray_all(&main_ui, &tray_ui, &snapshot);
            }
        });
    }

    // Phase 0-8b: 二重起動防止とローカル IPC サーバの起動
    let single_instance_state = Rc::new(RefCell::new(
        single_instance::SingleInstanceSpikeState::new(
            instance_lock.lock_path(),
            instance_lock.ipc_endpoint(),
        ),
    ));
    let si_delayed_timer: Rc<RefCell<Option<slint::Timer>>> = Rc::new(RefCell::new(None));
    {
        let snapshot = single_instance_state.borrow().snapshot();
        sync_single_instance_view(&ui, &snapshot);
    }

    {
        let main_weak = ui.as_weak();
        let tray_weak = tray_ui.as_weak();
        let si_state = Rc::clone(&single_instance_state);
        let tray_state = Rc::clone(&tray_state);
        ui.on_si_external_activation(move |sender_pid| {
            let req = single_instance::ActivationRequest {
                sender_pid: u32::try_from(sender_pid).ok(),
            };
            let si_snap = {
                let mut st = si_state.borrow_mut();
                let log = st.on_activation_received(req);
                println!("{log}");
                st.snapshot()
            };
            let tray_snap = {
                let mut st = tray_state.borrow_mut();
                st.set_pending_message("");
                st.record_log("[IPC] 2つ目の起動を検知して既存ウィンドウを手前に表示");
                st.snapshot()
            };
            if let Some(main_ui) = main_weak.upgrade() {
                if let Err(err) = notice_platform::bring_main_window_to_front(main_ui.window()) {
                    eprintln!("警告: 二重起動時の既存ウィンドウ表示に失敗しました: {err}");
                }
                sync_single_instance_view(&main_ui, &si_snap);
                if let Some(tray_ui) = tray_weak.upgrade() {
                    sync_tray_all(&main_ui, &tray_ui, &tray_snap);
                }
            }
        });
    }

    {
        let main_weak = ui.as_weak();
        let si_state = Rc::clone(&single_instance_state);
        ui.on_si_external_log(move |message| {
            let snapshot = {
                let mut st = si_state.borrow_mut();
                let log = st.record_log(message.as_str());
                println!("{log}");
                st.snapshot()
            };
            if let Some(main_ui) = main_weak.upgrade() {
                sync_single_instance_view(&main_ui, &snapshot);
            }
        });
    }

    let _single_instance_guard = {
        let main_weak = ui.as_weak();
        instance_lock.start_ipc_server(move |req| {
            let main_weak = main_weak.clone();
            let sender_pid = req
                .sender_pid
                .and_then(|pid| i32::try_from(pid).ok())
                .unwrap_or(-1);
            let _ = slint::invoke_from_event_loop(move || {
                if let Some(main_ui) = main_weak.upgrade() {
                    main_ui.invoke_si_external_activation(sender_pid);
                }
            });
        })?
    };

    {
        let main_weak = ui.as_weak();
        let si_state = Rc::clone(&single_instance_state);
        ui.on_si_spawn_second_instance(move || {
            let snapshot = {
                let mut st = si_state.borrow_mut();
                st.set_pending_message("2つ目の fuda-spike を起動して二重起動防止を検証中です。");
                let log = st.record_log("確認用に 2 つ目の fuda-spike プロセスを起動します");
                println!("{log}");
                st.snapshot()
            };
            if let Some(main_ui) = main_weak.upgrade() {
                sync_single_instance_view(&main_ui, &snapshot);
            }
            spawn_second_instance_async(main_weak.clone());
        });
    }

    {
        let main_weak = ui.as_weak();
        let tray_weak = tray_ui.as_weak();
        let si_state = Rc::clone(&single_instance_state);
        let tray_state = Rc::clone(&tray_state);
        let si_delayed_timer = Rc::clone(&si_delayed_timer);
        ui.on_si_close_and_spawn_second(move || {
            let msg = "メイン窓を閉じました。3秒後に2つ目を起動し、トレイ待機状態から復帰することを確認します。";
            let (ensured_tray_visible, si_snap, tray_snap) = {
                let mut s_st = si_state.borrow_mut();
                s_st.set_pending_message(msg);
                let log = s_st.record_log(msg);
                println!("{log}");

                let mut t_st = tray_state.borrow_mut();
                let ensured = !t_st.snapshot().tray_visible;
                if ensured {
                    t_st.set_tray_visible(true);
                }
                t_st.set_pending_message(msg);
                t_st.record_log(msg);
                (ensured, s_st.snapshot(), t_st.snapshot())
            };

            if let (Some(main_ui), Some(tray_ui)) = (main_weak.upgrade(), tray_weak.upgrade()) {
                if ensured_tray_visible {
                    let _ = tray_ui.show();
                }
                sync_single_instance_view(&main_ui, &si_snap);
                sync_tray_all(&main_ui, &tray_ui, &tray_snap);
                let _ = main_ui.hide();
            }

            let timer = slint::Timer::default();
            let main_weak_t = main_weak.clone();
            timer.start(
                slint::TimerMode::SingleShot,
                Duration::from_secs(3),
                move || {
                    spawn_second_instance_async(main_weak_t.clone());
                },
            );
            *si_delayed_timer.borrow_mut() = Some(timer);
        });
    }

    {
        let main_weak = ui.as_weak();
        let data_dir_for_ipc = data_dir.clone();
        ui.on_si_send_direct_ipc(move || {
            let main_weak = main_weak.clone();
            let dir = data_dir_for_ipc.clone();
            std::thread::spawn(move || {
                let (ok, detail) = single_instance::notify_existing_instance(&dir);
                let message = format!("直接ローカル IPC 送信 (ok={ok}): {detail}");
                let _ = slint::invoke_from_event_loop(move || {
                    if let Some(main_ui) = main_weak.upgrade() {
                        main_ui.invoke_si_external_log(message.into());
                    }
                });
            });
        });
    }

    {
        let main_weak = ui.as_weak();
        let si_state = Rc::clone(&single_instance_state);
        let si_delayed_timer = Rc::clone(&si_delayed_timer);
        ui.on_si_reset(move || {
            si_delayed_timer.borrow_mut().take();
            let snapshot = {
                let mut st = si_state.borrow_mut();
                let log = st.reset();
                println!("{log}");
                st.snapshot()
            };
            if let Some(main_ui) = main_weak.upgrade() {
                sync_single_instance_view(&main_ui, &snapshot);
            }
        });
    }

    // Phase 0-9: パソコンの通知（OS の通知センター）
    // mac-notification-sys による NSBundle swizzle より前に環境情報を取得しておく
    let os_notify_state = Rc::new(RefCell::new(os_notify::OsNotifySpikeState::new(
        os_notify::OsNotifyEnvironment::detect(),
    )));
    {
        let snapshot = os_notify_state.borrow().snapshot();
        println!(
            "OS 通知環境: {} ／ {}",
            snapshot.backend_label, snapshot.packaging_summary
        );
        sync_os_notify_view(&ui, &snapshot);
    }

    {
        let main_weak = ui.as_weak();
        let os_notify_state = Rc::clone(&os_notify_state);
        ui.on_os_notify_external_result(
            move |status_kind, title, time_text, with_notice_window, elapsed_ms, detail| {
                let payload = os_notify::OsNotificationPayload {
                    title: title.to_string(),
                    time_text: time_text.to_string(),
                };
                let elapsed = u128::try_from(elapsed_ms).unwrap_or(0);
                let outcome = match status_kind {
                    0 => os_notify::DeliveryOutcome::Sent {
                        elapsed_ms: elapsed,
                        detail: detail.to_string(),
                    },
                    1 => os_notify::DeliveryOutcome::SkippedDisabled,
                    _ => os_notify::DeliveryOutcome::Failed {
                        elapsed_ms: elapsed,
                        reason: detail.to_string(),
                    },
                };
                let snapshot = {
                    let mut st = os_notify_state.borrow_mut();
                    let log = st.on_delivery_finished(&payload, with_notice_window, &outcome);
                    println!("{log}");
                    st.snapshot()
                };
                if let Some(main_ui) = main_weak.upgrade() {
                    sync_os_notify_view(&main_ui, &snapshot);
                }
            },
        );
    }

    {
        let main_weak = ui.as_weak();
        let os_notify_state = Rc::clone(&os_notify_state);
        ui.on_os_notify_toggle_enabled(move || {
            let snapshot = {
                let mut st = os_notify_state.borrow_mut();
                let log = st.toggle_enabled();
                println!("{log}");
                st.snapshot()
            };
            if let Some(main_ui) = main_weak.upgrade() {
                sync_os_notify_view(&main_ui, &snapshot);
            }
        });
    }

    {
        let main_weak = ui.as_weak();
        let notice_weak = notice_ui.as_weak();
        let notice_state = Rc::clone(&notice_state);
        let os_notify_state = Rc::clone(&os_notify_state);
        ui.on_os_notify_send_with_notice_window(move || {
            // SPEC §5.9 / §9.5: パソコンの通知の成否や設定にかかわらず、知らせの窓は必ず先に出す
            let (notice_item, notice_log) = notice_state.borrow_mut().push_single_event();
            println!("{notice_log}");
            if let (Some(main_ui), Some(notice_ui)) = (main_weak.upgrade(), notice_weak.upgrade()) {
                sync_notice_all(&main_ui, &notice_ui, &notice_state);
            }

            // SPEC §5.9: パソコンの通知は同じ知らせの「タイトルと時刻だけ」を送る
            let payload = os_notify::OsNotificationPayload {
                title: notice_item.title,
                time_text: notice_item.header_text,
            };
            let (enabled, env, snapshot) = {
                let mut st = os_notify_state.borrow_mut();
                let enabled = st.is_enabled();
                let env = st.environment().clone();
                if enabled {
                    st.set_pending_message(
                        "パソコンの通知を送信中です（初回は OS の通知許可ダイアログが出る場合があります）...",
                    );
                }
                (enabled, env, st.snapshot())
            };
            if let Some(main_ui) = main_weak.upgrade() {
                sync_os_notify_view(&main_ui, &snapshot);
            }

            dispatch_os_notification_async(
                main_weak.clone(),
                payload,
                enabled,
                os_notify::DeliveryMode::Real,
                true,
                env,
            );
        });
    }

    {
        let main_weak = ui.as_weak();
        let os_notify_state = Rc::clone(&os_notify_state);
        ui.on_os_notify_send_os_only(move || {
            let (payload, enabled, env, snapshot) = {
                let mut st = os_notify_state.borrow_mut();
                let payload = st.next_payload();
                let enabled = st.is_enabled();
                let env = st.environment().clone();
                if enabled {
                    st.set_pending_message(
                        "パソコンの通知を送信中です（初回は OS の通知許可ダイアログが出る場合があります）...",
                    );
                }
                (payload, enabled, env, st.snapshot())
            };
            if let Some(main_ui) = main_weak.upgrade() {
                sync_os_notify_view(&main_ui, &snapshot);
            }

            dispatch_os_notification_async(
                main_weak.clone(),
                payload,
                enabled,
                os_notify::DeliveryMode::Real,
                false,
                env,
            );
        });
    }

    {
        let main_weak = ui.as_weak();
        let notice_weak = notice_ui.as_weak();
        let notice_state = Rc::clone(&notice_state);
        let os_notify_state = Rc::clone(&os_notify_state);
        ui.on_os_notify_simulate_failure_with_notice(move || {
            // 失敗時テストでも知らせの窓は必ず出す
            let (notice_item, notice_log) = notice_state.borrow_mut().push_single_event();
            println!("{notice_log}");
            if let (Some(main_ui), Some(notice_ui)) = (main_weak.upgrade(), notice_weak.upgrade()) {
                sync_notice_all(&main_ui, &notice_ui, &notice_state);
            }

            let payload = os_notify::OsNotificationPayload {
                title: notice_item.title,
                time_text: notice_item.header_text,
            };
            let (env, snapshot) = {
                let mut st = os_notify_state.borrow_mut();
                let env = st.environment().clone();
                st.set_pending_message("パソコンの通知の失敗時フォールバックを検証中です...");
                (env, st.snapshot())
            };
            if let Some(main_ui) = main_weak.upgrade() {
                sync_os_notify_view(&main_ui, &snapshot);
            }

            // 設定のオン／オフにかかわらず、模擬エラー経路を実行して失敗耐性を確認する
            dispatch_os_notification_async(
                main_weak.clone(),
                payload,
                true,
                os_notify::DeliveryMode::SimulateFailure,
                true,
                env,
            );
        });
    }

    {
        let main_weak = ui.as_weak();
        let os_notify_state = Rc::clone(&os_notify_state);
        ui.on_os_notify_reset(move || {
            let snapshot = {
                let mut st = os_notify_state.borrow_mut();
                let log = st.reset();
                println!("{log}");
                st.snapshot()
            };
            if let Some(main_ui) = main_weak.upgrade() {
                sync_os_notify_view(&main_ui, &snapshot);
            }
        });
    }

    // Phase 0-10: パソコンの起動時に動かす（既定オフ。起動時は読み取り専用の Refresh のみ実行）
    let login_item_state = Rc::new(RefCell::new(login_item::LoginItemSpikeState::new(
        login_item::LoginItemEnvironment::detect(login_item::LoginItemMode::Primary),
    )));
    {
        let (env, snapshot) = {
            let st = login_item_state.borrow();
            (st.environment().clone(), st.snapshot())
        };
        println!(
            "起動時自動起動環境: {} ／ {}",
            snapshot.backend_label, snapshot.packaging_summary
        );
        sync_login_item_view(&ui, &snapshot);
        dispatch_login_item_async(ui.as_weak(), env, login_item::LoginItemOperation::Refresh);
    }

    {
        let main_weak = ui.as_weak();
        let login_item_state = Rc::clone(&login_item_state);
        ui.on_login_item_external_result(
            move |succeeded,
                  op_kind,
                  status_kind,
                  elapsed_ms,
                  detail_or_reason,
                  artifact_preview,
                  unknown_raw| {
                let operation = match op_kind {
                    0 => login_item::LoginItemOperation::Refresh,
                    1 => login_item::LoginItemOperation::Enable,
                    2 => login_item::LoginItemOperation::Disable,
                    3 => login_item::LoginItemOperation::Cleanup,
                    _ => login_item::LoginItemOperation::SimulateFailure,
                };
                let elapsed = u128::try_from(elapsed_ms).unwrap_or(0);
                let outcome = if succeeded {
                    let status = match status_kind {
                        0 => login_item::LoginItemStatus::Disabled,
                        1 => login_item::LoginItemStatus::Enabled,
                        2 => login_item::LoginItemStatus::RequiresApproval,
                        3 => login_item::LoginItemStatus::NotFound,
                        _ => login_item::LoginItemStatus::Unknown(unknown_raw.to_string()),
                    };
                    login_item::LoginItemOutcome::Succeeded {
                        operation,
                        status,
                        elapsed_ms: elapsed,
                        detail: detail_or_reason.to_string(),
                        artifact_preview: artifact_preview.to_string(),
                    }
                } else {
                    login_item::LoginItemOutcome::Failed {
                        operation,
                        elapsed_ms: elapsed,
                        reason: detail_or_reason.to_string(),
                    }
                };

                let snapshot = {
                    let mut st = login_item_state.borrow_mut();
                    let log = st.on_operation_finished(&outcome);
                    println!("{log}");
                    st.snapshot()
                };
                if let Some(main_ui) = main_weak.upgrade() {
                    sync_login_item_view(&main_ui, &snapshot);
                }
            },
        );
    }

    {
        let main_weak = ui.as_weak();
        let login_item_state = Rc::clone(&login_item_state);
        ui.on_login_item_set_mode(move |mode_idx| {
            let Some(mode) = login_item::LoginItemMode::from_index(mode_idx) else {
                return;
            };
            let (env, snapshot) = {
                let mut st = login_item_state.borrow_mut();
                let log = st.set_mode(mode);
                println!("{log}");
                st.set_pending_message("選択した方式の状態を確認中です...");
                (st.environment().clone(), st.snapshot())
            };
            if let Some(main_ui) = main_weak.upgrade() {
                sync_login_item_view(&main_ui, &snapshot);
            }
            dispatch_login_item_async(
                main_weak.clone(),
                env,
                login_item::LoginItemOperation::Refresh,
            );
        });
    }

    {
        let main_weak = ui.as_weak();
        let login_item_state = Rc::clone(&login_item_state);
        ui.on_login_item_toggle_enabled(move || {
            let (op, env, snapshot) = {
                let mut st = login_item_state.borrow_mut();
                let op = if st.is_enabled() {
                    st.set_pending_message("「パソコンを起動したら動かす」をオフにしています...");
                    login_item::LoginItemOperation::Disable
                } else {
                    st.set_pending_message("「パソコンを起動したら動かす」をオンにしています...");
                    login_item::LoginItemOperation::Enable
                };
                (op, st.environment().clone(), st.snapshot())
            };
            if let Some(main_ui) = main_weak.upgrade() {
                sync_login_item_view(&main_ui, &snapshot);
            }
            dispatch_login_item_async(main_weak.clone(), env, op);
        });
    }

    {
        let main_weak = ui.as_weak();
        let login_item_state = Rc::clone(&login_item_state);
        ui.on_login_item_enable_from_banner(move || {
            let (env, snapshot) = {
                let mut st = login_item_state.borrow_mut();
                st.set_pending_message("状態バーの案内ボタンから起動時実行をオンにしています...");
                let log = st.record_log("初回案内ボタン［パソコンの起動時にも動かす］を押しました");
                println!("{log}");
                (st.environment().clone(), st.snapshot())
            };
            if let Some(main_ui) = main_weak.upgrade() {
                sync_login_item_view(&main_ui, &snapshot);
            }
            dispatch_login_item_async(
                main_weak.clone(),
                env,
                login_item::LoginItemOperation::Enable,
            );
        });
    }

    {
        let main_weak = ui.as_weak();
        let login_item_state = Rc::clone(&login_item_state);
        ui.on_login_item_refresh_status(move || {
            let (env, snapshot) = {
                let mut st = login_item_state.borrow_mut();
                st.set_pending_message("OS 側の登録状態を読み直しています...");
                (st.environment().clone(), st.snapshot())
            };
            if let Some(main_ui) = main_weak.upgrade() {
                sync_login_item_view(&main_ui, &snapshot);
            }
            dispatch_login_item_async(
                main_weak.clone(),
                env,
                login_item::LoginItemOperation::Refresh,
            );
        });
    }

    {
        let main_weak = ui.as_weak();
        let login_item_state = Rc::clone(&login_item_state);
        ui.on_login_item_cleanup_registration(move || {
            let (env, snapshot) = {
                let mut st = login_item_state.borrow_mut();
                st.set_pending_message("確認用の自動起動登録を削除しています...");
                (st.environment().clone(), st.snapshot())
            };
            if let Some(main_ui) = main_weak.upgrade() {
                sync_login_item_view(&main_ui, &snapshot);
            }
            dispatch_login_item_async(
                main_weak.clone(),
                env,
                login_item::LoginItemOperation::Cleanup,
            );
        });
    }

    {
        let main_weak = ui.as_weak();
        let login_item_state = Rc::clone(&login_item_state);
        ui.on_login_item_simulate_failure(move || {
            let (env, snapshot) = {
                let mut st = login_item_state.borrow_mut();
                st.set_pending_message("登録失敗時のフォールバックを検証しています...");
                (st.environment().clone(), st.snapshot())
            };
            if let Some(main_ui) = main_weak.upgrade() {
                sync_login_item_view(&main_ui, &snapshot);
            }
            dispatch_login_item_async(
                main_weak.clone(),
                env,
                login_item::LoginItemOperation::SimulateFailure,
            );
        });
    }

    {
        let main_weak = ui.as_weak();
        let login_item_state = Rc::clone(&login_item_state);
        ui.on_login_item_reset(move || {
            let (env, snapshot) = {
                let mut st = login_item_state.borrow_mut();
                let log = st.reset();
                println!("{log}");
                (st.environment().clone(), st.snapshot())
            };
            if let Some(main_ui) = main_weak.upgrade() {
                sync_login_item_view(&main_ui, &snapshot);
            }
            dispatch_login_item_async(
                main_weak.clone(),
                env,
                login_item::LoginItemOperation::Refresh,
            );
        });
    }

    // Phase 0-11: スリープ復帰時の slint::Timer 挙動と OS スリープ復帰通知の配線
    let main_weak_for_wake = ui.as_weak();
    let (_sleep_wake_observer, wake_observer_summary) =
        sleep_timer::OsSleepWakeObserver::install(move |kind| {
            let weak = main_weak_for_wake.clone();
            let code = kind.to_code();
            let _ = slint::invoke_from_event_loop(move || {
                if let Some(main_ui) = weak.upgrade() {
                    main_ui.invoke_sleep_external_event(code);
                }
            });
        });
    let sleep_timer_state = Rc::new(RefCell::new(sleep_timer::SleepTimerSpikeState::new(
        wake_observer_summary,
    )));
    let sleep_probe_timer = Rc::new(slint::Timer::default());
    {
        let snapshot = sleep_timer_state.borrow().snapshot();
        println!(
            "スリープ復帰計測: {} ／ 周期={}",
            snapshot.os_wake_observer_summary,
            snapshot.interval.label()
        );
        sync_sleep_timer_view(&ui, &snapshot);
    }

    {
        let main_weak = ui.as_weak();
        let notice_weak = notice_ui.as_weak();
        let notice_state = Rc::clone(&notice_state);
        let sleep_timer_state = Rc::clone(&sleep_timer_state);
        let initial_duration = sleep_timer_state.borrow().snapshot().interval.duration();
        sleep_probe_timer.start(slint::TimerMode::Repeated, initial_duration, move || {
            let (outcome, snapshot) = {
                let mut st = sleep_timer_state.borrow_mut();
                let outcome = st.on_timer_tick();
                (outcome, st.snapshot())
            };
            apply_sleep_check_outcome(&outcome, &snapshot, &main_weak, &notice_weak, &notice_state);
        });
    }

    {
        let main_weak = ui.as_weak();
        let notice_weak = notice_ui.as_weak();
        let notice_state = Rc::clone(&notice_state);
        let sleep_timer_state = Rc::clone(&sleep_timer_state);
        ui.on_sleep_external_event(move |code| {
            let Some(kind) = sleep_timer::WakeNotificationKind::from_code(code) else {
                return;
            };
            let (outcome, snapshot) = {
                let mut st = sleep_timer_state.borrow_mut();
                let outcome = st.on_os_wake_event(kind);
                (outcome, st.snapshot())
            };
            apply_sleep_check_outcome(&outcome, &snapshot, &main_weak, &notice_weak, &notice_state);
        });
    }

    {
        let main_weak = ui.as_weak();
        let sleep_timer_state = Rc::clone(&sleep_timer_state);
        let sleep_probe_timer = Rc::clone(&sleep_probe_timer);
        ui.on_sleep_set_interval(move |idx| {
            let Some(interval) = sleep_timer::SleepTimerInterval::from_index(idx) else {
                return;
            };
            let (log, snapshot) = {
                let mut st = sleep_timer_state.borrow_mut();
                let log = st.set_interval(interval);
                (log, st.snapshot())
            };
            println!("{log}");
            sleep_probe_timer.set_interval(interval.duration());
            if let Some(main_ui) = main_weak.upgrade() {
                sync_sleep_timer_view(&main_ui, &snapshot);
            }
        });
    }

    {
        let main_weak = ui.as_weak();
        let sleep_timer_state = Rc::clone(&sleep_timer_state);
        ui.on_sleep_set_threshold(move |idx| {
            let Some(mode) = sleep_timer::SleepThresholdMode::from_index(idx) else {
                return;
            };
            let (log, snapshot) = {
                let mut st = sleep_timer_state.borrow_mut();
                let log = st.set_threshold_mode(mode);
                (log, st.snapshot())
            };
            println!("{log}");
            if let Some(main_ui) = main_weak.upgrade() {
                sync_sleep_timer_view(&main_ui, &snapshot);
            }
        });
    }

    {
        let main_weak = ui.as_weak();
        let sleep_timer_state = Rc::clone(&sleep_timer_state);
        let sleep_probe_timer = Rc::clone(&sleep_probe_timer);
        ui.on_sleep_toggle_running(move || {
            let (next_running, log, snapshot) = {
                let mut st = sleep_timer_state.borrow_mut();
                let next_running = !st.snapshot().running;
                let log = st.set_running(next_running);
                (next_running, log, st.snapshot())
            };
            println!("{log}");
            if next_running {
                sleep_probe_timer.restart();
            } else {
                sleep_probe_timer.stop();
            }
            if let Some(main_ui) = main_weak.upgrade() {
                sync_sleep_timer_view(&main_ui, &snapshot);
            }
        });
    }

    {
        let main_weak = ui.as_weak();
        let sleep_timer_state = Rc::clone(&sleep_timer_state);
        ui.on_sleep_toggle_immediate_wake(move || {
            let (log, snapshot) = {
                let mut st = sleep_timer_state.borrow_mut();
                let (_enabled, log) = st.toggle_immediate_check_on_wake();
                (log, st.snapshot())
            };
            println!("{log}");
            if let Some(main_ui) = main_weak.upgrade() {
                sync_sleep_timer_view(&main_ui, &snapshot);
            }
        });
    }

    {
        let main_weak = ui.as_weak();
        let sleep_timer_state = Rc::clone(&sleep_timer_state);
        ui.on_sleep_schedule_test_reminder(move || {
            let (log, snapshot) = {
                let mut st = sleep_timer_state.borrow_mut();
                let log = st.schedule_test_reminder_in(30);
                (log, st.snapshot())
            };
            println!("{log}");
            if let Some(main_ui) = main_weak.upgrade() {
                sync_sleep_timer_view(&main_ui, &snapshot);
            }
        });
    }

    {
        let main_weak = ui.as_weak();
        let notice_weak = notice_ui.as_weak();
        let notice_state = Rc::clone(&notice_state);
        let sleep_timer_state = Rc::clone(&sleep_timer_state);
        ui.on_sleep_simulate_sleep(move || {
            let (outcome, snapshot) = {
                let mut st = sleep_timer_state.borrow_mut();
                let outcome = st.simulate_sleep_recovery(180);
                (outcome, st.snapshot())
            };
            apply_sleep_check_outcome(&outcome, &snapshot, &main_weak, &notice_weak, &notice_state);
        });
    }

    {
        let main_weak = ui.as_weak();
        let sleep_timer_state = Rc::clone(&sleep_timer_state);
        let sleep_probe_timer = Rc::clone(&sleep_probe_timer);
        ui.on_sleep_reset(move || {
            let (log, snapshot) = {
                let mut st = sleep_timer_state.borrow_mut();
                let log = st.reset();
                (log, st.snapshot())
            };
            println!("{log}");
            if snapshot.running {
                sleep_probe_timer.restart();
            }
            if let Some(main_ui) = main_weak.upgrade() {
                sync_sleep_timer_view(&main_ui, &snapshot);
            }
        });
    }

    ui.show()?;
    tray_ui.show()?;
    slint::run_event_loop()?;
    Ok(())
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;

    #[test]
    fn sqlite_version_returns_v3() {
        let version = sqlite_version().expect("メモリ上の SQLite バージョン取得に失敗");
        assert!(
            version.starts_with("3."),
            "想定外の SQLite バージョン: {version}"
        );
    }

    #[test]
    fn sqlite_in_memory_foreign_keys_and_crud_work() {
        let conn = rusqlite::Connection::open_in_memory().expect("メモリDBの作成に失敗");
        conn.execute_batch(
            "PRAGMA foreign_keys = ON;
             CREATE TABLE parent (id INTEGER PRIMARY KEY);
             CREATE TABLE child (
                 id INTEGER PRIMARY KEY,
                 parent_id INTEGER NOT NULL REFERENCES parent(id)
             );",
        )
        .expect("テスト用テーブルの作成に失敗");

        conn.execute("INSERT INTO parent (id) VALUES (1)", [])
            .expect("親行の挿入に失敗");
        conn.execute("INSERT INTO child (id, parent_id) VALUES (10, 1)", [])
            .expect("子行の挿入に失敗");

        let count: i64 = conn
            .query_row("SELECT COUNT(*) FROM child WHERE parent_id = 1", [], |r| {
                r.get(0)
            })
            .expect("子行の取得に失敗");
        assert_eq!(count, 1);

        // 外部キー制約が有効になっていることを確認する
        let fk_err = conn.execute("INSERT INTO child (id, parent_id) VALUES (11, 999)", []);
        assert!(fk_err.is_err(), "foreign_keys = ON なのに不正挿入が通った");
    }

    #[test]
    fn bundled_biz_udp_gothic_fonts_and_license_exist() {
        let manifest_dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
        let fonts_dir = manifest_dir.join("fonts");

        for font_file in ["BIZUDPGothic-Regular.ttf", "BIZUDPGothic-Bold.ttf"] {
            let path = fonts_dir.join(font_file);
            let bytes = std::fs::read(&path)
                .unwrap_or_else(|e| panic!("フォントファイル読込失敗 ({}): {e}", path.display()));
            assert!(
                bytes.len() > 4,
                "フォントファイルが空または小さすぎます: {}",
                path.display()
            );
            assert_eq!(
                &bytes[..4],
                &[0x00, 0x01, 0x00, 0x00],
                "TrueType マジックバイトが一致しません: {}",
                path.display()
            );
        }

        let ofl_path = fonts_dir.join("OFL.txt");
        let ofl_text = std::fs::read_to_string(&ofl_path)
            .unwrap_or_else(|e| panic!("OFL.txt 読込失敗 ({}): {e}", ofl_path.display()));
        assert!(
            ofl_text.contains("SIL OPEN FONT LICENSE Version 1.1"),
            "OFL.txt に SIL OPEN FONT LICENSE Version 1.1 が含まれていません"
        );
    }

    #[test]
    fn ime_state_records_accepted_and_adds_non_empty_card() {
        let mut state = ImeSpikeState::default();

        // 空白のみの入力ではカード一覧に追加されないが、accepted 回数とログは記録される
        let (empty_log, should_clear_empty) = state.on_line_accepted("   ");
        assert!(!should_clear_empty);
        assert_eq!(state.accepted_count, 1);
        assert!(state.added_cards_text().is_empty());
        assert!(empty_log.contains("[LineEdit] accepted"));

        // 通常の日本語入力はカード一覧に追加され、クリアフラグが true になる
        let (_log, should_clear) = state.on_line_accepted("  歯医者の予約  ");
        assert!(should_clear);
        assert_eq!(state.accepted_count, 2);
        assert_eq!(state.added_cards_text(), "1. 歯医者の予約");

        // ログ上限 12 件を超えた場合、古いログから押し出されて最新 12 件だけ残る
        for i in 1..=15 {
            state.on_line_edited(&format!("候補{i}"));
        }
        assert_eq!(state.line_edited_count, 15);
        assert_eq!(state.logs.len(), MAX_EVENT_LOGS);
        let log_text = state.event_log_text();
        assert!(log_text.contains("候補15"));
        assert!(!log_text.contains("候補1\""));
    }

    #[test]
    fn ime_state_counts_multiline_japanese_text() {
        let mut state = ImeSpikeState::default();

        let (lines, chars, _) = state.on_multi_edited("明日の予定");
        assert_eq!(lines, 1);
        assert_eq!(chars, 5);

        let (lines, chars, _) = state.on_multi_edited("１行目：歯医者\n２行目：買い物\n");
        assert_eq!(lines, 3);
        assert_eq!(chars, 16);

        let (lines, chars, _) = state.on_multi_edited("1行目\r\n2行目");
        assert_eq!(lines, 2);
        assert_eq!(chars, 7);

        state.on_key_pressed("TextEdit", "Return", false);
        assert!(!state.event_log_text().is_empty());

        state.clear();
        assert_eq!(state.seq, 0);
        assert_eq!(state.accepted_count, 0);
        assert_eq!(state.line_edited_count, 0);
        assert!(state.added_cards_text().is_empty());
        assert!(state.event_log_text().is_empty());
    }

    fn ttf_table_offset(bytes: &[u8], tag: &[u8; 4]) -> usize {
        let num_tables = usize::from(u16::from_be_bytes([bytes[4], bytes[5]]));
        for i in 0..num_tables {
            let rec = 12 + i * 16;
            if &bytes[rec..rec + 4] == tag {
                return u32::from_be_bytes([
                    bytes[rec + 8],
                    bytes[rec + 9],
                    bytes[rec + 10],
                    bytes[rec + 11],
                ]) as usize;
            }
        }
        panic!(
            "TTF テーブルが見つかりません: {}",
            String::from_utf8_lossy(tag)
        );
    }

    #[test]
    fn bundled_biz_udp_gothic_vertical_metrics_are_1em() {
        let fonts_dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("fonts");

        for font_file in ["BIZUDPGothic-Regular.ttf", "BIZUDPGothic-Bold.ttf"] {
            let path = fonts_dir.join(font_file);
            let bytes = std::fs::read(&path)
                .unwrap_or_else(|e| panic!("フォント読込失敗 ({}): {e}", path.display()));

            let head = ttf_table_offset(&bytes, b"head");
            let units_per_em = u16::from_be_bytes([bytes[head + 18], bytes[head + 19]]);

            let hhea = ttf_table_offset(&bytes, b"hhea");
            let ascender = i16::from_be_bytes([bytes[hhea + 4], bytes[hhea + 5]]);
            let descender = i16::from_be_bytes([bytes[hhea + 6], bytes[hhea + 7]]);
            let line_gap = i16::from_be_bytes([bytes[hhea + 8], bytes[hhea + 9]]);

            let natural_line_height =
                i32::from(ascender) - i32::from(descender) + i32::from(line_gap);
            assert_eq!(
                natural_line_height,
                i32::from(units_per_em),
                "{font_file} の natural line height が 1.0em ではありません"
            );
        }
    }

    #[test]
    fn pending_focus_tracks_only_when_move_succeeds() {
        assert_eq!(
            resolve_pending_focus(true, 2, 1),
            PendingFocus {
                card_id: 2,
                role: 1
            }
        );
        // 範囲外ロール番号はカード本体(0)へ丸める
        assert_eq!(
            resolve_pending_focus(true, 3, 99),
            PendingFocus {
                card_id: 3,
                role: 0
            }
        );
        // 無操作（moved = false）時は復元対象をクリアする
        assert_eq!(resolve_pending_focus(false, 2, 1), PendingFocus::none());
    }

    #[test]
    fn to_ui_cards_sets_move_buttons_and_parse_drop_args_guards_bounds() {
        use slint::Model;

        let single = to_ui_cards(&[board_drag::BoardCard {
            id: 10,
            title: "単体".to_string(),
            meta: "メタ".to_string(),
        }]);
        let row = single.row_data(0).expect("1件目が取得できるはず");
        assert!(!row.can_move_up);
        assert!(!row.can_move_down);

        let three = to_ui_cards(&[
            board_drag::BoardCard {
                id: 1,
                title: "A".to_string(),
                meta: "".to_string(),
            },
            board_drag::BoardCard {
                id: 2,
                title: "B".to_string(),
                meta: "".to_string(),
            },
            board_drag::BoardCard {
                id: 3,
                title: "C".to_string(),
                meta: "".to_string(),
            },
        ]);
        assert!(!three.row_data(0).unwrap().can_move_up);
        assert!(three.row_data(0).unwrap().can_move_down);
        assert!(three.row_data(1).unwrap().can_move_up);
        assert!(three.row_data(1).unwrap().can_move_down);
        assert!(three.row_data(2).unwrap().can_move_up);
        assert!(!three.row_data(2).unwrap().can_move_down);

        assert_eq!(
            parse_drop_args(0, 0),
            Some((board_drag::BoardColumn::Todo, 0))
        );
        assert_eq!(
            parse_drop_args(1, 3),
            Some((board_drag::BoardColumn::Doing, 3))
        );
        assert_eq!(parse_drop_args(-1, 0), None);
        assert_eq!(parse_drop_args(2, 0), None);
        assert_eq!(parse_drop_args(0, -1), None);
    }

    #[test]
    fn to_ui_notices_preserves_fields_and_order() {
        use slint::Model;

        let items = vec![
            notice::NoticeItem {
                id: 7,
                header_text: "9:30 の知らせ".to_string(),
                title: "歯医者".to_string(),
                detail_text: "10:00〜11:00（あと30分）".to_string(),
                is_task: false,
                is_missed: true,
            },
            notice::NoticeItem {
                id: 3,
                header_text: "13:00 の知らせ".to_string(),
                title: "買い物".to_string(),
                detail_text: "今日（やること）".to_string(),
                is_task: true,
                is_missed: false,
            },
        ];
        let model = to_ui_notices(&items);
        assert_eq!(model.row_count(), 2);
        let first = model.row_data(0).expect("1件目が取得できるはず");
        assert_eq!(first.id, 7);
        assert_eq!(first.title.as_str(), "歯医者");
        assert!(!first.is_task);
        assert!(first.is_missed);

        let second = model.row_data(1).expect("2件目が取得できるはず");
        assert_eq!(second.id, 3);
        assert!(second.is_task);
        assert!(!second.is_missed);
    }
}
