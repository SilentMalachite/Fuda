//! Slint の `global Bridge` / `global Theme` と `fuda-core` の型変換・橋渡し（SPEC §9.2, §9.4）。

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use fuda_core::repo::{cards, settings};
use fuda_core::{
    AppSettings, Card, CardColor, Command, Connection, FontSize, Place, ResumeView,
    ThemeKind as CoreThemeKind,
};
use i_slint_core::{MotionPreference, with_existing_context};
use slint::ComponentHandle;

use crate::autosave::{AutosaveController, LABEL_UNSAVED};
use crate::history::History;
use crate::resume;
use crate::ui::{
    AppWindow, Bridge, CardColorKind, FontSizeKind, PlaceKind, StatusKind, Theme,
    ThemeKind as UiThemeKind, ViewKind,
};

/// `fuda_core::ThemeKind` を Slint の `ThemeKind` へ変換する
pub const fn to_ui_theme_kind(kind: CoreThemeKind) -> UiThemeKind {
    match kind {
        CoreThemeKind::Yasashii => UiThemeKind::Yasashii,
        CoreThemeKind::Kurai => UiThemeKind::Kurai,
        CoreThemeKind::Hakkiri => UiThemeKind::Hakkiri,
    }
}

/// Slint の `ThemeKind` を `fuda_core::ThemeKind` へ変換する
pub const fn from_ui_theme_kind(kind: UiThemeKind) -> CoreThemeKind {
    match kind {
        UiThemeKind::Yasashii => CoreThemeKind::Yasashii,
        UiThemeKind::Kurai => CoreThemeKind::Kurai,
        UiThemeKind::Hakkiri => CoreThemeKind::Hakkiri,
    }
}

/// `fuda_core::FontSize` を Slint の `FontSizeKind` へ変換する
pub const fn to_ui_font_size_kind(size: FontSize) -> FontSizeKind {
    match size {
        FontSize::Standard => FontSizeKind::Standard,
        FontSize::Large => FontSizeKind::Large,
        FontSize::Xlarge => FontSizeKind::Xlarge,
        FontSize::Max => FontSizeKind::Max,
    }
}

/// Slint の `FontSizeKind` を `fuda_core::FontSize` へ変換する
pub const fn from_ui_font_size_kind(size: FontSizeKind) -> FontSize {
    match size {
        FontSizeKind::Standard => FontSize::Standard,
        FontSizeKind::Large => FontSize::Large,
        FontSizeKind::Xlarge => FontSize::Xlarge,
        FontSizeKind::Max => FontSize::Max,
    }
}

/// `fuda_core::CardColor` を Slint の `CardColorKind` へ変換する
pub const fn to_ui_card_color(color: CardColor) -> CardColorKind {
    match color {
        CardColor::None => CardColorKind::None,
        CardColor::Sora => CardColorKind::Sora,
        CardColor::Midori => CardColorKind::Midori,
        CardColor::Suna => CardColorKind::Suna,
        CardColor::Sakura => CardColorKind::Sakura,
        CardColor::Fuji => CardColorKind::Fuji,
        CardColor::Ishi => CardColorKind::Ishi,
    }
}

/// Slint の `CardColorKind` を `fuda_core::CardColor` へ変換する
pub const fn from_ui_card_color(color: CardColorKind) -> CardColor {
    match color {
        CardColorKind::None => CardColor::None,
        CardColorKind::Sora => CardColor::Sora,
        CardColorKind::Midori => CardColor::Midori,
        CardColorKind::Suna => CardColor::Suna,
        CardColorKind::Sakura => CardColor::Sakura,
        CardColorKind::Fuji => CardColor::Fuji,
        CardColorKind::Ishi => CardColor::Ishi,
    }
}

/// `fuda_core::Place` を Slint の `PlaceKind` へ変換する
pub const fn to_ui_place_kind(place: Place) -> PlaceKind {
    match place {
        Place::Inbox => PlaceKind::Inbox,
        Place::Tasks => PlaceKind::Tasks,
        Place::Events => PlaceKind::Events,
        Place::Notes => PlaceKind::Notes,
        Place::Board => PlaceKind::Board,
    }
}

/// Slint の `PlaceKind` を `fuda_core::Place` へ変換する
pub const fn from_ui_place_kind(place: PlaceKind) -> Place {
    match place {
        PlaceKind::Inbox => Place::Inbox,
        PlaceKind::Tasks => Place::Tasks,
        PlaceKind::Events => Place::Events,
        PlaceKind::Notes => Place::Notes,
        PlaceKind::Board => Place::Board,
    }
}

