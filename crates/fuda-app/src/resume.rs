//! 前回の画面・開いていたカード・ウィンドウの大きさの保存と復元、およびデータ保存先解決（SPEC §5.1, §8.1, §8.4）。
//!
//! データ保存先は `MPL-2.0` 依存を避けるため `directories` クレートを使わず、
//! OS 標準の環境変数から直接解決する（`FUDA_DATA_DIR` 指定時は最優先）。

use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use anyhow::Context;
use fuda_core::repo::{cards, settings};
use fuda_core::{AppSettings, Connection, WindowBounds};
use slint::{CloseRequestResponse, ComponentHandle, LogicalSize};

use crate::autosave::AutosaveController;
use crate::bridge::{apply_appearance, apply_current_view, from_ui_view_kind, to_ui_view_kind};
use crate::ui::{AppWindow, Bridge, ViewKind};

/// ウィンドウ最小幅（論理px、SPEC §5.1）
pub const MIN_WINDOW_WIDTH: u32 = 960;
/// ウィンドウ最小高さ（論理px、SPEC §5.1）
pub const MIN_WINDOW_HEIGHT: u32 = 640;
/// 初回起動時の既定ウィンドウ幅（論理px、SPEC §8.4）
pub const DEFAULT_WINDOW_WIDTH: u32 = 1280;
/// 初回起動時の既定ウィンドウ高さ（論理px、SPEC §8.4）
pub const DEFAULT_WINDOW_HEIGHT: u32 = 800;
/// 破損値防御のための上限幅（論理px）
pub const MAX_WINDOW_WIDTH: u32 = 7680;
/// 破損値防御のための上限高さ（論理px）
pub const MAX_WINDOW_HEIGHT: u32 = 4320;

/// テストや隔離起動用のデータ保存先上書き環境変数名
pub const ENV_DATA_DIR: &str = "FUDA_DATA_DIR";

/// OS 標準の環境変数から fuda のデータ保存先ディレクトリを解決する（SPEC §8.1）。
pub fn resolve_data_dir() -> PathBuf {
    if let Some(custom) = std::env::var_os(ENV_DATA_DIR) {
        let path = PathBuf::from(custom);
        if !path.as_os_str().is_empty() && !path.to_string_lossy().trim().is_empty() {
            return path;
        }
    }

    #[cfg(target_os = "macos")]
    if let Some(home) = std::env::var_os("HOME") {
        return PathBuf::from(home)
            .join("Library")
            .join("Application Support")
            .join("fuda");
    }

    #[cfg(target_os = "windows")]
    {
        if let Some(appdata) = std::env::var_os("APPDATA") {
            return PathBuf::from(appdata).join("fuda");
        }
        if let Some(profile) = std::env::var_os("USERPROFILE") {
            return PathBuf::from(profile)
                .join("AppData")
                .join("Roaming")
                .join("fuda");
        }
    }

    #[cfg(all(unix, not(target_os = "macos")))]
    {
        if let Some(xdg) = std::env::var_os("XDG_DATA_HOME") {
            let p = PathBuf::from(xdg);
            if p.is_absolute() {
                return p.join("fuda");
            }
        }
        if let Some(home) = std::env::var_os("HOME") {
            return PathBuf::from(home)
                .join(".local")
                .join("share")
                .join("fuda");
        }
    }

    std::env::temp_dir().join("fuda")
}

/// SQLite 本体ファイルのパス（`fuda.sqlite3`）を返す（SPEC §8.1）。
pub fn db_file_path(data_dir: &Path) -> PathBuf {
    data_dir.join("fuda.sqlite3")
}

/// 二重起動防止ロックファイルのパス（`fuda.lock`）を返す（SPEC §8.1）。
pub fn lock_file_path(data_dir: &Path) -> PathBuf {
    data_dir.join("fuda.lock")
}

/// バックアップディレクトリのパス（`backups/`）を返す（SPEC §8.1）。
pub fn backups_dir_path(data_dir: &Path) -> PathBuf {
    data_dir.join("backups")
}

/// ウィンドウ寸法を最小サイズ（960×640）以上・異常値上限以下に丸める
pub fn sanitize_window_bounds(bounds: WindowBounds) -> WindowBounds {
    WindowBounds {
        w: bounds.w.clamp(MIN_WINDOW_WIDTH, MAX_WINDOW_WIDTH),
        h: bounds.h.clamp(MIN_WINDOW_HEIGHT, MAX_WINDOW_HEIGHT),
    }
}

/// 現在の `AppWindow` の論理ピクセル寸法を取得する（Retina 等の倍率を正規化）
pub fn current_window_bounds(app: &AppWindow) -> Option<WindowBounds> {
    let raw_scale = app.window().scale_factor();
    let scale = if raw_scale.is_finite() && raw_scale > 0.0 {
        raw_scale
    } else {
        1.0
    };
    let logical = app.window().size().to_logical(scale);
    if !logical.width.is_finite()
        || !logical.height.is_finite()
        || logical.width <= 0.0
        || logical.height <= 0.0
    {
        return None;
    }
    let w = logical.width.round() as u32;
    let h = logical.height.round() as u32;
    Some(sanitize_window_bounds(WindowBounds { w, h }))
}

