//! Phase 0-10: パソコンの起動時に動かす（ログイン項目）技術確認モジュール。
//!
//! SPEC §5.9 / §5.12 / §9.5 の方針に基づき、以下を検証・実装する:
//! - 設定「パソコンを起動したら fuda を動かす」は既定オフ（起動時に自動で有効化しない）
//! - `auto-launch` 0.6.0 は非 Windows 依存の `dirs` -> `dirs-sys` -> `option-ext`（MPL-2.0）が
//!   ライセンス基準に反し、Windows パスの引用符処理・macOS エラー表現にも課題があるため採用せず、
//!   許可ライセンス（MIT / Apache-2.0 / Zlib 等）の範囲で OS 標準 API を直接呼び出す構成とする
//! - macOS: `LaunchAgent`（`~/Library/LaunchAgents/*.plist`）と `SMAppService`（macOS 13+ 公式）を切替比較
//! - Windows: `windows-sys` で `HKCU\SOFTWARE\Microsoft\Windows\CurrentVersion\Run`（クォート付き）と
//!   `Explorer\StartupApproved\Run` を直接読み書きする
//! - Linux: `$XDG_CONFIG_HOME/autostart/*.desktop` を標準ライブラリのみで読み書きする

use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::time::Instant;

/// 観測ログの最大保持件数
const MAX_LOGIN_ITEM_LOGS: usize = 14;

/// macOS LaunchAgent の Label 兼 plist ファイル名ベース（本番と衝突しないスパイク用識別子）
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub const SPIKE_LOGIN_ITEM_LABEL: &str = "io.github.silentmalachite.fuda-spike";

/// Windows `HKCU\SOFTWARE\Microsoft\Windows\CurrentVersion\Run` の値名
#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
pub const SPIKE_WINDOWS_RUN_VALUE: &str = "fuda-spike";

/// Linux XDG Autostart の `.desktop` ファイル名
#[cfg_attr(not(all(unix, not(target_os = "macos"))), allow(dead_code))]
pub const SPIKE_LINUX_DESKTOP_ID: &str = "fuda-spike.desktop";

/// 起動時自動起動の登録方式
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LoginItemMode {
    /// macOS では `LaunchAgent` plist、Windows では `HKCU\...\Run`、Linux では XDG Autostart
    Primary,
    /// macOS 13+ Apple 公式 `SMAppService.mainAppService()`（非 macOS では `Primary` と同義扱い）
    MacosSmAppService,
}

impl LoginItemMode {
    /// UI（Slint）側のインデックスから変換する
    pub fn from_index(index: i32) -> Option<Self> {
        match index {
            0 => Some(Self::Primary),
            1 => {
                if cfg!(target_os = "macos") {
                    Some(Self::MacosSmAppService)
                } else {
                    None
                }
            }
            _ => None,
        }
    }

    /// UI（Slint）側へ渡すインデックスへ変換する
    pub const fn to_index(self) -> i32 {
        match self {
            Self::Primary => 0,
            Self::MacosSmAppService => 1,
        }
    }

    /// 現在の OS で方式切り替えボタンを表示すべきかどうか
    pub const fn supports_mode_switch() -> bool {
        cfg!(target_os = "macos")
    }
}

/// OS 側の登録状態
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LoginItemStatus {
    /// 登録済みで有効
    Enabled,
    /// 未登録（オフ）
    Disabled,
    /// 登録はされているが、OS の設定（macOS ログイン項目 / Windows タスクマネージャー等）で承認待ち・無効化中
    RequiresApproval,
    /// サービスやバイナリが見つからない（macOS 非バンドル時の `SMAppServiceStatusNotFound` 等）
    NotFound,
    /// 予期しない状態値
    Unknown(String),
}

impl LoginItemStatus {
    /// 有効状態とみなせるかどうか
    pub const fn is_enabled(&self) -> bool {
        matches!(self, Self::Enabled)
    }

    /// 画面表示用の日本語ラベルを返す
    pub fn display_label(&self) -> String {
        match self {
            Self::Enabled => "オン（パソコンの起動時に動かす）".to_string(),
            Self::Disabled => "オフ（未登録・既定値）".to_string(),
            Self::RequiresApproval => {
                if cfg!(target_os = "macos") {
                    "承認待ち（システム設定 > 一般 > ログイン項目と機能拡張 で許可が必要）"
                        .to_string()
                } else {
                    "無効化中（Windows のスタートアップ設定でオフにされています）".to_string()
                }
            }
            Self::NotFound => {
                "対象が見つかりません（.app バンドル＋コード署名が必要です）".to_string()
            }
            Self::Unknown(raw) => format!("不明な状態（{raw}）"),
        }
    }
}

/// 実行する操作種別
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LoginItemOperation {
    /// OS の現在状態を読み直す（読み取り専用）
    Refresh,
    /// 自動起動をオンにする
    Enable,
    /// 自動起動をオフにする
    Disable,
    /// 登録物を完全に消去して既定のオフ状態へ戻す
    Cleanup,
    /// 失敗時フォールバック検証のための模擬エラー
    SimulateFailure,
}

impl LoginItemOperation {
    /// ログや結果文言用の操作名
    pub const fn label(self) -> &'static str {
        match self {
            Self::Refresh => "状態の確認",
            Self::Enable => "オンにする",
            Self::Disable => "オフにする",
            Self::Cleanup => "登録を解除してきれいにする",
            Self::SimulateFailure => "失敗時フォールバック検証",
        }
    }
}

/// 実行中のバイナリパスから `.app` バンドルルート（`.../Foo.app`）を抽出する
pub fn resolve_macos_app_bundle_path(executable_path: &Path) -> Option<PathBuf> {
    let macos_dir = executable_path.parent()?;
    if macos_dir.file_name()?.to_str()? != "MacOS" {
        return None;
    }
    let contents_dir = macos_dir.parent()?;
    if contents_dir.file_name()?.to_str()? != "Contents" {
        return None;
    }
    let app_dir = contents_dir.parent()?;
    let name = app_dir.file_name()?.to_str()?;
    if name.ends_with(".app") {
        Some(app_dir.to_path_buf())
    } else {
        None
    }
}

/// XML 文字列内の特殊文字をエスケープする
pub fn escape_xml(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for ch in input.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            _ => out.push(ch),
        }
    }
    out
}

/// macOS `~/Library/LaunchAgents/<label>.plist` 用の XML を生成する
pub fn build_launch_agent_plist(
    label: &str,
    executable_path: &Path,
    bundle_id: Option<&str>,
) -> String {
    let escaped_label = escape_xml(label);
    let escaped_exe = escape_xml(&executable_path.to_string_lossy());
    let bundle_block = match bundle_id.map(str::trim).filter(|id| !id.is_empty()) {
        Some(id) => {
            let escaped_id = escape_xml(id);
            format!(
                "  <key>AssociatedBundleIdentifiers</key>\n  <array>\n    <string>{escaped_id}</string>\n  </array>\n"
            )
        }
        None => String::new(),
    };

    format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n\
<!DOCTYPE plist PUBLIC \"-//Apple//DTD PLIST 1.0//EN\" \"http://www.apple.com/DTDs/PropertyList-1.0.dtd\">\n\
<plist version=\"1.0\">\n\
<dict>\n  \
  <key>Label</key>\n  \
  <string>{escaped_label}</string>\n\
{bundle_block}  \
  <key>ProgramArguments</key>\n  \
  <array>\n    \
    <string>{escaped_exe}</string>\n  \
  </array>\n  \
  <key>RunAtLoad</key>\n  \
  <true/>\n\
</dict>\n\
</plist>\n"
    )
}