/// `fuda_core::ResumeView` を Slint の `ViewKind` へ変換する
pub const fn to_ui_view_kind(view: ResumeView) -> ViewKind {
    match view {
        ResumeView::Inbox => ViewKind::Inbox,
        ResumeView::Tasks => ViewKind::Tasks,
        ResumeView::Events => ViewKind::Events,
        ResumeView::Notes => ViewKind::Notes,
        ResumeView::Board => ViewKind::Board,
        ResumeView::Focus => ViewKind::Focus,
        ResumeView::Search => ViewKind::Search,
        ResumeView::Tidy => ViewKind::Tidy,
        ResumeView::Settings => ViewKind::Settings,
    }
}

/// Slint の `ViewKind` を `fuda_core::ResumeView` へ変換する
pub const fn from_ui_view_kind(view: ViewKind) -> ResumeView {
    match view {
        ViewKind::Inbox => ResumeView::Inbox,
        ViewKind::Tasks => ResumeView::Tasks,
        ViewKind::Events => ResumeView::Events,
        ViewKind::Notes => ResumeView::Notes,
        ViewKind::Board => ResumeView::Board,
        ViewKind::Focus => ResumeView::Focus,
        ViewKind::Search => ResumeView::Search,
        ViewKind::Tidy => ResumeView::Tidy,
        ViewKind::Settings => ResumeView::Settings,
    }
}

/// `ViewKind` が 5 つの場所のいずれかなら対応する `PlaceKind` を返す
pub const fn view_to_place_kind(view: ViewKind) -> Option<PlaceKind> {
    match view {
        ViewKind::Inbox => Some(PlaceKind::Inbox),
        ViewKind::Tasks => Some(PlaceKind::Tasks),
        ViewKind::Events => Some(PlaceKind::Events),
        ViewKind::Notes => Some(PlaceKind::Notes),
        ViewKind::Board => Some(PlaceKind::Board),
        ViewKind::Focus | ViewKind::Search | ViewKind::Tidy | ViewKind::Settings => None,
    }
}

/// 画面見出しの日本語ラベルを返す（SPEC §3 用語集・§5.1）
pub const fn view_title_ja(view: ViewKind) -> &'static str {
    match view {
        ViewKind::Inbox => "とりあえず",
        ViewKind::Tasks => "やること",
        ViewKind::Events => "予定",
        ViewKind::Notes => "メモ",
        ViewKind::Board => "ボード",
        ViewKind::Focus => "いまの1つ",
        ViewKind::Search => "さがす",
        ViewKind::Tidy => "片付けたもの",
        ViewKind::Settings => "設定",
    }
}

/// OS 判定（ショートカット修飾キー用）を `global Bridge` へ反映する
pub fn apply_platform(app: &AppWindow) {
    app.global::<Bridge>()
        .set_is_macos(cfg!(target_os = "macos"));
}

/// `AppSettings` の見た目設定（配色・文字の大きさ・動きを減らす）を `global Theme` へ反映する
pub fn apply_appearance(app: &AppWindow, settings: &AppSettings) {
    let theme = app.global::<Theme>();
    theme.set_kind(to_ui_theme_kind(settings.theme));
    theme.set_font_size_kind(to_ui_font_size_kind(settings.font_size));
    theme.set_reduce_motion(settings.reduce_motion);
    apply_scroll_motion(settings.reduce_motion);
}

// 「設定」と「いまの1つ」は、前回の状態を復元するときも画面全体を使う。
fn allows_detail_panel(view: ViewKind) -> bool {
    !matches!(view, ViewKind::Settings | ViewKind::Focus)
}

/// 現在の表示画面を `global Bridge` へ反映する
pub fn apply_current_view(app: &AppWindow, view: ViewKind) {
    let bridge = app.global::<Bridge>();
    if bridge.get_settings_focused() && view != ViewKind::Settings {
        app.invoke_restore_focus();
        bridge.set_settings_focused(false);
    }
    if app.get_is_detail_open() && (app.get_is_narrow() || !allows_detail_panel(view)) {
        apply_opened_card(app, None);
    }
    bridge.set_current_view(view);
    bridge.set_current_view_title(view_title_ja(view).into());
    if let Some(place) = view_to_place_kind(view) {
        bridge.set_current_place(place);
    }
}

