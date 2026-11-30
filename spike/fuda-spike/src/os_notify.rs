//! Phase 0-9: パソコンの通知（OS の通知センター）技術確認モジュール。
//!
//! SPEC §5.9 / §9.5 の方針に基づき、以下を検証・実装する:
//! - タイトルと時刻だけを OS の通知センターへ送る（音は既定オフ＝無音）
//! - 設定（`os_notification_enabled`、既定オン）でオン／オフを切り替えられる
//! - パソコンの通知が失敗しても「知らせの窓」の表示を止めず、エラーはログだけに記録する
//! - macOS 27.2.1 実機で `notify-rust` 既定（非推奨 `NSUserNotificationCenter`）が表示されず、
//!   `preview-macos-un` も依存解決不能（`futures-timer ^3.0.4` 不在）だったため、
//!   macOS は Apple 公式の `UNUserNotificationCenter`（`objc2-user-notifications`）を直接呼び出し、
//!   Windows / Linux は `notify-rust` を使用する。

use std::collections::VecDeque;
use std::time::Instant;

/// 観測ログの最大保持件数
const MAX_OS_NOTIFY_LOGS: usize = 14;

/// Windows 向け確認用 AppUserModelID（本番ではインストーラ／スタートメニューショートカットと一致させる）
#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
pub const WINDOWS_APP_USER_MODEL_ID: &str = "io.github.silentmalachite.fuda-spike";

/// パソコンの通知へ渡す内容（SPEC §5.9: タイトルと時刻だけ）
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OsNotificationPayload {
    pub title: String,
    pub time_text: String,
}

impl OsNotificationPayload {
    /// タイトルと時刻を 1 行の要約文字列にまとめる（ログ・画面表示用）
    pub fn summary_line(&self) -> String {
        format!("{} ／ {}", self.title, self.time_text)
    }
}

/// 起動時に取得する OS 通知の実行環境情報
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OsNotifyEnvironment {
    /// OS と通知バックエンドの説明
    pub backend_label: String,
    /// `.app` バンドル有無や実行形態の説明
    pub packaging_summary: String,
    /// macOS で `.app` バンドルとして実行されているか（`UNUserNotificationCenter` 利用可否）
    pub has_valid_app_bundle: bool,
    /// macOS の `CFBundleIdentifier`（未バンドルまたは非 macOS では `None`）
    pub detected_bundle_id: Option<String>,
    /// アプリ ID 登録まわりの補足
    pub app_id_note: String,
}

impl OsNotifyEnvironment {
    /// 現在の実行環境から OS 通知に関する情報を収集する
    pub fn detect() -> Self {
        #[cfg(target_os = "macos")]
        {
            let (bundle_id, bundle_path) = macos_un::detect_bundle();
            let is_app_bundle = bundle_path.ends_with(".app");
            let has_valid_app_bundle = bundle_id.is_some() && is_app_bundle;
            let packaging_summary = match (&bundle_id, is_app_bundle) {
                (Some(id), true) => {
                    format!(".app バンドル内（CFBundleIdentifier: {id}）")
                }
                (Some(id), false) => {
                    format!("非 .app 実行（CFBundleIdentifier: {id} / パス: {bundle_path}）")
                }
                (None, _) => {
                    format!("未バンドル実行（CFBundleIdentifier: なし / パス: {bundle_path}）")
                }
            };
            let app_id_note = if has_valid_app_bundle {
                // .app バンドル内なら、フォアグラウンドでも無音バナー＆通知センターへ出るよう delegate を事前登録する
                macos_un::ensure_delegate_installed();
                "UNUserNotificationCenter 利用可能（初回は通知許可ダイアログ［音・バッジなし］を表示し、前面表示時も無音バナー＋通知センターへ表示）".to_string()
            } else {
                "UNUserNotificationCenter は .app バンドル必須（未バンドルでは送信せず、知らせの窓のみで通知）。確認は ./spike/fuda-spike/run-as-macos-app.sh を使用".to_string()
            };

            Self {
                backend_label: "macOS / Apple UNUserNotificationCenter (objc2-user-notifications)"
                    .to_string(),
                packaging_summary,
                has_valid_app_bundle,
                detected_bundle_id: bundle_id,
                app_id_note,
            }
        }

        #[cfg(target_os = "windows")]
        {
            let exe_path = std::env::current_exe()
                .map(|p| p.display().to_string())
                .unwrap_or_else(|_| "取得不可".to_string());
            Self {
                backend_label:
                    "Windows / notify-rust 4.19.0 (tauri-winrt-notification: WinRT Toast)"
                        .to_string(),
                packaging_summary: format!("Win32 実行ファイル（{exe_path}）"),
                has_valid_app_bundle: true,
                detected_bundle_id: None,
                app_id_note: format!(
                    "独自 AppUserModelID（{WINDOWS_APP_USER_MODEL_ID}）はスタートメニュー .lnk 登録が必要。未登録時は既定の PowerShell AppID で確認"
                ),
            }
        }

        #[cfg(all(unix, not(target_os = "macos")))]
        {
            Self {
                backend_label: "Linux / notify-rust 4.19.0 (XDG D-Bus)".to_string(),
                packaging_summary: "Unix 実行ファイル".to_string(),
                has_valid_app_bundle: true,
                detected_bundle_id: None,
                app_id_note: "appname に \"fuda\" を設定して送信".to_string(),
            }
        }
    }
}

