//! Phase 1-7: `Theme`（3 配色・4 文字サイズ・動き）・`Bridge`・`AppWindow` のヘッドレス UI テスト。

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::Duration;

use fuda_core::repo::{cards, settings};
use fuda_core::service::{self, CreateCardInput};
use fuda_core::{
    AppSettings, CardColor, Clock, Connection, FixedClock, FontSize, Place, ResumeView,
    ThemeKind as CoreThemeKind, db,
};
use i_slint_backend_testing::{AccessibleRole, ElementHandle, ElementQuery};
use slint::platform::{Key, PointerEventButton, WindowEvent};
use slint::{Color, ComponentHandle, LogicalPosition, PhysicalSize, SharedString};

use crate::autosave::AutosaveController;
use crate::bridge::{
    apply_appearance, apply_current_view, apply_platform, bind_appearance_callbacks,
    bind_history_callbacks, bind_layout_callbacks, bind_navigation_callbacks, from_ui_card_color,
    from_ui_font_size_kind, from_ui_place_kind, from_ui_theme_kind, from_ui_view_kind,
    record_command, to_ui_card_color, to_ui_font_size_kind, to_ui_place_kind, to_ui_theme_kind,
    to_ui_view_kind, view_title_ja, view_to_place_kind,
};
use crate::history::History;
use crate::resume;
use crate::ui::{
    AppWindow, Bridge, CardColorKind, FontSizeKind, StatusKind, Theme, ThemeKind, ViewKind,
};

/// テスト用バックエンドをスレッドごとに 1 回だけ初期化する（Phase 0-15 確定規約）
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

fn rgb(r: u8, g: u8, b: u8) -> Color {
    Color::from_rgb_u8(r, g, b)
}

struct TestRuntime {
    conn: Rc<RefCell<Connection>>,
    history: Rc<RefCell<History>>,
    clock: Rc<dyn Clock>,
    autosave: Rc<AutosaveController>,
}

impl TestRuntime {
    fn create_card(&self, title: &str) -> i32 {
        let created = service::create_card(
            &mut self.conn.borrow_mut(),
            self.clock.as_ref(),
            CreateCardInput::new(Place::Inbox, title),
        )
        .unwrap();
        i32::try_from(created.value.id).unwrap()
    }
}

fn setup_test_runtime(app: &AppWindow) -> TestRuntime {
    let clock_val = FixedClock::parse_local("2026-11-19 09:00").unwrap();
    let conn = Rc::new(RefCell::new(
        db::open_in_memory(clock_val.now_utc_ms()).expect("テスト用 DB の初期化に失敗"),
    ));
    let history = Rc::new(RefCell::new(History::new()));
    let clock: Rc<dyn Clock> = Rc::new(clock_val);
    let autosave = AutosaveController::new(
        app,
        Rc::clone(&conn),
        Rc::clone(&history),
        Rc::clone(&clock),
    );
    TestRuntime {
        conn,
        history,
        clock,
        autosave,
    }
}

#[test]
fn theme_defaults_match_spec_7_1_and_7_2() {
    ensure_testing_backend_initialized();
    let app = AppWindow::new().expect("AppWindow の生成に失敗");
    let theme = app.global::<Theme>();

    // SPEC §5.12 既定値
    assert_eq!(theme.get_kind(), ThemeKind::Yasashii);
    assert_eq!(theme.get_font_size_kind(), FontSizeKind::Standard);
    assert!(theme.get_reduce_motion());
    assert_eq!(theme.get_font_family().as_str(), "BIZ UDPGothic");

    // SPEC §7.1 文字サイズ・行間・固定余白
    assert!((theme.get_font_base() - 16.0).abs() < 0.01);
    assert!((theme.get_font_heading() - 24.0).abs() < 0.01);
    assert!((theme.get_font_small() - 14.0).abs() < 0.01);
    assert!((theme.get_line_height() - 1.6).abs() < 0.001);
    assert!(!theme.get_is_xlarge_or_more());
    assert!((theme.get_space_1() - 4.0).abs() < 0.01);
    assert!((theme.get_space_2() - 8.0).abs() < 0.01);
    assert!((theme.get_space_3() - 12.0).abs() < 0.01);
    assert!((theme.get_space_4() - 16.0).abs() < 0.01);
    assert!((theme.get_space_6() - 24.0).abs() < 0.01);
    assert!((theme.get_space_8() - 32.0).abs() < 0.01);
    assert!((theme.get_touch_min() - 44.0).abs() < 0.01);
    assert!((theme.get_focus_width() - 3.0).abs() < 0.01);
    assert!((theme.get_card_band_width() - 6.0).abs() < 0.01);
    assert_eq!(theme.get_motion_duration(), 0);
}

#[test]
fn theme_switches_all_three_palettes_accurately() {
    ensure_testing_backend_initialized();
    let app = AppWindow::new().expect("AppWindow の生成に失敗");
    let theme = app.global::<Theme>();

    // やさしい（SPEC §7.2, §7.3）
    theme.set_kind(ThemeKind::Yasashii);
    assert_eq!(theme.get_bg(), rgb(0xF3, 0xF1, 0xEC));
    assert_eq!(theme.get_surface(), rgb(0xFB, 0xFA, 0xF7));
    assert_eq!(theme.get_text(), rgb(0x2E, 0x2E, 0x2B));
    assert_eq!(theme.get_text_muted(), rgb(0x5E, 0x5D, 0x58));
    assert_eq!(theme.get_border(), rgb(0xD9, 0xD5, 0xCC));
    assert_eq!(theme.get_border_control(), rgb(0x7D, 0x7A, 0x72));
    assert_eq!(theme.get_accent(), rgb(0x2F, 0x6F, 0x6A));
    assert_eq!(theme.get_on_accent(), rgb(0xFF, 0xFF, 0xFF));
    assert_eq!(theme.get_focus(), rgb(0x2B, 0x5F, 0xA6));
    assert_eq!(theme.get_select(), rgb(0xDC, 0xE9, 0xE6));
    assert_eq!(theme.get_danger(), rgb(0xA6, 0x3A, 0x3A));
    assert_eq!(theme.get_on_danger(), rgb(0xFF, 0xFF, 0xFF));
    assert_eq!(
        theme.invoke_card_color_brush(CardColorKind::None).alpha(),
        0
    );
    assert_eq!(
        theme.invoke_card_color_brush(CardColorKind::Sora),
        rgb(0x4F, 0x86, 0xB8)
    );
    assert_eq!(
        theme.invoke_card_color_brush(CardColorKind::Midori),
        rgb(0x4E, 0x8A, 0x5C)
    );
    assert_eq!(
        theme.invoke_card_color_brush(CardColorKind::Suna),
        rgb(0x9E, 0x7B, 0x3A)
    );
    assert_eq!(
        theme.invoke_card_color_brush(CardColorKind::Sakura),
        rgb(0xB8, 0x60, 0x7A)
    );
    assert_eq!(
        theme.invoke_card_color_brush(CardColorKind::Fuji),
        rgb(0x7D, 0x68, 0xA8)
    );
    assert_eq!(
        theme.invoke_card_color_brush(CardColorKind::Ishi),
        rgb(0x77, 0x73, 0x6B)
    );

    // くらい（SPEC §7.2, §7.3）
    theme.set_kind(ThemeKind::Kurai);
    assert_eq!(theme.get_bg(), rgb(0x1C, 0x24, 0x22));
    assert_eq!(theme.get_surface(), rgb(0x26, 0x30, 0x2E));
    assert_eq!(theme.get_text(), rgb(0xE7, 0xE9, 0xE6));
    assert_eq!(theme.get_text_muted(), rgb(0xB3, 0xBA, 0xB6));
    assert_eq!(theme.get_border(), rgb(0x3A, 0x46, 0x43));
    assert_eq!(theme.get_border_control(), rgb(0x8E, 0x9C, 0x98));
    assert_eq!(theme.get_accent(), rgb(0x7F, 0xC4, 0xBA));
    assert_eq!(theme.get_on_accent(), rgb(0x10, 0x22, 0x20));
    assert_eq!(theme.get_focus(), rgb(0x9C, 0xC8, 0xFF));
    assert_eq!(theme.get_select(), rgb(0x2F, 0x4A, 0x46));
    assert_eq!(theme.get_danger(), rgb(0xE0, 0x85, 0x85));
    assert_eq!(theme.get_on_danger(), rgb(0x1F, 0x0D, 0x0D));
    assert_eq!(
        theme.invoke_card_color_brush(CardColorKind::Sora),
        rgb(0x8D, 0xB8, 0xE0)
    );
    assert_eq!(
        theme.invoke_card_color_brush(CardColorKind::Midori),
        rgb(0x8C, 0xC4, 0x9A)
    );
    assert_eq!(
        theme.invoke_card_color_brush(CardColorKind::Suna),
        rgb(0xD9, 0xB8, 0x78)
    );
    assert_eq!(
        theme.invoke_card_color_brush(CardColorKind::Sakura),
        rgb(0xE3, 0x9A, 0xB0)
    );
    assert_eq!(
        theme.invoke_card_color_brush(CardColorKind::Fuji),
        rgb(0xB3, 0xA3, 0xDB)
    );
    assert_eq!(
        theme.invoke_card_color_brush(CardColorKind::Ishi),
        rgb(0xB0, 0xAB, 0xA2)
    );

    // はっきり（SPEC §7.2, §7.3）
    theme.set_kind(ThemeKind::Hakkiri);
    assert_eq!(theme.get_bg(), rgb(0xFF, 0xFF, 0xFF));
    assert_eq!(theme.get_surface(), rgb(0xFF, 0xFF, 0xFF));
    assert_eq!(theme.get_text(), rgb(0x00, 0x00, 0x00));
    assert_eq!(theme.get_text_muted(), rgb(0x33, 0x33, 0x33));
    assert_eq!(theme.get_border(), rgb(0x00, 0x00, 0x00));
    assert_eq!(theme.get_border_control(), rgb(0x00, 0x00, 0x00));
    assert_eq!(theme.get_accent(), rgb(0x08, 0x3E, 0x7D));
    assert_eq!(theme.get_on_accent(), rgb(0xFF, 0xFF, 0xFF));
    assert_eq!(theme.get_focus(), rgb(0xB3, 0x47, 0x00));
    assert_eq!(theme.get_select(), rgb(0xD6, 0xE6, 0xFA));
    assert_eq!(theme.get_danger(), rgb(0x99, 0x1B, 0x1B));
    assert_eq!(theme.get_on_danger(), rgb(0xFF, 0xFF, 0xFF));
    assert_eq!(
        theme.invoke_card_color_brush(CardColorKind::Sora),
        rgb(0x1F, 0x5C, 0x99)
    );
    assert_eq!(
        theme.invoke_card_color_brush(CardColorKind::Midori),
        rgb(0x2A, 0x6B, 0x37)
    );
    assert_eq!(
        theme.invoke_card_color_brush(CardColorKind::Suna),
        rgb(0x7A, 0x5A, 0x12)
    );
    assert_eq!(
        theme.invoke_card_color_brush(CardColorKind::Sakura),
        rgb(0x9C, 0x2F, 0x52)
    );
    assert_eq!(
        theme.invoke_card_color_brush(CardColorKind::Fuji),
        rgb(0x5A, 0x3E, 0x94)
    );
    assert_eq!(
        theme.invoke_card_color_brush(CardColorKind::Ishi),
        rgb(0x4D, 0x4A, 0x44)
    );
}

