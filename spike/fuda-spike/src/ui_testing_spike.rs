// Phase 0-15: Slint テスト用バックエンド（i-slint-backend-testing）の同期 UI テスト検証
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::Duration;

use i_slint_backend_testing::{AccessibleRole, ElementHandle, ElementQuery};
use slint::platform::{Key, PointerEventButton, WindowEvent};
use slint::winit_030::WinitWindowAccessor;
use slint::{
    ComponentHandle, LogicalPosition, Model, PhysicalSize, SharedString, Timer, TimerMode,
};

use crate::board_drag::BoardDragSpikeState;
use crate::notice::NoticeSpikeState;
use crate::ui::{FudaTrayIcon, NoticeWindow, SpikeWindow, Theme};
use crate::{
    ImeSpikeState, PendingFocus, apply_board_move_with_focus, parse_drop_args, sync_board_view,
    sync_ime_view, to_ui_notices,
};

/// テスト用バックエンドをスレッドごとに1回だけ初期化する。
/// `init_no_event_loop()` は `thread_local!` な `GLOBAL_CONTEXT` を初期化するため、
/// `--test-threads=1` で複数テストが同一スレッドに載ると 2 回目で panic する。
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

/// ウィンドウを最小想定サイズ以上へ明示設定し、モック時間を 1ms 進めて
/// 動的リピータや条件分岐（`if` / `for`）の要素ツリーを確定させる。
fn prepare_window_layout(ui: &SpikeWindow) {
    ui.window().set_size(PhysicalSize::new(960, 760));
    i_slint_backend_testing::mock_elapsed_time(Duration::from_millis(1));
}

/// role と accessible-label で一意の操作要素を取得するヘルパー。
/// 自作ボタン／タブは親 FocusScope（role=Button/Tab）と子 Text（role=Text）の両方が
/// 同じ accessible-label を持つため、role を必ず併用して絞り込む。
fn find_single_by_role_and_label(
    component: &impl i_slint_backend_testing::ElementRoot,
    role: AccessibleRole,
    label: &str,
) -> ElementHandle {
    let matches = ElementQuery::from_root(component)
        .match_accessible_role(role)
        .match_accessible_label(label)
        .find_all();
    assert_eq!(
        matches.len(),
        1,
        "role={role:?}, accessible-label='{label}' に一致する要素が 1 件ではありません（実測: {} 件）",
        matches.len()
    );
    matches.into_iter().next().unwrap()
}

/// 文字・キー入力を 1 キーずつ `KeyPressed` / `KeyReleased` として送出する
fn dispatch_key_tap(window: &slint::Window, text: impl Into<SharedString>) {
    let text = text.into();
    window.dispatch_event(WindowEvent::KeyPressed { text: text.clone() });
    window.dispatch_event(WindowEvent::KeyReleased { text });
}

/// 1. アクセシビリティアクション経由のタブ切替・ボタン押下・Theme 更新検証
#[test]
fn ui_test_tab_switch_and_font_size_button_via_accessible_action() {
    ensure_testing_backend_initialized();

    let ui = SpikeWindow::new().expect("SpikeWindow の生成に失敗");
    prepare_window_layout(&ui);

    let selected_font_px = Rc::new(Cell::new(0.0_f32));
    {
        let selected_font_px = Rc::clone(&selected_font_px);
        let ui_weak = ui.as_weak();
        ui.on_set_font_base(move |px| {
            selected_font_px.set(px);
            if let Some(w) = ui_weak.upgrade() {
                w.global::<Theme>().set_font_base(px);
            }
        });
    }

    // 初期状態は 0-11 タブ（active_tab == 10）
    assert_eq!(ui.get_active_tab(), 10);

    // 「0-4 テーマ」タブを role + accessible-label で検索し、既定アクションで押下
    let theme_tab = find_single_by_role_and_label(&ui, AccessibleRole::Tab, "0-4 テーマ");
    assert_eq!(theme_tab.accessible_role(), Some(AccessibleRole::Tab));
    assert_eq!(theme_tab.accessible_enabled(), Some(true));
    assert_eq!(theme_tab.accessible_checkable(), Some(true));
    assert_eq!(theme_tab.accessible_checked(), Some(false));

    theme_tab.invoke_accessible_default_action();
    i_slint_backend_testing::mock_elapsed_time(Duration::from_millis(1));

    assert_eq!(ui.get_active_tab(), 2);
    assert_eq!(theme_tab.accessible_checked(), Some(true));

    // タブ切替で生成された Phase04ThemeView 内の「最大（26px）」ボタンを検索して押下
    let max_font_btn =
        find_single_by_role_and_label(&ui, AccessibleRole::RadioButton, "最大（26px）");
    assert_eq!(
        max_font_btn.accessible_role(),
        Some(AccessibleRole::RadioButton)
    );
    assert_eq!(max_font_btn.accessible_checked(), Some(false));

    max_font_btn.invoke_accessible_default_action();
    assert_eq!(selected_font_px.get(), 26.0);
    assert_eq!(ui.global::<Theme>().get_font_base(), 26.0);
    assert_eq!(max_font_btn.accessible_checked(), Some(true));
}

