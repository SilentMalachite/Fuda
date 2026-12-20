//! 300ms 待って自動保存するしくみと状態バー「保存済み」制御（SPEC §6.4, §6.5, §9.1, §10.2）。
//!
//! - 入力のたびに `slint::Timer`（300ms・単発）を張り直し、手が止まって 300ms 後に DB へ保存する。
//! - 同じ入力欄にいるあいだの連続自動保存は 1 つの `Command::UpdateCardText`
//!   （`before` = 編集開始前の値、`after` = 最新値）へまとめ、欄から出たとき／別カードへ移ったとき／
//!   アプリ終了時にちょうど 1 単位として [`History`] へ積む（SPEC §6.4）。
//! - 状態バー右端の「保存済み」は入力のたびに書き換えず、1 秒以上かかったときだけ「保存中…」にする（SPEC §6.5）。

use std::cell::RefCell;
use std::rc::Rc;
use std::time::Duration;

use fuda_core::{Clock, Command, Connection, service};
use slint::{ComponentHandle, Timer, TimerMode};

use crate::bridge::{set_status, show_error};
use crate::history::History;
use crate::ui::{AppWindow, Bridge, StatusKind};

/// 自動保存までの待ち時間（SPEC §6.4, §9.1）
pub const AUTOSAVE_DELAY: Duration = Duration::from_millis(300);

/// 「保存中…」表示に切り替えるしきい値（SPEC §6.5: 1 秒以上かかったときだけ）
pub const SAVING_INDICATOR_THRESHOLD: Duration = Duration::from_secs(1);

/// 状態バー右端の通常表示
pub const LABEL_SAVED: &str = "保存済み";

pub(crate) const LABEL_UNSAVED: &str = "未保存";

/// 保存に 1 秒以上かかったときだけの表示
pub const LABEL_SAVING: &str = "保存中…";

/// まだ DB へ書き込んでいない保留中のカード本文・タイトル編集
#[derive(Debug, Clone, PartialEq, Eq)]
struct PendingCardTextEdit {
    card_id: i64,
    title: String,
    body: String,
}

#[derive(Default)]
struct AutosaveState {
    pending: Option<PendingCardTextEdit>,
    /// 現在の編集セッション（1 つの欄に入ってから出るまで）で DB 保存済みの集約コマンド
    session_command: Option<Command>,
}

/// 300ms デバウンス自動保存と編集セッションの履歴まとめを管理するコントローラ
pub struct AutosaveController {
    app_weak: slint::Weak<AppWindow>,
    conn: Rc<RefCell<Connection>>,
    history: Rc<RefCell<History>>,
    clock: Rc<dyn Clock>,
    state: Rc<RefCell<AutosaveState>>,
    timer: Timer,
}

impl AutosaveController {
    /// 自動保存コントローラを作成する
    pub fn new(
        app: &AppWindow,
        conn: Rc<RefCell<Connection>>,
        history: Rc<RefCell<History>>,
        clock: Rc<dyn Clock>,
    ) -> Rc<Self> {
        Rc::new(Self {
            app_weak: app.as_weak(),
            conn,
            history,
            clock,
            state: Rc::new(RefCell::new(AutosaveState::default())),
            timer: Timer::default(),
        })
    }

    /// カードのタイトル・本文の編集を受け付け、300ms 後に DB へ自動保存するよう予約する。
    ///
    /// 別カードの未保存編集や未確定セッションが残っていれば先に確定させてから予約する。
    /// 切替前の保存が失敗したときは元の下書きを保ち、新しい編集を受け付けない。
    #[must_use]
    pub fn schedule_card_text_edit(
        self: &Rc<Self>,
        card_id: i64,
        title: impl Into<String>,
        body: impl Into<String>,
    ) -> bool {
        let switched_card = {
            let st = self.state.borrow();
            let pending_other = st.pending.as_ref().is_some_and(|p| p.card_id != card_id);
            let session_other = match st.session_command.as_ref() {
                Some(Command::UpdateCardText { card_id: prev, .. }) => *prev != card_id,
                _ => false,
            };
            pending_other || session_other
        };
        if switched_card && !self.finish_editing_session() {
            return false;
        }

        if let Some(window) = self.app_weak.upgrade() {
            let bridge = window.global::<Bridge>();
            match bridge.get_status_kind() {
                // 次の Undo は入力中の編集を確定してから行うため、前の操作の案内を消す。
                StatusKind::Message if !bridge.get_operation_message().is_empty() => {
                    set_status(&window, "", false);
                }
                // 新しい入力を、以前の警告に対する再クローズで破棄しない。
                StatusKind::CloseWarning => show_error(&window, StatusKind::SaveError),
                _ => {}
            }
        }

        {
            let mut st = self.state.borrow_mut();
            st.pending = Some(PendingCardTextEdit {
                card_id,
                title: title.into(),
                body: body.into(),
            });
        }

        // 300ms の単発タイマーを張り直す（状態バー「保存済み」は入力のたびに変えない）
        let controller_weak = Rc::downgrade(self);
        self.timer
            .start(TimerMode::SingleShot, AUTOSAVE_DELAY, move || {
                if let Some(controller) = controller_weak.upgrade() {
                    controller.flush_pending();
                }
            });
        true
    }