/// パソコンの通知の送信結果
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DeliveryOutcome {
    /// OS 通知の送信呼び出しが正常終了した
    Sent { elapsed_ms: u128, detail: String },
    /// 設定「パソコンの通知にも出す」がオフのため送信しなかった
    SkippedDisabled,
    /// OS 通知の送信が失敗した（知らせの窓には影響させない）
    Failed { elapsed_ms: u128, reason: String },
}

/// 送信要求のモード
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DeliveryMode {
    /// 実際に OS 通知を送る
    Real,
    /// 失敗時フォールバック検証のため意図的にエラーを返す
    SimulateFailure,
}

/// パソコンの通知を同期実行で送信する（メインスレッドを止めないようワーカースレッドから呼ぶこと）
///
/// SPEC §5.9 / §9.5 に従い、音は鳴らさずタイトルと時刻だけを送信する。
/// 失敗しても panic せず `DeliveryOutcome::Failed` を返す。
pub fn deliver_os_notification(
    payload: &OsNotificationPayload,
    enabled: bool,
    mode: DeliveryMode,
    env: &OsNotifyEnvironment,
) -> DeliveryOutcome {
    if !enabled {
        return DeliveryOutcome::SkippedDisabled;
    }

    let started = Instant::now();
    if mode == DeliveryMode::SimulateFailure {
        return DeliveryOutcome::Failed {
            elapsed_ms: started.elapsed().as_millis(),
            reason: "模擬エラー: OS 通知の送信に失敗しました（知らせの窓はそのまま表示されます）"
                .to_string(),
        };
    }

    match send_platform_notification(payload, env) {
        Ok(detail) => DeliveryOutcome::Sent {
            elapsed_ms: started.elapsed().as_millis(),
            detail,
        },
        Err(reason) => DeliveryOutcome::Failed {
            elapsed_ms: started.elapsed().as_millis(),
            reason,
        },
    }
}

/// プラットフォーム別の無音通知送信ディスパッチ
fn send_platform_notification(
    payload: &OsNotificationPayload,
    env: &OsNotifyEnvironment,
) -> Result<String, String> {
    #[cfg(target_os = "macos")]
    {
        macos_un::send_notification(payload, env)
    }

    #[cfg(not(target_os = "macos"))]
    {
        send_via_notify_rust(payload, env)
    }
}

/// Windows / Linux 向け: `notify-rust` 経由で無音通知を送る
#[cfg(not(target_os = "macos"))]
fn send_via_notify_rust(
    payload: &OsNotificationPayload,
    _env: &OsNotifyEnvironment,
) -> Result<String, String> {
    let mut notification = notify_rust::Notification::new();
    notification
        .appname("fuda")
        .summary(&payload.title)
        .body(&payload.time_text);

    // 音は既定オフ（SPEC §2 / §5.9）:
    // - Windows: sound_name 未設定で tauri-winrt-notification が <audio silent="true"/> を生成（無音）
    // - Linux: XDG の suppress-sound ヒントを明示する
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        notification.hint(notify_rust::Hint::SuppressSound(true));
    }

    // Windows では未登録の独自 AppUserModelID を渡すとトーストが静かに破棄されるため、
    // 環境変数 FUDA_SPIKE_WINDOWS_APP_ID が指定された場合のみ独自 ID を使い、既定は PowerShell AppID で確認する
    #[cfg(target_os = "windows")]
    let app_note = {
        if let Ok(custom_id) = std::env::var("FUDA_SPIKE_WINDOWS_APP_ID") {
            let trimmed = custom_id.trim();
            if !trimmed.is_empty() {
                notification.app_id(trimmed);
                format!("app_id={trimmed}（環境変数指定）")
            } else {
                "app_id=既定（PowerShell AppID）".to_string()
            }
        } else {
            "app_id=既定（PowerShell AppID）".to_string()
        }
    };

    #[cfg(all(unix, not(target_os = "macos")))]
    let app_note = "XDG D-Bus（suppress-sound=true）".to_string();

    let handle = notification
        .show()
        .map_err(|err| format!("notify_rust::Notification::show() が失敗: {err}"))?;
    drop(handle);

    Ok(format!("音なし送信完了（{app_note}）"))
}