// Slint 1.19 の標準 ScrollView は Theme の duration とは別に、この設定を参照する。
// 「オフ」に戻すときも OS が指定した動きの抑制は解除しない。
thread_local! {
    // Slint のコンテキストと同じスレッドで、fuda が上書きする前の OS 設定を保持する。
    static SYSTEM_MOTION: Cell<MotionPreference> =
        Cell::new(with_existing_context(|ctx| ctx.motion_preference()).unwrap_or_default());
}

fn apply_scroll_motion(reduce: bool) {
    let system = SYSTEM_MOTION.get();
    let _ = with_existing_context(|ctx| {
        ctx.set_motion_preference(if reduce {
            MotionPreference::Reduced
        } else {
            system
        });
    });
}

#[cfg(any(target_os = "windows", test))]
pub(crate) fn should_refresh_system_motion(
    event: &slint::winit_030::winit::event::WindowEvent,
) -> bool {
    use slint::winit_030::winit::event::WindowEvent;
    matches!(event, WindowEvent::Focused(true))
}

/// メッセージと対応する操作を一緒に更新し、消えるボタンからフォーカスを移す。
pub(crate) fn set_status(app: &AppWindow, message: &str, can_undo: bool) {
    let bridge = app.global::<Bridge>();
    let show_undo = can_undo && !message.is_empty();
    app.invoke_prepare_status_change(show_undo, !message.is_empty());
    bridge.set_operation_message(message.into());
    bridge.set_status_kind(StatusKind::Message);
    bridge.set_status_can_undo(show_undo);
}

pub(crate) fn show_error(app: &AppWindow, kind: StatusKind) {
    app.invoke_prepare_status_change(false, true);
    let bridge = app.global::<Bridge>();
    bridge.set_status_kind(kind);
    bridge.set_status_can_undo(false);
}

/// 設定の保存では、下書き自体の保存失敗や終了警告は解消しない。
fn clear_recovered_error(app: &AppWindow) {
    let bridge = app.global::<Bridge>();
    let recovered = match bridge.get_status_kind() {
        StatusKind::AppearanceError | StatusKind::OpenError => true,
        StatusKind::SaveError => bridge.get_draft_save_status() != LABEL_UNSAVED,
        StatusKind::Message | StatusKind::CloseWarning => false,
    };
    if recovered {
        set_status(app, "", false);
    }
}

/// 保存できた設定だけを画面に反映する。
fn finish_appearance_save(
    window: &AppWindow,
    result: fuda_core::CoreResult<()>,
    apply: impl FnOnce(),
) {
    if let Err(err) = result {
        eprintln!("エラー: 見た目の保存: {err}");
        show_error(window, StatusKind::AppearanceError);
        return;
    }
    apply();
    clear_recovered_error(window);
}

/// 見た目変更コールバックを `global Theme` と DB（`settings`）へ接続する（SPEC §5.12, §6.4）
///
/// 変更すると即座に画面全体へ反映し DB へ永続化する。設定変更は元に戻す履歴へ積まない。
pub fn bind_appearance_callbacks(app: &AppWindow, conn: Rc<RefCell<Connection>>) {
    let bridge = app.global::<Bridge>();

    apply_scroll_motion(app.global::<Theme>().get_reduce_motion());

    // Windows 版 Slint はウィンドウがフォーカスを得たときだけ OS 設定を再読込する。
    // その直後、次のイベントを処理する前に fuda の設定を重ねる。
    #[cfg(target_os = "windows")]
    {
        use slint::winit_030::{EventResult, WinitWindowAccessor};
        let weak = app.as_weak();
        let mut refresh = false;
        app.window().on_winit_window_event(move |_, event| {
            if refresh && let Some(window) = weak.upgrade() {
                if let Ok(pref) = with_existing_context(|ctx| ctx.motion_preference()) {
                    SYSTEM_MOTION.set(pref);
                }
                apply_scroll_motion(window.global::<Theme>().get_reduce_motion());
            }
            refresh = should_refresh_system_motion(event);
            EventResult::Propagate
        });
    }

    {
        let weak = app.as_weak();
        let conn = Rc::clone(&conn);
        bridge.on_set_theme(move |kind| {
            if let Some(window) = weak.upgrade() {
                let save_result = settings::set_theme(&conn.borrow(), from_ui_theme_kind(kind));
                finish_appearance_save(&window, save_result, || {
                    window.global::<Theme>().set_kind(kind);
                });
            }
        });
    }

    {
        let weak = app.as_weak();
        let conn = Rc::clone(&conn);
        bridge.on_set_font_size(move |size| {
            if let Some(window) = weak.upgrade() {
                let save_result =
                    settings::set_font_size(&conn.borrow(), from_ui_font_size_kind(size));
                finish_appearance_save(&window, save_result, || {
                    window.global::<Theme>().set_font_size_kind(size);
                });
            }
        });
    }

    {
        let weak = app.as_weak();
        bridge.on_set_reduce_motion(move |reduce| {
            if let Some(window) = weak.upgrade() {
                let save_result = settings::set_reduce_motion(&conn.borrow(), reduce);
                finish_appearance_save(&window, save_result, || {
                    window.global::<Theme>().set_reduce_motion(reduce);
                    apply_scroll_motion(reduce);
                });
            }
        });
    }
}