/// Windows の `Run` レジストリ値用に実行パスを必ずダブルクォートで囲む
#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
pub fn format_windows_run_command(executable_path: &Path) -> String {
    let raw = executable_path.to_string_lossy().replace('"', "");
    format!("\"{raw}\"")
}

/// Windows の `StartupApproved\Run` バイナリ値から有効状態を判定する
///
/// 12 バイトのバイナリ値では、先頭バイトが偶数（例: `0x02` / `0x06`）かつ
/// 末尾 8 バイト（無効化時の FILETIME）がすべて `0` のとき有効とみなされる。
#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
pub fn is_windows_startup_approved(bytes: &[u8]) -> bool {
    if bytes.len() < 12 {
        return true;
    }
    let state_enabled = bytes[0].is_multiple_of(2);
    let timestamp_zero = bytes[bytes.len() - 8..].iter().all(|b| *b == 0);
    state_enabled && timestamp_zero
}

/// Linux XDG Autostart 用の `.desktop` ファイル内容を組み立てる
#[cfg_attr(not(all(unix, not(target_os = "macos"))), allow(dead_code))]
pub fn build_xdg_desktop_entry(app_name: &str, executable_path: &Path) -> String {
    let escaped_exec = executable_path
        .to_string_lossy()
        .replace('\\', "\\\\")
        .replace('"', "\\\"");
    format!(
        "[Desktop Entry]\n\
Type=Application\n\
Version=1.0\n\
Name={app_name}\n\
Exec=\"{escaped_exec}\"\n\
Terminal=false\n\
X-GNOME-Autostart-enabled=true\n"
    )
}

/// 実行環境の検出情報
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LoginItemEnvironment {
    /// 現在の方式を表すバックエンド名
    pub backend_label: String,
    /// 実行形態（`.app` バンドル内／未バンドル／Win32 等）の要約
    pub packaging_summary: String,
    /// `.app` バンドルとして実行されているか（非 macOS では true 扱い）
    pub has_valid_app_bundle: bool,
    /// 実行バイナリの絶対パス
    pub executable_path: PathBuf,
    /// macOS で `.app` バンドル内にいる場合の `.app` パス
    pub app_bundle_path: Option<PathBuf>,
    /// macOS `CFBundleIdentifier`
    pub detected_bundle_id: Option<String>,
    /// 登録先の補足説明
    pub registration_target_note: String,
    /// 現在の方式
    pub mode: LoginItemMode,
    /// 方式切り替えUIを出せるか
    pub supports_mode_switch: bool,
}

impl LoginItemEnvironment {
    /// 指定した方式で現在の実行環境を検出する
    pub fn detect(mode: LoginItemMode) -> Self {
        let executable_path = std::env::current_exe().unwrap_or_else(|_| PathBuf::from("取得不可"));

        #[cfg(target_os = "macos")]
        {
            let (bundle_id, bundle_path) = macos_login::detect_bundle();
            let app_bundle_path = resolve_macos_app_bundle_path(&executable_path);
            let is_app_bundle = bundle_path.ends_with(".app") && app_bundle_path.is_some();
            let has_valid_app_bundle = bundle_id.is_some() && is_app_bundle;

            let packaging_summary = match (&bundle_id, is_app_bundle) {
                (Some(id), true) => {
                    format!(
                        ".app バンドル内（CFBundleIdentifier: {id} / 実行ファイル: {}）",
                        executable_path.display()
                    )
                }
                (Some(id), false) => {
                    format!(
                        "非 .app 実行（CFBundleIdentifier: {id} / 実行ファイル: {}）",
                        executable_path.display()
                    )
                }
                (None, _) => {
                    format!(
                        "未バンドル実行（CFBundleIdentifier: なし / 実行ファイル: {}）",
                        executable_path.display()
                    )
                }
            };

            let plist_path = macos_launch_agent_plist_path()
                .map(|p| p.display().to_string())
                .unwrap_or_else(|err| format!("取得不可（{err}）"));

            let (backend_label, registration_target_note) = match mode {
                LoginItemMode::Primary => (
                    "macOS / LaunchAgent (~/Library/LaunchAgents/*.plist)".to_string(),
                    format!(
                        "登録先: {plist_path}（未バンドルでも動作。macOS 13+ ではログイン項目に開発元表示あり）"
                    ),
                ),
                LoginItemMode::MacosSmAppService => (
                    "macOS / Apple SMAppService (objc2-service-management)".to_string(),
                    if has_valid_app_bundle {
                        "登録先: SMAppService.mainAppService()（.app バンドル内。アドホック署名でも挙動を確認できます）"
                            .to_string()
                    } else {
                        "登録先: SMAppService.mainAppService()（.app バンドル＋コード署名必須。未バンドルでは失敗を安全に観測します）"
                            .to_string()
                    },
                ),
            };

            Self {
                backend_label,
                packaging_summary,
                has_valid_app_bundle,
                executable_path,
                app_bundle_path,
                detected_bundle_id: bundle_id,
                registration_target_note,
                mode,
                supports_mode_switch: LoginItemMode::supports_mode_switch(),
            }
        }

        #[cfg(target_os = "windows")]
        {
            let _ = mode;
            Self {
                backend_label: "Windows / windows-sys (HKCU\\...\\Run 直接操作)".to_string(),
                packaging_summary: format!("Win32 実行ファイル（{}）", executable_path.display()),
                has_valid_app_bundle: true,
                executable_path,
                app_bundle_path: None,
                detected_bundle_id: None,
                registration_target_note: format!(
                    "登録先: HKEY_CURRENT_USER\\SOFTWARE\\Microsoft\\Windows\\CurrentVersion\\Run（値名: {SPIKE_WINDOWS_RUN_VALUE}、管理者権限不要・パス二重引用符付き）"
                ),
                mode: LoginItemMode::Primary,
                supports_mode_switch: false,
            }
        }

        #[cfg(all(unix, not(target_os = "macos")))]
        {
            let _ = mode;
            let desktop_path = linux_autostart_file_path()
                .map(|p| p.display().to_string())
                .unwrap_or_else(|err| format!("取得不可（{err}）"));
            Self {
                backend_label: "Linux / XDG Autostart (~/.config/autostart/*.desktop)".to_string(),
                packaging_summary: format!("Unix 実行ファイル（{}）", executable_path.display()),
                has_valid_app_bundle: true,
                executable_path,
                app_bundle_path: None,
                detected_bundle_id: None,
                registration_target_note: format!("登録先: {desktop_path}"),
                mode: LoginItemMode::Primary,
                supports_mode_switch: false,
            }
        }
    }
}

/// バックエンド実行結果
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LoginItemOutcome {
    Succeeded {
        operation: LoginItemOperation,
        status: LoginItemStatus,
        elapsed_ms: u128,
        detail: String,
        artifact_preview: String,
    },
    Failed {
        operation: LoginItemOperation,
        elapsed_ms: u128,
        reason: String,
    },
}

/// テスト時に実 OS 環境を汚さず差し替えるためのバックエンドトレイト
pub trait LoginItemBackend {
    fn status(&self) -> Result<LoginItemStatus, String>;
    fn enable(&self) -> Result<String, String>;
    fn disable(&self) -> Result<String, String>;
    fn inspect_artifact(&self) -> String;
}