/// macOS 向け: Apple 公式の `UNUserNotificationCenter` 実装
#[cfg(target_os = "macos")]
mod macos_un {
    use std::ptr::NonNull;
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::sync::{Mutex, OnceLock, mpsc};
    use std::time::{Duration, SystemTime, UNIX_EPOCH};

    use block2::RcBlock;
    use objc2::rc::Retained;
    use objc2::runtime::{Bool, ProtocolObject};
    use objc2::{AnyThread, define_class, msg_send};
    use objc2_foundation::{NSBundle, NSError, NSObject, NSObjectProtocol, NSString};
    use objc2_user_notifications::{
        UNAuthorizationOptions, UNAuthorizationStatus, UNMutableNotificationContent,
        UNNotification, UNNotificationPresentationOptions, UNNotificationRequest,
        UNNotificationSettings, UNUserNotificationCenter, UNUserNotificationCenterDelegate,
    };

    use super::{OsNotificationPayload, OsNotifyEnvironment};

    /// 通知リクエスト ID 用の連番カウンタ
    static REQUEST_SEQ: AtomicU64 = AtomicU64::new(1);

    /// `UNUserNotificationCenter::setDelegate` は weak 参照のためプロセス終了まで保持するラッパ
    struct StaticDelegateHolder(#[allow(dead_code)] Retained<FudaUserNotificationDelegate>);
    // SAFETY: FudaUserNotificationDelegate は内部状態を持たない不変の Objective-C オブジェクトであり、
    // 通知センターの弱参照先として生存期間を延ばすためだけに保持する。
    unsafe impl Send for StaticDelegateHolder {}
    unsafe impl Sync for StaticDelegateHolder {}

    static DELEGATE_HOLDER: OnceLock<StaticDelegateHolder> = OnceLock::new();

    define_class!(
        /// フォアグラウンド表示時にも無音バナーと通知センター一覧へ表示するためのデリゲート
        #[unsafe(super(NSObject))]
        #[name = "FudaSpikeUserNotificationDelegate"]
        struct FudaUserNotificationDelegate;

        unsafe impl NSObjectProtocol for FudaUserNotificationDelegate {}

        unsafe impl UNUserNotificationCenterDelegate for FudaUserNotificationDelegate {
            #[unsafe(method(userNotificationCenter:willPresentNotification:withCompletionHandler:))]
            fn will_present_notification(
                &self,
                _center: &UNUserNotificationCenter,
                _notification: &UNNotification,
                completion_handler: &block2::DynBlock<dyn Fn(UNNotificationPresentationOptions)>,
            ) {
                // SPEC §2 / §5.9: 音・バッジは出さず、バナーと通知センター一覧のみを表示する
                completion_handler.call((UNNotificationPresentationOptions::Banner
                    | UNNotificationPresentationOptions::List,));
            }
        }
    );

    impl FudaUserNotificationDelegate {
        fn new() -> Retained<Self> {
            let this = Self::alloc().set_ivars(());
            unsafe { msg_send![super(this), init] }
        }
    }

    /// 現在のプロセスの `NSBundle::mainBundle()` からバンドル情報を取得する
    pub fn detect_bundle() -> (Option<String>, String) {
        let main_bundle = NSBundle::mainBundle();
        let bundle_id = main_bundle.bundleIdentifier().map(|s| s.to_string());
        let bundle_path = main_bundle.bundlePath().to_string();
        (bundle_id, bundle_path)
    }

    /// フォアグラウンド表示用デリゲートを `UNUserNotificationCenter` へ一度だけ登録する
    ///
    /// 注意: 必ず `.app` バンドル内であることが確認済みのときだけ呼ぶこと
    /// （未バンドルで `currentNotificationCenter` を呼ぶと ObjC 例外で終了するため）。
    pub fn ensure_delegate_installed() {
        let holder = DELEGATE_HOLDER.get_or_init(|| {
            let delegate = FudaUserNotificationDelegate::new();
            let center = UNUserNotificationCenter::currentNotificationCenter();
            let proto = ProtocolObject::from_ref(&*delegate);
            center.setDelegate(Some(proto));
            StaticDelegateHolder(delegate)
        });
        let _ = holder;
    }

    /// 通知権限状態を取得する
    fn fetch_authorization_status(
        center: &UNUserNotificationCenter,
    ) -> Result<UNAuthorizationStatus, String> {
        let (tx, rx) = mpsc::channel::<UNAuthorizationStatus>();
        let tx_cell = Mutex::new(Some(tx));
        let block = RcBlock::new(move |settings: NonNull<UNNotificationSettings>| {
            // SAFETY: macOS が有効な UNNotificationSettings ポインタを渡してコールバックする
            let status = unsafe { settings.as_ref() }.authorizationStatus();
            if let Ok(mut guard) = tx_cell.lock()
                && let Some(sender) = guard.take()
            {
                let _ = sender.send(status);
            }
        });
        center.getNotificationSettingsWithCompletionHandler(&block);
        rx.recv_timeout(Duration::from_secs(5))
            .map_err(|_| "macOS の通知設定の取得がタイムアウトしました".to_string())
    }

    /// 初回のみユーザーへ通知許可を求める（Alert のみ。音・バッジは要求しない）
    fn request_alert_authorization(center: &UNUserNotificationCenter) -> Result<bool, String> {
        let (tx, rx) = mpsc::channel::<Result<bool, String>>();
        let tx_cell = Mutex::new(Some(tx));
        let block = RcBlock::new(move |granted: Bool, err: *mut NSError| {
            let res = if !err.is_null() {
                // SAFETY: macOS が非 NULL の NSError ポインタを渡したときのみ参照する
                let desc = unsafe { &*err }.localizedDescription().to_string();
                Err(format!("通知許可のリクエストに失敗しました: {desc}"))
            } else {
                Ok(granted.as_bool())
            };
            if let Ok(mut guard) = tx_cell.lock()
                && let Some(sender) = guard.take()
            {
                let _ = sender.send(res);
            }
        });
        // SPEC §2 / §5.9: 音・バッジは使わないため Alert のみ要求する
        center.requestAuthorizationWithOptions_completionHandler(
            UNAuthorizationOptions::Alert,
            &block,
        );
        // ユーザーが OS の許可ダイアログを操作する時間を確保して最大 30 秒待つ
        rx.recv_timeout(Duration::from_secs(30))
            .map_err(|_| "通知許可ダイアログの応答待ちがタイムアウトしました".to_string())?
    }

    /// `UNUserNotificationCenter` でタイトルと時刻だけの無音通知を即時配信する
    pub fn send_notification(
        payload: &OsNotificationPayload,
        env: &OsNotifyEnvironment,
    ) -> Result<String, String> {
        if !env.has_valid_app_bundle {
            return Err(
                "未バンドル実行のため macOS の UNUserNotificationCenter を利用できません（.app バンドルが必要。./spike/fuda-spike/run-as-macos-app.sh で確認してください）"
                    .to_string(),
            );
        }

        ensure_delegate_installed();
        let center = UNUserNotificationCenter::currentNotificationCenter();

        let status = fetch_authorization_status(&center)?;
        let auth_note = match status {
            UNAuthorizationStatus::Authorized => "許可済み",
            UNAuthorizationStatus::Provisional => "仮許可",
            UNAuthorizationStatus::Ephemeral => "一時許可",
            UNAuthorizationStatus::NotDetermined => {
                let granted = request_alert_authorization(&center)?;
                if !granted {
                    return Err(
                        "macOS の通知許可が拒否されました（システム設定 > 通知 から許可できます）"
                            .to_string(),
                    );
                }
                "今回許可されました"
            }
            UNAuthorizationStatus::Denied => {
                return Err(
                    "macOS の通知が拒否されています（システム設定 > 通知 > fuda-spike で許可してください）"
                        .to_string(),
                );
            }
            _ => {
                return Err("想定外の macOS 通知許可状態です".to_string());
            }
        };

        let content = UNMutableNotificationContent::new();
        content.setTitle(&NSString::from_str(&payload.title));
        content.setBody(&NSString::from_str(&payload.time_text));
        // SPEC §2 / §5.9: 音は既定オフ（sound = nil で完全無音）
        content.setSound(None);

        let seq = REQUEST_SEQ.fetch_add(1, Ordering::Relaxed);
        let millis = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_millis())
            .unwrap_or(0);
        let req_id = format!("fuda-spike-notice-{millis}-{seq}");
        let request = UNNotificationRequest::requestWithIdentifier_content_trigger(
            &NSString::from_str(&req_id),
            &content,
            None,
        );

        let (tx, rx) = mpsc::channel::<Result<(), String>>();
        let tx_cell = Mutex::new(Some(tx));
        let block = RcBlock::new(move |err: *mut NSError| {
            let res = if !err.is_null() {
                // SAFETY: macOS が非 NULL の NSError ポインタを渡したときのみ参照する
                let desc = unsafe { &*err }.localizedDescription().to_string();
                Err(format!("UNUserNotificationCenter 配信失敗: {desc}"))
            } else {
                Ok(())
            };
            if let Ok(mut guard) = tx_cell.lock()
                && let Some(sender) = guard.take()
            {
                let _ = sender.send(res);
            }
        });
        center.addNotificationRequest_withCompletionHandler(&request, Some(&block));
        rx.recv_timeout(Duration::from_secs(5)).map_err(|_| {
            "UNUserNotificationCenter の配信応答がタイムアウトしました".to_string()
        })??;

        let bundle_id = env.detected_bundle_id.as_deref().unwrap_or("不明");
        Ok(format!(
            "UNUserNotificationCenter 音なし送信完了（権限: {auth_note} / BundleID: {bundle_id}）"
        ))
    }
}

