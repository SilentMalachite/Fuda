use std::collections::VecDeque;
use std::fs::{File, OpenOptions, TryLockError};
use std::io::{Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use anyhow::Context;

const MAX_SI_LOGS: usize = 12;
const IPC_RETRY_COUNT: usize = 5;
const IPC_RETRY_INTERVAL: Duration = Duration::from_millis(100);
const IPC_IO_TIMEOUT: Duration = Duration::from_millis(500);

/// 既存プロセスへ送られる前面表示リクエスト
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ActivationRequest {
    pub sender_pid: Option<u32>,
}

/// 受信した IPC コマンド文字列を検証してパースする
pub fn parse_activation_command(raw: &str) -> Option<ActivationRequest> {
    let trimmed = raw.trim();
    if trimmed == "ACTIVATE" {
        return Some(ActivationRequest { sender_pid: None });
    }
    let rest = trimmed.strip_prefix("ACTIVATE ")?;
    let pid = rest.trim().parse::<u32>().ok()?;
    Some(ActivationRequest {
        sender_pid: Some(pid),
    })
}

/// Phase 0-8b スパイク用のアプリデータ保存先を解決する
pub fn resolve_spike_data_dir() -> PathBuf {
    if let Ok(custom) = std::env::var("FUDA_SPIKE_DATA_DIR") {
        let trimmed = custom.trim();
        if !trimmed.is_empty() {
            return PathBuf::from(trimmed);
        }
    }

    #[cfg(target_os = "macos")]
    if let Some(home) = std::env::var_os("HOME") {
        return PathBuf::from(home)
            .join("Library")
            .join("Application Support")
            .join("fuda-spike");
    }

    #[cfg(target_os = "windows")]
    if let Some(appdata) = std::env::var_os("APPDATA") {
        return PathBuf::from(appdata).join("fuda-spike");
    }

    #[cfg(all(unix, not(target_os = "macos")))]
    {
        if let Some(xdg) = std::env::var_os("XDG_DATA_HOME") {
            let p = PathBuf::from(xdg);
            if p.is_absolute() {
                return p.join("fuda-spike");
            }
        }
        if let Some(home) = std::env::var_os("HOME") {
            return PathBuf::from(home)
                .join(".local")
                .join("share")
                .join("fuda-spike");
        }
    }

    std::env::temp_dir().join("fuda-spike")
}

/// ロックファイル `fuda.lock` のパスを返す
pub fn lock_file_path(data_dir: &Path) -> PathBuf {
    data_dir.join("fuda.lock")
}

/// 文字列から安定した 64bit ハッシュ値（FNV-1a）を計算する
fn fnv1a_64(bytes: &[u8]) -> u64 {
    let mut hash = 0xcbf2_9ce4_8422_2325_u64;
    for &b in bytes {
        hash ^= u64::from(b);
        hash = hash.wrapping_mul(0x0100_0000_01b3);
    }
    hash
}

/// Unix ドメインソケット `fuda.ipc` のパスを決定する（104 バイト制限を超える環境では `/tmp` へ逃がす）
#[cfg(unix)]
pub fn resolve_ipc_socket_path(data_dir: &Path) -> PathBuf {
    let candidate = data_dir.join("fuda.ipc");
    // macOS の sockaddr_un.sun_path 上限（104 バイト）に収まらない場合のみ短縮パスを使う
    if candidate.as_os_str().len() < 100 {
        candidate
    } else {
        let hash = fnv1a_64(data_dir.to_string_lossy().as_bytes());
        PathBuf::from(format!("/tmp/fuda-spike-{hash:016x}.ipc"))
    }
}

/// Windows Named Pipe のローカルエンドポイント名を決定する
#[cfg(target_os = "windows")]
pub fn resolve_pipe_name(data_dir: &Path) -> String {
    let hash = fnv1a_64(data_dir.to_string_lossy().as_bytes());
    format!(r"\\.\pipe\fuda-spike-{hash:016x}")
}

/// OS ごとのローカル IPC エンドポイント文字列を返す
pub fn resolve_ipc_endpoint(data_dir: &Path) -> String {
    #[cfg(unix)]
    {
        resolve_ipc_socket_path(data_dir)
            .to_string_lossy()
            .into_owned()
    }
    #[cfg(target_os = "windows")]
    {
        resolve_pipe_name(data_dir)
    }
}

/// 二重起動ロック取得の結果
#[derive(Debug)]
pub enum AcquireOutcome {
    Primary(SingleInstanceLock),
    AlreadyRunning { notified: bool, detail: String },
}

/// DB を開く前に取得する単一インスタンス排他ロック（IPC サーバ起動前段階）
#[derive(Debug)]
pub struct SingleInstanceLock {
    _lock_file: File,
    lock_path: PathBuf,
    ipc_endpoint: String,
}

impl SingleInstanceLock {
    /// `fuda.lock` へ非ブロッキングの排他ロック（`File::try_lock`）を試行する
    pub fn acquire(data_dir: &Path) -> anyhow::Result<AcquireOutcome> {
        std::fs::create_dir_all(data_dir).with_context(|| {
            format!(
                "データディレクトリの作成に失敗しました: {}",
                data_dir.display()
            )
        })?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = std::fs::set_permissions(data_dir, std::fs::Permissions::from_mode(0o700));
        }

        let lock_path = lock_file_path(data_dir);
        let ipc_endpoint = resolve_ipc_endpoint(data_dir);

        let mut file = OpenOptions::new()
            .create(true)
            .read(true)
            .write(true)
            .truncate(false)
            .open(&lock_path)
            .with_context(|| {
                format!("ロックファイルを開けませんでした: {}", lock_path.display())
            })?;

        match file.try_lock() {
            Ok(()) => {
                // ロック取得に成功したので自プロセスの PID を記録する（失敗してもロック自体は有効）
                let _ = file.set_len(0);
                let _ = file.seek(SeekFrom::Start(0));
                let _ = writeln!(file, "{}", std::process::id());
                let _ = file.flush();
                Ok(AcquireOutcome::Primary(Self {
                    _lock_file: file,
                    lock_path,
                    ipc_endpoint,
                }))
            }
            Err(TryLockError::WouldBlock) => {
                let (notified, detail) = notify_existing_endpoint(&ipc_endpoint);
                Ok(AcquireOutcome::AlreadyRunning { notified, detail })
            }
            Err(TryLockError::Error(err)) => Err(err).with_context(|| {
                format!(
                    "ロックファイルの排他取得に失敗しました: {}",
                    lock_path.display()
                )
            }),
        }
    }

    /// ロックファイルのパスを返す
    pub fn lock_path(&self) -> &Path {
        &self.lock_path
    }

    /// ローカル IPC エンドポイントの文字列表現を返す
    pub fn ipc_endpoint(&self) -> &str {
        &self.ipc_endpoint
    }

    /// 既存プロセスの UI 準備後にローカル IPC サーバを起動し、終了まで保持するガードを返す
    pub fn start_ipc_server<F>(self, on_activate: F) -> anyhow::Result<SingleInstanceGuard>
    where
        F: Fn(ActivationRequest) + Send + 'static,
    {
        #[cfg(unix)]
        {
            unix_ipc::start_server(self, on_activate)
        }
        #[cfg(target_os = "windows")]
        {
            windows_ipc::start_server(self, on_activate)
        }
    }
}