/// 保存エラー時に状態バーへ分かりやすいメッセージを出す（SPEC §6.5）
fn finish_resume_save(app: &AppWindow, context: &str, result: anyhow::Result<()>) {
    if let Err(err) = result {
        eprintln!("エラー: {context}: {err}");
        show_error(app, StatusKind::SaveError);
    } else {
        clear_recovered_error(app);
    }
}

/// 開くときも復元時も、表示できるカードの ID とタイトルだけを一緒に反映する。
pub(crate) fn apply_opened_card(app: &AppWindow, card: Option<Card>) -> Option<i64> {
    let bridge = app.global::<Bridge>();
    if allows_detail_panel(bridge.get_current_view())
        && let Some(card) = card.filter(Card::is_active)
        && let Ok(id) = i32::try_from(card.id)
    {
        bridge.set_opened_card_id(id);
        bridge.set_opened_card_title(card.title.into());
        return Some(card.id);
    }
    if bridge.get_detail_focused() {
        app.invoke_restore_focus();
        bridge.set_detail_focused(false);
    }
    bridge.set_opened_card_id(-1);
    bridge.set_opened_card_title("".into());
    None
}

/// サイドバーおよびショートカットからの画面切替コールバックを接続し、前回の画面を保存する
pub fn bind_navigation_callbacks(
    app: &AppWindow,
    conn: Rc<RefCell<Connection>>,
    autosave: Rc<AutosaveController>,
) {
    let bridge = app.global::<Bridge>();
    let weak = app.as_weak();
    bridge.on_select_view(move |view| {
        if !autosave.finish_editing_session() {
            return;
        }
        if let Some(window) = weak.upgrade() {
            let had_card = window.get_is_detail_open();
            apply_current_view(&window, view);
            let closed_card = had_card && !window.get_is_detail_open();

            let save_result = {
                let db = conn.borrow();
                let view_res = resume::save_view(&db, view);
                let card_res = if closed_card {
                    resume::save_opened_card(&db, None)
                } else {
                    Ok(())
                };
                let _ = resume::save_current_window_bounds(&window, &db);
                view_res.and(card_res)
            };
            finish_resume_save(&window, "画面切替状態の保存", save_result);
        }
    });
}

/// 全体配置の基本操作（カード開閉・状態バーの閉じる）を接続し、開いたカード ID を保存する
pub fn bind_layout_callbacks(
    app: &AppWindow,
    conn: Rc<RefCell<Connection>>,
    autosave: Rc<AutosaveController>,
) {
    let bridge = app.global::<Bridge>();

    {
        let weak = app.as_weak();
        let conn = Rc::clone(&conn);
        let autosave = Rc::clone(&autosave);
        bridge.on_open_card(move |card_id| {
            if !autosave.finish_editing_session() {
                return;
            }
            if let Some(window) = weak.upgrade() {
                let card = cards::get_card(&conn.borrow(), i64::from(card_id));
                let card = match card {
                    Ok(card) => card,
                    Err(err) => {
                        eprintln!("エラー: カードの取得に失敗しました: {err}");
                        show_error(&window, StatusKind::OpenError);
                        return;
                    }
                };
                let opened_id = apply_opened_card(&window, card);
                let save_result = {
                    let db = conn.borrow();
                    let res = resume::save_opened_card(&db, opened_id);
                    let _ = resume::save_current_window_bounds(&window, &db);
                    res
                };
                finish_resume_save(&window, "開いているカードの保存", save_result);
            }
        });
    }

    {
        let weak = app.as_weak();
        let conn = Rc::clone(&conn);
        let autosave = Rc::clone(&autosave);
        bridge.on_close_card(move || {
            if !autosave.finish_editing_session() {
                return;
            }
            if let Some(window) = weak.upgrade() {
                apply_opened_card(&window, None);
                let save_result = {
                    let db = conn.borrow();
                    let res = resume::save_opened_card(&db, None);
                    let _ = resume::save_current_window_bounds(&window, &db);
                    res
                };
                finish_resume_save(&window, "カードを閉じた状態の保存", save_result);
            }
        });
    }

    {
        let weak = app.as_weak();
        bridge.on_dismiss_status(move || {
            if let Some(window) = weak.upgrade() {
                set_status(&window, "", false);
            }
        });
    }
}