/// 保存済みのウィンドウ寸法（未設定時は既定 1280×800）を `AppWindow` へ適用する
pub fn apply_window_bounds(app: &AppWindow, bounds: Option<WindowBounds>) {
    let target = bounds.map(sanitize_window_bounds).unwrap_or(WindowBounds {
        w: DEFAULT_WINDOW_WIDTH,
        h: DEFAULT_WINDOW_HEIGHT,
    });
    app.window()
        .set_size(LogicalSize::new(target.w as f32, target.h as f32));
}

/// DB から設定を読み込み、見た目・ウィンドウ寸法・前回の画面・前回開いていたカードを復元する
pub fn restore_on_startup(app: &AppWindow, conn: &Connection) -> anyhow::Result<AppSettings> {
    let loaded = match settings::load_all(conn) {
        Ok(s) => s,
        Err(err) => {
            eprintln!("警告: 設定の読み込みに失敗したため既定値で起動します: {err}");
            AppSettings::default()
        }
    };

    apply_appearance(app, &loaded);
    apply_window_bounds(app, loaded.resume_window);
    apply_current_view(app, to_ui_view_kind(loaded.resume_view));

    restore_opened_card(app, conn, loaded.resume_card_id)?;
    Ok(loaded)
}

/// 前回開いていたカードを検証して復元する（存在しない・ゴミ箱入り・しまったカードは無視して片付ける）
fn restore_opened_card(
    app: &AppWindow,
    conn: &Connection,
    saved_card_id: Option<i64>,
) -> anyhow::Result<()> {
    let bridge = app.global::<Bridge>();
    let Some(card_id) = saved_card_id else {
        bridge.set_opened_card_id(-1);
        bridge.set_opened_card_title("".into());
        return Ok(());
    };

    let card = cards::get_card(conn, card_id)
        .with_context(|| format!("前回開いていたカード({card_id})の取得に失敗"))?;
    match card {
        Some(c) if c.is_active() => {
            if let Ok(ui_id) = i32::try_from(c.id) {
                bridge.set_opened_card_id(ui_id);
                bridge.set_opened_card_title(c.title.into());
                return Ok(());
            }
        }
        _ => {}
    }

    // 削除済み・存在しない等の古い参照は安全に閉じた状態へ戻し、DB の古いキーも片付ける
    bridge.set_opened_card_id(-1);
    bridge.set_opened_card_title("".into());
    if let Err(err) = settings::set_resume_card_id(conn, None) {
        eprintln!("警告: 無効な resume.card_id の片付けに失敗しました: {err}");
    }
    Ok(())
}

/// 現在表示している画面を DB の `resume.view` へ保存する
pub fn save_view(conn: &Connection, view: ViewKind) -> anyhow::Result<()> {
    settings::set_resume_view(conn, from_ui_view_kind(view)).context("前回の画面の保存に失敗")
}

/// 現在開いているカード ID（閉じた場合は `None`）を DB の `resume.card_id` へ保存する
pub fn save_opened_card(conn: &Connection, card_id: Option<i64>) -> anyhow::Result<()> {
    settings::set_resume_card_id(conn, card_id).context("前回開いていたカードの保存に失敗")
}

/// 指定のウィンドウ寸法を DB の `resume.window` へ保存する
pub fn save_window_bounds(conn: &Connection, bounds: WindowBounds) -> anyhow::Result<()> {
    settings::set_resume_window(conn, Some(sanitize_window_bounds(bounds)))
        .context("ウィンドウの大きさの保存に失敗")
}

/// 現在の `AppWindow` の論理寸法を読み取って DB の `resume.window` へ保存する
pub fn save_current_window_bounds(
    app: &AppWindow,
    conn: &Connection,
) -> anyhow::Result<Option<WindowBounds>> {
    let Some(bounds) = current_window_bounds(app) else {
        return Ok(None);
    };
    save_window_bounds(conn, bounds)?;
    Ok(Some(bounds))
}