/// 2. 座標クリック（mock_single_click）でのボタン押下とメイン窓・知らせ窓の同期検証
#[test]
fn ui_test_mock_single_click_triggers_and_acknowledges_notice() {
    ensure_testing_backend_initialized();

    let ui = SpikeWindow::new().expect("SpikeWindow の生成に失敗");
    let notice_ui = NoticeWindow::new().expect("NoticeWindow の生成に失敗");
    prepare_window_layout(&ui);
    notice_ui.window().set_size(PhysicalSize::new(424, 320));

    let notice_state = Rc::new(RefCell::new(NoticeSpikeState::new()));

    // 「いま知らせを1件出す」と「わかった」を最小配線して本番と同じデータ流れを再現
    {
        let notice_state = Rc::clone(&notice_state);
        let ui_weak = ui.as_weak();
        let notice_weak = notice_ui.as_weak();
        ui.on_trigger_single_notice(move || {
            let (items, has_missed) = {
                let mut st = notice_state.borrow_mut();
                st.push_single_event();
                let snap = st.snapshot();
                (snap.items, snap.has_missed)
            };
            if let Some(main_w) = ui_weak.upgrade() {
                main_w.set_active_notices(to_ui_notices(&items));
                main_w.set_notice_has_missed(has_missed);
            }
            if let Some(notice_w) = notice_weak.upgrade() {
                notice_w.set_items(to_ui_notices(&items));
                notice_w.set_has_missed(has_missed);
            }
        });
    }
    {
        let notice_state = Rc::clone(&notice_state);
        let ui_weak = ui.as_weak();
        let notice_weak = notice_ui.as_weak();
        let handle_ack = Rc::new(move |id: i32| {
            let (items, has_missed) = {
                let mut st = notice_state.borrow_mut();
                st.acknowledge(id, "test");
                let snap = st.snapshot();
                (snap.items, snap.has_missed)
            };
            if let Some(main_w) = ui_weak.upgrade() {
                main_w.set_active_notices(to_ui_notices(&items));
                main_w.set_notice_has_missed(has_missed);
            }
            if let Some(notice_w) = notice_weak.upgrade() {
                notice_w.set_items(to_ui_notices(&items));
                notice_w.set_has_missed(has_missed);
            }
        });
        let handle_ack_notice = Rc::clone(&handle_ack);
        ui.on_notice_acknowledge(move |id| handle_ack(id));
        notice_ui.on_acknowledge(move |id| handle_ack_notice(id));
    }

    // 座標クリックで「0-7 知らせ」タブへ切り替え
    let notice_tab = find_single_by_role_and_label(&ui, AccessibleRole::Tab, "0-7 知らせ");
    let tab_size = notice_tab.size();
    assert!(
        tab_size.height >= 44.0,
        "タブのクリック領域高さが 44px 未満です: {}",
        tab_size.height
    );
    notice_tab.mock_single_click(PointerEventButton::Left);
    i_slint_backend_testing::mock_elapsed_time(Duration::from_millis(1));
    assert_eq!(ui.get_active_tab(), 5);

    // 座標クリックで「いま知らせを1件出す」ボタンを押下
    let trigger_btn =
        find_single_by_role_and_label(&ui, AccessibleRole::Button, "いま知らせを1件出す");
    assert!(trigger_btn.size().width > 0.0 && trigger_btn.size().height >= 44.0);
    trigger_btn.mock_single_click(PointerEventButton::Left);
    i_slint_backend_testing::mock_elapsed_time(Duration::from_millis(1));

    // メイン窓上部 MainNoticeBar と別窓 NoticeWindow の双方に知らせが表示されていること
    assert_eq!(ui.get_active_notices().row_count(), 1);
    assert_eq!(notice_ui.get_items().row_count(), 1);

    // NoticeWindow 側の［わかった］ボタンを座標クリックで押すと、両ウィンドウから消えること
    let ack_btn = find_single_by_role_and_label(
        &notice_ui,
        AccessibleRole::Button,
        "歯医者 の知らせをわかったにする",
    );
    ack_btn.mock_single_click(PointerEventButton::Left);
    i_slint_backend_testing::mock_elapsed_time(Duration::from_millis(1));

    assert_eq!(ui.get_active_notices().row_count(), 0);
    assert_eq!(notice_ui.get_items().row_count(), 0);
}

