//! Phase 1-7: `Theme`（3 配色・4 文字サイズ・動き）・`Bridge`・`AppWindow` のヘッドレス UI テスト。

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::cell::Cell;
use std::time::Duration;

use fuda_core::{AppSettings, CardColor, FontSize, Place, ResumeView, ThemeKind as CoreThemeKind};
use i_slint_backend_testing::ElementQuery;
use slint::{Color, ComponentHandle, PhysicalSize};

use crate::bridge::{
    apply_appearance, apply_current_view, bind_appearance_callbacks, from_ui_card_color,
    from_ui_font_size_kind, from_ui_place_kind, from_ui_theme_kind, from_ui_view_kind,
    to_ui_card_color, to_ui_font_size_kind, to_ui_place_kind, to_ui_theme_kind, to_ui_view_kind,
    view_title_ja, view_to_place_kind,
};
use crate::ui::{AppWindow, Bridge, CardColorKind, FontSizeKind, Theme, ThemeKind, ViewKind};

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

    bind_appearance_callbacks(&app);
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

#[test]
fn app_window_renders_cleanly_at_min_size_and_max_font() {
    ensure_testing_backend_initialized();
    let app = AppWindow::new().expect("AppWindow の生成に失敗");
    app.global::<Theme>().set_font_size_kind(FontSizeKind::Max);
    app.window().set_size(PhysicalSize::new(960, 640));
    i_slint_backend_testing::mock_elapsed_time(Duration::from_millis(1));

    // 見出し・案内文・保存済みテキストがすべて最小サイズ 960×640 の枠内に収まること
    for label in [
        "とりあえず",
        "ここは空です。思いついたことを上の欄に書けます。",
        "保存済み",
    ] {
        let elem = ElementQuery::from_root(&app)
            .match_accessible_label(label)
            .find_first()
            .unwrap_or_else(|| panic!("要素 '{label}' が見つかりません"));
        let pos = elem.absolute_position();
        let size = elem.size();
        assert!(size.width > 0.0 && size.height > 0.0);
        assert!(
            pos.x >= 0.0 && pos.x + size.width <= 960.0 + 1.0,
            "要素 '{label}' が横方向にはみ出しています: x={}, width={}",
            pos.x,
            size.width
        );
        assert!(
            pos.y >= 0.0 && pos.y + size.height <= 640.0 + 1.0,
            "要素 '{label}' が縦方向にはみ出しています: y={}, height={}",
            pos.y,
            size.height
        );
    }
}