/// `LoginItemBackend` に対して 1 回の操作を実行し、変更系では必ず `status()` を再照会する
pub fn execute_login_item_operation(
    backend: &dyn LoginItemBackend,
    operation: LoginItemOperation,
) -> LoginItemOutcome {
    let started = Instant::now();

    if operation == LoginItemOperation::SimulateFailure {
        return LoginItemOutcome::Failed {
            operation,
            elapsed_ms: started.elapsed().as_millis(),
            reason:
                "模擬エラー: ログイン項目の登録に失敗しました（既存データや画面操作は止まりません）"
                    .to_string(),
        };
    }

    let action_note = match operation {
        LoginItemOperation::Refresh => String::new(),
        LoginItemOperation::Enable => match backend.enable() {
            Ok(note) => note,
            Err(reason) => {
                return LoginItemOutcome::Failed {
                    operation,
                    elapsed_ms: started.elapsed().as_millis(),
                    reason,
                };
            }
        },
        LoginItemOperation::Disable | LoginItemOperation::Cleanup => match backend.disable() {
            Ok(note) => note,
            Err(reason) => {
                return LoginItemOutcome::Failed {
                    operation,
                    elapsed_ms: started.elapsed().as_millis(),
                    reason,
                };
            }
        },
        LoginItemOperation::SimulateFailure => unreachable!(),
    };

    match backend.status() {
        Ok(status) => {
            let artifact_preview = backend.inspect_artifact();
            let detail = match operation {
                LoginItemOperation::Refresh => {
                    format!("状態を確認しました: {}", status.display_label())
                }
                LoginItemOperation::Enable => {
                    if status.is_enabled() {
                        format!("{action_note}（再照会: 有効を確認）")
                    } else {
                        format!("{action_note}（再照会: {}）", status.display_label())
                    }
                }
                LoginItemOperation::Disable | LoginItemOperation::Cleanup => {
                    if !status.is_enabled() {
                        format!("{action_note}（再照会: 未登録を確認）")
                    } else {
                        format!("{action_note}（再照会: {}）", status.display_label())
                    }
                }
                LoginItemOperation::SimulateFailure => unreachable!(),
            };
            LoginItemOutcome::Succeeded {
                operation,
                status,
                elapsed_ms: started.elapsed().as_millis(),
                detail,
                artifact_preview,
            }
        }
        Err(reason) => LoginItemOutcome::Failed {
            operation,
            elapsed_ms: started.elapsed().as_millis(),
            reason,
        },
    }
}

/// 実 OS バックエンド実装
pub struct PlatformLoginItemBackend {
    env: LoginItemEnvironment,
}

impl PlatformLoginItemBackend {
    pub fn new(env: LoginItemEnvironment) -> Self {
        Self { env }
    }
}

impl LoginItemBackend for PlatformLoginItemBackend {
    fn status(&self) -> Result<LoginItemStatus, String> {
        #[cfg(target_os = "macos")]
        {
            match self.env.mode {
                LoginItemMode::Primary => macos_launch_agent_status(),
                LoginItemMode::MacosSmAppService => macos_login::sm_app_service_status(&self.env),
            }
        }

        #[cfg(target_os = "windows")]
        {
            windows_reg::status()
        }

        #[cfg(all(unix, not(target_os = "macos")))]
        {
            linux_xdg_status()
        }
    }

    fn enable(&self) -> Result<String, String> {
        #[cfg(target_os = "macos")]
        {
            match self.env.mode {
                LoginItemMode::Primary => macos_launch_agent_enable(&self.env),
                LoginItemMode::MacosSmAppService => macos_login::sm_app_service_enable(&self.env),
            }
        }

        #[cfg(target_os = "windows")]
        {
            windows_reg::enable(&self.env.executable_path)
        }

        #[cfg(all(unix, not(target_os = "macos")))]
        {
            linux_xdg_enable(&self.env.executable_path)
        }
    }

    fn disable(&self) -> Result<String, String> {
        #[cfg(target_os = "macos")]
        {
            match self.env.mode {
                LoginItemMode::Primary => macos_launch_agent_disable(),
                LoginItemMode::MacosSmAppService => macos_login::sm_app_service_disable(&self.env),
            }
        }

        #[cfg(target_os = "windows")]
        {
            windows_reg::disable()
        }

        #[cfg(all(unix, not(target_os = "macos")))]
        {
            linux_xdg_disable()
        }
    }

    fn inspect_artifact(&self) -> String {
        #[cfg(target_os = "macos")]
        {
            match self.env.mode {
                LoginItemMode::Primary => macos_launch_agent_inspect(),
                LoginItemMode::MacosSmAppService => macos_login::sm_app_service_inspect(&self.env),
            }
        }

        #[cfg(target_os = "windows")]
        {
            windows_reg::inspect()
        }

        #[cfg(all(unix, not(target_os = "macos")))]
        {
            linux_xdg_inspect()
        }
    }
}

/// macOS LaunchAgent の plist パスを解決する
#[cfg(target_os = "macos")]
fn macos_launch_agent_plist_path() -> Result<PathBuf, String> {
    let home = std::env::var_os("HOME")
        .map(PathBuf::from)
        .filter(|p| !p.as_os_str().is_empty())
        .ok_or_else(|| "HOME 環境変数を取得できませんでした".to_string())?;
    Ok(home
        .join("Library")
        .join("LaunchAgents")
        .join(format!("{SPIKE_LOGIN_ITEM_LABEL}.plist")))
}

#[cfg(target_os = "macos")]
fn macos_launch_agent_status() -> Result<LoginItemStatus, String> {
    let path = macos_launch_agent_plist_path()?;
    if path.exists() {
        Ok(LoginItemStatus::Enabled)
    } else {
        Ok(LoginItemStatus::Disabled)
    }
}

#[cfg(target_os = "macos")]
fn macos_launch_agent_enable(env: &LoginItemEnvironment) -> Result<String, String> {
    if !env.executable_path.is_absolute() || !env.executable_path.exists() {
        return Err(format!(
            "実行バイナリが見つかりません: {}",
            env.executable_path.display()
        ));
    }
    let path = macos_launch_agent_plist_path()?;
    let Some(dir) = path.parent() else {
        return Err("LaunchAgents ディレクトリの親パスを解決できませんでした".to_string());
    };
    std::fs::create_dir_all(dir).map_err(|err| {
        format!(
            "LaunchAgents ディレクトリ作成に失敗 ({}): {err}",
            dir.display()
        )
    })?;

    let plist = build_launch_agent_plist(
        SPIKE_LOGIN_ITEM_LABEL,
        &env.executable_path,
        env.detected_bundle_id.as_deref(),
    );
    std::fs::write(&path, plist.as_bytes())
        .map_err(|err| format!("plist の書き込みに失敗 ({}): {err}", path.display()))?;

    Ok(format!(
        "LaunchAgent plist を作成しました: {}",
        path.display()
    ))
}

#[cfg(target_os = "macos")]
fn macos_launch_agent_disable() -> Result<String, String> {
    let path = macos_launch_agent_plist_path()?;
    if path.exists() {
        std::fs::remove_file(&path)
            .map_err(|err| format!("plist の削除に失敗 ({}): {err}", path.display()))?;
        Ok(format!(
            "LaunchAgent plist を削除しました: {}",
            path.display()
        ))
    } else {
        Ok("LaunchAgent plist はすでに存在しません".to_string())
    }
}