/// 終了まで排他ロックとローカル IPC サーバを保持し、Drop 時に安全に停止・片付けを行うガード
#[derive(Debug)]
pub struct SingleInstanceGuard {
    _lock_file: File,
    ipc_endpoint: String,
    shutdown: Arc<AtomicBool>,
    server_thread: Option<JoinHandle<()>>,
}

impl Drop for SingleInstanceGuard {
    fn drop(&mut self) {
        self.shutdown.store(true, Ordering::Release);
        #[cfg(target_os = "windows")]
        {
            windows_ipc::wake_server(&self.ipc_endpoint);
        }
        if let Some(handle) = self.server_thread.take() {
            let _ = handle.join();
        }
        #[cfg(unix)]
        {
            let _ = std::fs::remove_file(&self.ipc_endpoint);
        }
    }
}

/// 指定したデータディレクトリで待ち受け中の既存プロセスへ前面表示リクエストを送信する
pub fn notify_existing_instance(data_dir: &Path) -> (bool, String) {
    let endpoint = resolve_ipc_endpoint(data_dir);
    notify_existing_endpoint(&endpoint)
}

/// リトライ付きで既存プロセスのローカル IPC へ `ACTIVATE <pid>` を送る
fn notify_existing_endpoint(endpoint: &str) -> (bool, String) {
    let mut last_err = String::new();
    for attempt in 1..=IPC_RETRY_COUNT {
        #[cfg(unix)]
        let res = unix_ipc::send_activate(Path::new(endpoint));
        #[cfg(target_os = "windows")]
        let res = windows_ipc::send_activate(endpoint);

        match res {
            Ok(()) => {
                return (
                    true,
                    format!(
                        "ローカル IPC（{endpoint}）で既存プロセスに前面表示を依頼しました（試行 {attempt} 回目）"
                    ),
                );
            }
            Err(err) => {
                last_err = err.to_string();
                if attempt < IPC_RETRY_COUNT {
                    thread::sleep(IPC_RETRY_INTERVAL);
                }
            }
        }
    }
    (
        false,
        format!(
            "既存プロセスのローカル IPC（{endpoint}）に応答がないため静かに終了します: {last_err}"
        ),
    )
}