/// 3. キーボード入力（LineEdit 文字入力＋Return 送信・FocusScope ボタン Space 押下）の検証
#[test]
fn ui_test_keyboard_input_and_enter_submission() {
    ensure_testing_backend_initialized();

    let ui = SpikeWindow::new().expect("SpikeWindow の生成に失敗");
    prepare_window_layout(&ui);

    let ime_state = Rc::new(RefCell::new(ImeSpikeState::default()));
    {
        let ime_state = Rc::clone(&ime_state);
        let ui_weak = ui.as_weak();
        ui.on_line_edited(move |text| {
            let snap = {
                let mut st = ime_state.borrow_mut();
                st.on_line_edited(text.as_str());
                st.snapshot()
            };
            if let Some(w) = ui_weak.upgrade() {
                sync_ime_view(&w, &snap);
            }
        });
    }
    {
        let ime_state = Rc::clone(&ime_state);
        let ui_weak = ui.as_weak();
        ui.on_line_accepted(move |text| {
            let (should_clear, snap) = {
                let mut st = ime_state.borrow_mut();
                let (_, should_clear) = st.on_line_accepted(text.as_str());
                (should_clear, st.snapshot())
            };
            if let Some(w) = ui_weak.upgrade() {
                sync_ime_view(&w, &snap);
                if should_clear {
                    w.set_line_text(SharedString::default());
                }
            }
        });
    }
    {
        let ime_state = Rc::clone(&ime_state);
        let ui_weak = ui.as_weak();
        ui.on_clear_all(move || {
            let snap = {
                let mut st = ime_state.borrow_mut();
                st.clear();
                st.snapshot()
            };
            if let Some(w) = ui_weak.upgrade() {
                sync_ime_view(&w, &snap);
            }
        });
    }

    // 「0-3 入力」タブへ切り替え
    find_single_by_role_and_label(&ui, AccessibleRole::Tab, "0-3 入力")
        .invoke_accessible_default_action();
    i_slint_backend_testing::mock_elapsed_time(Duration::from_millis(1));
    assert_eq!(ui.get_active_tab(), 1);

    // LineEdit をクリックしてフォーカスを当て、キーイベントで日本語文字＋Return を送出
    let line_edit =
        find_single_by_role_and_label(&ui, AccessibleRole::TextInput, "1行入力のテスト欄");
    line_edit.mock_single_click(PointerEventButton::Left);
    for ch in "歯医者の予約".chars() {
        dispatch_key_tap(ui.window(), ch.to_string());
    }
    assert_eq!(ui.get_line_text().as_str(), "歯医者の予約");
    assert_eq!(ui.get_line_edited_count(), 6);

    dispatch_key_tap(ui.window(), Key::Return);
    assert_eq!(ui.get_accepted_count(), 1);
    assert_eq!(ui.get_added_cards_text().as_str(), "1. 歯医者の予約");
    assert_eq!(ui.get_line_text().as_str(), "");

    // 自作 FocusScope ボタン「ログと一覧を消す」も操作できることを確認
    let clear_btn = find_single_by_role_and_label(&ui, AccessibleRole::Button, "ログと一覧を消す");
    clear_btn.invoke_accessible_default_action();
    assert_eq!(ui.get_accepted_count(), 0);
    assert_eq!(ui.get_added_cards_text().as_str(), "");
}