#[cfg(target_os = "macos")]
fn macos_launch_agent_inspect() -> String {
    match macos_launch_agent_plist_path() {
        Ok(path) => {
            if !path.exists() {
                return format!("未登録（{} は存在しません）", path.display());
            }
            match std::fs::read_to_string(&path) {
                Ok(content) => format!("ファイル: {}\n{}", path.display(), content.trim_end()),
                Err(err) => format!("ファイル {} の読込に失敗: {err}", path.display()),
            }
        }
        Err(err) => format!("plist パス解決に失敗: {err}"),
    }
}

/// macOS 向け Apple 公式 `NSBundle` / `SMAppService` 実装
#[cfg(target_os = "macos")]
mod macos_login {
    use objc2_foundation::NSBundle;
    use objc2_service_management::{SMAppService, SMAppServiceStatus};

    use super::{LoginItemEnvironment, LoginItemStatus};

    /// `NSBundle::mainBundle()` からバンドル情報を安全に取得する
    pub fn detect_bundle() -> (Option<String>, String) {
        let main_bundle = NSBundle::mainBundle();
        let bundle_id = main_bundle.bundleIdentifier().map(|s| s.to_string());
        let bundle_path = main_bundle.bundlePath().to_string();
        (bundle_id, bundle_path)
    }

    fn map_sm_status(status: SMAppServiceStatus) -> LoginItemStatus {
        match status {
            SMAppServiceStatus::NotRegistered => LoginItemStatus::Disabled,
            SMAppServiceStatus::Enabled => LoginItemStatus::Enabled,
            SMAppServiceStatus::RequiresApproval => LoginItemStatus::RequiresApproval,
            SMAppServiceStatus::NotFound => LoginItemStatus::NotFound,
            other => LoginItemStatus::Unknown(format!("SMAppServiceStatus({})", other.0)),
        }
    }

    pub fn sm_app_service_status(_env: &LoginItemEnvironment) -> Result<LoginItemStatus, String> {
        // SAFETY: macOS 13+ のメインスレッドまたはバックグラウンドスレッドから安全に取得可能
        let service = unsafe { SMAppService::mainAppService() };
        let status = unsafe { service.status() };
        Ok(map_sm_status(status))
    }

    pub fn sm_app_service_enable(env: &LoginItemEnvironment) -> Result<String, String> {
        if !env.has_valid_app_bundle {
            return Err(
                "未バンドル実行のため SMAppService.mainAppService() へ登録できません（.app バンドル＋コード署名が必要。./spike/fuda-spike/run-as-macos-app.sh で確認できます）"
                    .to_string(),
            );
        }

        // SAFETY: .app バンドル内であることを確認済み
        let service = unsafe { SMAppService::mainAppService() };
        let current = unsafe { service.status() };
        if current == SMAppServiceStatus::Enabled {
            return Ok("SMAppService はすでに有効です".to_string());
        }

        match unsafe { service.registerAndReturnError() } {
            Ok(()) => Ok("SMAppService.mainAppService().register() が成功しました".to_string()),
            Err(err) => {
                let code = err.code();
                let domain = err.domain().to_string();
                let desc = err.localizedDescription().to_string();
                Err(format!(
                    "SMAppService 登録失敗 (domain={domain}, code={code}): {desc}"
                ))
            }
        }
    }

    pub fn sm_app_service_disable(env: &LoginItemEnvironment) -> Result<String, String> {
        if !env.has_valid_app_bundle {
            return Ok("未バンドル実行のため SMAppService の解除対象はありません".to_string());
        }

        let service = unsafe { SMAppService::mainAppService() };
        let current = unsafe { service.status() };
        if matches!(
            current,
            SMAppServiceStatus::NotRegistered | SMAppServiceStatus::NotFound
        ) {
            return Ok("SMAppService はすでに未登録です".to_string());
        }

        match unsafe { service.unregisterAndReturnError() } {
            Ok(()) => Ok("SMAppService.mainAppService().unregister() が成功しました".to_string()),
            Err(err) => {
                let code = err.code();
                let domain = err.domain().to_string();
                let desc = err.localizedDescription().to_string();
                Err(format!(
                    "SMAppService 解除失敗 (domain={domain}, code={code}): {desc}"
                ))
            }
        }
    }

    pub fn sm_app_service_inspect(env: &LoginItemEnvironment) -> String {
        let service = unsafe { SMAppService::mainAppService() };
        let status = unsafe { service.status() };
        let mapped = map_sm_status(status);
        let bundle_note = env
            .app_bundle_path
            .as_ref()
            .map(|p| p.display().to_string())
            .unwrap_or_else(|| "なし（未バンドル）".to_string());
        format!(
            "SMAppService.mainAppService().status() = {} (raw={})\n.app バンドル: {bundle_note}",
            mapped.display_label(),
            status.0
        )
    }
}

/// Windows 向け: `windows-sys` で `HKCU\...\Run` と `StartupApproved\Run` を直接操作する
#[cfg(target_os = "windows")]
mod windows_reg {
    use std::path::Path;
    use std::ptr::null_mut;

    use windows_sys::Win32::Foundation::{ERROR_FILE_NOT_FOUND, ERROR_SUCCESS};
    use windows_sys::Win32::System::Registry::{
        HKEY, HKEY_CURRENT_USER, KEY_READ, KEY_WRITE, REG_BINARY, REG_OPTION_NON_VOLATILE, REG_SZ,
        RegCloseKey, RegCreateKeyExW, RegDeleteValueW, RegOpenKeyExW, RegQueryValueExW,
        RegSetValueExW,
    };

    use super::{
        LoginItemStatus, SPIKE_WINDOWS_RUN_VALUE, format_windows_run_command,
        is_windows_startup_approved,
    };

    const RUN_SUBKEY: &str = r"SOFTWARE\Microsoft\Windows\CurrentVersion\Run";
    const STARTUP_APPROVED_SUBKEY: &str =
        r"SOFTWARE\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run";
    const STARTUP_APPROVED_ENABLED_BYTES: [u8; 12] = [
        0x02, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    ];

    fn to_wide_null(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(std::iter::once(0)).collect()
    }

    struct RegKeyGuard(HKEY);

    impl Drop for RegKeyGuard {
        fn drop(&mut self) {
            if !self.0.is_null() {
                unsafe {
                    RegCloseKey(self.0);
                }
            }
        }
    }

    fn query_run_value() -> Result<Option<String>, String> {
        let subkey = to_wide_null(RUN_SUBKEY);
        let value_name = to_wide_null(SPIKE_WINDOWS_RUN_VALUE);
        let mut hkey: HKEY = null_mut();

        let open_rc =
            unsafe { RegOpenKeyExW(HKEY_CURRENT_USER, subkey.as_ptr(), 0, KEY_READ, &mut hkey) };
        if open_rc == ERROR_FILE_NOT_FOUND {
            return Ok(None);
        }
        if open_rc != ERROR_SUCCESS {
            return Err(format!("HKCU Run キーを開けませんでした (win32={open_rc})"));
        }
        let _guard = RegKeyGuard(hkey);

        let mut reg_type: u32 = 0;
        let mut byte_len: u32 = 0;
        let size_rc = unsafe {
            RegQueryValueExW(
                hkey,
                value_name.as_ptr(),
                std::ptr::null(),
                &mut reg_type,
                null_mut(),
                &mut byte_len,
            )
        };
        if size_rc == ERROR_FILE_NOT_FOUND {
            return Ok(None);
        }
        if size_rc != ERROR_SUCCESS {
            return Err(format!(
                "HKCU Run 値のサイズ取得に失敗しました (win32={size_rc})"
            ));
        }

        let mut buf = vec![0u8; usize::try_from(byte_len).unwrap_or(0)];
        let read_rc = unsafe {
            RegQueryValueExW(
                hkey,
                value_name.as_ptr(),
                std::ptr::null(),
                &mut reg_type,
                buf.as_mut_ptr(),
                &mut byte_len,
            )
        };
        if read_rc != ERROR_SUCCESS {
            return Err(format!("HKCU Run 値の読込に失敗しました (win32={read_rc})"));
        }

        let utf16: Vec<u16> = buf
            .chunks_exact(2)
            .map(|c| u16::from_le_bytes([c[0], c[1]]))
            .take_while(|&ch| ch != 0)
            .collect();
        Ok(Some(String::from_utf16_lossy(&utf16)))
    }