#[cfg(unix)]
mod unix_ipc {
    use std::io::{Read, Write};
    use std::os::unix::fs::PermissionsExt;
    use std::os::unix::net::{UnixListener, UnixStream};
    use std::path::Path;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::thread;

    use anyhow::Context;

    use super::{
        ActivationRequest, IPC_IO_TIMEOUT, SingleInstanceGuard, SingleInstanceLock,
        parse_activation_command,
    };

    pub fn start_server<F>(
        lock: SingleInstanceLock,
        on_activate: F,
    ) -> anyhow::Result<SingleInstanceGuard>
    where
        F: Fn(ActivationRequest) + Send + 'static,
    {
        let ipc_path = Path::new(&lock.ipc_endpoint).to_path_buf();
        if ipc_path.exists() {
            let _ = std::fs::remove_file(&ipc_path);
        }

        let listener = UnixListener::bind(&ipc_path).with_context(|| {
            format!(
                "ローカル IPC ソケットを作成できませんでした: {}",
                ipc_path.display()
            )
        })?;
        // 同一ユーザーのみ接続できるよう権限を 0600 に限定し、Drop 時に connect なしで確実停止できるよう非ブロッキング化する
        let _ = std::fs::set_permissions(&ipc_path, std::fs::Permissions::from_mode(0o600));
        listener
            .set_nonblocking(true)
            .context("ローカル IPC ソケットの非ブロッキング設定に失敗しました")?;

        let shutdown = Arc::new(AtomicBool::new(false));
        let shutdown_flag = Arc::clone(&shutdown);
        let ipc_endpoint = lock.ipc_endpoint.clone();

        let handle = thread::Builder::new()
            .name("fuda-ipc-server".to_string())
            .spawn(move || {
                run_accept_loop(listener, shutdown_flag, on_activate);
            })
            .context("ローカル IPC 待ち受けスレッドの起動に失敗しました")?;

        Ok(SingleInstanceGuard {
            _lock_file: lock._lock_file,
            ipc_endpoint,
            shutdown,
            server_thread: Some(handle),
        })
    }

