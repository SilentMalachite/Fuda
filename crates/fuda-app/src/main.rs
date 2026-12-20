//! fuda デスクトップアプリのエントリーポイント。

#![deny(clippy::unwrap_used, clippy::expect_used)]

use std::cell::RefCell;
use std::rc::Rc;

use fuda_app::autosave::AutosaveController;
use fuda_app::bridge;
use fuda_app::fonts;
use fuda_app::history::History;
use fuda_app::resume;
use fuda_app::ui::AppWindow;
use fuda_core::{Clock, SystemClock, db};
use slint::ComponentHandle;

/// フォント登録前に Slint のバックエンドを初期化する。
///
/// `slint::fontique_012::shared_collection()` は暗黙に既定プラットフォームを初期化するため、
/// `BackendSelector::select()` をフォント読み込みより先に呼ぶ（Phase 0-7 確定事項）。
fn configure_backend() -> anyhow::Result<()> {
    let mut selector = slint::BackendSelector::new();
    if std::env::var_os("SLINT_BACKEND").is_none() {
        selector = selector.backend_name("winit".into());
    }
    selector.select()?;
    Ok(())
}

fn main() -> anyhow::Result<()> {
    configure_backend()?;

    if let Err(err) = fonts::register_bundled_fonts() {
        eprintln!("警告: 同梱フォントを読み込めず既定フォントにフォールバックします: {err}");
    }

    let data_dir = resume::resolve_data_dir();
    let db_path = resume::db_file_path(&data_dir);
    let clock: Rc<dyn Clock> = Rc::new(SystemClock);
    let conn = db::open_file(&db_path, clock.now_utc_ms())?;

    let app = AppWindow::new()?;
    bridge::apply_platform(&app);
    resume::restore_on_startup(&app, &conn)?;

    let conn = Rc::new(RefCell::new(conn));
    let history = Rc::new(RefCell::new(History::new()));
    let autosave = AutosaveController::new(
        &app,
        Rc::clone(&conn),
        Rc::clone(&history),
        Rc::clone(&clock),
    );
    bridge::bind_appearance_callbacks(&app, Rc::clone(&conn));
    bridge::bind_navigation_callbacks(&app, Rc::clone(&conn), Rc::clone(&autosave));
    bridge::bind_layout_callbacks(&app, Rc::clone(&conn), Rc::clone(&autosave));
    bridge::bind_history_callbacks(
        &app,
        Rc::clone(&conn),
        Rc::clone(&history),
        Rc::clone(&autosave),
    );
    resume::bind_window_close_save(&app, Rc::clone(&conn), Rc::clone(&autosave));

    // 閉じる要求を経由せずイベントループが終了した場合も、下書きを残して再試行できるようにする。
    loop {
        app.run()?;
        if autosave.finish_editing_session() {
            break;
        }
    }
    if let Err(err) = resume::save_current_window_bounds(&app, &conn.borrow()) {
        eprintln!("警告: 終了後のウィンドウ寸法の保存に失敗しました: {err}");
    }
    Ok(())
}