    fn query_startup_approved() -> Result<Option<Vec<u8>>, String> {
        let subkey = to_wide_null(STARTUP_APPROVED_SUBKEY);
        let value_name = to_wide_null(SPIKE_WINDOWS_RUN_VALUE);
        let mut hkey: HKEY = null_mut();

        let open_rc =
            unsafe { RegOpenKeyExW(HKEY_CURRENT_USER, subkey.as_ptr(), 0, KEY_READ, &mut hkey) };
        if open_rc == ERROR_FILE_NOT_FOUND {
            return Ok(None);
        }
        if open_rc != ERROR_SUCCESS {
            return Err(format!(
                "StartupApproved\\Run キーを開けませんでした (win32={open_rc})"
            ));
        }
        let _guard = RegKeyGuard(hkey);

        let mut reg_type: u32 = 0;
        let mut byte_len: u32 = 0;
        let size_rc = unsafe {
            RegQueryValueExW(
                hkey,
                value_name.as_ptr(),
                std::ptr::null(),
                &mut reg_type,
                null_mut(),
                &mut byte_len,
            )
        };
        if size_rc == ERROR_FILE_NOT_FOUND {
            return Ok(None);
        }
        if size_rc != ERROR_SUCCESS {
            return Err(format!(
                "StartupApproved 値のサイズ取得に失敗しました (win32={size_rc})"
            ));
        }

        let mut buf = vec![0u8; usize::try_from(byte_len).unwrap_or(0)];
        let read_rc = unsafe {
            RegQueryValueExW(
                hkey,
                value_name.as_ptr(),
                std::ptr::null(),
                &mut reg_type,
                buf.as_mut_ptr(),
                &mut byte_len,
            )
        };
        if read_rc != ERROR_SUCCESS {
            return Err(format!(
                "StartupApproved 値の読込に失敗しました (win32={read_rc})"
            ));
        }
        Ok(Some(buf))
    }

    pub fn status() -> Result<LoginItemStatus, String> {
        let Some(_cmd) = query_run_value()? else {
            return Ok(LoginItemStatus::Disabled);
        };
        if let Some(bytes) = query_startup_approved()?
            && !is_windows_startup_approved(&bytes)
        {
            return Ok(LoginItemStatus::RequiresApproval);
        }
        Ok(LoginItemStatus::Enabled)
    }

    pub fn enable(executable_path: &Path) -> Result<String, String> {
        if !executable_path.is_absolute() || !executable_path.exists() {
            return Err(format!(
                "実行バイナリが見つかりません: {}",
                executable_path.display()
            ));
        }

        let command = format_windows_run_command(executable_path);
        let subkey = to_wide_null(RUN_SUBKEY);
        let value_name = to_wide_null(SPIKE_WINDOWS_RUN_VALUE);
        let data_wide = to_wide_null(&command);
        let data_bytes: &[u8] = unsafe {
            std::slice::from_raw_parts(
                data_wide.as_ptr().cast::<u8>(),
                data_wide.len().saturating_mul(2),
            )
        };
        let cb_data = u32::try_from(data_bytes.len())
            .map_err(|_| "レジストリ値サイズが上限を超えました".to_string())?;

        let mut hkey: HKEY = null_mut();
        let create_rc = unsafe {
            RegCreateKeyExW(
                HKEY_CURRENT_USER,
                subkey.as_ptr(),
                0,
                std::ptr::null(),
                REG_OPTION_NON_VOLATILE,
                KEY_WRITE,
                std::ptr::null(),
                &mut hkey,
                null_mut(),
            )
        };
        if create_rc != ERROR_SUCCESS {
            return Err(format!(
                "HKCU Run キーの作成/開錠に失敗しました (win32={create_rc})"
            ));
        }
        let _guard = RegKeyGuard(hkey);

        let set_rc = unsafe {
            RegSetValueExW(
                hkey,
                value_name.as_ptr(),
                0,
                REG_SZ,
                data_bytes.as_ptr(),
                cb_data,
            )
        };
        if set_rc != ERROR_SUCCESS {
            return Err(format!(
                "HKCU Run 値の書き込みに失敗しました (win32={set_rc})"
            ));
        }

        // StartupApproved\Run が存在する環境ではタスクマネージャー側の無効化状態もリセットする
        let approved_subkey = to_wide_null(STARTUP_APPROVED_SUBKEY);
        let mut approved_hkey: HKEY = null_mut();
        let approved_rc = unsafe {
            RegOpenKeyExW(
                HKEY_CURRENT_USER,
                approved_subkey.as_ptr(),
                0,
                KEY_WRITE,
                &mut approved_hkey,
            )
        };
        if approved_rc == ERROR_SUCCESS {
            let _approved_guard = RegKeyGuard(approved_hkey);
            let approved_len = u32::try_from(STARTUP_APPROVED_ENABLED_BYTES.len()).unwrap_or(12);
            let set_approved_rc = unsafe {
                RegSetValueExW(
                    approved_hkey,
                    value_name.as_ptr(),
                    0,
                    REG_BINARY,
                    STARTUP_APPROVED_ENABLED_BYTES.as_ptr(),
                    approved_len,
                )
            };
            if set_approved_rc != ERROR_SUCCESS {
                return Err(format!(
                    "StartupApproved\\Run の更新に失敗しました (win32={set_approved_rc})"
                ));
            }
        }

        Ok(format!(
            "HKCU\\{RUN_SUBKEY}\\{SPIKE_WINDOWS_RUN_VALUE} = {command}"
        ))
    }

    pub fn disable() -> Result<String, String> {
        let subkey = to_wide_null(RUN_SUBKEY);
        let value_name = to_wide_null(SPIKE_WINDOWS_RUN_VALUE);
        let mut hkey: HKEY = null_mut();

        let open_rc =
            unsafe { RegOpenKeyExW(HKEY_CURRENT_USER, subkey.as_ptr(), 0, KEY_WRITE, &mut hkey) };
        if open_rc == ERROR_FILE_NOT_FOUND {
            return Ok("HKCU Run キーは存在しません".to_string());
        }
        if open_rc != ERROR_SUCCESS {
            return Err(format!(
                "HKCU Run キーの削除用オープンに失敗しました (win32={open_rc})"
            ));
        }
        let _guard = RegKeyGuard(hkey);

        let del_rc = unsafe { RegDeleteValueW(hkey, value_name.as_ptr()) };
        if del_rc == ERROR_FILE_NOT_FOUND {
            return Ok("HKCU Run の値はすでに削除されています".to_string());
        }
        if del_rc != ERROR_SUCCESS {
            return Err(format!("HKCU Run 値の削除に失敗しました (win32={del_rc})"));
        }

        Ok(format!(
            "HKCU\\{RUN_SUBKEY}\\{SPIKE_WINDOWS_RUN_VALUE} を削除しました"
        ))
    }