/// 4. ボード操作（ボタン代替移動・モデル再構築後の状態・mock_drag による DragArea/DropArea 検証）
#[test]
fn ui_test_board_button_move_and_mock_drag() {
    ensure_testing_backend_initialized();

    let ui = SpikeWindow::new().expect("SpikeWindow の生成に失敗");
    prepare_window_layout(&ui);

    let board_state = Rc::new(RefCell::new(BoardDragSpikeState::new()));
    sync_board_view(&ui, &board_state.borrow().snapshot(), PendingFocus::none());

    ui.on_make_card_drag_data(crate::board_drag::make_card_drag_data);
    {
        let board_state = Rc::clone(&board_state);
        ui.on_can_drop_card(move |data, col_idx, insert_idx| {
            let Some((target_col, insert_at)) = parse_drop_args(col_idx, insert_idx) else {
                return false;
            };
            let Some(card_id) = crate::board_drag::extract_dragged_card_id(&data) else {
                return false;
            };
            board_state
                .borrow()
                .can_drop(card_id, target_col, insert_at)
        });
    }
    {
        let board_state = Rc::clone(&board_state);
        let ui_weak = ui.as_weak();
        ui.on_drop_card(move |data, col_idx, insert_idx| {
            let Some((target_col, insert_at)) = parse_drop_args(col_idx, insert_idx) else {
                return false;
            };
            let Some(card_id) = crate::board_drag::extract_dragged_card_id(&data) else {
                return false;
            };
            let (moved, snapshot) = {
                let mut st = board_state.borrow_mut();
                let moved = st.move_card(card_id, target_col, insert_at, "ドラッグ");
                (moved, st.snapshot())
            };
            if moved && let Some(w) = ui_weak.upgrade() {
                sync_board_view(&w, &snapshot, PendingFocus::none());
            }
            moved
        });
    }
    {
        let board_state = Rc::clone(&board_state);
        let ui_weak = ui.as_weak();
        ui.on_move_card_other_col(move |card_id, role| {
            apply_board_move_with_focus(&board_state, &ui_weak, card_id, role, |st| {
                st.move_to_other_column(card_id, "ボタン")
            });
        });
    }

    // 「0-5 ドラッグ」タブへ切り替え
    find_single_by_role_and_label(&ui, AccessibleRole::Tab, "0-5 ドラッグ")
        .invoke_accessible_default_action();
    i_slint_backend_testing::mock_elapsed_time(Duration::from_millis(1));
    assert_eq!(ui.get_active_tab(), 3);

    let initial_todo_count = ui.get_board_todo_cards().row_count();
    let initial_doing_count = ui.get_board_doing_cards().row_count();
    assert_eq!(initial_todo_count, 3);
    assert_eq!(initial_doing_count, 2);

    // まずボタン代替操作で「まだ」の 1 枚目を「やっている」へ移動
    let move_btn = find_single_by_role_and_label(
        &ui,
        AccessibleRole::Button,
        "「保険証と診察券をかばんに入れる」をやっている列へ移動",
    );
    move_btn.invoke_accessible_default_action();
    i_slint_backend_testing::mock_elapsed_time(Duration::from_millis(1));

    assert_eq!(ui.get_board_todo_cards().row_count(), 2);
    assert_eq!(ui.get_board_doing_cards().row_count(), 3);

    // 次に DragArea → DropArea へ mock_drag でドラッグ移動できるか検証
    // 「まだ」列のカード「牛乳とパンを買う」を「やっている」列のカード「洗濯物をたたむ」へドラッグする
    let drag_areas: Vec<_> = ElementHandle::find_by_element_type_name(&ui, "DragArea").collect();
    assert!(
        drag_areas.len() >= 3,
        "DragArea が期待数見つかりませんでした: {}",
        drag_areas.len()
    );
    let source_card = find_single_by_role_and_label(
        &ui,
        AccessibleRole::ListItem,
        "牛乳とパンを買う（期限なし）",
    );
    let target_card = find_single_by_role_and_label(
        &ui,
        AccessibleRole::ListItem,
        "洗濯物をたたむ（ステップ 2/4）",
    );
    let target_pos = target_card.absolute_position();
    let target_size = target_card.size();
    let drop_point = LogicalPosition::new(
        target_pos.x + target_size.width * 0.5,
        target_pos.y + target_size.height * 0.25,
    );

    source_card.mock_drag(drop_point, PointerEventButton::Left);
    i_slint_backend_testing::mock_elapsed_time(Duration::from_millis(1));

    assert_eq!(
        ui.get_board_todo_cards().row_count(),
        1,
        "mock_drag 後に「まだ」列からカードが減っていません"
    );
    assert_eq!(
        ui.get_board_doing_cards().row_count(),
        4,
        "mock_drag 後に「やっている」列へカードが増えていません"
    );
}

