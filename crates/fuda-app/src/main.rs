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

fn app_clock() -> anyhow::Result<Rc<dyn Clock>> {
    #[cfg(feature = "dev-clock")]
    if let Some(raw) = std::env::var_os("FUDA_FAKE_NOW") {
        let value = raw
            .to_str()
            .ok_or_else(|| anyhow::anyhow!("FUDA_FAKE_NOW は UTF-8 で指定してください"))?;
        let clock = fuda_core::OffsetClock::parse_fake_now(value).map_err(|err| {
            anyhow::anyhow!("FUDA_FAKE_NOW は YYYY-MM-DD HH:MM で指定してください: {err}")
        })?;
        return Ok(Rc::new(clock));
    }
    Ok(Rc::new(SystemClock))
}

fn main() -> anyhow::Result<()> {
    let clock = app_clock()?;
    configure_backend()?;

    if let Err(err) = fonts::register_bundled_fonts() {
        eprintln!("警告: 同梱フォントを読み込めず既定フォントにフォールバックします: {err}");
    }

    let data_dir = resume::resolve_data_dir();
    let db_path = resume::db_file_path(&data_dir);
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

    app.run()?;
    // OS からの終了など、閉じる要求を経由しなかった場合だけ最後に一度保存する。
    if autosave.has_pending() && !autosave.flush_pending() {
        anyhow::bail!("終了時に下書きを保存できませんでした。");
    }
    Ok(())
}
