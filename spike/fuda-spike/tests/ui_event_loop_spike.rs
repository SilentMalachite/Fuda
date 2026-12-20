// Phase 0-15: イベントループ有効な統合テスト（init_integration_test_with_system_time）
// NOTE:
// - `init_integration_test_with_*` はプロセスグローバルの EventLoopProxy を 1 回だけ設定するため、
//   独立した統合テストバイナリ（tests/*.rs）に 1 つの #[test] として配置する。
// - `slint::slint!` マクロは `build.rs` の `with_debug_info(true)` を通らず
//   `SLINT_EMIT_DEBUG_INFO=1` 環境変数がないと `ElementHandle` 検索が 0 件になるが、
//   `slint::include_modules!()` で `build.rs` コンパイル済み UI を読み込めば環境変数なしで動作する。

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::cell::Cell;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use i_slint_backend_testing::{AccessibleRole, ElementQuery};
use slint::platform::PointerEventButton;
use slint::{ComponentHandle, PhysicalSize};

mod ui {
    slint::include_modules!();
}

use ui::SpikeWindow;

#[test]
fn integration_test_async_single_click_and_invoke_from_event_loop() {
    i_slint_backend_testing::init_integration_test_with_system_time();

    // `app` はイベントループ終了まで生存させ、ワーカースレッドからの `invoke_from_event_loop`
    // による UI 更新結果を `run_event_loop()` 復帰後に検証する。
    let app = SpikeWindow::new().expect("SpikeWindow の生成に失敗");
    app.window().set_size(PhysicalSize::new(960, 760));

    let worker_done = Arc::new(AtomicBool::new(false));
    {
        let app_weak = app.as_weak();
        let worker_done = Arc::clone(&worker_done);
        app.on_trigger_single_notice(move || {
            let app_weak = app_weak.clone();
            let worker_done = Arc::clone(&worker_done);
            std::thread::spawn(move || {
                let _ = slint::invoke_from_event_loop(move || {
                    if let Some(ui) = app_weak.upgrade() {
                        ui.set_notice_last_opened_text("ワーカーから通知完了".into());
                        worker_done.store(true, Ordering::SeqCst);
                    }
                    let _ = slint::quit_event_loop();
                });
            });
        });
    }

    let clicked = Rc::new(Cell::new(false));
    {
        let app_weak = app.as_weak();
        let clicked = Rc::clone(&clicked);
        slint::spawn_local(async move {
            let ui = app_weak
                .upgrade()
                .expect("SpikeWindow がすでに解放されています");

            // 「0-7 知らせ」タブを非同期 single_click().await（内部で 50ms タイマー待機）で押下
            let notice_tab = ElementQuery::from_root(&ui)
                .match_accessible_role(AccessibleRole::Tab)
                .match_accessible_label("0-7 知らせ")
                .find_first()
                .expect("0-7 知らせ タブが見つかりません");
            notice_tab.single_click(PointerEventButton::Left).await;
            assert_eq!(ui.get_active_tab(), 5);

            // 「いま知らせを1件出す」ボタンを非同期クリックしてワーカースレッド→invoke_from_event_loop を起動
            let trigger_btn = ElementQuery::from_root(&ui)
                .match_accessible_role(AccessibleRole::Button)
                .match_accessible_label("いま知らせを1件出す")
                .find_first()
                .expect("いま知らせを1件出す ボタンが見つかりません");
            trigger_btn.single_click(PointerEventButton::Left).await;

            clicked.set(true);
        })
        .expect("spawn_local に失敗");
    }

    slint::run_event_loop().expect("run_event_loop に失敗");
    assert!(clicked.get(), "非同期クリック処理が完了していません");
    assert!(
        worker_done.load(Ordering::SeqCst),
        "ワーカースレッドからの invoke_from_event_loop が完了していません"
    );
    assert_eq!(
        app.get_notice_last_opened_text().as_str(),
        "ワーカーから通知完了"
    );
}