    pub fn inspect() -> String {
        match query_run_value() {
            Ok(Some(val)) => format!("HKCU\\{RUN_SUBKEY}\\{SPIKE_WINDOWS_RUN_VALUE} = {val}"),
            Ok(None) => format!("未登録（HKCU\\{RUN_SUBKEY}\\{SPIKE_WINDOWS_RUN_VALUE} なし）"),
            Err(err) => format!("レジストリ確認失敗: {err}"),
        }
    }
}

#[cfg(all(unix, not(target_os = "macos")))]
fn linux_autostart_file_path() -> Result<PathBuf, String> {
    let config_dir = if let Some(xdg) = std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
    {
        xdg
    } else if let Some(home) = std::env::var_os("HOME")
        .map(PathBuf::from)
        .filter(|p| !p.as_os_str().is_empty())
    {
        home.join(".config")
    } else {
        return Err("XDG_CONFIG_HOME / HOME 環境変数を取得できませんでした".to_string());
    };
    Ok(config_dir.join("autostart").join(SPIKE_LINUX_DESKTOP_ID))
}

#[cfg(all(unix, not(target_os = "macos")))]
fn linux_xdg_status() -> Result<LoginItemStatus, String> {
    let path = linux_autostart_file_path()?;
    if path.exists() {
        Ok(LoginItemStatus::Enabled)
    } else {
        Ok(LoginItemStatus::Disabled)
    }
}

#[cfg(all(unix, not(target_os = "macos")))]
fn linux_xdg_enable(executable_path: &Path) -> Result<String, String> {
    if !executable_path.is_absolute() || !executable_path.exists() {
        return Err(format!(
            "実行バイナリが見つかりません: {}",
            executable_path.display()
        ));
    }
    let path = linux_autostart_file_path()?;
    let Some(dir) = path.parent() else {
        return Err("autostart ディレクトリの親パスを解決できませんでした".to_string());
    };
    std::fs::create_dir_all(dir).map_err(|err| {
        format!(
            "autostart ディレクトリ作成に失敗 ({}): {err}",
            dir.display()
        )
    })?;
    let entry = build_xdg_desktop_entry("fuda-spike", executable_path);
    std::fs::write(&path, entry.as_bytes())
        .map_err(|err| format!(".desktop の書き込みに失敗 ({}): {err}", path.display()))?;
    Ok(format!("XDG Autostart を作成しました: {}", path.display()))
}

#[cfg(all(unix, not(target_os = "macos")))]
fn linux_xdg_disable() -> Result<String, String> {
    let path = linux_autostart_file_path()?;
    if path.exists() {
        std::fs::remove_file(&path)
            .map_err(|err| format!(".desktop の削除に失敗 ({}): {err}", path.display()))?;
        Ok(format!("XDG Autostart を削除しました: {}", path.display()))
    } else {
        Ok("XDG Autostart ファイルはすでに存在しません".to_string())
    }
}

#[cfg(all(unix, not(target_os = "macos")))]
fn linux_xdg_inspect() -> String {
    match linux_autostart_file_path() {
        Ok(path) => {
            if !path.exists() {
                return format!("未登録（{} は存在しません）", path.display());
            }
            match std::fs::read_to_string(&path) {
                Ok(content) => format!("ファイル: {}\n{}", path.display(), content.trim_end()),
                Err(err) => format!("ファイル {} の読込に失敗: {err}", path.display()),
            }
        }
        Err(err) => format!("autostart パス解決に失敗: {err}"),
    }
}

/// Phase 0-10 UI へ渡す表示用スナップショット
#[derive(Debug, Clone)]
pub struct LoginItemViewSnapshot {
    pub mode_index: i32,
    pub supports_mode_switch: bool,
    pub backend_label: String,
    pub packaging_summary: String,
    pub registration_target_note: String,
    pub current_enabled: bool,
    pub status_label: String,
    pub artifact_preview: String,
    pub enable_success_count: i32,
    pub disable_success_count: i32,
    pub failed_count: i32,
    pub refresh_count: i32,
    pub last_status_text: String,
    pub pending_message: String,
    pub log_text: String,
}

/// Phase 0-10 の状態と観測ログを管理する構造体
#[derive(Debug)]
pub struct LoginItemSpikeState {
    seq: usize,
    env: LoginItemEnvironment,
    current_enabled: bool,
    status_label: String,
    artifact_preview: String,
    enable_success_count: i32,
    disable_success_count: i32,
    failed_count: i32,
    refresh_count: i32,
    last_status_text: String,
    pending_message: String,
    logs: VecDeque<String>,
}

impl LoginItemSpikeState {
    /// 実行環境を受け取って初期状態を作成する（SPEC §5.12: 起動時に動かす設定は既定オフ）
    pub fn new(env: LoginItemEnvironment) -> Self {
        let mut state = Self {
            seq: 0,
            current_enabled: false,
            status_label: LoginItemStatus::Disabled.display_label(),
            artifact_preview: "確認中...".to_string(),
            enable_success_count: 0,
            disable_success_count: 0,
            failed_count: 0,
            refresh_count: 0,
            last_status_text: "初期状態を確認しています...".to_string(),
            pending_message: String::new(),
            logs: VecDeque::new(),
            env,
        };
        state.record_log(&format!(
            "初期化完了（既定オフ前提・自動登録しません）: {} ／ {}",
            state.env.backend_label, state.env.packaging_summary
        ));
        state
    }

    /// 現在の環境情報への参照を返す
    pub fn environment(&self) -> &LoginItemEnvironment {
        &self.env
    }

    /// 現在の登録状態（オン／オフ）を返す
    pub fn is_enabled(&self) -> bool {
        self.current_enabled
    }

    /// 実行方式を切り替えて環境情報を再取得する
    pub fn set_mode(&mut self, mode: LoginItemMode) -> String {
        self.env = LoginItemEnvironment::detect(mode);
        self.record_log(&format!(
            "検証方式を切り替えました: {}",
            self.env.backend_label
        ))
    }

    /// 処理中メッセージを設定する
    pub fn set_pending_message(&mut self, message: impl Into<String>) {
        self.pending_message = message.into();
    }

    /// OS 操作の完了結果を状態とログへ反映する
    pub fn on_operation_finished(&mut self, outcome: &LoginItemOutcome) -> String {
        self.pending_message.clear();
        match outcome {
            LoginItemOutcome::Succeeded {
                operation,
                status,
                elapsed_ms,
                detail,
                artifact_preview,
            } => {
                self.current_enabled = status.is_enabled();
                self.status_label = status.display_label();
                self.artifact_preview = artifact_preview.clone();
                match operation {
                    LoginItemOperation::Refresh => {
                        self.refresh_count = self.refresh_count.saturating_add(1);
                    }
                    LoginItemOperation::Enable => {
                        self.enable_success_count = self.enable_success_count.saturating_add(1);
                    }
                    LoginItemOperation::Disable | LoginItemOperation::Cleanup => {
                        self.disable_success_count = self.disable_success_count.saturating_add(1);
                    }
                    LoginItemOperation::SimulateFailure => {}
                }
                self.last_status_text =
                    format!("{}（{elapsed_ms}ms）: {detail}", operation.label());
                self.record_log(&format!(
                    "[{}] 成功 ({elapsed_ms}ms) {detail}",
                    operation.label()
                ))
            }
            LoginItemOutcome::Failed {
                operation,
                elapsed_ms,
                reason,
            } => {
                self.failed_count = self.failed_count.saturating_add(1);
                self.last_status_text =
                    format!("{} 失敗（{elapsed_ms}ms）: {reason}", operation.label());
                self.record_log(&format!(
                    "[{}] 失敗 ({elapsed_ms}ms): {reason}",
                    operation.label()
                ))
            }
        }
    }