/// 5. init_no_event_loop() + mock_elapsed_time() で slint::Timer（自動保存300ms／知らせ30秒）を
///    実時間待機なしで正確に検証できることを確認する
#[test]
fn ui_test_mock_elapsed_time_drives_slint_timers_deterministically() {
    ensure_testing_backend_initialized();

    // 300ms 自動保存（SingleShot）の境界確認
    let saved_count = Rc::new(Cell::new(0_u32));
    let autosave_timer = Timer::default();
    {
        let saved_count = Rc::clone(&saved_count);
        autosave_timer.start(
            TimerMode::SingleShot,
            Duration::from_millis(300),
            move || {
                saved_count.set(saved_count.get() + 1);
            },
        );
    }

    i_slint_backend_testing::mock_elapsed_time(Duration::from_millis(299));
    assert_eq!(saved_count.get(), 0, "299ms 時点で早発火してはならない");

    i_slint_backend_testing::mock_elapsed_time(Duration::from_millis(1));
    assert_eq!(saved_count.get(), 1, "300ms 到達で 1 回発火するはず");

    // 30秒ごとの知らせ確認（Repeated）の確認
    let poll_count = Rc::new(Cell::new(0_u32));
    let poll_timer = Timer::default();
    {
        let poll_count = Rc::clone(&poll_count);
        poll_timer.start(TimerMode::Repeated, Duration::from_secs(30), move || {
            poll_count.set(poll_count.get() + 1);
        });
    }

    for expected in 1..=3 {
        i_slint_backend_testing::mock_elapsed_time(Duration::from_secs(30));
        assert_eq!(poll_count.get(), expected);
    }

    // 30 秒周期に対して 90 秒を一気に進めても 1 回の期限到来として 1 回のみ発火する（Phase 0-11 確認済みの仕様）
    i_slint_backend_testing::mock_elapsed_time(Duration::from_secs(90));
    assert_eq!(poll_count.get(), 4);
}

/// 6. ElementQuery による全操作要素のアクセシビリティ自動検査（SPEC §10.4）
#[test]
fn ui_test_accessibility_audit_checks_all_interactive_controls() {
    ensure_testing_backend_initialized();

    let ui = SpikeWindow::new().expect("SpikeWindow の生成に失敗");
    prepare_window_layout(&ui);

    // 初期表示タブ（0-11）のタブ・ボタンすべてに空でない accessible-label と enabled があること
    let tabs = ElementQuery::from_root(&ui)
        .match_accessible_role(AccessibleRole::Tab)
        .find_all();
    assert_eq!(tabs.len(), 11, "タブ数が 11 件のはず");
    for tab in &tabs {
        let label = tab.accessible_label().unwrap_or_default();
        assert!(
            !label.trim().is_empty(),
            "accessible-label が空のタブがあります"
        );
        assert_eq!(
            tab.accessible_enabled(),
            Some(true),
            "タブ '{label}' の accessible-enabled が true ではありません"
        );
        assert_eq!(
            tab.accessible_checkable(),
            Some(true),
            "タブ '{label}' の accessible-checkable が true ではありません"
        );
    }

    let buttons = ElementQuery::from_root(&ui)
        .match_accessible_role(AccessibleRole::Button)
        .find_all();
    assert!(!buttons.is_empty(), "ボタンが 1 件以上見つかるはず");
    for btn in &buttons {
        let label = btn.accessible_label().unwrap_or_default();
        assert!(
            !label.trim().is_empty(),
            "accessible-label が空のボタンがあります"
        );
        assert!(
            btn.accessible_enabled().is_some(),
            "ボタン '{label}' に accessible-enabled が設定されていません"
        );
    }
}