/// Phase 0-9 UI へ渡す表示用スナップショット
#[derive(Debug, Clone)]
pub struct OsNotifyViewSnapshot {
    pub enabled: bool,
    pub backend_label: String,
    pub packaging_summary: String,
    pub app_id_note: String,
    pub sample_title: String,
    pub sample_time: String,
    pub sent_count: i32,
    pub skipped_count: i32,
    pub failed_count: i32,
    pub last_status_text: String,
    pub pending_message: String,
    pub log_text: String,
}

/// Phase 0-9 の状態と観測ログを管理する構造体
#[derive(Debug)]
pub struct OsNotifySpikeState {
    seq: usize,
    enabled: bool,
    env: OsNotifyEnvironment,
    sample_index: usize,
    sent_count: i32,
    skipped_count: i32,
    failed_count: i32,
    last_status_text: String,
    pending_message: String,
    logs: VecDeque<String>,
}

const SAMPLE_PAYLOADS: [(&str, &str); 3] = [
    ("歯医者", "10:00〜11:00（9:30 の知らせ）"),
    ("薬を飲む", "12:00（いまの知らせ）"),
    ("役所に書類を出す", "15:00（14:30 の知らせ）"),
];

impl OsNotifySpikeState {
    /// 実行環境情報を受け取って初期状態を作成する（SPEC §5.9: パソコンの通知は既定オン）
    pub fn new(env: OsNotifyEnvironment) -> Self {
        let mut state = Self {
            seq: 0,
            enabled: true,
            env,
            sample_index: 0,
            sent_count: 0,
            skipped_count: 0,
            failed_count: 0,
            last_status_text: "まだ送信していません".to_string(),
            pending_message: String::new(),
            logs: VecDeque::new(),
        };
        state.record_log(&format!(
            "初期化完了: {} ／ {}",
            state.env.backend_label, state.env.packaging_summary
        ));
        state
    }