    /// 保留中の入力があればタイマーを止めて即座に DB へ保存し、セッション内コマンドへ集約する。
    ///
    /// 保存を実行して成功した場合は `true`、保留なしまたは失敗時は `false` を返す。
    pub fn flush_pending(&self) -> bool {
        self.timer.stop();
        let Some(edit) = self.state.borrow_mut().pending.take() else {
            return false;
        };

        let result = {
            let mut db = self.conn.borrow_mut();
            service::update_card_text(
                &mut db,
                self.clock.as_ref(),
                edit.card_id,
                edit.title.clone(),
                edit.body.clone(),
            )
        };

        match result {
            Ok(action) => {
                {
                    let mut st = self.state.borrow_mut();
                    let merged = st
                        .session_command
                        .as_mut()
                        .is_some_and(|existing| existing.try_merge_text_edit(&action.command));
                    if !merged {
                        st.session_command = Some(action.command);
                    }
                }
                if let Some(window) = self.app_weak.upgrade() {
                    let b = window.global::<Bridge>();
                    if i64::from(b.get_opened_card_id()) == action.value.id {
                        b.set_opened_card_title(action.value.title.into());
                    }
                    if b.get_status_kind() != StatusKind::Message {
                        set_status(&window, "", false);
                    }
                    apply_save_status_text(&window, LABEL_SAVED);
                }
                true
            }
            Err(err) => {
                // 保存に失敗した場合は下書きを失わないよう保留へ戻し、状態バーへ知らせる（SPEC §6.5）
                {
                    let mut st = self.state.borrow_mut();
                    if st.pending.is_none() {
                        st.pending = Some(edit);
                    }
                }
                eprintln!("エラー: 自動保存に失敗しました: {err}");
                if let Some(window) = self.app_weak.upgrade() {
                    show_error(&window, StatusKind::SaveError);
                    apply_save_status_text(&window, LABEL_UNSAVED);
                }
                false
            }
        }
    }

    /// 現在の編集セッションを終了する（欄のフォーカス喪失・別カード切替・画面切替・アプリ終了時）。
    ///
    /// 保留中の入力を即座に DB へ書き込んだうえで、セッション開始前から実質的な変化があった場合のみ
    /// ちょうど 1 単位の [`Command`] として [`History`] へ積む（SPEC §6.4）。
    /// 保存に失敗したら下書きと確定前の履歴を両方残し、呼び出し側に操作中止を求める。
    #[must_use]
    pub fn finish_editing_session(&self) -> bool {
        if self.has_pending() && !self.flush_pending() {
            return false;
        }

        let Some(command) = self.state.borrow_mut().session_command.take() else {
            return true;
        };

        if !has_meaningful_text_change(&command) {
            return true;
        }

        self.history.borrow_mut().push(command);

        if let Some(window) = self.app_weak.upgrade() {
            let b = window.global::<Bridge>();
            // 直前の案内が指す操作と、履歴の先頭にある文字編集は別の操作。
            if b.get_status_can_undo() {
                set_status(&window, "", false);
            }
            b.set_status_can_redo(false);
        }
        true
    }

    /// 警告を表示したまま再度閉じた場合も保存を再試行し、失敗が続くときだけ破棄する。
    #[must_use]
    pub(crate) fn finish_for_close(&self, window: &AppWindow) -> bool {
        let warned = window.global::<Bridge>().get_status_kind() == StatusKind::CloseWarning;
        if self.finish_editing_session() {
            return true;
        }
        if !warned {
            show_error(window, StatusKind::CloseWarning);
            return false;
        }
        *self.state.borrow_mut() = AutosaveState::default();
        apply_save_status_text(window, LABEL_SAVED);
        set_status(window, "", false);
        true
    }

    /// 未保存の下書きがタイマー待ち中か
    pub fn has_pending(&self) -> bool {
        self.state.borrow().pending.is_some()
    }