#[test]
fn theme_switches_all_four_font_sizes_and_motion() {
    ensure_testing_backend_initialized();
    let app = AppWindow::new().expect("AppWindow の生成に失敗");
    let theme = app.global::<Theme>();

    let cases = [
        (FontSizeKind::Standard, 16.0_f32, 24.0_f32, 14.0_f32, false),
        (FontSizeKind::Large, 18.0_f32, 27.0_f32, 15.75_f32, false),
        (FontSizeKind::Xlarge, 22.0_f32, 33.0_f32, 19.25_f32, true),
        (FontSizeKind::Max, 26.0_f32, 39.0_f32, 22.75_f32, true),
    ];

    for (kind, base, heading, small, xlarge_or_more) in cases {
        theme.set_font_size_kind(kind);
        assert!((theme.get_font_base() - base).abs() < 0.01);
        assert!((theme.get_font_heading() - heading).abs() < 0.01);
        assert!((theme.get_font_small() - small).abs() < 0.01);
        assert_eq!(theme.get_is_xlarge_or_more(), xlarge_or_more);
        // 余白は文字サイズを変えても固定論理 px（SPEC §7.1）
        assert!((theme.get_space_4() - 16.0).abs() < 0.01);
    }

    theme.set_reduce_motion(true);
    assert_eq!(theme.get_motion_duration(), 0);
    theme.set_reduce_motion(false);
    assert_eq!(theme.get_motion_duration(), 150);
}

#[test]
fn bridge_callbacks_update_theme_and_enum_roundtrips() {
    ensure_testing_backend_initialized();
    let app = AppWindow::new().expect("AppWindow の生成に失敗");

    let custom = AppSettings {
        theme: CoreThemeKind::Kurai,
        font_size: FontSize::Xlarge,
        reduce_motion: false,
        ..AppSettings::default()
    };
    apply_appearance(&app, &custom);
    assert_eq!(app.global::<Theme>().get_kind(), ThemeKind::Kurai);
    assert_eq!(
        app.global::<Theme>().get_font_size_kind(),
        FontSizeKind::Xlarge
    );
    assert!(!app.global::<Theme>().get_reduce_motion());

    let rt = setup_test_runtime(&app);
    bind_appearance_callbacks(&app, Rc::clone(&rt.conn));
    let bridge = app.global::<Bridge>();
    bridge.invoke_set_theme(ThemeKind::Hakkiri);
    bridge.invoke_set_font_size(FontSizeKind::Max);
    bridge.invoke_set_reduce_motion(true);

    assert_eq!(app.global::<Theme>().get_kind(), ThemeKind::Hakkiri);
    assert_eq!(
        app.global::<Theme>().get_font_size_kind(),
        FontSizeKind::Max
    );
    assert!(app.global::<Theme>().get_reduce_motion());
    assert_eq!(
        settings::get_theme(&rt.conn.borrow()).unwrap(),
        CoreThemeKind::Hakkiri
    );
    assert_eq!(
        settings::get_font_size(&rt.conn.borrow()).unwrap(),
        FontSize::Max
    );
    assert!(settings::get_reduce_motion(&rt.conn.borrow()).unwrap());

    // 画面見出しと場所の同期
    apply_current_view(&app, ViewKind::Events);
    assert_eq!(bridge.get_current_view(), ViewKind::Events);
    assert_eq!(bridge.get_current_view_title().as_str(), "予定");
    assert_eq!(bridge.get_current_place(), to_ui_place_kind(Place::Events));

    apply_current_view(&app, ViewKind::Settings);
    assert_eq!(bridge.get_current_view(), ViewKind::Settings);
    assert_eq!(bridge.get_current_view_title().as_str(), "設定");
    assert_eq!(view_to_place_kind(ViewKind::Settings), None);

    // fuda-core と Slint enum の全バリアント往復変換
    for kind in CoreThemeKind::ALL {
        assert_eq!(from_ui_theme_kind(to_ui_theme_kind(kind)), kind);
    }
    for size in FontSize::ALL {
        assert_eq!(from_ui_font_size_kind(to_ui_font_size_kind(size)), size);
    }
    for color in CardColor::ALL {
        assert_eq!(from_ui_card_color(to_ui_card_color(color)), color);
    }
    for place in Place::ALL {
        assert_eq!(from_ui_place_kind(to_ui_place_kind(place)), place);
    }
    for (view, expected_title) in [
        (ResumeView::Inbox, "とりあえず"),
        (ResumeView::Tasks, "やること"),
        (ResumeView::Events, "予定"),
        (ResumeView::Notes, "メモ"),
        (ResumeView::Board, "ボード"),
        (ResumeView::Focus, "いまの1つ"),
        (ResumeView::Search, "さがす"),
        (ResumeView::Tidy, "片付けたもの"),
        (ResumeView::Settings, "設定"),
    ] {
        let ui_view = to_ui_view_kind(view);
        assert_eq!(from_ui_view_kind(ui_view), view);
        assert_eq!(view_title_ja(ui_view), expected_title);
    }
}