    /// ログを 1 行先頭へ追記する
    pub fn record_log(&mut self, message: &str) -> String {
        self.seq = self.seq.saturating_add(1);
        let line = format!("#{} [0-10] {message}", self.seq);
        self.logs.push_front(line.clone());
        self.logs.truncate(MAX_LOGIN_ITEM_LOGS);
        line
    }

    /// カウンタとログを初期化し、方式も既定へ戻す
    pub fn reset(&mut self) -> String {
        self.seq = 0;
        self.env = LoginItemEnvironment::detect(LoginItemMode::Primary);
        self.enable_success_count = 0;
        self.disable_success_count = 0;
        self.failed_count = 0;
        self.refresh_count = 0;
        self.last_status_text = "表示状態とカウンタを初期化しました".to_string();
        self.pending_message.clear();
        self.logs.clear();
        self.record_log("Phase 0-10 の状態を初期化しました（登録状態を再確認します）")
    }

    /// UI 反映用スナップショットを作成する
    pub fn snapshot(&self) -> LoginItemViewSnapshot {
        LoginItemViewSnapshot {
            mode_index: self.env.mode.to_index(),
            supports_mode_switch: self.env.supports_mode_switch,
            backend_label: self.env.backend_label.clone(),
            packaging_summary: self.env.packaging_summary.clone(),
            registration_target_note: self.env.registration_target_note.clone(),
            current_enabled: self.current_enabled,
            status_label: self.status_label.clone(),
            artifact_preview: self.artifact_preview.clone(),
            enable_success_count: self.enable_success_count,
            disable_success_count: self.disable_success_count,
            failed_count: self.failed_count,
            refresh_count: self.refresh_count,
            last_status_text: self.last_status_text.clone(),
            pending_message: self.pending_message.clone(),
            log_text: self.logs.iter().cloned().collect::<Vec<_>>().join("\n"),
        }
    }
}