    /// 実行環境情報への参照を返す
    pub fn environment(&self) -> &OsNotifyEnvironment {
        &self.env
    }

    /// 現在の設定「パソコンの通知にも出す」がオンかどうかを返す
    pub fn is_enabled(&self) -> bool {
        self.enabled
    }

    /// 設定「パソコンの通知にも出す」を切り替える
    pub fn toggle_enabled(&mut self) -> String {
        self.enabled = !self.enabled;
        let label = if self.enabled { "オン" } else { "オフ" };
        self.last_status_text = format!("設定を「{label}」へ変更しました");
        self.record_log(&format!("設定「パソコンの通知にも出す」を {label} に変更"))
    }

    /// 次の確認用ペイロード（タイトルと時刻のみ）を取り出してローテーションする
    pub fn next_payload(&mut self) -> OsNotificationPayload {
        let (title, time_text) = SAMPLE_PAYLOADS[self.sample_index % SAMPLE_PAYLOADS.len()];
        self.sample_index = self.sample_index.wrapping_add(1);
        OsNotificationPayload {
            title: title.to_string(),
            time_text: time_text.to_string(),
        }
    }

    /// 次に送る予定のサンプル（プレビュー表示用）を返す
    pub fn current_preview_payload(&self) -> OsNotificationPayload {
        let (title, time_text) = SAMPLE_PAYLOADS[self.sample_index % SAMPLE_PAYLOADS.len()];
        OsNotificationPayload {
            title: title.to_string(),
            time_text: time_text.to_string(),
        }
    }