    fn run_accept_loop<F>(listener: UnixListener, shutdown: Arc<AtomicBool>, on_activate: F)
    where
        F: Fn(ActivationRequest) + Send + 'static,
    {
        loop {
            if shutdown.load(Ordering::Acquire) {
                break;
            }
            match listener.accept() {
                Ok((mut stream, _)) => {
                    if shutdown.load(Ordering::Acquire) {
                        break;
                    }
                    // macOS/BSD では非ブロッキング listener から accept したソケットも非ブロッキングを継承するため戻す
                    let _ = stream.set_nonblocking(false);
                    let _ = stream.set_read_timeout(Some(IPC_IO_TIMEOUT));
                    let _ = stream.set_write_timeout(Some(IPC_IO_TIMEOUT));
                    let mut buf = [0u8; 128];
                    let Ok(n) = stream.read(&mut buf) else {
                        continue;
                    };
                    let raw = String::from_utf8_lossy(&buf[..n]);
                    if let Some(req) = parse_activation_command(&raw) {
                        let _ = stream.write_all(b"OK\n");
                        let _ = stream.flush();
                        on_activate(req);
                    }
                }
                Err(err) if err.kind() == std::io::ErrorKind::WouldBlock => {
                    thread::sleep(std::time::Duration::from_millis(25));
                }
                Err(err) => {
                    if shutdown.load(Ordering::Acquire) {
                        break;
                    }
                    eprintln!("警告: ローカル IPC 接続受付エラー: {err}");
                    thread::sleep(std::time::Duration::from_millis(50));
                }
            }
        }
    }

    pub fn send_activate(ipc_path: &Path) -> anyhow::Result<()> {
        let mut stream = UnixStream::connect(ipc_path)?;
        stream.set_read_timeout(Some(IPC_IO_TIMEOUT))?;
        stream.set_write_timeout(Some(IPC_IO_TIMEOUT))?;
        let payload = format!("ACTIVATE {}\n", std::process::id());
        stream.write_all(payload.as_bytes())?;
        stream.flush()?;

        let mut buf = [0u8; 16];
        let n = stream.read(&mut buf)?;
        let resp = String::from_utf8_lossy(&buf[..n]);
        if resp.trim_start().starts_with("OK") {
            Ok(())
        } else {
            anyhow::bail!("想定外の IPC 応答: {resp}");
        }
    }
}

#[cfg(target_os = "windows")]
mod windows_ipc {
    use std::ffi::OsStr;
    use std::io::{Read, Write};
    use std::os::windows::ffi::OsStrExt;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::thread;

    use anyhow::Context;
    use windows_sys::Win32::Foundation::{
        CloseHandle, ERROR_PIPE_CONNECTED, GetLastError, HANDLE, INVALID_HANDLE_VALUE,
    };
    use windows_sys::Win32::Storage::FileSystem::{
        FILE_FLAG_FIRST_PIPE_INSTANCE, PIPE_ACCESS_DUPLEX, ReadFile, WriteFile,
    };
    use windows_sys::Win32::System::Pipes::{
        ConnectNamedPipe, CreateNamedPipeW, DisconnectNamedPipe, PIPE_READMODE_BYTE,
        PIPE_TYPE_BYTE, PIPE_WAIT,
    };

    use super::{
        ActivationRequest, SingleInstanceGuard, SingleInstanceLock, parse_activation_command,
    };

    fn to_wide_null(s: &str) -> Vec<u16> {
        OsStr::new(s).encode_wide().chain(Some(0)).collect()
    }

    pub fn start_server<F>(
        lock: SingleInstanceLock,
        on_activate: F,
    ) -> anyhow::Result<SingleInstanceGuard>
    where
        F: Fn(ActivationRequest) + Send + 'static,
    {
        let pipe_name = lock.ipc_endpoint.clone();
        let shutdown = Arc::new(AtomicBool::new(false));
        let shutdown_flag = Arc::clone(&shutdown);
        let pipe_for_thread = pipe_name.clone();

        let handle = thread::Builder::new()
            .name("fuda-pipe-server".to_string())
            .spawn(move || {
                run_pipe_loop(&pipe_for_thread, shutdown_flag, on_activate);
            })
            .context("Named Pipe 待ち受けスレッドの起動に失敗しました")?;

        Ok(SingleInstanceGuard {
            _lock_file: lock._lock_file,
            ipc_endpoint: pipe_name,
            shutdown,
            server_thread: Some(handle),
        })
    }