/// CLI から実機での登録・確認・解除（クリーンアップ）サイクルを安全に自己検証する
pub fn run_cli_verification() -> anyhow::Result<()> {
    let modes: &[LoginItemMode] = if LoginItemMode::supports_mode_switch() {
        &[LoginItemMode::Primary, LoginItemMode::MacosSmAppService]
    } else {
        &[LoginItemMode::Primary]
    };

    println!("=== Phase 0-10 実機検証 (--check-login-item) ===");
    for &mode in modes {
        let env = LoginItemEnvironment::detect(mode);
        println!("\n--- 方式: {} ---", env.backend_label);
        println!("実行形態: {}", env.packaging_summary);
        println!("{}", env.registration_target_note);

        let backend = PlatformLoginItemBackend::new(env);
        let initial = execute_login_item_operation(&backend, LoginItemOperation::Refresh);
        match initial {
            LoginItemOutcome::Succeeded { status, .. } => {
                println!("初期状態: {}", status.display_label());
                if status.is_enabled() {
                    println!(
                        "すでに登録済みのため、既存設定を壊さないよう書き込み検証をスキップします。"
                    );
                    continue;
                }
            }
            LoginItemOutcome::Failed { reason, .. } => {
                println!("初期状態の確認に失敗: {reason}");
                continue;
            }
        }

        let enable_res = execute_login_item_operation(&backend, LoginItemOperation::Enable);
        match &enable_res {
            LoginItemOutcome::Succeeded {
                status,
                elapsed_ms,
                detail,
                artifact_preview,
                ..
            } => {
                println!("有効化 ({elapsed_ms}ms): {detail}");
                println!("有効化後の状態: {}", status.display_label());
                println!("登録物確認:\n{artifact_preview}");
            }
            LoginItemOutcome::Failed {
                elapsed_ms, reason, ..
            } => {
                println!("有効化に失敗 ({elapsed_ms}ms): {reason}");
            }
        }

        // 成否にかかわらず必ず解除クリーンアップを試行し、実機にゴミを残さない
        let cleanup_res = execute_login_item_operation(&backend, LoginItemOperation::Cleanup);
        match &cleanup_res {
            LoginItemOutcome::Succeeded {
                status,
                elapsed_ms,
                detail,
                artifact_preview,
                ..
            } => {
                println!("解除クリーンアップ ({elapsed_ms}ms): {detail}");
                println!("解除後の状態: {}", status.display_label());
                println!("解除後の確認: {artifact_preview}");
            }
            LoginItemOutcome::Failed {
                elapsed_ms, reason, ..
            } => {
                println!("解除クリーンアップに失敗 ({elapsed_ms}ms): {reason}");
            }
        }
    }
    println!("\n=== Phase 0-10 実機検証終了 ===");
    Ok(())
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use std::cell::{Cell, RefCell};

    use super::*;

    struct FakeBackend {
        enabled: Cell<bool>,
        status_override: RefCell<Option<LoginItemStatus>>,
        fail_next: Cell<bool>,
        enable_calls: Cell<usize>,
        disable_calls: Cell<usize>,
    }

    impl FakeBackend {
        fn new(initial_enabled: bool) -> Self {
            Self {
                enabled: Cell::new(initial_enabled),
                status_override: RefCell::new(None),
                fail_next: Cell::new(false),
                enable_calls: Cell::new(0),
                disable_calls: Cell::new(0),
            }
        }
    }

    impl LoginItemBackend for FakeBackend {
        fn status(&self) -> Result<LoginItemStatus, String> {
            if let Some(over) = self.status_override.borrow().clone() {
                return Ok(over);
            }
            if self.enabled.get() {
                Ok(LoginItemStatus::Enabled)
            } else {
                Ok(LoginItemStatus::Disabled)
            }
        }

        fn enable(&self) -> Result<String, String> {
            self.enable_calls.set(self.enable_calls.get() + 1);
            if self.fail_next.get() {
                return Err("書き込み権限がありません".to_string());
            }
            self.enabled.set(true);
            Ok("テスト登録完了".to_string())
        }

        fn disable(&self) -> Result<String, String> {
            self.disable_calls.set(self.disable_calls.get() + 1);
            if self.fail_next.get() {
                return Err("削除に失敗しました".to_string());
            }
            self.enabled.set(false);
            Ok("テスト解除完了".to_string())
        }

        fn inspect_artifact(&self) -> String {
            if self.enabled.get() {
                "登録あり（テスト用）".to_string()
            } else {
                "未登録（テスト用）".to_string()
            }
        }
    }

    fn dummy_env() -> LoginItemEnvironment {
        LoginItemEnvironment {
            backend_label: "test-backend".to_string(),
            packaging_summary: "テスト実行".to_string(),
            has_valid_app_bundle: false,
            executable_path: PathBuf::from("/tmp/fuda-spike"),
            app_bundle_path: None,
            detected_bundle_id: None,
            registration_target_note: "テスト登録先".to_string(),
            mode: LoginItemMode::Primary,
            supports_mode_switch: false,
        }
    }

    #[test]
    fn initial_state_is_disabled_and_never_auto_enables() {
        let backend = FakeBackend::new(false);
        let mut state = LoginItemSpikeState::new(dummy_env());
        assert!(!state.is_enabled(), "SPEC §5.12: 既定値はオフであるべき");

        let outcome = execute_login_item_operation(&backend, LoginItemOperation::Refresh);
        state.on_operation_finished(&outcome);

        assert_eq!(backend.enable_calls.get(), 0);
        assert_eq!(backend.disable_calls.get(), 0);
        let snap = state.snapshot();
        assert!(!snap.current_enabled);
        assert_eq!(snap.refresh_count, 1);
        assert_eq!(snap.enable_success_count, 0);
        assert!(snap.status_label.contains("オフ"));
    }

    #[test]
    fn enable_disable_cleanup_update_status_and_counters() {
        let backend = FakeBackend::new(false);
        let mut state = LoginItemSpikeState::new(dummy_env());

        let enable_out = execute_login_item_operation(&backend, LoginItemOperation::Enable);
        state.on_operation_finished(&enable_out);
        assert!(state.is_enabled());
        assert_eq!(state.snapshot().enable_success_count, 1);
        assert!(state.snapshot().artifact_preview.contains("登録あり"));

        let disable_out = execute_login_item_operation(&backend, LoginItemOperation::Disable);
        state.on_operation_finished(&disable_out);
        assert!(!state.is_enabled());
        assert_eq!(state.snapshot().disable_success_count, 1);

        let cleanup_out = execute_login_item_operation(&backend, LoginItemOperation::Cleanup);
        state.on_operation_finished(&cleanup_out);
        assert!(!state.is_enabled());
        assert_eq!(state.snapshot().disable_success_count, 2);
        assert!(state.snapshot().artifact_preview.contains("未登録"));
    }

    #[test]
    fn simulated_and_real_failures_are_recorded_without_panicking() {
        let backend = FakeBackend::new(false);
        let mut state = LoginItemSpikeState::new(dummy_env());
        state.set_pending_message("処理中...");

        let sim_out = execute_login_item_operation(&backend, LoginItemOperation::SimulateFailure);
        state.on_operation_finished(&sim_out);
        assert_eq!(backend.enable_calls.get(), 0);
        assert_eq!(state.snapshot().failed_count, 1);
        assert!(state.snapshot().pending_message.is_empty());
        assert!(state.snapshot().last_status_text.contains("失敗"));

        backend.fail_next.set(true);
        let err_out = execute_login_item_operation(&backend, LoginItemOperation::Enable);
        state.on_operation_finished(&err_out);
        assert_eq!(state.snapshot().failed_count, 2);
        assert!(state.snapshot().last_status_text.contains("書き込み権限"));
    }

    #[test]
    fn requires_approval_is_surfaced_as_disabled_with_clear_label() {
        let backend = FakeBackend::new(false);
        *backend.status_override.borrow_mut() = Some(LoginItemStatus::RequiresApproval);
        let mut state = LoginItemSpikeState::new(dummy_env());

        let out = execute_login_item_operation(&backend, LoginItemOperation::Refresh);
        state.on_operation_finished(&out);
        let snap = state.snapshot();
        assert!(!snap.current_enabled);
        assert!(
            snap.status_label.contains("承認待ち") || snap.status_label.contains("無効化中"),
            "unexpected label: {}",
            snap.status_label
        );
    }

    #[test]
    fn resolve_macos_app_bundle_path_extracts_dot_app_and_rejects_unbundled() {
        let bundled =
            Path::new("/Users/hiro/target/debug/fuda-spike.app/Contents/MacOS/fuda-spike");
        assert_eq!(
            resolve_macos_app_bundle_path(bundled),
            Some(PathBuf::from("/Users/hiro/target/debug/fuda-spike.app"))
        );

        let unbundled = Path::new("/Users/hiro/target/debug/fuda-spike");
        assert_eq!(resolve_macos_app_bundle_path(unbundled), None);

        let wrong_dir = Path::new("/Users/hiro/Foo.app/Contents/Resources/fuda-spike");
        assert_eq!(resolve_macos_app_bundle_path(wrong_dir), None);
    }

    #[test]
    fn build_launch_agent_plist_escapes_xml_and_handles_bundle_id() {
        let plist = build_launch_agent_plist(
            "io.github.silentmalachite.fuda-spike",
            Path::new("/Users/test & <dev>/fuda-spike.app/Contents/MacOS/fuda-spike"),
            Some("io.github.silentmalachite.fuda-spike"),
        );
        assert!(plist.contains("<key>Label</key>"));
        assert!(plist.contains("<string>io.github.silentmalachite.fuda-spike</string>"));
        assert!(plist.contains("<key>AssociatedBundleIdentifiers</key>"));
        assert!(
            plist
                .contains("/Users/test &amp; &lt;dev&gt;/fuda-spike.app/Contents/MacOS/fuda-spike")
        );
        assert!(plist.contains("  <key>ProgramArguments</key>\n  <array>"));
        assert!(plist.contains("  <key>RunAtLoad</key>\n  <true/>"));

        let unbundled_plist = build_launch_agent_plist(
            "io.github.silentmalachite.fuda-spike",
            Path::new("/tmp/fuda-spike"),
            None,
        );
        assert!(!unbundled_plist.contains("AssociatedBundleIdentifiers"));
    }

    #[test]
    fn windows_command_quoting_and_startup_approved_check_work() {
        assert_eq!(
            format_windows_run_command(Path::new(r"C:\Program Files\fuda\fuda.exe")),
            r#""C:\Program Files\fuda\fuda.exe""#
        );
        assert_eq!(
            format_windows_run_command(Path::new(r#"C:\bad"path\fuda.exe"#)),
            r#""C:\badpath\fuda.exe""#
        );

        assert!(is_windows_startup_approved(&[
            0x02, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0
        ]));
        assert!(!is_windows_startup_approved(&[
            0x03, 0, 0, 0, 1, 0, 0, 0, 0, 0, 0, 0
        ]));
        assert!(!is_windows_startup_approved(&[
            0x02, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1
        ]));
        assert!(is_windows_startup_approved(&[0x02, 0x00]));
    }

    #[test]
    fn build_xdg_desktop_entry_contains_exec_and_autostart_flag() {
        let desktop = build_xdg_desktop_entry("fuda-spike", Path::new("/opt/fuda/fuda-spike"));
        assert!(desktop.contains("[Desktop Entry]"));
        assert!(desktop.contains("Exec=\"/opt/fuda/fuda-spike\""));
        assert!(desktop.contains("X-GNOME-Autostart-enabled=true"));
    }

    #[test]
    fn log_truncates_at_max_limit_and_reset_clears_counters() {
        let mut state = LoginItemSpikeState::new(dummy_env());
        for i in 1..=20 {
            state.record_log(&format!("テストログ {i}"));
        }
        let snap = state.snapshot();
        assert_eq!(snap.log_text.lines().count(), MAX_LOGIN_ITEM_LOGS);
        assert!(snap.log_text.contains("テストログ 20"));
        assert!(!snap.log_text.contains("テストログ 1\n"));

        state.reset();
        let reset_snap = state.snapshot();
        assert_eq!(reset_snap.enable_success_count, 0);
        assert_eq!(reset_snap.disable_success_count, 0);
        assert_eq!(reset_snap.failed_count, 0);
        assert_eq!(reset_snap.refresh_count, 0);
    }

    #[test]
    fn detect_environment_returns_non_empty_info() {
        let env = LoginItemEnvironment::detect(LoginItemMode::Primary);
        assert!(!env.backend_label.is_empty());
        assert!(!env.packaging_summary.is_empty());
        assert!(!env.registration_target_note.is_empty());
    }
}
