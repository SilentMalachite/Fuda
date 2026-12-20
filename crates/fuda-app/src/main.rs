//! fuda デスクトップアプリのエントリーポイント。

#![deny(clippy::unwrap_used, clippy::expect_used)]

use fuda_app::bridge;
use fuda_app::fonts;
use fuda_app::ui::AppWindow;
use fuda_core::AppSettings;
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

    let app = AppWindow::new()?;
    let settings = AppSettings::default();
    bridge::apply_platform(&app);
    bridge::apply_appearance(&app, &settings);
    bridge::apply_current_view(&app, bridge::to_ui_view_kind(settings.resume_view));
    bridge::bind_appearance_callbacks(&app);
    bridge::bind_navigation_callbacks(&app);
    bridge::bind_layout_callbacks(&app);

    app.run()?;
    Ok(())
}