    fn run_pipe_loop<F>(pipe_name: &str, shutdown: Arc<AtomicBool>, on_activate: F)
    where
        F: Fn(ActivationRequest) + Send + 'static,
    {
        let wide = to_wide_null(pipe_name);
        let mut first_instance = true;
        loop {
            if shutdown.load(Ordering::Acquire) {
                break;
            }
            let open_mode = if first_instance {
                PIPE_ACCESS_DUPLEX | FILE_FLAG_FIRST_PIPE_INSTANCE
            } else {
                PIPE_ACCESS_DUPLEX
            };
            first_instance = false;

            let pipe: HANDLE = unsafe {
                CreateNamedPipeW(
                    wide.as_ptr(),
                    open_mode,
                    PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_WAIT,
                    4,
                    256,
                    256,
                    500,
                    std::ptr::null(),
                )
            };
            if pipe == INVALID_HANDLE_VALUE {
                thread::sleep(std::time::Duration::from_millis(50));
                continue;
            }

            let connected = unsafe { ConnectNamedPipe(pipe, std::ptr::null_mut()) };
            let is_connected = connected != 0 || unsafe { GetLastError() } == ERROR_PIPE_CONNECTED;
            if is_connected && !shutdown.load(Ordering::Acquire) {
                let mut buf = [0u8; 128];
                let mut read_len: u32 = 0;
                let read_ok = unsafe {
                    ReadFile(
                        pipe,
                        buf.as_mut_ptr(),
                        buf.len() as u32,
                        &mut read_len,
                        std::ptr::null_mut(),
                    )
                };
                if read_ok != 0 && read_len > 0 {
                    let raw = String::from_utf8_lossy(&buf[..read_len as usize]);
                    if let Some(req) = parse_activation_command(&raw) {
                        let reply = b"OK\n";
                        let mut written: u32 = 0;
                        unsafe {
                            WriteFile(
                                pipe,
                                reply.as_ptr(),
                                reply.len() as u32,
                                &mut written,
                                std::ptr::null_mut(),
                            );
                        }
                        on_activate(req);
                    }
                }
            }
            unsafe {
                DisconnectNamedPipe(pipe);
                CloseHandle(pipe);
            }
        }
    }

    pub fn send_activate(pipe_name: &str) -> anyhow::Result<()> {
        let mut pipe = std::fs::OpenOptions::new()
            .read(true)
            .write(true)
            .open(pipe_name)?;
        let payload = format!("ACTIVATE {}\n", std::process::id());
        pipe.write_all(payload.as_bytes())?;
        pipe.flush()?;

        let mut buf = [0u8; 16];
        let n = pipe.read(&mut buf)?;
        let resp = String::from_utf8_lossy(&buf[..n]);
        if resp.trim_start().starts_with("OK") {
            Ok(())
        } else {
            anyhow::bail!("想定外の Named Pipe 応答: {resp}");
        }
    }

    pub fn wake_server(pipe_name: &str) {
        let _ = std::fs::OpenOptions::new()
            .read(true)
            .write(true)
            .open(pipe_name);
    }
}

/// RefCell 借用解放後に Slint 側へ反映するためのスナップショット
#[derive(Debug, Clone)]
pub struct SingleInstanceViewSnapshot {
    pub current_pid: i32,
    pub lock_path_text: String,
    pub ipc_path_text: String,
    pub activation_count: i32,
    pub last_sender_text: String,
    pub pending_message: String,
    pub log_text: String,
}

/// Phase 0-8b の二重起動防止・ローカル IPC 確認用状態
#[derive(Debug)]
pub struct SingleInstanceSpikeState {
    current_pid: i32,
    lock_path_text: String,
    ipc_path_text: String,
    activation_count: i32,
    last_sender_text: String,
    pending_message: String,
    seq: usize,
    logs: VecDeque<String>,
}

impl SingleInstanceSpikeState {
    /// 取得済みロック情報を元に初期状態を生成する
    pub fn new(lock_path: &Path, ipc_endpoint: &str) -> Self {
        let current_pid = i32::try_from(std::process::id()).unwrap_or(i32::MAX);
        let mut state = Self {
            current_pid,
            lock_path_text: lock_path.display().to_string(),
            ipc_path_text: ipc_endpoint.to_string(),
            activation_count: 0,
            last_sender_text: "まだ前面表示リクエストを受信していません".to_string(),
            pending_message: String::new(),
            seq: 0,
            logs: VecDeque::new(),
        };
        state.push_log(|seq| {
            format!(
                "#{seq} 排他ロック取得済み (PID={current_pid}): {}",
                lock_path.display()
            )
        });
        state
    }