/// 7. 無効ボタン・非表示要素・キーボード操作（Space / Return / Ctrl+Shift+R）の検証
#[test]
fn ui_test_disabled_controls_hidden_elements_and_keyboard_shortcuts() {
    ensure_testing_backend_initialized();

    let ui = SpikeWindow::new().expect("SpikeWindow の生成に失敗");
    prepare_window_layout(&ui);

    // 知らせ 0 件のとき MainNoticeBar は非表示のため、「わかった」ボタンは要素ツリー検索に出てこない
    assert!(
        ElementQuery::from_root(&ui)
            .match_accessible_role(AccessibleRole::Button)
            .match_accessible_label("歯医者 の知らせをわかったにする")
            .find_first()
            .is_none(),
        "非表示の MainNoticeBar 内のボタンが検索にヒットしてはならない"
    );

    // ボードタブで先頭カードの「上へ」ボタンは enabled: false（accessible-enabled: false）
    let board_state = Rc::new(RefCell::new(BoardDragSpikeState::new()));
    sync_board_view(&ui, &board_state.borrow().snapshot(), PendingFocus::none());
    let up_called = Rc::new(Cell::new(false));
    {
        let up_called = Rc::clone(&up_called);
        ui.on_move_card_up(move |_, _| up_called.set(true));
    }

    find_single_by_role_and_label(&ui, AccessibleRole::Tab, "0-5 ドラッグ")
        .invoke_accessible_default_action();
    i_slint_backend_testing::mock_elapsed_time(Duration::from_millis(1));

    let disabled_up_btn = find_single_by_role_and_label(
        &ui,
        AccessibleRole::Button,
        "「保険証と診察券をかばんに入れる」を上へ",
    );
    assert_eq!(disabled_up_btn.accessible_enabled(), Some(false));
    disabled_up_btn.invoke_accessible_default_action();
    assert!(
        !up_called.get(),
        "disabled なボタンの既定アクションでコールバックが発火してはならない"
    );

    // 知らせを 1 件出したあと、Ctrl+Shift+R で MainNoticeBar 先頭の［わかった］ボタンへフォーカス移動し、
    // Space キーで［わかった］を発火できることを確認（SPEC §6.1 / §10.4）
    let acked_id = Rc::new(Cell::new(-1_i32));
    {
        let acked_id = Rc::clone(&acked_id);
        ui.on_notice_acknowledge(move |id| acked_id.set(id));
    }
    let mut notice_state = NoticeSpikeState::new();
    let (item, _) = notice_state.push_single_event();
    let snap = notice_state.snapshot();
    ui.set_active_notices(to_ui_notices(&snap.items));
    ui.set_notice_has_missed(snap.has_missed);
    i_slint_backend_testing::mock_elapsed_time(Duration::from_millis(1));

    // まずタブを座標クリックしてウィンドウ内にフォーカスを入れてから、
    // Ctrl+Shift+R で MainNoticeBar 先頭の［わかった］ボタンへフォーカス移動し、
    // Space キーで［わかった］を発火できることを確認（SPEC §6.1 / §10.4）
    // ※ Slint の capture-key-pressed は自身または子孫にフォーカスがあるときのみ発火する
    find_single_by_role_and_label(&ui, AccessibleRole::Tab, "0-5 ドラッグ")
        .mock_single_click(PointerEventButton::Left);

    // Ctrl+Shift+R 送出 → Space 押下
    ui.window().dispatch_event(WindowEvent::KeyPressed {
        text: Key::Control.into(),
    });
    ui.window().dispatch_event(WindowEvent::KeyPressed {
        text: Key::Shift.into(),
    });
    dispatch_key_tap(ui.window(), "r");
    ui.window().dispatch_event(WindowEvent::KeyReleased {
        text: Key::Shift.into(),
    });
    ui.window().dispatch_event(WindowEvent::KeyReleased {
        text: Key::Control.into(),
    });
    dispatch_key_tap(ui.window(), " ");

    assert_eq!(
        acked_id.get(),
        item.id,
        "Ctrl+Shift+R → Space で先頭知らせの［わかった］が発火するはず"
    );
}

/// 8. テスト用バックエンド上で SystemTrayIcon と winit 固有 API がどう振る舞うかを確認する
#[test]
fn ui_test_platform_specific_apis_behavior_under_testing_backend() {
    ensure_testing_backend_initialized();

    let ui = SpikeWindow::new().expect("SpikeWindow の生成に失敗");

    // テスト用バックエンドは TestingWindow であり winit ウィンドウではないため、
    // with_winit_window はパニックせず None を返す（本番コードでは安全にスキップできる）
    let winit_res = ui.window().with_winit_window(|_| ());
    assert!(
        winit_res.is_none(),
        "TestingBackend 上では with_winit_window が None になるはず"
    );

    // SystemTrayIcon のコンポーネント生成自体は TestingBackend でもパニックせず実行できる
    let tray_res = FudaTrayIcon::new();
    assert!(
        tray_res.is_ok(),
        "TestingBackend 上で FudaTrayIcon::new() が失敗しました: {:?}",
        tray_res.err()
    );
}