fn find_single_by_role_and_label(
    app: &AppWindow,
    role: AccessibleRole,
    label: &str,
) -> ElementHandle {
    let matches = ElementQuery::from_root(app)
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

fn assert_within_window(elem: &ElementHandle, max_w: f32, max_h: f32, label: &str) {
    let pos = elem.absolute_position();
    let size = elem.size();
    assert!(
        size.width > 0.0 && size.height > 0.0,
        "要素 '{label}' の寸法が 0 です: {size:?}"
    );
    assert!(
        pos.x >= -0.5 && pos.x + size.width <= max_w + 1.0,
        "要素 '{label}' が横方向にはみ出しています: x={}, width={}, max_w={max_w}",
        pos.x,
        size.width
    );
    assert!(
        pos.y >= -0.5 && pos.y + size.height <= max_h + 1.0,
        "要素 '{label}' が縦方向にはみ出しています: y={}, height={}, max_h={max_h}",
        pos.y,
        size.height
    );
}

#[test]
fn layout_shows_sidebar_center_status_and_wide_detail_panel() {
    ensure_testing_backend_initialized();
    let app = AppWindow::new().expect("AppWindow の生成に失敗");
    let rt = setup_test_runtime(&app);
    bind_layout_callbacks(&app, Rc::clone(&rt.conn), Rc::clone(&rt.autosave));
    app.window().set_size(PhysicalSize::new(1280, 800));
    i_slint_backend_testing::mock_elapsed_time(Duration::from_millis(1));

    // 通常幅（1280px）＋標準（16px）は 2 列表示（is_narrow == false）
    assert!(!app.get_is_narrow());
    assert!(!app.get_is_detail_open());

    // サイドバー 9 項目がすべて role=Tab・a11y 契約・44px 以上で縦に重ならず収まること
    let nav_labels = [
        "とりあえず",
        "やること",
        "予定",
        "メモ",
        "ボード",
        "いまの1つ",
        "さがす",
        "片付けたもの",
        "設定",
    ];
    let mut prev_bottom = -1.0_f32;
    for (idx, label) in nav_labels.iter().enumerate() {
        let tab = find_single_by_role_and_label(&app, AccessibleRole::Tab, label);
        assert_eq!(tab.accessible_enabled(), Some(true));
        assert_eq!(tab.accessible_checkable(), Some(true));
        assert_eq!(tab.accessible_checked(), Some(idx == 0));
        assert!(
            tab.size().height >= 44.0,
            "サイドバー項目 '{label}' の高さが 44px 未満です: {}",
            tab.size().height
        );
        assert_within_window(&tab, 1280.0, 800.0, label);
        let top = tab.absolute_position().y;
        assert!(
            top >= prev_bottom - 0.5,
            "サイドバー項目 '{label}' が前の項目と重なっています: top={top}, prev_bottom={prev_bottom}"
        );
        prev_bottom = top + tab.size().height;
    }

    // 状態バーの「保存済み」は画面最下部（高さ 80px 未満の帯）に収まっていること
    let saved_label = ElementQuery::from_root(&app)
        .match_accessible_role(AccessibleRole::Text)
        .match_accessible_label("保存済み")
        .find_first()
        .expect("状態バーの「保存済み」が見つかりません");
    assert!(
        saved_label.absolute_position().y >= 800.0 - 80.0,
        "状態バーが縦に広がりすぎています: y={}",
        saved_label.absolute_position().y
    );

    // カードを開くと通常幅では中央の一覧と右パネルが同時に表示される（SPEC §5.1）
    let bridge = app.global::<Bridge>();
    bridge.invoke_open_card(rt.create_card("歯医者の予約"));
    i_slint_backend_testing::mock_elapsed_time(Duration::from_millis(1));

    assert!(app.get_is_detail_open());
    // 中央の見出しも消えずに見えたまま（サイドバーのラベルより右側にある Text 要素）
    let center_heading = ElementQuery::from_root(&app)
        .match_accessible_role(AccessibleRole::Text)
        .match_accessible_label("とりあえず")
        .find_all()
        .into_iter()
        .find(|el| el.absolute_position().x >= 200.0)
        .expect("通常幅では中央の見出しが見えたままであるべき");
    // 右パネルのタイトルと［閉じる］ボタンが表示され、［一覧に戻る］は出ない
    let detail_title = ElementQuery::from_root(&app)
        .match_accessible_role(AccessibleRole::Text)
        .match_accessible_label("歯医者の予約")
        .find_first()
        .expect("右パネルのカードタイトルが見つかりません");
    assert!(
        detail_title.absolute_position().x >= center_heading.absolute_position().x + 100.0,
        "右パネルが中央の右側に配置されていません"
    );
    let close_btn =
        find_single_by_role_and_label(&app, AccessibleRole::Button, "カードの中身を閉じる");
    assert!(close_btn.size().height >= 44.0 && close_btn.size().width >= 44.0);
    assert_within_window(&close_btn, 1280.0, 800.0, "カードの中身を閉じる");
    assert!(
        ElementQuery::from_root(&app)
            .match_accessible_role(AccessibleRole::Button)
            .match_accessible_label("一覧に戻る")
            .find_first()
            .is_none()
    );

    // ［閉じる］を押すと右パネルが閉じる
    close_btn.invoke_accessible_default_action();
    i_slint_backend_testing::mock_elapsed_time(Duration::from_millis(1));
    assert!(!app.get_is_detail_open());
}

#[test]
fn layout_switches_to_single_column_when_narrow_or_xlarge_font() {
    ensure_testing_backend_initialized();
    let app = AppWindow::new().expect("AppWindow の生成に失敗");
    let rt = setup_test_runtime(&app);
    bind_layout_callbacks(&app, Rc::clone(&rt.conn), Rc::clone(&rt.autosave));

    // 条件 1: 幅 1100px 未満（960×640・標準 16px）は狭い 1 列表示（SPEC §5.1）
    app.window().set_size(PhysicalSize::new(960, 640));
    let bridge = app.global::<Bridge>();
    let card = rt.create_card("買い物メモ");
    bridge.invoke_open_card(card);
    i_slint_backend_testing::mock_elapsed_time(Duration::from_millis(1));

    assert!(app.get_is_narrow());
    assert!(app.get_is_detail_open());
    // 中央の見出しは右パネルに置き換わって非表示になる（サイドバー外の「とりあえず」が存在しない）
    assert!(
        ElementQuery::from_root(&app)
            .match_accessible_role(AccessibleRole::Text)
            .match_accessible_label("とりあえず")
            .find_all()
            .into_iter()
            .all(|el| el.absolute_position().x < 200.0),
        "狭いときはカードを開くと中央が非表示になるべき"
    );
    // 上に「← 一覧に戻る」ボタンが出る
    let back_btn = find_single_by_role_and_label(&app, AccessibleRole::Button, "一覧に戻る");
    assert!(back_btn.size().height >= 44.0 && back_btn.size().width >= 44.0);
    assert_within_window(&back_btn, 960.0, 640.0, "一覧に戻る");

    // 押すとカードが閉じて中央の一覧見出しに戻る
    back_btn.invoke_accessible_default_action();
    i_slint_backend_testing::mock_elapsed_time(Duration::from_millis(1));
    assert!(!app.get_is_detail_open());
    assert!(
        ElementQuery::from_root(&app)
            .match_accessible_role(AccessibleRole::Text)
            .match_accessible_label("とりあえず")
            .find_all()
            .into_iter()
            .any(|el| el.absolute_position().x >= 200.0)
    );

    // 条件 2: 幅 1280px でも文字サイズ「特大（22px）」以上は 1 列表示（SPEC §5.1）
    app.window().set_size(PhysicalSize::new(1280, 800));
    app.global::<Theme>()
        .set_font_size_kind(FontSizeKind::Large);
    i_slint_backend_testing::mock_elapsed_time(Duration::from_millis(1));
    assert!(!app.get_is_narrow());

    app.global::<Theme>()
        .set_font_size_kind(FontSizeKind::Xlarge);
    bridge.invoke_open_card(card);
    i_slint_backend_testing::mock_elapsed_time(Duration::from_millis(1));
    assert!(app.get_is_narrow());
    let back_btn_xlarge = find_single_by_role_and_label(&app, AccessibleRole::Button, "一覧に戻る");
    assert_within_window(&back_btn_xlarge, 1280.0, 800.0, "一覧に戻る(特大)");
}

#[test]
fn status_bar_and_min_size_max_font_keep_all_controls_accessible_and_in_bounds() {
    ensure_testing_backend_initialized();
    let app = AppWindow::new().expect("AppWindow の生成に失敗");
    let rt = setup_test_runtime(&app);
    bind_layout_callbacks(&app, Rc::clone(&rt.conn), Rc::clone(&rt.autosave));
    app.global::<Theme>().set_font_size_kind(FontSizeKind::Max);
    app.window().set_size(PhysicalSize::new(960, 640));

    // 状態バーにメッセージと［元に戻す］［閉じる］を表示した最大負荷状態
    let bridge = app.global::<Bridge>();
    crate::bridge::set_status(&app, "「歯医者」をやることへ移しました", true);
    i_slint_backend_testing::mock_elapsed_time(Duration::from_millis(1));

    // サイドバー 9 項目＋状態バー 2 ボタンすべてが 960×640 の枠内・44px 以上・a11y 完備であること
    for role in [AccessibleRole::Tab, AccessibleRole::Button] {
        let controls = ElementQuery::from_root(&app)
            .match_accessible_role(role)
            .find_all();
        assert!(!controls.is_empty());
        for ctrl in controls {
            let label = ctrl
                .accessible_label()
                .expect("操作要素に accessible-label がありません");
            assert!(!label.is_empty(), "accessible-label が空です");
            assert_eq!(ctrl.accessible_enabled(), Some(true));
            assert!(
                ctrl.size().width >= 44.0 && ctrl.size().height >= 44.0,
                "操作要素 '{label}' が 44×44px 未満です: {:?}",
                ctrl.size()
            );
            assert_within_window(&ctrl, 960.0, 640.0, &label);
        }
    }

    // 状態バーの「保存済み」とメッセージも枠内
    for text_label in ["「歯医者」をやることへ移しました", "保存済み"] {
        let elem = ElementQuery::from_root(&app)
            .match_accessible_role(AccessibleRole::Text)
            .match_accessible_label(text_label)
            .find_first()
            .unwrap_or_else(|| panic!("要素 '{text_label}' が見つかりません"));
        assert_within_window(&elem, 960.0, 640.0, text_label);
    }

    // ［閉じる］を押すとメッセージと［元に戻す］が消え、「保存済み」は残る（SPEC §6.5）
    let dismiss_btn =
        find_single_by_role_and_label(&app, AccessibleRole::Button, "メッセージを閉じる");
    dismiss_btn.invoke_accessible_default_action();
    i_slint_backend_testing::mock_elapsed_time(Duration::from_millis(1));
    assert_eq!(bridge.get_status_message().as_str(), "");
    assert!(!bridge.get_status_can_undo());
    assert!(
        ElementQuery::from_root(&app)
            .match_accessible_role(AccessibleRole::Text)
            .match_accessible_label("保存済み")
            .find_first()
            .is_some()
    );
}

fn dispatch_key_tap(window: &slint::Window, text: impl Into<SharedString>) {
    let text = text.into();
    window.dispatch_event(WindowEvent::KeyPressed { text: text.clone() });
    window.dispatch_event(WindowEvent::KeyReleased { text });
}

fn dispatch_modified_key(window: &slint::Window, modifier: Key, key: &str) {
    let mod_text: SharedString = modifier.into();
    window.dispatch_event(WindowEvent::KeyPressed {
        text: mod_text.clone(),
    });
    dispatch_key_tap(window, key);
    window.dispatch_event(WindowEvent::KeyReleased { text: mod_text });
}

#[test]
fn sidebar_switches_all_nine_views_and_updates_heading() {
    ensure_testing_backend_initialized();
    let app = AppWindow::new().expect("AppWindow の生成に失敗");
    let rt = setup_test_runtime(&app);
    let conn = Rc::clone(&rt.conn);
    apply_platform(&app);
    bind_navigation_callbacks(&app, Rc::clone(&rt.conn), Rc::clone(&rt.autosave));
    bind_layout_callbacks(&app, Rc::clone(&rt.conn), Rc::clone(&rt.autosave));
    app.window().set_size(PhysicalSize::new(1280, 800));
    i_slint_backend_testing::mock_elapsed_time(Duration::from_millis(1));

    let cases = [
        (ViewKind::Tasks, "やること", Some(Place::Tasks)),
        (ViewKind::Events, "予定", Some(Place::Events)),
        (ViewKind::Notes, "メモ", Some(Place::Notes)),
        (ViewKind::Board, "ボード", Some(Place::Board)),
        (ViewKind::Focus, "いまの1つ", None),
        (ViewKind::Search, "さがす", None),
        (ViewKind::Tidy, "片付けたもの", None),
        (ViewKind::Settings, "設定", None),
        (ViewKind::Inbox, "とりあえず", Some(Place::Inbox)),
    ];

    let bridge = app.global::<Bridge>();
    for (view, label, expected_place) in cases {
        let tab = find_single_by_role_and_label(&app, AccessibleRole::Tab, label);
        tab.invoke_accessible_default_action();
        i_slint_backend_testing::mock_elapsed_time(Duration::from_millis(1));

        assert_eq!(bridge.get_current_view(), view);
        assert_eq!(bridge.get_current_view_title().as_str(), label);
        assert_eq!(tab.accessible_checked(), Some(true));
        if let Some(place) = expected_place {
            assert_eq!(bridge.get_current_place(), to_ui_place_kind(place));
        }

        // 中央領域（サイドバー右側）に見出しが表示されていること
        let center_heading = ElementQuery::from_root(&app)
            .match_accessible_role(AccessibleRole::Text)
            .match_accessible_label(label)
            .find_all()
            .into_iter()
            .find(|el| el.absolute_position().x >= 200.0);
        assert!(
            center_heading.is_some(),
            "画面 '{label}' の中央見出しが見つかりません"
        );
        assert_eq!(
            settings::get_resume_view(&conn.borrow()).unwrap(),
            from_ui_view_kind(view)
        );
    }
}

#[test]
fn shortcuts_ctrl_or_cmd_1_to_5_and_escape_follow_spec_6_1() {
    ensure_testing_backend_initialized();
    let app = AppWindow::new().expect("AppWindow の生成に失敗");
    let rt = setup_test_runtime(&app);
    bind_navigation_callbacks(&app, Rc::clone(&rt.conn), Rc::clone(&rt.autosave));
    bind_layout_callbacks(&app, Rc::clone(&rt.conn), Rc::clone(&rt.autosave));
    app.window().set_size(PhysicalSize::new(960, 640));
    i_slint_backend_testing::mock_elapsed_time(Duration::from_millis(1));

    let bridge = app.global::<Bridge>();

    // 1 文字だけの数字キー（修飾キーなし）では切り替わらない（SPEC §6.1）
    bridge.set_is_macos(false);
    dispatch_key_tap(app.window(), "2");
    assert_eq!(bridge.get_current_view(), ViewKind::Inbox);

    // Windows / Linux モード: Ctrl+1〜5 で 5 つの場所へ移動
    let shortcut_targets = [
        ("2", ViewKind::Tasks, "やること"),
        ("3", ViewKind::Events, "予定"),
        ("4", ViewKind::Notes, "メモ"),
        ("5", ViewKind::Board, "ボード"),
        ("1", ViewKind::Inbox, "とりあえず"),
    ];
    for (digit, expected_view, expected_title) in shortcut_targets {
        dispatch_modified_key(app.window(), Key::Control, digit);
        assert_eq!(bridge.get_current_view(), expected_view);
        assert_eq!(bridge.get_current_view_title().as_str(), expected_title);
    }
    // 非 macOS で Meta+3 を押しても反応しない
    dispatch_modified_key(app.window(), Key::Meta, "3");
    assert_eq!(bridge.get_current_view(), ViewKind::Inbox);

    // macOS モード: ⌘ (Slint の Control)+1〜5 で 5 つの場所へ移動
    bridge.set_is_macos(true);
    for (digit, expected_view, expected_title) in shortcut_targets {
        dispatch_modified_key(app.window(), Key::Control, digit);
        assert_eq!(bridge.get_current_view(), expected_view);
        assert_eq!(bridge.get_current_view_title().as_str(), expected_title);
    }
    // macOS で Ctrl+3 を押しても反応しない
    dispatch_modified_key(app.window(), Key::Meta, "3");
    assert_eq!(bridge.get_current_view(), ViewKind::Inbox);

    // 狭い 1 列表示でカードが開いているときに ⌘+3 を押すと、カードが閉じて「予定」の見出しが出る
    let card = rt.create_card("予定");
    bridge.invoke_open_card(card);
    i_slint_backend_testing::mock_elapsed_time(Duration::from_millis(1));
    assert!(app.get_is_narrow() && app.get_is_detail_open());
    dispatch_modified_key(app.window(), Key::Control, "3");
    i_slint_backend_testing::mock_elapsed_time(Duration::from_millis(1));
    assert_eq!(bridge.get_current_view(), ViewKind::Events);
    assert!(!app.get_is_detail_open());

    // カードを開いた状態で Esc を押すとカードの中身が閉じる（SPEC §6.1）
    bridge.invoke_open_card(card);
    i_slint_backend_testing::mock_elapsed_time(Duration::from_millis(1));
    assert!(app.get_is_detail_open());
    dispatch_key_tap(app.window(), Key::Escape);
    i_slint_backend_testing::mock_elapsed_time(Duration::from_millis(1));
    assert!(!app.get_is_detail_open());
}

fn dispatch_modified_shift_key(window: &slint::Window, modifier: Key, key: &str) {
    let mod_text: SharedString = modifier.into();
    let shift_text: SharedString = Key::Shift.into();
    window.dispatch_event(WindowEvent::KeyPressed {
        text: mod_text.clone(),
    });
    window.dispatch_event(WindowEvent::KeyPressed {
        text: shift_text.clone(),
    });
    dispatch_key_tap(window, key);
    window.dispatch_event(WindowEvent::KeyReleased { text: shift_text });
    window.dispatch_event(WindowEvent::KeyReleased { text: mod_text });
}

#[test]
fn open_card_clears_the_previous_card_for_missing_and_inactive_ids() {
    ensure_testing_backend_initialized();
    let app = AppWindow::new().unwrap();
    let rt = setup_test_runtime(&app);
    bind_layout_callbacks(&app, rt.conn.clone(), rt.autosave.clone());
    let bridge = app.global::<Bridge>();
    let active = rt.create_card("歯医者");
    let deleted = rt.create_card("削除済み");
    let archived = rt.create_card("しまったもの");
    service::trash_card(&mut rt.conn.borrow_mut(), rt.clock.as_ref(), deleted.into()).unwrap();
    service::archive_card(
        &mut rt.conn.borrow_mut(),
        rt.clock.as_ref(),
        archived.into(),
    )
    .unwrap();

    for invalid in [99, deleted, archived] {
        bridge.invoke_open_card(active);
        assert_eq!(bridge.get_opened_card_title(), "歯医者");
        bridge.invoke_open_card(invalid);
        assert!(!app.get_is_detail_open());
        assert!(bridge.get_opened_card_title().is_empty());
        assert_eq!(
            settings::get_resume_card_id(&rt.conn.borrow()).unwrap(),
            None
        );
    }
}

#[test]
fn settings_keeps_focus_when_large_fonts_force_one_column_after_opening_a_card() {
    ensure_testing_backend_initialized();
    for label in ["文字の大きさ：特大（22px）", "文字の大きさ：最大（26px）"]
    {
        let app = AppWindow::new().unwrap();
        let rt = setup_test_runtime(&app);
        bind_appearance_callbacks(&app, rt.conn.clone());
        bind_navigation_callbacks(&app, rt.conn.clone(), rt.autosave.clone());
        bind_layout_callbacks(&app, rt.conn.clone(), rt.autosave.clone());
        app.window().set_size(PhysicalSize::new(1280, 800));
        let bridge = app.global::<Bridge>();
        bridge.invoke_open_card(rt.create_card("買い物"));
        assert!(app.get_is_detail_open());
        find_single_by_role_and_label(&app, AccessibleRole::Tab, "設定")
            .mock_single_click(PointerEventButton::Left);
        let choice = find_single_by_role_and_label(&app, AccessibleRole::RadioButton, label);
        choice.mock_single_click(PointerEventButton::Left);
        i_slint_backend_testing::mock_elapsed_time(Duration::from_millis(1));
        assert!(app.get_is_narrow());
        find_single_by_role_and_label(&app, AccessibleRole::Text, "見た目");
        assert_eq!(choice.accessible_checked(), Some(true));
        assert!(bridge.get_settings_focused());
        assert!(!app.get_is_detail_open());
        assert_eq!(
            settings::get_resume_card_id(&rt.conn.borrow()).unwrap(),
            None
        );

        dispatch_modified_key(app.window(), Key::Control, "2");
        assert_eq!(bridge.get_current_view(), ViewKind::Tasks);
        assert!(!bridge.get_settings_focused());
        // サイドバーで「予定」を押したあとの Tab は「メモ」へ進む。
        find_single_by_role_and_label(&app, AccessibleRole::Tab, "予定")
            .mock_single_click(PointerEventButton::Left);
        dispatch_key_tap(app.window(), Key::Tab);
        dispatch_key_tap(app.window(), Key::Return);
        assert_eq!(bridge.get_current_view(), ViewKind::Notes);
    }
}

#[test]
fn settings_and_focus_do_not_restore_an_obsolete_detail_panel() {
    ensure_testing_backend_initialized();
    for view in [ViewKind::Settings, ViewKind::Focus] {
        let app = AppWindow::new().unwrap();
        let rt = setup_test_runtime(&app);
        let id = rt.create_card("買い物");
        let db = rt.conn.borrow();
        resume::save_view(&db, view).unwrap();
        resume::save_opened_card(&db, Some(id.into())).unwrap();
        resume::restore_on_startup(&app, &db).unwrap();
        assert_eq!(app.global::<Bridge>().get_current_view(), view);
        assert!(!app.get_is_detail_open());
        assert_eq!(settings::get_resume_card_id(&db).unwrap(), None);
    }
}

#[test]
fn resizing_a_focused_detail_panel_preserves_keyboard_operation_in_both_directions() {
    ensure_testing_backend_initialized();
    for (from, to, label) in [
        (1280, 960, "一覧に戻る"),
        (960, 1280, "カードの中身を閉じる"),
    ] {
        let app = AppWindow::new().unwrap();
        let rt = setup_test_runtime(&app);
        bind_layout_callbacks(&app, rt.conn.clone(), rt.autosave.clone());
        bind_navigation_callbacks(&app, rt.conn.clone(), rt.autosave.clone());
        bind_history_callbacks(
            &app,
            rt.conn.clone(),
            rt.history.clone(),
            rt.autosave.clone(),
        );
        app.window().set_size(PhysicalSize::new(from, 640));
        let bridge = app.global::<Bridge>();
        let id = rt.create_card("買い物");
        bridge.invoke_open_card(id);
        assert!(rt.autosave.schedule_card_text_edit(id.into(), "牛乳", ""));
        assert!(rt.autosave.finish_editing_session());
        i_slint_backend_testing::mock_elapsed_time(Duration::from_millis(1));
        // サイドバーの 9 項目を通ってパネルのボタンに移る。
        for _ in 0..10 {
            dispatch_key_tap(app.window(), Key::Tab);
        }
        assert!(bridge.get_detail_focused());
        app.window().set_size(PhysicalSize::new(to, 640));
        i_slint_backend_testing::mock_elapsed_time(Duration::from_millis(1));
        find_single_by_role_and_label(&app, AccessibleRole::Button, label);
        assert!(bridge.get_detail_focused());
        dispatch_modified_key(app.window(), Key::Control, "z");
        assert_eq!(bridge.get_opened_card_title(), "買い物");
        dispatch_key_tap(app.window(), Key::Escape);
        assert!(!app.get_is_detail_open());
        assert!(!bridge.get_detail_focused());
        dispatch_modified_key(app.window(), Key::Control, "3");
        assert_eq!(bridge.get_current_view(), ViewKind::Events);
    }
}

#[test]
fn sidebar_keeps_keyboard_focus_when_the_detail_panel_closes() {
    ensure_testing_backend_initialized();
    for width in [960, 1280] {
        let app = AppWindow::new().unwrap();
        let rt = setup_test_runtime(&app);
        bind_navigation_callbacks(&app, rt.conn.clone(), rt.autosave.clone());
        bind_layout_callbacks(&app, rt.conn.clone(), rt.autosave.clone());
        app.window().set_size(PhysicalSize::new(width, 640));
        let bridge = app.global::<Bridge>();
        bridge.invoke_open_card(rt.create_card("買い物"));
        i_slint_backend_testing::mock_elapsed_time(Duration::from_millis(1));
        assert!(app.get_is_detail_open());
        // 「やること」にフォーカスしたまま、1 列では画面切替、2 列では Esc で閉じる。
        dispatch_key_tap(app.window(), Key::Tab);
        dispatch_key_tap(app.window(), Key::Tab);
        if width == 960 {
            dispatch_key_tap(app.window(), Key::Return);
            assert_eq!(bridge.get_current_view(), ViewKind::Tasks);
        } else {
            dispatch_key_tap(app.window(), Key::Escape);
        }
        i_slint_backend_testing::mock_elapsed_time(Duration::from_millis(1));
        assert!(!app.get_is_detail_open());
        // 先頭へ戻らず、次の Tab で「予定」に進む。
        dispatch_key_tap(app.window(), Key::Tab);
        dispatch_key_tap(app.window(), Key::Return);
        assert_eq!(bridge.get_current_view(), ViewKind::Events, "幅 {width}");
    }
}

#[test]
fn view_shortcut_keeps_the_focused_sidebar_item() {
    ensure_testing_backend_initialized();
    let app = AppWindow::new().unwrap();
    let rt = setup_test_runtime(&app);
    bind_navigation_callbacks(&app, rt.conn.clone(), rt.autosave.clone());
    app.window().set_size(PhysicalSize::new(1280, 800));
    let bridge = app.global::<Bridge>();
    find_single_by_role_and_label(&app, AccessibleRole::Tab, "設定")
        .mock_single_click(PointerEventButton::Left);
    assert_eq!(bridge.get_current_view(), ViewKind::Settings);
    dispatch_modified_key(app.window(), Key::Control, "2");
    assert_eq!(bridge.get_current_view(), ViewKind::Tasks);
    dispatch_key_tap(app.window(), Key::Return);
    assert_eq!(bridge.get_current_view(), ViewKind::Settings);
}

#[test]
fn shortcuts_survive_clicks_that_remove_the_focused_button() {
    ensure_testing_backend_initialized();
    let app = AppWindow::new().unwrap();
    let rt = setup_test_runtime(&app);
    bind_navigation_callbacks(&app, rt.conn.clone(), rt.autosave.clone());
    bind_layout_callbacks(&app, rt.conn.clone(), rt.autosave.clone());
    bind_history_callbacks(
        &app,
        rt.conn.clone(),
        rt.history.clone(),
        rt.autosave.clone(),
    );
    let bridge = app.global::<Bridge>();
    let created = service::create_card(
        &mut rt.conn.borrow_mut(),
        rt.clock.as_ref(),
        CreateCardInput::new(Place::Inbox, "予定"),
    )
    .unwrap();
    let id = created.value.id;
    let click = |label: &str| {
        find_single_by_role_and_label(&app, AccessibleRole::Button, label)
            .mock_single_click(PointerEventButton::Left);
        i_slint_backend_testing::mock_elapsed_time(Duration::from_millis(1));
        assert!(
            ElementQuery::from_root(&app)
                .match_accessible_label(label)
                .find_first()
                .is_none()
        );
    };
    for (width, label, key, view) in [
        (1280, "カードの中身を閉じる", "2", ViewKind::Tasks),
        (960, "一覧に戻る", "3", ViewKind::Events),
    ] {
        app.window().set_size(PhysicalSize::new(width, 640));
        bridge.invoke_open_card(id as i32);
        click(label);
        dispatch_modified_key(app.window(), Key::Control, key);
        assert_eq!(bridge.get_current_view(), view);
    }

    record_command(&app, &rt.history, created.command, None);
    click("メッセージを閉じる");
    dispatch_modified_key(app.window(), Key::Control, "z");
    assert!(rt.history.borrow().can_redo());
    dispatch_modified_shift_key(app.window(), Key::Control, "z");
    click("元に戻す");
    dispatch_modified_shift_key(app.window(), Key::Control, "z");
    assert!(cards::get_card(&rt.conn.borrow(), id).unwrap().is_some());
}

#[test]
fn modified_space_and_return_do_not_activate_focused_controls() {
    ensure_testing_backend_initialized();
    let app = AppWindow::new().unwrap();
    let rt = setup_test_runtime(&app);
    app.window().set_size(PhysicalSize::new(1280, 800));
    bind_appearance_callbacks(&app, rt.conn.clone());
    bind_navigation_callbacks(&app, rt.conn.clone(), rt.autosave.clone());
    let bridge = app.global::<Bridge>();
    let modified_keys = || {
        let enter: SharedString = Key::Return.into();
        for modifier in [Key::Control, Key::Meta, Key::Alt, Key::Shift] {
            dispatch_modified_key(app.window(), modifier, " ");
            dispatch_modified_key(app.window(), modifier, enter.as_str());
        }
    };
    find_single_by_role_and_label(&app, AccessibleRole::Tab, "設定")
        .mock_single_click(PointerEventButton::Left);
    apply_current_view(&app, ViewKind::Inbox);
    modified_keys();
    assert_eq!(bridge.get_current_view(), ViewKind::Inbox);
    dispatch_key_tap(app.window(), Key::Return);
    assert_eq!(bridge.get_current_view(), ViewKind::Settings);

    find_single_by_role_and_label(&app, AccessibleRole::RadioButton, "配色：くらい")
        .mock_single_click(PointerEventButton::Left);
    app.global::<Theme>().set_kind(ThemeKind::Yasashii);
    modified_keys();
    assert_eq!(app.global::<Theme>().get_kind(), ThemeKind::Yasashii);
    dispatch_key_tap(app.window(), " ");
    assert_eq!(app.global::<Theme>().get_kind(), ThemeKind::Kurai);

    // 閉じる操作を接続する前に、右パネルのボタンへフォーカスを移す。
    let id = rt.create_card("買い物");
    bridge.set_opened_card_id(id);
    find_single_by_role_and_label(&app, AccessibleRole::Button, "カードの中身を閉じる")
        .mock_single_click(PointerEventButton::Left);
    bind_layout_callbacks(&app, rt.conn.clone(), rt.autosave.clone());
    modified_keys();
    assert!(app.get_is_detail_open());
    dispatch_key_tap(app.window(), Key::Escape);
    assert!(!app.get_is_detail_open());
    i_slint_backend_testing::mock_elapsed_time(Duration::from_millis(1));
    dispatch_modified_key(app.window(), Key::Control, "2");
    assert_eq!(bridge.get_current_view(), ViewKind::Tasks);
}

#[test]
fn history_shortcuts_and_status_bar_undo_button_update_db_and_ui() {
    ensure_testing_backend_initialized();
    let app = AppWindow::new().expect("AppWindow の生成に失敗");
    let TestRuntime {
        conn,
        history,
        clock,
        autosave,
    } = setup_test_runtime(&app);

    bind_layout_callbacks(&app, Rc::clone(&conn), Rc::clone(&autosave));
    bind_history_callbacks(
        &app,
        Rc::clone(&conn),
        Rc::clone(&history),
        Rc::clone(&autosave),
    );
    app.window().set_size(PhysicalSize::new(1280, 800));
    i_slint_backend_testing::mock_elapsed_time(Duration::from_millis(1));

    // 操作 1: カード作成 + 操作 2: タイトル編集を履歴へ積む
    let created = service::create_card(
        &mut conn.borrow_mut(),
        clock.as_ref(),
        CreateCardInput::new(Place::Inbox, "買い物"),
    )
    .unwrap();
    let card_id = created.value.id;
    record_command(&app, &history, created.command, None);

    let bridge = app.global::<Bridge>();
    bridge.invoke_open_card(i32::try_from(card_id).unwrap());

    let edited = service::update_card_text(
        &mut conn.borrow_mut(),
        clock.as_ref(),
        card_id,
        "買い物（牛乳）".to_owned(),
        "駅前の店".to_owned(),
    )
    .unwrap();
    record_command(
        &app,
        &history,
        edited.command,
        Some("カードの内容を変えました"),
    );
    bridge.set_opened_card_title("買い物（牛乳）".into());
    i_slint_backend_testing::mock_elapsed_time(Duration::from_millis(1));

    // 1. 状態バーの［元に戻す］ボタンでタイトル編集を取り消す
    let undo_btn = find_single_by_role_and_label(&app, AccessibleRole::Button, "元に戻す");
    assert!(undo_btn.size().height >= 44.0 && undo_btn.size().width >= 44.0);
    undo_btn.invoke_accessible_default_action();
    i_slint_backend_testing::mock_elapsed_time(Duration::from_millis(1));

    assert_eq!(
        cards::get_card(&conn.borrow(), card_id)
            .unwrap()
            .unwrap()
            .title,
        "買い物"
    );
    assert_eq!(bridge.get_opened_card_title().as_str(), "買い物");
    assert_eq!(bridge.get_status_message().as_str(), "元に戻しました");
    assert!(bridge.get_status_can_undo());
    assert!(bridge.get_status_can_redo());

    // 2. Windows / Linux: Ctrl+Z でカード作成も取り消され、開いていた右パネルも自動で閉じる
    bridge.set_is_macos(false);
    // 右パネルのボタンにフォーカスしたまま、パネルごと消える操作を行う。
    bridge.on_close_card(|| {});
    find_single_by_role_and_label(&app, AccessibleRole::Button, "カードの中身を閉じる")
        .mock_single_click(PointerEventButton::Left);
    // 1 文字単独の "z" は反応しない（SPEC §6.1）
    dispatch_key_tap(app.window(), "z");
    assert!(cards::get_card(&conn.borrow(), card_id).unwrap().is_some());

    dispatch_modified_key(app.window(), Key::Control, "z");
    i_slint_backend_testing::mock_elapsed_time(Duration::from_millis(1));
    assert!(cards::get_card(&conn.borrow(), card_id).unwrap().is_none());
    assert!(!app.get_is_detail_open());
    assert!(!bridge.get_status_can_undo());
    assert!(bridge.get_status_can_redo());

    // 3. Windows / Linux: Ctrl+Shift+Z でカード作成をやり直し、Ctrl+Y でタイトル編集もやり直す
    dispatch_modified_shift_key(app.window(), Key::Control, "z");
    assert_eq!(
        cards::get_card(&conn.borrow(), card_id)
            .unwrap()
            .unwrap()
            .title,
        "買い物"
    );
    assert_eq!(bridge.get_status_message().as_str(), "やり直しました");

    dispatch_modified_key(app.window(), Key::Control, "y");
    assert_eq!(
        cards::get_card(&conn.borrow(), card_id)
            .unwrap()
            .unwrap()
            .title,
        "買い物（牛乳）"
    );

    // 4. macOS: ⌘+Z / ⌘+Shift+Z が効き、⌘+Y は反応しない
    bridge.set_is_macos(true);
    dispatch_modified_key(app.window(), Key::Control, "z");
    assert_eq!(
        cards::get_card(&conn.borrow(), card_id)
            .unwrap()
            .unwrap()
            .title,
        "買い物"
    );
    dispatch_modified_key(app.window(), Key::Control, "y");
    assert_eq!(
        cards::get_card(&conn.borrow(), card_id)
            .unwrap()
            .unwrap()
            .title,
        "買い物"
    );
    dispatch_modified_shift_key(app.window(), Key::Control, "z");
    assert_eq!(
        cards::get_card(&conn.borrow(), card_id)
            .unwrap()
            .unwrap()
            .title,
        "買い物（牛乳）"
    );

    // 5. 文字入力欄で編集中（text-input-editing == true）は ⌘+Z がアプリ履歴を動かさない（SPEC §6.1）
    bridge.set_text_input_editing(true);
    dispatch_modified_key(app.window(), Key::Control, "z");
    assert_eq!(
        cards::get_card(&conn.borrow(), card_id)
            .unwrap()
            .unwrap()
            .title,
        "買い物（牛乳）"
    );
}

#[test]
fn settings_appearance_updates_theme_persists_to_db_and_restores_without_undo() {
    ensure_testing_backend_initialized();
    let app = AppWindow::new().expect("AppWindow の生成に失敗");
    let rt = setup_test_runtime(&app);
    bind_appearance_callbacks(&app, Rc::clone(&rt.conn));
    bind_navigation_callbacks(&app, Rc::clone(&rt.conn), Rc::clone(&rt.autosave));
    bind_layout_callbacks(&app, Rc::clone(&rt.conn), Rc::clone(&rt.autosave));
    bind_history_callbacks(
        &app,
        Rc::clone(&rt.conn),
        Rc::clone(&rt.history),
        Rc::clone(&rt.autosave),
    );
    app.window().set_size(PhysicalSize::new(1280, 800));
    i_slint_backend_testing::mock_elapsed_time(Duration::from_millis(1));

    // サイドバーから「設定」画面へ移る
    let settings_tab = find_single_by_role_and_label(&app, AccessibleRole::Tab, "設定");
    settings_tab.invoke_accessible_default_action();
    i_slint_backend_testing::mock_elapsed_time(Duration::from_millis(1));

    // 「見た目」まとまりと 3 項目見出しが表示されていること
    for heading in ["見た目", "文字の大きさ", "配色", "動きを減らす"] {
        assert!(
            ElementQuery::from_root(&app)
                .match_accessible_role(AccessibleRole::Text)
                .match_accessible_label(heading)
                .find_first()
                .is_some(),
            "設定画面に見出し '{heading}' が見つかりません"
        );
    }

    // 初期選択（SPEC §5.12 既定値: 標準・やさしい・オン）
    let initial_checks = [
        ("文字の大きさ：標準（16px）", true),
        ("文字の大きさ：大（18px）", false),
        ("文字の大きさ：特大（22px）", false),
        ("文字の大きさ：最大（26px）", false),
        ("配色：やさしい", true),
        ("配色：くらい", false),
        ("配色：はっきり", false),
        ("動きを減らす：オン", true),
        ("動きを減らす：オフ", false),
    ];
    for (label, expected_checked) in initial_checks {
        let radio = find_single_by_role_and_label(&app, AccessibleRole::RadioButton, label);
        assert_eq!(radio.accessible_enabled(), Some(true));
        assert_eq!(radio.accessible_checkable(), Some(true));
        assert_eq!(radio.accessible_checked(), Some(expected_checked));
    }

    // a11y 操作で「最大（26px）」「くらい」「オフ」へ切替（即時反映＋DB 永続化）
    find_single_by_role_and_label(
        &app,
        AccessibleRole::RadioButton,
        "文字の大きさ：最大（26px）",
    )
    .invoke_accessible_default_action();
    find_single_by_role_and_label(&app, AccessibleRole::RadioButton, "配色：くらい")
        .invoke_accessible_default_action();
    find_single_by_role_and_label(&app, AccessibleRole::RadioButton, "動きを減らす：オフ")
        .invoke_accessible_default_action();
    i_slint_backend_testing::mock_elapsed_time(Duration::from_millis(1));

    let theme = app.global::<Theme>();
    assert_eq!(theme.get_font_size_kind(), FontSizeKind::Max);
    assert!((theme.get_font_base() - 26.0).abs() < 0.01);
    assert_eq!(theme.get_kind(), ThemeKind::Kurai);
    assert_eq!(theme.get_bg(), rgb(0x1C, 0x24, 0x22));
    assert!(!theme.get_reduce_motion());
    assert_eq!(theme.get_motion_duration(), 150);

    {
        let db = rt.conn.borrow();
        assert_eq!(settings::get_font_size(&db).unwrap(), FontSize::Max);
        assert_eq!(settings::get_theme(&db).unwrap(), CoreThemeKind::Kurai);
        assert!(!settings::get_reduce_motion(&db).unwrap());
    }

    // さらに「大（18px）」「はっきり」「オン」へ切替
    find_single_by_role_and_label(
        &app,
        AccessibleRole::RadioButton,
        "文字の大きさ：大（18px）",
    )
    .invoke_accessible_default_action();
    find_single_by_role_and_label(&app, AccessibleRole::RadioButton, "配色：はっきり")
        .invoke_accessible_default_action();
    find_single_by_role_and_label(&app, AccessibleRole::RadioButton, "動きを減らす：オン")
        .invoke_accessible_default_action();
    i_slint_backend_testing::mock_elapsed_time(Duration::from_millis(1));

    assert_eq!(theme.get_font_size_kind(), FontSizeKind::Large);
    assert_eq!(theme.get_kind(), ThemeKind::Hakkiri);
    assert!(theme.get_reduce_motion());
    assert_eq!(theme.get_motion_duration(), 0);

    // SPEC §6.4: 設定変更は「元に戻す」の対象にしない
    assert!(!rt.history.borrow().can_undo());
    assert!(!app.global::<Bridge>().get_status_can_undo());

    // 別ウィンドウへ DB から再起動復元すると見た目設定と設定画面の選択状態が戻る
    let restarted = AppWindow::new().expect("再起動後 AppWindow の生成に失敗");
    resume::restore_on_startup(&restarted, &rt.conn.borrow()).unwrap();
    restarted.window().set_size(PhysicalSize::new(1280, 800));
    i_slint_backend_testing::mock_elapsed_time(Duration::from_millis(1));

    let restored_theme = restarted.global::<Theme>();
    assert_eq!(restored_theme.get_font_size_kind(), FontSizeKind::Large);
    assert_eq!(restored_theme.get_kind(), ThemeKind::Hakkiri);
    assert!(restored_theme.get_reduce_motion());
    assert_eq!(
        restarted.global::<Bridge>().get_current_view(),
        ViewKind::Settings
    );
    assert_eq!(
        find_single_by_role_and_label(
            &restarted,
            AccessibleRole::RadioButton,
            "文字の大きさ：大（18px）",
        )
        .accessible_checked(),
        Some(true)
    );
    assert_eq!(
        find_single_by_role_and_label(&restarted, AccessibleRole::RadioButton, "配色：はっきり")
            .accessible_checked(),
        Some(true)
    );
    assert_eq!(
        find_single_by_role_and_label(
            &restarted,
            AccessibleRole::RadioButton,
            "動きを減らす：オン",
        )
        .accessible_checked(),
        Some(true)
    );
}

#[test]
fn settings_appearance_stays_accessible_and_in_bounds_at_min_size_and_max_font() {
    ensure_testing_backend_initialized();
    let app = AppWindow::new().expect("AppWindow の生成に失敗");
    let rt = setup_test_runtime(&app);
    bind_appearance_callbacks(&app, Rc::clone(&rt.conn));
    bind_navigation_callbacks(&app, Rc::clone(&rt.conn), Rc::clone(&rt.autosave));
    apply_current_view(&app, ViewKind::Settings);

    // 1. 既定ウィンドウ（1280×800）× 最大（26px）では 9 選択肢すべてが一画面内に収まること
    app.window().set_size(PhysicalSize::new(1280, 800));
    app.global::<Bridge>()
        .invoke_set_font_size(FontSizeKind::Max);
    i_slint_backend_testing::mock_elapsed_time(Duration::from_millis(1));

    let wide_radios = ElementQuery::from_root(&app)
        .match_accessible_role(AccessibleRole::RadioButton)
        .find_all();
    assert_eq!(
        wide_radios.len(),
        9,
        "1280×800・最大 26px では 9 選択肢すべてが見えるべき"
    );
    for radio in &wide_radios {
        let label = radio
            .accessible_label()
            .expect("ラジオボタンに accessible-label がありません");
        assert_within_window(radio, 1280.0, 800.0, &label);
    }

    // 2. 最小サイズ（960×640）× 最大（26px）× 3 配色すべてで横溢れ・重なりなく、
    //    縦スクロールで下部の「動きを減らす」まで到達・操作できること
    app.window().set_size(PhysicalSize::new(960, 640));

    let rows: [&[&str]; 4] = [
        &["文字の大きさ：標準（16px）", "文字の大きさ：大（18px）"],
        &["文字の大きさ：特大（22px）", "文字の大きさ：最大（26px）"],
        &["配色：やさしい", "配色：くらい", "配色：はっきり"],
        &["動きを減らす：オン", "動きを減らす：オフ"],
    ];

    for palette in [ThemeKind::Yasashii, ThemeKind::Kurai, ThemeKind::Hakkiri] {
        app.global::<Bridge>().invoke_set_theme(palette);
        // 先頭へ戻してから上部の行を検査
        app.window().dispatch_event(WindowEvent::PointerScrolled {
            position: LogicalPosition::new(500.0, 300.0),
            delta_x: 0.0,
            delta_y: 600.0,
        });
        i_slint_backend_testing::mock_elapsed_time(Duration::from_millis(1));

        let mut prev_row_bottom = -1.0_f32;
        for row in &rows[..3] {
            let mut prev_right = -1.0_f32;
            let mut row_bottom = 0.0_f32;
            for label in *row {
                let btn = find_single_by_role_and_label(&app, AccessibleRole::RadioButton, label);
                assert_eq!(btn.accessible_enabled(), Some(true));
                assert_eq!(btn.accessible_checkable(), Some(true));
                let pos = btn.absolute_position();
                let size = btn.size();
                assert!(
                    size.width >= 44.0 && size.height >= 44.0,
                    "選択肢 '{label}' ({palette:?}) が 44×44px 未満です: {size:?}"
                );
                assert!(
                    pos.x >= -0.5 && pos.x + size.width <= 960.0 + 1.0,
                    "選択肢 '{label}' ({palette:?}) が横方向にはみ出しています: x={}, width={}",
                    pos.x,
                    size.width
                );
                assert!(
                    pos.x >= prev_right - 0.5,
                    "選択肢 '{label}' が左隣と重なっています: x={}, prev_right={prev_right}",
                    pos.x
                );
                assert!(
                    pos.y >= prev_row_bottom - 0.5,
                    "選択肢 '{label}' が上の行と重なっています: y={}, prev_row_bottom={prev_row_bottom}",
                    pos.y
                );
                prev_right = pos.x + size.width;
                row_bottom = row_bottom.max(pos.y + size.height);
            }
            prev_row_bottom = row_bottom;
        }

        // 下方向へスクロールして「動きを減らす」の 2 選択肢を表示・検証する
        app.window().dispatch_event(WindowEvent::PointerScrolled {
            position: LogicalPosition::new(500.0, 300.0),
            delta_x: 0.0,
            delta_y: -600.0,
        });
        i_slint_backend_testing::mock_elapsed_time(Duration::from_millis(1));

        let mut prev_right = -1.0_f32;
        for label in rows[3] {
            let btn = find_single_by_role_and_label(&app, AccessibleRole::RadioButton, label);
            assert_eq!(btn.accessible_enabled(), Some(true));
            assert_eq!(btn.accessible_checkable(), Some(true));
            let pos = btn.absolute_position();
            let size = btn.size();
            assert!(
                size.width >= 44.0 && size.height >= 44.0,
                "選択肢 '{label}' ({palette:?}) が 44×44px 未満です: {size:?}"
            );
            assert!(
                pos.x >= -0.5 && pos.x + size.width <= 960.0 + 1.0,
                "選択肢 '{label}' ({palette:?}) が横方向にはみ出しています: x={}, width={}",
                pos.x,
                size.width
            );
            assert!(
                pos.x >= prev_right - 0.5,
                "選択肢 '{label}' が左隣と重なっています: x={}, prev_right={prev_right}",
                pos.x
            );
            prev_right = pos.x + size.width;
        }
    }

    // 3. キーボード操作（クリックでフォーカス → Space / Enter）で ChoiceButton を切り替えられること
    app.window().set_size(PhysicalSize::new(1280, 800));
    i_slint_backend_testing::mock_elapsed_time(Duration::from_millis(1));
    let kurai_btn =
        find_single_by_role_and_label(&app, AccessibleRole::RadioButton, "配色：くらい");
    kurai_btn.mock_single_click(PointerEventButton::Left);
    i_slint_backend_testing::mock_elapsed_time(Duration::from_millis(1));
    assert_eq!(app.global::<Theme>().get_kind(), ThemeKind::Kurai);

    // フォーカスが残ったボタンを別テーマへ戻してから Space / Enter で再選択できること
    app.global::<Theme>().set_kind(ThemeKind::Yasashii);
    dispatch_key_tap(app.window(), " ");
    i_slint_backend_testing::mock_elapsed_time(Duration::from_millis(1));
    assert_eq!(app.global::<Theme>().get_kind(), ThemeKind::Kurai);

    app.global::<Theme>().set_kind(ThemeKind::Yasashii);
    dispatch_key_tap(app.window(), Key::Return);
    i_slint_backend_testing::mock_elapsed_time(Duration::from_millis(1));
    assert_eq!(app.global::<Theme>().get_kind(), ThemeKind::Kurai);
}

#[test]
fn starting_a_text_edit_removes_the_previous_operations_undo_button() {
    ensure_testing_backend_initialized();
    let app = AppWindow::new().unwrap();
    let rt = setup_test_runtime(&app);
    let id = i64::from(rt.create_card("買い物"));
    let moved = service::move_card(
        &mut rt.conn.borrow_mut(),
        rt.clock.as_ref(),
        id,
        service::MoveTarget::Tasks,
    )
    .unwrap();
    record_command(&app, &rt.history, moved.command, None);
    let bridge = app.global::<Bridge>();
    assert_eq!(bridge.get_status_message(), "カードを移しました");
    find_single_by_role_and_label(&app, AccessibleRole::Button, "元に戻す");

    assert!(rt.autosave.schedule_card_text_edit(id, "牛乳を買う", ""));
    assert!(rt.autosave.has_pending());
    assert!(bridge.get_status_message().is_empty());
    assert!(!bridge.get_status_can_undo());
    assert!(
        ElementQuery::from_root(&app)
            .match_accessible_role(AccessibleRole::Button)
            .match_accessible_label("元に戻す")
            .find_first()
            .is_none()
    );
    assert_eq!(rt.history.borrow().undo_len(), 1);
    assert!(rt.autosave.finish_editing_session());
    assert_eq!(rt.history.borrow().undo_len(), 2);
}

#[test]
fn autosave_updates_only_the_open_cards_heading_after_success() {
    ensure_testing_backend_initialized();
    let app = AppWindow::new().unwrap();
    let rt = setup_test_runtime(&app);
    bind_layout_callbacks(&app, rt.conn.clone(), rt.autosave.clone());
    let bridge = app.global::<Bridge>();
    let id = rt.create_card("買い物");
    let other = rt.create_card("別のカード");
    bridge.invoke_open_card(id);
    assert!(
        rt.autosave
            .schedule_card_text_edit(id.into(), "牛乳を買う", "")
    );
    assert_eq!(bridge.get_opened_card_title(), "買い物");
    i_slint_backend_testing::mock_elapsed_time(crate::autosave::AUTOSAVE_DELAY);
    assert_eq!(bridge.get_opened_card_title(), "牛乳を買う");
    assert!(
        rt.autosave
            .schedule_card_text_edit(other.into(), "別の編集", "")
    );
    assert!(rt.autosave.flush_pending());
    assert_eq!(bridge.get_opened_card_title(), "牛乳を買う");
}

#[test]
fn open_error_clears_on_retry_navigation_appearance_save_or_autosave() {
    ensure_testing_backend_initialized();
    let app = AppWindow::new().unwrap();
    let rt = setup_test_runtime(&app);
    bind_layout_callbacks(&app, rt.conn.clone(), rt.autosave.clone());
    bind_navigation_callbacks(&app, rt.conn.clone(), rt.autosave.clone());
    let bridge = app.global::<Bridge>();
    let id = rt.create_card("買い物");
    let fail_open = || {
        // テーブルのない接続で読み取りエラーを起こし、元のメモリ DB に戻す。
        let original = rt.conn.replace(Connection::open_in_memory().unwrap());
        bridge.invoke_open_card(id);
        rt.conn.replace(original);
        assert_eq!(bridge.get_status_kind(), StatusKind::OpenError);
        assert_eq!(bridge.get_save_status_text(), "保存済み");
    };
    fail_open();
    bridge.invoke_open_card(id);
    assert_eq!(bridge.get_opened_card_id(), id);
    assert!(bridge.get_status_message().is_empty());

    fail_open();
    bridge.invoke_select_view(ViewKind::Tasks);
    assert!(bridge.get_status_message().is_empty());

    bind_appearance_callbacks(&app, rt.conn.clone());
    fail_open();
    bridge.invoke_set_font_size(FontSizeKind::Large);
    assert!(bridge.get_status_message().is_empty());
    assert_eq!(bridge.get_save_status_text(), "保存済み");

    fail_open();
    assert!(rt.autosave.schedule_card_text_edit(id.into(), "編集", ""));
    assert_eq!(bridge.get_status_kind(), StatusKind::OpenError);
    assert!(rt.autosave.flush_pending());
    assert!(bridge.get_status_message().is_empty());
}

#[test]
fn save_errors_override_a_saved_draft_indicator_until_recovery() {
    ensure_testing_backend_initialized();
    let app = AppWindow::new().unwrap();
    let rt = setup_test_runtime(&app);
    bind_navigation_callbacks(&app, rt.conn.clone(), rt.autosave.clone());
    bind_appearance_callbacks(&app, rt.conn.clone());
    let bridge = app.global::<Bridge>();
    let fail_view_save = |view| {
        let db = rt.conn.borrow();
        db.pragma_update(None, "query_only", true).unwrap();
        bridge.invoke_select_view(view);
        db.pragma_update(None, "query_only", false).unwrap();
        assert_eq!(bridge.get_status_kind(), StatusKind::SaveError);
        assert_eq!(bridge.get_draft_save_status(), "保存済み");
        assert_eq!(bridge.get_save_status_text(), "未保存");
    };
    fail_view_save(ViewKind::Tasks);
    bridge.invoke_select_view(ViewKind::Tasks);
    assert!(bridge.get_status_message().is_empty());
    assert_eq!(bridge.get_save_status_text(), "保存済み");

    fail_view_save(ViewKind::Settings);
    bridge.invoke_set_theme(ThemeKind::Kurai);
    assert!(bridge.get_status_message().is_empty());
    assert_eq!(bridge.get_save_status_text(), "保存済み");

    bridge.set_status_kind(StatusKind::CloseWarning);
    bridge.invoke_set_reduce_motion(false);
    assert_eq!(bridge.get_status_kind(), StatusKind::CloseWarning);
    assert_eq!(bridge.get_save_status_text(), "未保存");
}

#[test]
fn failed_autosave_blocks_switch_history_and_close_until_draft_is_saved() {
    use slint::platform::WindowEventDispatchResult;
    ensure_testing_backend_initialized();
    let app = AppWindow::new().unwrap();
    let rt = setup_test_runtime(&app);
    bind_navigation_callbacks(&app, rt.conn.clone(), rt.autosave.clone());
    bind_layout_callbacks(&app, rt.conn.clone(), rt.autosave.clone());
    bind_history_callbacks(
        &app,
        rt.conn.clone(),
        rt.history.clone(),
        rt.autosave.clone(),
    );
    resume::bind_window_close_save(&app, rt.conn.clone(), rt.autosave.clone());
    let create = |title| {
        service::create_card(
            &mut rt.conn.borrow_mut(),
            rt.clock.as_ref(),
            CreateCardInput::new(Place::Inbox, title),
        )
        .unwrap()
        .value
        .id
    };
    let a = create("A");
    let b = create("B");
    let bridge = app.global::<Bridge>();
    bridge.invoke_open_card(a as i32);
    assert!(rt.autosave.schedule_card_text_edit(a, "途中", ""));
    assert!(rt.autosave.flush_pending());
    assert!(
        rt.autosave
            .schedule_card_text_edit(a, "最後の入力", "下書き")
    );
    rt.conn
        .borrow()
        .pragma_update(None, "query_only", true)
        .unwrap();

    assert!(!rt.autosave.schedule_card_text_edit(b, "Bの入力", ""));
    bridge.invoke_open_card(b as i32);
    bridge.invoke_close_card();
    bridge.invoke_select_view(ViewKind::Notes);
    bridge.invoke_undo();
    bridge.invoke_redo();
    let close = || {
        app.window()
            .dispatch_event_with_result(WindowEvent::CloseRequested)
            .unwrap()
    };
    assert_eq!(close(), WindowEventDispatchResult::Rejected);
    assert_eq!(bridge.get_current_view(), ViewKind::Inbox);
    assert_eq!(bridge.get_opened_card_id(), a as i32);
    assert_eq!(bridge.get_save_status_text(), "未保存");
    assert!(rt.autosave.has_pending());
    assert_eq!(rt.history.borrow().undo_len(), 0);

    rt.conn
        .borrow()
        .pragma_update(None, "query_only", false)
        .unwrap();
    assert_eq!(close(), WindowEventDispatchResult::Accepted);
    assert!(!rt.autosave.has_active_session());
    assert!(bridge.get_status_message().is_empty());
    assert_eq!(bridge.get_save_status_text(), "保存済み");
    let card = |id| cards::get_card(&rt.conn.borrow(), id).unwrap().unwrap();
    assert_eq!(card(a).title, "最後の入力");
    assert_eq!(card(a).body, "下書き");
    assert_eq!(card(b).title, "B");
    assert_eq!(rt.history.borrow().undo_len(), 1);
    rt.history
        .borrow_mut()
        .undo(&mut rt.conn.borrow_mut())
        .unwrap();
    assert_eq!(card(a).title, "A");
}

#[test]
fn closing_with_a_persistent_save_failure_requires_a_current_warning() {
    use slint::platform::WindowEventDispatchResult::{Accepted, Rejected};
    ensure_testing_backend_initialized();
    let app = AppWindow::new().unwrap();
    let rt = setup_test_runtime(&app);
    bind_layout_callbacks(&app, rt.conn.clone(), rt.autosave.clone());
    resume::bind_window_close_save(&app, rt.conn.clone(), rt.autosave.clone());
    let bridge = app.global::<Bridge>();
    let id = i64::from(rt.create_card("保存済みの内容"));
    rt.conn
        .borrow()
        .pragma_update(None, "query_only", true)
        .unwrap();
    let close = || {
        app.window()
            .dispatch_event_with_result(WindowEvent::CloseRequested)
            .unwrap()
    };
    assert!(rt.autosave.schedule_card_text_edit(id, "下書き", ""));
    assert_eq!(close(), Rejected);
    assert!(
        bridge
            .get_status_message()
            .contains("未保存の入力は消えます")
    );
    assert!(rt.autosave.has_pending());

    bridge.invoke_dismiss_status();
    assert_eq!(bridge.get_save_status_text(), "未保存");
    assert_eq!(close(), Rejected);
    assert!(rt.autosave.schedule_card_text_edit(id, "次の入力", ""));
    assert_eq!(close(), Rejected);
    assert!(rt.autosave.has_pending());
    assert_eq!(close(), Accepted);
    assert!(!rt.autosave.has_active_session());
    assert!(bridge.get_status_message().is_empty());
    assert_eq!(bridge.get_save_status_text(), "保存済み");
    assert_eq!(
        cards::get_card(&rt.conn.borrow(), id)
            .unwrap()
            .unwrap()
            .title,
        "保存済みの内容"
    );
}

#[test]
fn save_indicator_recovers_across_operations_without_hiding_a_failed_draft() {
    ensure_testing_backend_initialized();
    let app = AppWindow::new().unwrap();
    let rt = setup_test_runtime(&app);
    bind_appearance_callbacks(&app, rt.conn.clone());
    bind_history_callbacks(
        &app,
        rt.conn.clone(),
        rt.history.clone(),
        rt.autosave.clone(),
    );
    let b = app.global::<Bridge>();
    let read_only = |enabled: bool| {
        rt.conn
            .borrow()
            .pragma_update(None, "query_only", enabled)
            .unwrap()
    };
    let fail_setting = || {
        read_only(true);
        b.invoke_set_theme(ThemeKind::Kurai);
        assert_eq!(b.get_save_status_text(), "未保存");
        assert!(!b.get_status_can_undo());
        read_only(false);
    };
    fail_setting();
    let created = service::create_card(
        &mut rt.conn.borrow_mut(),
        rt.clock.as_ref(),
        CreateCardInput::new(Place::Inbox, "元の文字"),
    )
    .unwrap();
    let id = created.value.id;
    record_command(&app, &rt.history, created.command, None);
    assert_eq!(b.get_save_status_text(), "保存済み");
    assert!(b.get_status_can_undo());

    fail_setting();
    b.invoke_undo();
    assert_eq!(b.get_save_status_text(), "保存済み");
    fail_setting();
    b.invoke_redo();
    assert_eq!(b.get_save_status_text(), "保存済み");

    fail_setting();
    assert!(rt.autosave.schedule_card_text_edit(id, "編集", ""));
    assert!(rt.autosave.flush_pending());
    assert_eq!(b.get_save_status_text(), "保存済み");
    assert!(b.get_status_message().is_empty());
    assert!(rt.autosave.finish_editing_session());
    assert!(!b.get_status_can_undo());
    assert!(rt.history.borrow().can_undo());

    read_only(true);
    assert!(rt.autosave.schedule_card_text_edit(id, "未保存の入力", ""));
    assert!(!rt.autosave.flush_pending());
    read_only(false);
    b.invoke_set_theme(ThemeKind::Kurai);
    assert_eq!(b.get_status_kind(), StatusKind::SaveError);
    assert!(rt.autosave.has_pending());
    assert_eq!(b.get_save_status_text(), "未保存");
    assert!(rt.autosave.finish_editing_session());
    assert_eq!(b.get_save_status_text(), "保存済み");
}

#[test]
fn windows_refreshes_system_motion_only_after_gaining_focus() {
    use crate::bridge::should_refresh_system_motion;
    use slint::winit_030::winit::event::WindowEvent;

    assert!(should_refresh_system_motion(&WindowEvent::Focused(true)));
    assert!(!should_refresh_system_motion(&WindowEvent::Focused(false)));
    assert!(!should_refresh_system_motion(&WindowEvent::RedrawRequested));
}

#[test]
fn startup_recovers_each_setting_and_reapplies_scroll_motion() {
    use i_slint_core::{MotionPreference, with_existing_context};
    ensure_testing_backend_initialized();
    let app = AppWindow::new().unwrap();
    let rt = setup_test_runtime(&app);
    let conn = rt.conn.borrow();
    settings::set_font_size(&conn, FontSize::Max).unwrap();
    settings::set_theme(&conn, CoreThemeKind::Kurai).unwrap();
    settings::set_resume_view(&conn, ResumeView::Tasks).unwrap();
    settings::set_raw(&conn, settings::KEY_RESUME_WINDOW, "invalid").unwrap();
    assert!(settings::load_all(&conn).is_err());
    let motion = || with_existing_context(|ctx| ctx.motion_preference()).unwrap();
    let loaded = resume::restore_on_startup(&app, &conn).unwrap();
    assert_eq!(loaded.resume_window, None);
    assert_eq!(
        app.global::<Theme>().get_font_size_kind(),
        FontSizeKind::Max
    );
    assert_eq!(app.global::<Theme>().get_kind(), ThemeKind::Kurai);
    assert_eq!(app.global::<Bridge>().get_current_view(), ViewKind::Tasks);
    assert_eq!(motion(), MotionPreference::Reduced);

    bind_appearance_callbacks(&app, rt.conn.clone());
    settings::set_raw(&conn, settings::KEY_UI_THEME, "invalid").unwrap();
    settings::set_reduce_motion(&conn, false).unwrap();
    resume::restore_on_startup(&app, &conn).unwrap();
    assert_eq!(app.global::<Theme>().get_kind(), ThemeKind::Yasashii);
    assert_eq!(
        app.global::<Theme>().get_font_size_kind(),
        FontSizeKind::Max
    );
    assert_eq!(motion(), MotionPreference::NoPreference);
    assert!(settings::get_resume_window(&conn).is_err());
}

#[test]
fn appearance_save_failure_keeps_previous_settings_and_clears_on_retry() {
    ensure_testing_backend_initialized();
    let app = AppWindow::new().unwrap();
    let rt = setup_test_runtime(&app);
    bind_appearance_callbacks(&app, rt.conn.clone());
    let bridge = app.global::<Bridge>();
    let theme = app.global::<Theme>();
    rt.conn
        .borrow()
        .pragma_update(None, "query_only", true)
        .unwrap();
    bridge.invoke_set_theme(ThemeKind::Kurai);
    bridge.invoke_set_font_size(FontSizeKind::Max);
    bridge.invoke_set_reduce_motion(false);
    assert_eq!(theme.get_kind(), ThemeKind::Yasashii);
    assert_eq!(theme.get_font_size_kind(), FontSizeKind::Standard);
    assert!(theme.get_reduce_motion());
    assert!(bridge.get_status_message().contains("保存できませんでした"));
    assert_ne!(bridge.get_save_status_text(), "保存済み");
    rt.conn
        .borrow()
        .pragma_update(None, "query_only", false)
        .unwrap();
    bridge.invoke_set_theme(ThemeKind::Kurai);
    assert_eq!(theme.get_kind(), ThemeKind::Kurai);
    assert_eq!(
        settings::get_theme(&rt.conn.borrow()).unwrap(),
        CoreThemeKind::Kurai
    );
    assert!(bridge.get_status_message().is_empty());
    assert_eq!(bridge.get_save_status_text(), "保存済み");
}

#[test]
fn settings_reflow_preserves_focus_and_shortcuts_after_leaving_settings() {
    ensure_testing_backend_initialized();
    let app = AppWindow::new().unwrap();
    let rt = setup_test_runtime(&app);
    bind_appearance_callbacks(&app, rt.conn.clone());
    bind_navigation_callbacks(&app, rt.conn.clone(), rt.autosave.clone());
    apply_current_view(&app, ViewKind::Settings);
    app.window().set_size(PhysicalSize::new(1280, 800));
    let tick = || i_slint_backend_testing::mock_elapsed_time(Duration::from_millis(1));
    tick();
    let max = find_single_by_role_and_label(
        &app,
        AccessibleRole::RadioButton,
        "文字の大きさ：最大（26px）",
    );
    max.mock_single_click(PointerEventButton::Left);
    tick();
    assert_eq!(
        app.global::<Theme>().get_font_size_kind(),
        FontSizeKind::Max
    );
    assert_eq!(max.accessible_checked(), Some(true));
    // Tab を挟まず連続して切り替える。設定画面の破棄後もキーを受け取る。
    for (key, view) in [("2", ViewKind::Tasks), ("3", ViewKind::Events)] {
        dispatch_modified_key(app.window(), Key::Control, key);
        tick();
        assert_eq!(app.global::<Bridge>().get_current_view(), view);
    }
}

#[test]
fn reduced_motion_reveals_focused_choice_without_intermediate_frames() {
    ensure_testing_backend_initialized();
    let app = AppWindow::new().unwrap();
    let rt = setup_test_runtime(&app);
    bind_appearance_callbacks(&app, rt.conn.clone());
    apply_current_view(&app, ViewKind::Settings);
    app.window().set_size(PhysicalSize::new(960, 640));
    let bridge = app.global::<Bridge>();
    bridge.invoke_set_font_size(FontSizeKind::Max);
    bridge.invoke_set_reduce_motion(false);
    bridge.invoke_set_reduce_motion(true);
    let tick = |ms| i_slint_backend_testing::mock_elapsed_time(Duration::from_millis(ms));
    tick(1);
    let choice = find_single_by_role_and_label(&app, AccessibleRole::RadioButton, "配色：はっきり");
    choice.mock_single_click(PointerEventButton::Left);
    tick(1);
    let start = choice.absolute_position().y;
    dispatch_key_tap(app.window(), Key::Tab);
    tick(1);
    let first = choice.absolute_position().y;
    tick(300);
    assert!(first < start, "下の行までスクロールしていません");
    assert_eq!(first, choice.absolute_position().y);
}

#[test]
fn detail_panel_keeps_close_button_unclipped_and_in_bounds_for_long_titles() {
    ensure_testing_backend_initialized();
    let app = AppWindow::new().unwrap();
    let rt = setup_test_runtime(&app);
    bind_layout_callbacks(&app, rt.conn.clone(), rt.autosave.clone());
    app.window().set_size(PhysicalSize::new(1280, 800));

    let bridge = app.global::<Bridge>();
    let short_id = rt.create_card("短い");
    let long_jp_id = rt.create_card(
        "これは非常に長いカードのタイトルで右パネルの360ピクセル幅を大幅に超えて複数行に折り返される日本語文字列です",
    );
    let long_url_id = rt.create_card(
        "https://example.com/very/long/url/without/any/spaces/at/all/abcdefghijklmnopqrstuvwxyz0123456789",
    );

    for font_size in [FontSizeKind::Standard, FontSizeKind::Large] {
        app.global::<Theme>().set_font_size_kind(font_size);
        bridge.invoke_open_card(short_id);
        i_slint_backend_testing::mock_elapsed_time(Duration::from_millis(1));
        assert!(!app.get_is_narrow());

        let baseline_width =
            find_single_by_role_and_label(&app, AccessibleRole::Button, "カードの中身を閉じる")
                .size()
                .width;
        assert!(baseline_width >= 44.0);

        for (card_id, title) in [
            (
                long_jp_id,
                "これは非常に長いカードのタイトルで右パネルの360ピクセル幅を大幅に超えて複数行に折り返される日本語文字列です",
            ),
            (
                long_url_id,
                "https://example.com/very/long/url/without/any/spaces/at/all/abcdefghijklmnopqrstuvwxyz0123456789",
            ),
        ] {
            bridge.invoke_open_card(card_id);
            i_slint_backend_testing::mock_elapsed_time(Duration::from_millis(1));

            let close_btn =
                find_single_by_role_and_label(&app, AccessibleRole::Button, "カードの中身を閉じる");
            let title_el = find_single_by_role_and_label(&app, AccessibleRole::Text, title);

            assert_within_window(&close_btn, 1280.0, 800.0, "カードの中身を閉じる");
            assert_within_window(&title_el, 1280.0, 800.0, title);
            assert!(
                (close_btn.size().width - baseline_width).abs() < 0.5,
                "［閉じる］ボタン幅が押し潰されています ({font_size:?}): expected={baseline_width}, actual={}",
                close_btn.size().width
            );
            assert!(close_btn.size().height >= 44.0);
            assert!(
                title_el.absolute_position().x + title_el.size().width
                    <= close_btn.absolute_position().x + 0.5,
                "タイトルと［閉じる］ボタンが重なっています ({font_size:?}): title_right={}, btn_x={}",
                title_el.absolute_position().x + title_el.size().width,
                close_btn.absolute_position().x
            );
        }
    }
}