    fn push_log(&mut self, msg: impl FnOnce(usize) -> String) -> String {
        self.seq = self.seq.saturating_add(1);
        let line = msg(self.seq);
        self.logs.push_front(line.clone());
        self.logs.truncate(MAX_SI_LOGS);
        line
    }

    /// 2 つ目のプロセスまたはテストからローカル IPC の前面表示要求を受信した記録を残す
    pub fn on_activation_received(&mut self, req: ActivationRequest) -> String {
        self.activation_count = self.activation_count.saturating_add(1);
        let sender_label = match req.sender_pid {
            Some(pid) => format!("PID={pid}"),
            None => "PID=不明".to_string(),
        };
        let count = self.activation_count;
        self.last_sender_text =
            format!("{sender_label} から前面表示リクエスト（通算 {count} 回目）");
        self.pending_message =
            format!("2つ目の起動（{sender_label}）を検知し、既存ウィンドウを前面に出しました。");
        self.push_log(|seq| {
            format!(
                "#{seq} [IPC受信] {sender_label} → 既存ウィンドウを手前へ表示（通算 {count} 回）"
            )
        })
    }

    /// 案内メッセージを更新する
    pub fn set_pending_message(&mut self, msg: impl Into<String>) {
        self.pending_message = msg.into();
    }

    /// 操作ログへ追記する
    pub fn record_log(&mut self, msg: impl Into<String>) -> String {
        let text = msg.into();
        self.push_log(|seq| format!("#{seq} {text}"))
    }

    /// 確認用の受信回数・メッセージ・ログを初期化する
    pub fn reset(&mut self) -> String {
        self.activation_count = 0;
        self.last_sender_text = "まだ前面表示リクエストを受信していません".to_string();
        self.pending_message.clear();
        self.seq = 0;
        self.logs.clear();
        self.push_log(|seq| format!("#{seq} 二重起動確認ログをリセットしました"))
    }