/// 変更操作を履歴へ積み、状態バーにメッセージと［元に戻す］ボタンを表示する（SPEC §6.4, §6.5）
pub fn record_command(
    app: &AppWindow,
    history: &Rc<RefCell<History>>,
    command: Command,
    custom_message: Option<&str>,
) {
    let default_label = command.label_ja();
    let (can_undo, can_redo) = {
        let mut h = history.borrow_mut();
        h.push(command);
        (h.can_undo(), h.can_redo())
    };
    let bridge = app.global::<Bridge>();
    set_status(app, custom_message.unwrap_or(default_label), can_undo);
    bridge.set_status_can_redo(can_redo);
}

/// Undo / Redo 後に、開いているカードが DB 上の最新状態と矛盾しないよう同期する
fn sync_opened_card_from_db(app: &AppWindow, conn: &Connection) {
    let bridge = app.global::<Bridge>();
    let current_id = bridge.get_opened_card_id();
    if current_id < 0 {
        return;
    }

    match cards::get_card(conn, i64::from(current_id)) {
        Ok(card) => {
            if apply_opened_card(app, card).is_none() {
                let _ = resume::save_opened_card(conn, None);
            }
        }
        Err(err) => {
            eprintln!("警告: 開いているカードの同期に失敗しました: {err}");
        }
    }
}

/// 状態バーの［元に戻す］および `Ctrl/⌘+Z`・`Ctrl/⌘+Shift+Z`（Windows は `Ctrl+Y` も）を接続する
pub fn bind_history_callbacks(
    app: &AppWindow,
    conn: Rc<RefCell<Connection>>,
    history: Rc<RefCell<History>>,
    autosave: Rc<AutosaveController>,
) {
    let bridge = app.global::<Bridge>();

    {
        let weak = app.as_weak();
        let conn = Rc::clone(&conn);
        let history = Rc::clone(&history);
        let autosave = Rc::clone(&autosave);
        bridge.on_undo(move || {
            if !autosave.finish_editing_session() {
                return;
            }
            let Some(window) = weak.upgrade() else {
                return;
            };
            let result = {
                let mut db = conn.borrow_mut();
                let mut h = history.borrow_mut();
                let res = h.undo(&mut db);
                (res, h.can_undo(), h.can_redo())
            };
            match result {
                (Ok(Some(_cmd)), can_undo, can_redo) => {
                    sync_opened_card_from_db(&window, &conn.borrow());
                    let b = window.global::<Bridge>();
                    set_status(&window, "元に戻しました", can_undo);
                    b.set_status_can_redo(can_redo);
                }
                (Ok(None), _, _) => {}
                (Err(err), _, _) => {
                    eprintln!("エラー: 元に戻す処理に失敗しました: {err}");
                    set_status(
                        &window,
                        "元に戻せませんでした。もう一度ためしてください。",
                        false,
                    );
                }
            }
        });
    }

    {
        let weak = app.as_weak();
        let conn = Rc::clone(&conn);
        let history = Rc::clone(&history);
        let autosave = Rc::clone(&autosave);
        bridge.on_redo(move || {
            if !autosave.finish_editing_session() {
                return;
            }
            let Some(window) = weak.upgrade() else {
                return;
            };
            let result = {
                let mut db = conn.borrow_mut();
                let mut h = history.borrow_mut();
                let res = h.redo(&mut db);
                (res, h.can_undo(), h.can_redo())
            };
            match result {
                (Ok(Some(_cmd)), can_undo, can_redo) => {
                    sync_opened_card_from_db(&window, &conn.borrow());
                    let b = window.global::<Bridge>();
                    set_status(&window, "やり直しました", can_undo);
                    b.set_status_can_redo(can_redo);
                }
                (Ok(None), _, _) => {}
                (Err(err), _, _) => {
                    eprintln!("エラー: やり直す処理に失敗しました: {err}");
                    set_status(
                        &window,
                        "やり直せませんでした。もう一度ためしてください。",
                        false,
                    );
                }
            }
        });
    }
}