    /// 確定待ちの編集セッションがあるか
    pub fn has_active_session(&self) -> bool {
        let st = self.state.borrow();
        st.pending.is_some() || st.session_command.is_some()
    }
}

/// 保存処理の経過時間に応じて状態バー右端の表示文言を決める（SPEC §6.5）
pub fn save_status_label_for_elapsed(in_progress: bool, elapsed: Duration) -> &'static str {
    if in_progress && elapsed >= SAVING_INDICATOR_THRESHOLD {
        LABEL_SAVING
    } else {
        LABEL_SAVED
    }
}

/// 状態バー右端の保存状態テキストを更新する
pub fn apply_save_status_text(app: &AppWindow, label: &str) {
    let bridge = app.global::<Bridge>();
    if bridge.get_draft_save_status().as_str() != label {
        bridge.set_draft_save_status(label.into());
    }
}

/// 編集セッション前後でタイトル・本文に実質的な変化があるか判定する
fn has_meaningful_text_change(command: &Command) -> bool {
    match command {
        Command::UpdateCardText { before, after, .. } => {
            before.title != after.title || before.body != after.body
        }
        _ => true,
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;
    use std::cell::Cell;

    use fuda_core::repo::cards;
    use fuda_core::service::CreateCardInput;
    use fuda_core::{FixedClock, Place, db};

    fn ensure_testing_backend_initialized() {
        thread_local! {
            static INITIALIZED: Cell<bool> = const { Cell::new(false) };
        }
        INITIALIZED.with(|flag| {
            if !flag.get() {
                i_slint_backend_testing::init_no_event_loop();
                flag.set(true);
            }
        });
    }

    struct TestHarness {
        app: AppWindow,
        conn: Rc<RefCell<Connection>>,
        history: Rc<RefCell<History>>,
        clock: Rc<dyn Clock>,
        autosave: Rc<AutosaveController>,
    }

    fn setup() -> TestHarness {
        ensure_testing_backend_initialized();
        let clock_val = FixedClock::parse_local("2026-11-19 09:00").unwrap();
        let conn = Rc::new(RefCell::new(
            db::open_in_memory(clock_val.now_utc_ms()).unwrap(),
        ));
        let history = Rc::new(RefCell::new(History::new()));
        let clock: Rc<dyn Clock> = Rc::new(clock_val);
        let app = AppWindow::new().unwrap();
        let autosave = AutosaveController::new(
            &app,
            Rc::clone(&conn),
            Rc::clone(&history),
            Rc::clone(&clock),
        );
        TestHarness {
            app,
            conn,
            history,
            clock,
            autosave,
        }
    }

    #[test]
    fn autosave_debounces_300ms_and_merges_session_into_single_undo_unit() {
        let TestHarness {
            app,
            conn,
            history,
            clock,
            autosave,
        } = setup();
        let card = service::create_card(
            &mut conn.borrow_mut(),
            clock.as_ref(),
            CreateCardInput::new(Place::Notes, "最初のメモ"),
        )
        .unwrap()
        .value;

        let bridge = app.global::<Bridge>();
        assert_eq!(bridge.get_save_status_text().as_str(), LABEL_SAVED);

        // 1 回目入力: 200ms 時点ではまだ DB へ書かれず、状態バーも「保存済み」のまま
        assert!(autosave.schedule_card_text_edit(card.id, "途中のメモ", "1行目"));
        assert!(autosave.has_pending());
        i_slint_backend_testing::mock_elapsed_time(Duration::from_millis(200));
        assert_eq!(
            cards::get_card(&conn.borrow(), card.id)
                .unwrap()
                .unwrap()
                .title,
            "最初のメモ"
        );
        assert_eq!(bridge.get_save_status_text().as_str(), LABEL_SAVED);

        // 2 回目入力（デバウンス延長）: さらに 200ms ではまだ未保存、残り 100ms で保存発火
        assert!(autosave.schedule_card_text_edit(card.id, "書き換えたメモ", "1行目\n2行目"));
        i_slint_backend_testing::mock_elapsed_time(Duration::from_millis(200));
        assert!(autosave.has_pending());
        i_slint_backend_testing::mock_elapsed_time(Duration::from_millis(100));

        assert!(!autosave.has_pending());
        assert!(autosave.has_active_session());
        let saved = cards::get_card(&conn.borrow(), card.id).unwrap().unwrap();
        assert_eq!(saved.title, "書き換えたメモ");
        assert_eq!(saved.body, "1行目\n2行目");
        assert_eq!(bridge.get_save_status_text().as_str(), LABEL_SAVED);
        // 欄を出るまではまだ履歴に積まれていない（SPEC §6.4）
        assert_eq!(history.borrow().undo_len(), 0);

        // 同じ欄でさらに追加入力 → 300ms で DB 保存
        assert!(autosave.schedule_card_text_edit(card.id, "最終メモ", "1行目\n2行目\n3行目"));
        i_slint_backend_testing::mock_elapsed_time(Duration::from_millis(300));
        assert_eq!(
            cards::get_card(&conn.borrow(), card.id)
                .unwrap()
                .unwrap()
                .title,
            "最終メモ"
        );

        // 欄から出ると、連続自動保存がちょうど 1 単位として履歴へ積まれる
        assert!(autosave.finish_editing_session());
        assert!(!autosave.has_active_session());
        assert_eq!(history.borrow().undo_len(), 1);
        assert!(history.borrow().can_undo());
        assert!(bridge.get_status_message().is_empty());
        assert!(!bridge.get_status_can_undo());

        // 1 回の Undo でセッション開始前の「最初のメモ」まで一気に戻る
        history.borrow_mut().undo(&mut conn.borrow_mut()).unwrap();
        let restored = cards::get_card(&conn.borrow(), card.id).unwrap().unwrap();
        assert_eq!(restored.title, "最初のメモ");
        assert_eq!(restored.body, "");
    }

    #[test]
    fn autosave_flushes_immediately_on_card_switch_and_finish() {
        let TestHarness {
            app: _app,
            conn,
            history,
            clock,
            autosave,
        } = setup();
        let card1 = service::create_card(
            &mut conn.borrow_mut(),
            clock.as_ref(),
            CreateCardInput::new(Place::Inbox, "カード1"),
        )
        .unwrap()
        .value;
        let card2 = service::create_card(
            &mut conn.borrow_mut(),
            clock.as_ref(),
            CreateCardInput::new(Place::Inbox, "カード2"),
        )
        .unwrap()
        .value;

        // 300ms 経つ前に別カードへ移ると、カード 1 が即フラッシュ＆履歴確定される
        assert!(autosave.schedule_card_text_edit(card1.id, "カード1・編集中", "下書き"));
        i_slint_backend_testing::mock_elapsed_time(Duration::from_millis(100));
        assert!(autosave.schedule_card_text_edit(card2.id, "カード2・編集中", ""));

        assert_eq!(
            cards::get_card(&conn.borrow(), card1.id)
                .unwrap()
                .unwrap()
                .title,
            "カード1・編集中"
        );
        assert_eq!(history.borrow().undo_len(), 1);

        // 終了時フラッシュでも 300ms 未満のカード 2 が確実に保存される（SPEC §10.2）
        assert!(autosave.finish_editing_session());
        assert_eq!(
            cards::get_card(&conn.borrow(), card2.id)
                .unwrap()
                .unwrap()
                .title,
            "カード2・編集中"
        );
        assert_eq!(history.borrow().undo_len(), 2);
    }

    #[test]
    fn autosave_skips_history_when_text_returns_to_original() {
        let TestHarness {
            app: _app,
            conn,
            history,
            clock,
            autosave,
        } = setup();
        let card = service::create_card(
            &mut conn.borrow_mut(),
            clock.as_ref(),
            CreateCardInput::new(Place::Notes, "元の文字"),
        )
        .unwrap()
        .value;

        assert!(autosave.schedule_card_text_edit(card.id, "一時変更", ""));
        i_slint_backend_testing::mock_elapsed_time(Duration::from_millis(300));
        assert!(autosave.schedule_card_text_edit(card.id, "元の文字", ""));
        i_slint_backend_testing::mock_elapsed_time(Duration::from_millis(300));

        assert!(autosave.finish_editing_session());
        assert_eq!(history.borrow().undo_len(), 0);
    }

    #[test]
    fn save_status_label_only_shows_saving_after_one_second() {
        assert_eq!(
            save_status_label_for_elapsed(true, Duration::from_millis(300)),
            LABEL_SAVED
        );
        assert_eq!(
            save_status_label_for_elapsed(true, Duration::from_millis(999)),
            LABEL_SAVED
        );
        assert_eq!(
            save_status_label_for_elapsed(true, Duration::from_secs(1)),
            LABEL_SAVING
        );
        assert_eq!(
            save_status_label_for_elapsed(false, Duration::from_secs(2)),
            LABEL_SAVED
        );
    }
}