    /// RefCell 借用解放後に Slint 側へ反映するためのスナップショットを作る
    pub fn snapshot(&self) -> SingleInstanceViewSnapshot {
        SingleInstanceViewSnapshot {
            current_pid: self.current_pid,
            lock_path_text: self.lock_path_text.clone(),
            ipc_path_text: self.ipc_path_text.clone(),
            activation_count: self.activation_count,
            last_sender_text: self.last_sender_text.clone(),
            pending_message: self.pending_message.clone(),
            log_text: self.logs.iter().cloned().collect::<Vec<_>>().join("\n"),
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;
    use std::sync::atomic::AtomicUsize;
    use std::sync::mpsc;

    static TEST_DIR_SEQ: AtomicUsize = AtomicUsize::new(1);

    struct TempTestDir(PathBuf);

    impl TempTestDir {
        fn new(label: &str) -> Self {
            let seq = TEST_DIR_SEQ.fetch_add(1, Ordering::Relaxed);
            let dir = PathBuf::from(format!(
                "/tmp/fuda-si-{}-{}-{seq}",
                std::process::id(),
                label
            ));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).expect("テスト用一時ディレクトリの作成に失敗");
            Self(dir)
        }

        fn path(&self) -> &Path {
            &self.0
        }
    }

    impl Drop for TempTestDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn primary_lock_blocks_second_acquire_and_releases_on_drop() {
        let temp = TempTestDir::new("lock");
        let first = match SingleInstanceLock::acquire(temp.path()).expect("1回目の取得に失敗")
        {
            AcquireOutcome::Primary(lock) => lock,
            AcquireOutcome::AlreadyRunning { .. } => panic!("1回目は Primary のはず"),
        };

        // 1 つ目がロック保持中は 2 つ目が AlreadyRunning（notified=false）になる
        match SingleInstanceLock::acquire(temp.path()).expect("2回目の試行に失敗") {
            AcquireOutcome::Primary(_) => panic!("ロック保持中に2つ目が取得できてしまった"),
            AcquireOutcome::AlreadyRunning { notified, .. } => {
                assert!(!notified, "IPCサーバ未起動時は notified=false のはず");
            }
        }

        // ロック解放後は再び Primary として取得できる
        drop(first);
        match SingleInstanceLock::acquire(temp.path()).expect("解放後の再取得に失敗") {
            AcquireOutcome::Primary(_lock) => {}
            AcquireOutcome::AlreadyRunning { .. } => panic!("解放後は再取得できるはず"),
        }
    }

    #[test]
    fn ipc_server_receives_activation_from_second_instance_and_replies_ok() {
        let temp = TempTestDir::new("ipc");
        let lock = match SingleInstanceLock::acquire(temp.path()).expect("ロック取得に失敗")
        {
            AcquireOutcome::Primary(lock) => lock,
            AcquireOutcome::AlreadyRunning { .. } => panic!("初回は Primary のはず"),
        };

        let (tx, rx) = mpsc::channel();
        let guard = lock
            .start_ipc_server(move |req| {
                let _ = tx.send(req);
            })
            .expect("IPC サーバの起動に失敗");

        // 2つ目のプロセスを模擬して acquire を呼ぶと IPC 通知が成功する
        match SingleInstanceLock::acquire(temp.path()).expect("2回目の試行に失敗") {
            AcquireOutcome::Primary(_) => panic!("ロック保持中に Primary になってしまった"),
            AcquireOutcome::AlreadyRunning { notified, detail } => {
                assert!(notified, "IPC 通知が成功するはず: {detail}");
            }
        }

        let req = rx
            .recv_timeout(Duration::from_secs(2))
            .expect("IPC サーバが前面表示リクエストを受信できるはず");
        assert_eq!(req.sender_pid, Some(std::process::id()));

        drop(guard);
    }

    #[cfg(unix)]
    #[test]
    fn stale_ipc_socket_is_removed_and_rebound_when_lock_is_free() {
        let temp = TempTestDir::new("stale");
        let stale_sock = resolve_ipc_socket_path(temp.path());
        std::fs::write(&stale_sock, b"stale").expect("残留ソケットファイルの作成に失敗");

        let lock = match SingleInstanceLock::acquire(temp.path()).expect("ロック取得に失敗")
        {
            AcquireOutcome::Primary(lock) => lock,
            AcquireOutcome::AlreadyRunning { .. } => panic!("ロックが空なら Primary のはず"),
        };
        let guard = lock
            .start_ipc_server(|_| {})
            .expect("残留ファイルがあっても再バインドできるはず");
        assert!(stale_sock.exists());

        drop(guard);
        assert!(
            !stale_sock.exists(),
            "Drop 時にソケットファイルが削除されるはず"
        );
    }

    #[test]
    fn parse_activation_command_and_state_invariants() {
        assert_eq!(
            parse_activation_command("ACTIVATE\n"),
            Some(ActivationRequest { sender_pid: None })
        );
        assert_eq!(
            parse_activation_command("ACTIVATE 12345\r\n"),
            Some(ActivationRequest {
                sender_pid: Some(12345)
            })
        );
        assert_eq!(parse_activation_command("ACTIVATE abc"), None);
        assert_eq!(parse_activation_command("PING"), None);

        let mut state = SingleInstanceSpikeState::new(Path::new("/tmp/fuda.lock"), "/tmp/fuda.ipc");
        assert_eq!(state.snapshot().activation_count, 0);
        state.on_activation_received(ActivationRequest {
            sender_pid: Some(4242),
        });
        assert_eq!(state.snapshot().activation_count, 1);
        assert!(state.snapshot().last_sender_text.contains("PID=4242"));

        for i in 1..=15 {
            state.record_log(format!("log {i}"));
        }
        assert_eq!(state.logs.len(), MAX_SI_LOGS);

        state.reset();
        assert_eq!(state.snapshot().activation_count, 0);
        assert_eq!(state.logs.len(), 1);
    }
}