/// ウィンドウを閉じる直前に未保存の自動保存を確定し、現在のウィンドウ寸法を保存するフックを登録する
pub fn bind_window_close_save(
    app: &AppWindow,
    conn: Rc<RefCell<Connection>>,
    autosave: Rc<AutosaveController>,
) {
    let weak = app.as_weak();
    app.window().on_close_requested(move || {
        if !autosave.finish_editing_session() {
            return CloseRequestResponse::KeepWindowShown;
        }
        if let Some(window) = weak.upgrade()
            && let Err(err) = save_current_window_bounds(&window, &conn.borrow())
        {
            eprintln!("警告: 終了時のウィンドウ寸法の保存に失敗しました: {err}");
        }
        CloseRequestResponse::HideWindow
    });
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;
    use fuda_core::{Clock, FixedClock, Place, ResumeView, db, service};
    use std::cell::Cell;
    use std::time::{SystemTime, UNIX_EPOCH};

    struct TempDirGuard {
        path: PathBuf,
    }

    impl TempDirGuard {
        fn new(prefix: &str) -> Self {
            let unique = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .expect("システム時刻の取得に失敗")
                .as_nanos();
            let path = std::env::temp_dir().join(format!(
                "fuda_resume_test_{prefix}_{}_{unique}",
                std::process::id()
            ));
            std::fs::create_dir_all(&path).expect("一時ディレクトリの作成に失敗");
            Self { path }
        }
    }

    impl Drop for TempDirGuard {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.path);
        }
    }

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

    #[test]
    fn data_dir_paths_match_spec_8_1() {
        let base = Path::new("/tmp/fuda-sample-data");
        assert_eq!(
            db_file_path(base),
            PathBuf::from("/tmp/fuda-sample-data/fuda.sqlite3")
        );
        assert_eq!(
            lock_file_path(base),
            PathBuf::from("/tmp/fuda-sample-data/fuda.lock")
        );
        assert_eq!(
            backups_dir_path(base),
            PathBuf::from("/tmp/fuda-sample-data/backups")
        );
        let resolved = resolve_data_dir();
        assert!(!resolved.as_os_str().is_empty());
    }

    #[test]
    fn sanitize_window_bounds_clamps_to_valid_range() {
        assert_eq!(
            sanitize_window_bounds(WindowBounds { w: 400, h: 300 }),
            WindowBounds { w: 960, h: 640 }
        );
        assert_eq!(
            sanitize_window_bounds(WindowBounds { w: 1440, h: 900 }),
            WindowBounds { w: 1440, h: 900 }
        );
        assert_eq!(
            sanitize_window_bounds(WindowBounds { w: 99999, h: 99999 }),
            WindowBounds {
                w: MAX_WINDOW_WIDTH,
                h: MAX_WINDOW_HEIGHT
            }
        );
    }

    #[test]
    fn restore_and_persist_roundtrip_across_file_db_reopen() {
        ensure_testing_backend_initialized();
        let temp = TempDirGuard::new("roundtrip");
        let db_path = db_file_path(&temp.path);
        let clock = FixedClock::parse_local("2026-11-19 09:00").unwrap();

        // 1 回目起動: カード作成・画面切替・カードを開く・ウィンドウ寸法保存
        let created_card_id = {
            let mut conn = db::open_file(&db_path, clock.now_utc_ms()).unwrap();
            let created = service::create_card(
                &mut conn,
                &clock,
                service::CreateCardInput::new(Place::Events, "歯医者の予約"),
            )
            .unwrap()
            .value;

            let app = AppWindow::new().unwrap();
            save_view(&conn, ViewKind::Events).unwrap();
            save_opened_card(&conn, Some(created.id)).unwrap();
            app.window().set_size(LogicalSize::new(1120.0, 740.0));
            let saved_bounds = save_current_window_bounds(&app, &conn).unwrap();
            assert_eq!(saved_bounds, Some(WindowBounds { w: 1120, h: 740 }));
            created.id
        };

        // 2 回目起動: DB を開き直して新しい AppWindow へ復元すると前回と完全一致
        {
            let conn = db::open_file(&db_path, clock.now_utc_ms()).unwrap();
            let app = AppWindow::new().unwrap();
            let loaded = restore_on_startup(&app, &conn).unwrap();

            assert_eq!(loaded.resume_view, ResumeView::Events);
            assert_eq!(loaded.resume_card_id, Some(created_card_id));
            assert_eq!(loaded.resume_window, Some(WindowBounds { w: 1120, h: 740 }));

            let bridge = app.global::<Bridge>();
            assert_eq!(bridge.get_current_view(), ViewKind::Events);
            assert_eq!(bridge.get_current_view_title().as_str(), "予定");
            assert_eq!(
                bridge.get_opened_card_id(),
                i32::try_from(created_card_id).unwrap()
            );
            assert_eq!(bridge.get_opened_card_title().as_str(), "歯医者の予約");
            assert_eq!(
                current_window_bounds(&app),
                Some(WindowBounds { w: 1120, h: 740 })
            );
        }
    }

    #[test]
    fn restore_clears_trashed_or_missing_resume_card_id() {
        ensure_testing_backend_initialized();
        let clock = FixedClock::parse_local("2026-11-19 09:00").unwrap();
        let mut conn = db::open_in_memory(clock.now_utc_ms()).unwrap();

        let card = service::create_card(
            &mut conn,
            &clock,
            service::CreateCardInput::new(Place::Inbox, "下書き"),
        )
        .unwrap()
        .value;
        save_opened_card(&conn, Some(card.id)).unwrap();
        // ゴミ箱へ入れたカードは復元時に開かない
        service::trash_card(&mut conn, &clock, card.id).unwrap();

        let app = AppWindow::new().unwrap();
        restore_on_startup(&app, &conn).unwrap();

        let bridge = app.global::<Bridge>();
        assert_eq!(bridge.get_opened_card_id(), -1);
        assert_eq!(bridge.get_opened_card_title().as_str(), "");
        assert_eq!(settings::get_resume_card_id(&conn).unwrap(), None);
    }
}