    /// 処理中メッセージを設定する
    pub fn set_pending_message(&mut self, message: impl Into<String>) {
        self.pending_message = message.into();
    }

    /// 送信結果を状態とログへ反映する
    pub fn on_delivery_finished(
        &mut self,
        payload: &OsNotificationPayload,
        with_notice_window: bool,
        outcome: &DeliveryOutcome,
    ) -> String {
        self.pending_message.clear();
        let scope = if with_notice_window {
            "知らせの窓＋パソコンの通知"
        } else {
            "パソコンの通知のみ"
        };

        match outcome {
            DeliveryOutcome::Sent { elapsed_ms, detail } => {
                self.sent_count = self.sent_count.saturating_add(1);
                self.last_status_text =
                    format!("送信成功（{elapsed_ms}ms）: {}", payload.summary_line());
                self.record_log(&format!(
                    "[{scope}] 成功 ({elapsed_ms}ms) {} — {detail}",
                    payload.summary_line()
                ))
            }
            DeliveryOutcome::SkippedDisabled => {
                self.skipped_count = self.skipped_count.saturating_add(1);
                self.last_status_text = if with_notice_window {
                    "パソコンの通知はオフのため省略（知らせの窓のみ表示）".to_string()
                } else {
                    "パソコンの通知はオフのため送信を省略しました".to_string()
                };
                self.record_log(&format!(
                    "[{scope}] 設定オフのためパソコンの通知を省略: {}",
                    payload.summary_line()
                ))
            }
            DeliveryOutcome::Failed { elapsed_ms, reason } => {
                self.failed_count = self.failed_count.saturating_add(1);
                self.last_status_text = if with_notice_window {
                    format!("パソコンの通知は失敗しましたが、知らせの窓は表示しました（{reason}）")
                } else {
                    format!("送信失敗（{elapsed_ms}ms）: {reason}")
                };
                self.record_log(&format!(
                    "[{scope}] 失敗 ({elapsed_ms}ms) {} — {reason}",
                    payload.summary_line()
                ))
            }
        }
    }

    /// ログを 1 行先頭へ追記する
    pub fn record_log(&mut self, message: &str) -> String {
        self.seq = self.seq.saturating_add(1);
        let line = format!("#{} [0-9] {message}", self.seq);
        self.logs.push_front(line.clone());
        self.logs.truncate(MAX_OS_NOTIFY_LOGS);
        line
    }

    /// カウンタとログを初期状態へ戻す（設定は既定のオンへ戻す）
    pub fn reset(&mut self) -> String {
        self.seq = 0;
        self.enabled = true;
        self.sample_index = 0;
        self.sent_count = 0;
        self.skipped_count = 0;
        self.failed_count = 0;
        self.last_status_text = "状態を初期化しました".to_string();
        self.pending_message.clear();
        self.logs.clear();
        self.record_log("Phase 0-9 の状態を初期化しました（パソコンの通知: オン）")
    }

    /// UI 反映用スナップショットを作成する
    pub fn snapshot(&self) -> OsNotifyViewSnapshot {
        let preview = self.current_preview_payload();
        OsNotifyViewSnapshot {
            enabled: self.enabled,
            backend_label: self.env.backend_label.clone(),
            packaging_summary: self.env.packaging_summary.clone(),
            app_id_note: self.env.app_id_note.clone(),
            sample_title: preview.title,
            sample_time: preview.time_text,
            sent_count: self.sent_count,
            skipped_count: self.skipped_count,
            failed_count: self.failed_count,
            last_status_text: self.last_status_text.clone(),
            pending_message: self.pending_message.clone(),
            log_text: self.logs.iter().cloned().collect::<Vec<_>>().join("\n"),
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;

    fn dummy_env() -> OsNotifyEnvironment {
        OsNotifyEnvironment {
            backend_label: "test-backend".to_string(),
            packaging_summary: "未バンドル実行（テスト）".to_string(),
            has_valid_app_bundle: false,
            detected_bundle_id: None,
            app_id_note: "test-note".to_string(),
        }
    }

    fn dummy_payload() -> OsNotificationPayload {
        OsNotificationPayload {
            title: "歯医者".to_string(),
            time_text: "10:00〜11:00（9:30 の知らせ）".to_string(),
        }
    }

    #[test]
    fn disabled_setting_skips_os_notification_without_calling_backend() {
        let env = dummy_env();
        let payload = dummy_payload();

        let outcome = deliver_os_notification(&payload, false, DeliveryMode::Real, &env);
        assert_eq!(outcome, DeliveryOutcome::SkippedDisabled);

        let mut state = OsNotifySpikeState::new(env);
        assert!(state.is_enabled(), "SPEC §5.9: 既定値はオンであるべき");
        state.toggle_enabled();
        assert!(!state.is_enabled());

        state.on_delivery_finished(&payload, true, &outcome);
        let snap = state.snapshot();
        assert_eq!(snap.skipped_count, 1);
        assert_eq!(snap.sent_count, 0);
        assert_eq!(snap.failed_count, 0);
        assert!(snap.last_status_text.contains("知らせの窓のみ表示"));
    }

    #[test]
    fn simulated_failure_is_logged_without_panicking_and_preserves_notice_window() {
        let env = dummy_env();
        let payload = dummy_payload();

        let outcome = deliver_os_notification(&payload, true, DeliveryMode::SimulateFailure, &env);
        match &outcome {
            DeliveryOutcome::Failed { reason, .. } => {
                assert!(reason.contains("模擬エラー"));
            }
            other => panic!("Failed を期待したが {other:?} だった"),
        }

        let mut state = OsNotifySpikeState::new(env);
        state.set_pending_message("送信中...");
        state.on_delivery_finished(&payload, true, &outcome);
        let snap = state.snapshot();
        assert_eq!(snap.failed_count, 1);
        assert!(snap.pending_message.is_empty());
        assert!(snap.last_status_text.contains("知らせの窓は表示しました"));
        assert!(snap.log_text.contains("失敗"));
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn unbundled_macos_returns_failed_safely_without_crashing() {
        let env = dummy_env();
        let payload = dummy_payload();
        let outcome = deliver_os_notification(&payload, true, DeliveryMode::Real, &env);
        match outcome {
            DeliveryOutcome::Failed { reason, .. } => {
                assert!(reason.contains(".app"));
            }
            other => panic!("未バンドル時は安全な Failed を期待したが {other:?} だった"),
        }
    }

    #[test]
    fn payload_rotates_and_log_truncates_at_max_limit() {
        let mut state = OsNotifySpikeState::new(dummy_env());
        let first = state.next_payload();
        let second = state.next_payload();
        let third = state.next_payload();
        let fourth = state.next_payload();

        assert_eq!(first.title, "歯医者");
        assert_eq!(second.title, "薬を飲む");
        assert_eq!(third.title, "役所に書類を出す");
        assert_eq!(fourth, first);

        for i in 1..=20 {
            state.record_log(&format!("テストログ {i}"));
        }
        let snap = state.snapshot();
        assert_eq!(snap.log_text.lines().count(), MAX_OS_NOTIFY_LOGS);
        assert!(snap.log_text.contains("テストログ 20"));
        assert!(!snap.log_text.contains("テストログ 1\n"));

        state.reset();
        let reset_snap = state.snapshot();
        assert!(reset_snap.enabled);
        assert_eq!(reset_snap.sent_count, 0);
        assert_eq!(reset_snap.skipped_count, 0);
        assert_eq!(reset_snap.failed_count, 0);
        assert_eq!(reset_snap.sample_title, "歯医者");
    }

    #[test]
    fn detect_environment_returns_non_empty_backend_and_packaging_info() {
        let env = OsNotifyEnvironment::detect();
        assert!(!env.backend_label.is_empty());
        assert!(!env.packaging_summary.is_empty());
        assert!(!env.app_id_note.is_empty());
    }
}
