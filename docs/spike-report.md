# Phase 0 技術確認レポート（spike-report）

作成日: 2026-12-20  
対象範囲: `docs/ROADMAP.md` Phase 0（`0-1`〜`0-15`、`0-8b` を含む）  
スパイク実装: `spike/fuda-spike/`、`tools/update_holidays_jp.py`、`data/holidays_jp.csv`

---

## 1. 検証環境と前提

### 実機検証した環境（macOS 先行）

| 項目 | 値 |
|---|---|
| OS | macOS（Apple Silicon、検証期間中 27.2.1 → 27.3） |
| Rust | edition 2024 / stable（`rustc 1.100.0`〜`1.100.1`、`rust-toolchain.toml` は `channel = "stable"`） |
| UI | `slint = "=1.19.0"`、`slint-build = "=1.19.0"`、`i-slint-backend-testing = "=1.19.0"` |
| DB | `rusqlite = "0.43.0"`（`features = ["bundled"]`、同梱 SQLite `3.54.1`） |
| フォント | BIZ UDPゴシック `v1.051`（`googlefonts/morisawa-biz-ud-gothic`、SIL OFL 1.1） |
| 祝日変換 | Python 3 標準ライブラリのみ（`tools/update_holidays_jp.py`） |

### プラットフォーム別の実施状況

- **macOS**: Phase 0 の macOS 対象項目（`0-1a`〜`0-15`）はすべて実装・実機検証を完了した（`0-14` のみ現環境に `claude` CLI 未導入のため Streamable HTTP JSON-RPC クライアントで代替確認）。
- **Windows**: `2026-11-19` の方針どおり macOS 先行で実装・検証を進めた。Windows 向けコード（`notice_platform.rs`、`single_instance.rs`、`os_notify.rs`、`login_item.rs`）は実装済みだが、実機ビルドおよび動作確認（`0-1b`, `0-3b`, `0-7b`, `0-8b(Win)`, `0-9(Win)`, `0-10(Win)`, `0-11(Win)` の 7 項目）は Windows 環境確保時に実施する。
- **Linux**: 参考実装を用意済み（配布は P3）。

---

## 2. 全体サマリー（0-1〜0-15）

| 項目 | 確認内容 | macOS 判定 | Windows 判定 | 結論・回避策の要点 |
|---|---|---|---|---|
| **0-1a / 0-1b** | workspace、`slint` + `rusqlite(bundled)` 空ウィンドウ | **できた** | 未確認（実装済） | `Cargo.toml` の `[workspace.dependencies]` で版を一元管理。`slint` と `slint-build` は `=1.19.0` 固定。 |
| **0-2** | BIZ UDPゴシック読込、日本語表示、時刻の桁揃え | **できた（回避策あり）** | 未確認（実装済） | GPLv3 × OFL-1.1 分離のため静的埋込を廃し `fontique_012` で外部読込。数字 `1` が細く `tnum` 非搭載のため時刻欄を固定幅化。 |
| **0-3a / 0-3b** | `LineEdit` / `TextEdit` の日本語 IME 入力 | **できた** | 未確認 | 変換中表示・変換確定 Enter での `accepted` 非発火・複数行改行を確認。 |
| **0-4** | `Theme.font-base` 16→26px、行間 1.6、960×640 | **できた** | 未確認 | `line-height-factor: 1.6` 対応を確認。余白は固定論理 px、配色は WCAG 適合トークン（`border-control` / `danger` 追加）で確定。 |
| **0-5** | `DragArea` / `DropArea` の 2 列移動と挿入線 | **できた** | 未確認 | `set_user_data` 専用インウィンドウドラッグ＋上下半分 3px 挿入線＋キーボード/ボタン代替・フォーカス復元を確認。 |
| **0-6** | 標準 `DatePickerPopup` / `TimePickerPopup` | **できない（要件未達）** | 同左 | 日本語・月曜はじまり・`Theme`/26px・キーボード操作を満たせない。**回避策**: Slint `PopupWindow`＋`Theme` の自作ピッカーへ切替。 |
| **0-7a / 0-7b** | 知らせの窓（`always-on-top`・フォーカス非奪取・配置） | **できた（OS API 併用）** | 未確認（実装済） | `with_active(false)` 単独では不可。OS API 併用で達成。メイン窓上部欄同期と、できない OS 向け代替策（SPEC §13 #5）を確定。 |
| **0-8** | `SystemTrayIcon` と閉鎖後のイベントループ・Timer 継続 | **できた** | 未確認（実装済） | `icon`＋`visible: true` で自動 `keep_alive()`。`ui.show()` + `tray_ui.show()` + `run_event_loop()` で継続。トレイ非表示時ガード必須。 |
| **0-8b** | 二重起動防止（`fuda.lock` + ローカル IPC） | **できた** | 未確認（実装済） | DB・Slint 初期化前に `File::try_lock` を取得。Unix は非ブロッキング `AF_UNIX` `fuda.ipc`、Windows は Named Pipe。 |
| **0-9** | パソコンの通知（無音・タイトルと時刻のみ） | **できた（方式変更）** | 未確認（実装済） | macOS は `notify-rust` 不可のため `objc2-user-notifications` で `UNUserNotificationCenter` 直接呼出（`.app` 必須）。Win/Linux は `notify-rust`。 |
| **0-10** | パソコンの起動時に動かす | **できた（候補不採用）** | 未確認（実装済） | `auto-launch` は `MPL-2.0` 依存・品質課題で**不採用**。macOS は `SMAppService` 主＋`LaunchAgent`、Win は `windows-sys` で直接操作。 |
| **0-11** | スリープ復帰時の `slint::Timer` 挙動 | **できた（設計補強）** | 未確認（実装済） | `TimerList` は連打しないが `Instant` はスリープ中停止。壁時計 `last_checked_at` 差分＋macOS `NSWorkspaceDidWakeNotification` を併用。 |
| **0-12** | SQLite（PRAGMA、`user_version`、`VACUUM INTO`、§8.3） | **できた** | クロスプラットフォーム | SPEC §8.3 SQL が無改変で通過。`VACUUM INTO ?1`・`(stamp, seq)` 7 世代管理・5 段階安全復元を確立。 |
| **0-13** | 内閣府祝日 CSV 変換スクリプトと `data/holidays_jp.csv` | **できた** | クロスプラットフォーム | Python 3 標準ライブラリのみで 1955〜2027 年（1,067 件）生成。HTTPS 固定・5MB 上限・macOS OpenSSL 失敗時 `curl` 退避。 |
| **0-14** | Slint MCP サーバー接続（要素ツリー・a11y・画像） | **できた（一部未確認）** | 未確認 | Streamable HTTP で 18 ツール・2 窓・a11y・PNG を確認。`claude` CLI 接続のみ未導入環境のため別途確認。 |
| **0-15** | Slint テスト用バックエンドによる自動 UI テスト | **できた** | クロスプラットフォーム | `i-slint-backend-testing = "=1.19.0"`＋`build.rs` debug 限定 `with_debug_info(true)` でヘッドレス自動テスト（同期 8 + 統合 1）達成。 |

---

## 3. 項目別の詳細結果（できた／できない／回避策）

### 0-1a / 0-1b: workspace 構築と `slint` + `rusqlite(bundled)` 空ウィンドウ

- **判定**: `0-1a`（macOS）**できた** ／ `0-1b`（Windows）**未確認（実装済み）**
- **できたこと**:
  - `Cargo.toml`（`resolver = "3"`、`edition = "2024"`、`license = "GPL-3.0-only"`）に `[workspace.dependencies]` を整備し、`slint = "=1.19.0"`・`slint-build = "=1.19.0"`・`rusqlite = "0.43.0"`（`bundled`、SQLite `3.54.1`）でビルド・起動・画面描画を確認した。
  - 改行コード揺れ防止のため `.gitattributes` を整備した。
- **できないこと・制約**:
  - Windows 環境での実機ビルド・起動確認（`0-1b`）は未実施。
  - サンドボックス環境では通常の `~/.cargo/bin/cargo` 実行時に `rustup` 同期エラーが起きる場合があるため、ツールチェーン直下バイナリを `PATH` 先頭に通して実行する必要がある（開発環境固有の注意）。
- **回避策・本番設計への引き継ぎ**:
  - `slint`・`slint-build`・`i-slint-backend-testing` の 3 クレートは常に `=1.19.x` の厳密一致で揃える。
  - Windows 環境確保後、最初に `0-1b`（および後続の Windows 未確認項目）をまとめて確認し、`rust-toolchain.toml` の版固定へ進める。

---

### 0-2: BIZ UDPゴシック同梱と日本語・時刻の桁揃え

- **判定**: **できた（回避策あり）**
- **できたこと**:
  - `BIZUDPGothic-Regular.ttf` / `BIZUDPGothic-Bold.ttf`（v1.051、SIL OFL 1.1）を `default-font-family: "BIZ UDPGothic"` で Regular(400) / Bold(700) とも表示でき、ひらがな・カタカナ・漢字・記号「〜・※」の描画を確認した。
  - `GPL-3.0-only` バイナリと `SIL OFL 1.1` フォントファイルのライセンス分離（集合体／Aggregate）のため、`.slint` からの静的埋め込み（`include_bytes!`）を廃し、実行時に独立ファイル（macOS `.app/Contents/Resources/fonts/`、Windows `<exe_dir>/fonts/`、開発時 `fonts/`）を `slint::fontique_012::shared_collection()` へ読み込む方式を確立した（`spike/fuda-spike/src/fonts.rs`）。
- **できないこと・制約**:
  - 実測メトリクス上、BIZ UDPゴシックの数字は `0, 2〜9` が `1556/2048` に対し `1` のみ `1290/2048` と幅が狭く、`tnum`（等幅数字）OpenType 機能も非搭載である。また Slint 1.19 側にも OpenType feature 指定 API がない。
  - `slint::fontique_012::shared_collection()` を呼ぶと Slint のプラットフォームが暗黙初期化されるため、`BackendSelector::select()` より前に呼ぶとバックエンド選択に失敗する。
- **回避策・本番設計への引き継ぎ**:
  - SPEC §7.4 どおり、時刻欄はフォントの等幅機能に頼らずレイアウト側で固定幅にして桁を揃える。
  - 起動順は必ず **`BackendSelector::select()` → `register_bundled_fonts()` → ウィンドウ生成** を守る。
  - 配布パッケージ（Phase 9-6）には `BIZUDPGothic-Regular.ttf`・`BIZUDPGothic-Bold.ttf`・`OFL.txt` を独立ファイルとして同梱する。

---

### 0-3a / 0-3b: `LineEdit` / `TextEdit` での日本語 IME 入力

- **判定**: `0-3a`（macOS）**できた** ／ `0-3b`（Windows）**未確認**
- **できたこと**:
  - macOS 実機で `LineEdit`（1 行入力）と `TextEdit`（複数行入力）の日本語 IME 入力を確認し、変換中の文字と下線表示、**変換確定の Enter で `accepted` が発火しないこと**（確定後の追加 Enter のみ発火）、および `TextEdit` の複数行改行が正常に動作することを確認した。
- **できないこと・制約**:
  - Windows（MS-IME 等）での挙動（`0-3b`）は未確認。
  - 複数行の文字数カウントは改行コード差（`\r\n` vs `\n`）の影響を受ける。
- **回避策・本番設計への引き継ぎ**:
  - 複数行文字数カウントは `\r\n` を `\n` に正規化する。
  - もし Windows の MS-IME 等で変換確定 Enter が `accepted` を誤発火する不具合が見つかった場合は、Phase 2-1 の入力部品で直前の `edited`（テキスト変化）タイミングやキー状態を見てガードする回避策を用意する。

---

### 0-4: `Theme.font-base` 16→26px、行間 1.6、最小サイズ 960×640

- **判定**: **できた**
- **できたこと**:
  - Slint 1.19.0 の `Text` が `line-height-factor` をサポートすることを確認した。BIZ UDPゴシック（`unitsPerEm=2048, asc=1802, desc=-246, gap=0`）の natural line height は厳密に `1.0000em` のため、`line-height-factor: 1.6` で SPEC §7.1 の目安どおり 1.6 倍になる。
  - `Theme.font-base` を 16px → 26px に即時切替した際、文字・固定幅時刻欄・行間が追従し、960×640 の最小ウィンドウサイズでも文字切れ・横溢れしないことを確認した。
  - 敵対的レビュー（H-1 / H-4）を反映し、操作要素枠線 `border-control` と `danger` / `on-danger` トークン追加、`hakkiri` の `accent`・`yasashii` の `suna` 配色調整、および固定論理 px 余白（`4/8/12/16/24/32`）を確立した。
- **できないこと・制約**:
  - `global Theme` はトップレベル `Window` ごとに別インスタンスとなるため、メインウィンドウの `Theme.font-base` を変えても `NoticeWindow` 側へ自動伝播しない。
- **回避策・本番設計への引き継ぎ**:
  - 文字サイズ・配色・動きを減らす設定を変更した際は、メインウィンドウと `NoticeWindow` 双方の `Theme` グローバルへ必ず同期する（0-7 で実証済み）。
  - 選択中表示の下線は 3px フォーカス枠の内側に配置し、視認性と色覚非依存（下線＋太字）を保つ。

---

### 0-5: `DragArea` / `DropArea` による 2 列間カード移動と挿入線

- **判定**: **できた**
- **できたこと**:
  - `DragArea` で `DataTransfer::set_user_data` のみを設定すると `has_native_data() == false` となり、OS ネイティブドラッグを介さないインウィンドウ専用ドラッグ（外部アプリからのテキストドロップ等を自動拒否）として安全に動作することを確認した。
  - 各カード全体と列末尾空き領域を `DropArea` とし、`event.position.y >= self.height / 2` で上下 3px 挿入線を切替（無操作境界は `DragAction.none`）、さらに `⌘+↑↓←→` と移動ボタンによるドラッグ不要の代替操作＋モデル再構築後のフォーカス復元（`pending-focus-card-id` / `pending-focus-role` と `init =>`）を macOS 実機（960×640・26px 含む）で確認した。
- **できないこと・制約**:
  - `DragArea` / `DropArea` 内部の子要素高さは自動伝播しないため、明示しないとレイアウトが潰れる。
- **回避策・本番設計への引き継ぎ**:
  - `DragArea` / `DropArea` 内のカード要素には `min-height` / `preferred-height` を明示伝播する。
  - Phase 7（ボード）および Phase 2-9（やること並べ替え）ではこのスパイクのパターン（`board_drag.rs` / `phase05_drag_drop.slint`）をそのまま本番へ展開する。

---

### 0-6: `DatePickerPopup` と `TimePickerPopup`

- **判定**: **できない（要件未達 → 自作部品へ切替）**
- **できたこと**:
  - Slint 1.19.0 標準の `DatePickerPopup` / `TimePickerPopup` 自体は開くことができ、`TimePickerPopup` は `use-24-hour-format: true` で 24 時間表示に切り替えられた。
- **できないこと・制約**:
  - **`DatePickerPopup`**: `month_offset()` が日曜はじまり固定（SPEC の既定「月曜はじまり」および週始まり設定切替不可）、月・曜日ラベルが英語固定、テキスト入力が `mm/dd/yyyy` 固定、年リストが `2024..=2043` 固定、`Theme` の 3 配色および文字サイズ「最大（26px）」非追従。
  - **`TimePickerPopup`**: 2 重円アナログ時計盤がキーボード操作非対応（SPEC §10.4 違反）、UI 文言が英語固定、`Theme` 配色／26px 非追従、キーボード入力モードで負数入力を許す制約がある。
- **回避策・本番設計への引き継ぎ**:
  - **外部クレートは増やさず、Phase 2〜3 の本番 UI では Slint の `PopupWindow`＋`Theme` による自作カレンダー／24 時間時刻ピッカー部品へ差し替える。**
  - 日付ピッカー: 月曜はじまり／日曜はじまり切替、日本語月・曜日表示、土日・祝日（文字表示）、`Theme` 配色・26px 追従、矢印キー・Enter・Esc 操作に対応（`date_time_picker.rs` の日付計算をベースに `fuda-core` の `dates.rs` / `holidays.rs` と接続）。
  - 時刻ピッカー: `timeparse.rs` による自由入力欄（SPEC §6.6）を主とし、「時刻を選ぶ」ポップアップは 24 時間の時（0〜23）・分（5 分刻み＋任意入力）をキーボードで選べるシンプルな `PopupWindow` とする。
  - `docs/SPEC.md` §5.8 と `CLAUDE.md` の記述も自作ピッカー方針へ更新する。

---

### 0-7a / 0-7b: 知らせの窓（`always-on-top`・フォーカス非奪取・作業領域配置）

- **判定**: `0-7a`（macOS）**できた（OS API 併用）** ／ `0-7b`（Windows）**未確認（実装済み）**
- **できたこと**:
  - **macOS 実機確認済み**: 2 つ目の Slint 窓（`NoticeWindow`）を他アプリ入力中・メイン窓入力中・メイン窓最小化中のいずれでも、**キーボードフォーカスを一切奪わず最前面に表示**できることを確認した。
  - メニューバー・Dock を除いた作業領域（macOS `NSScreen::visibleFrame`、Windows `GetMonitorInfoW` の `rcWork`）を取得し、メイン窓表示中はそのディスプレイ・非表示／最小化時はプライマリディスプレイの指定隅（余白 16px）へ配置できることを確認した。
  - 文字サイズ「最大（26px）」×複数件（6 件）で高さ上限（作業領域 60%、かつ高さ − 32px 以下）を適用し、一覧部のみスクロール・［全部わかった］を下端固定で表示できることを確認した。
  - 知らせ表示中はメインウィンドウ上部の「いま出ている知らせ」欄と状態を同期し、`Ctrl/⌘+Shift+R` や Tab 移動・明示フォーカス時のキーボード操作で全操作できることを確認した。
- **できないこと・制約**:
  - Slint の `Window::show()` は内部で `winit_window.set_visible(true)`（macOS は無条件に `makeKeyAndOrderFront`、Windows は 2 回目以降 `SW_SHOW`）を呼ぶため、winit の `with_active(false)` 属性だけではフォーカス奪取を防げない。
  - macOS の `set_outer_position` は現在の窓高さで Y 座標を反転するため、サイズ変更と位置設定の順を誤ると配置がずれる。
  - Wayland（Linux）や将来の OS セキュリティ仕様変更により、一般ウィンドウの非アクティブ最前面表示が制限される可能性がある。
- **回避策・本番実装方式**:
  - **macOS**: `slint::BackendSelector::with_winit_window_attributes_hook`（`with_active(false)`、`with_accepts_first_mouse(true)`、`with_has_shadow(false)`）に加え、`NoticeWindow::show()` 実行中のみ `WinitWindow` の `canBecomeKeyWindow` / `canBecomeMainWindow` を一時抑止し、`NSFloatingWindowLevel`・`CanJoinAllSpaces | FullScreenAuxiliary`・`orderFrontRegardless()` で前面表示する。配置時は必ず `set_size` を `set_outer_position` より先に呼ぶ。
  - **Windows（0-7b 実装済み・実機確認待ち）**: `with_skip_taskbar(true)` に加え、`show()` 実行中のみ `WS_EX_NOACTIVATE` を付与して `SetWindowPos(HWND_TOPMOST, ..., SWP_NOACTIVATE | SWP_SHOWWINDOW)` を呼び、表示後に `WS_EX_NOACTIVATE` を戻して明示クリック／キーボード操作を可能にする。
- **【重要】フォーカス非奪取が「できない OS・環境」での代わりの方法（SPEC §13 #5 の結論）**:
  - SPEC §2 原則 4（「勝手に動かない・フォーカスを奪わない」）を最優先とし、**フォーカスを奪ってしまう窓は絶対に出さない**。
  - もしある OS・環境（例: Wayland、将来の OS 更新、または Windows 実機検証で不具合が解消できない場合）で非アクティブ最前面表示が実現できない場合は、次の多層フォールバックへ切り替える:
    1. **他アプリが前面・入力中のとき**: `NoticeWindow` の自動表示を抑止し、**(a) メインウィンドウ上部「いま出ている知らせ」欄へ即時反映**（次回 fuda を手前に出したときに消すまで残る）＋ **(b) パソコンの通知（無音・タイトルと時刻のみ）** ＋ **(c) トレイアイコン／トレイメニューへの未確認表示** で知らせる。
    2. **fuda 自身が前面のとき**: フォーカスを奪わない同一アプリ内の **メインウィンドウ上部「いま出ている知らせ」欄**（フォーカス位置は動かさず、静かに上部に表示・`Ctrl/⌘+Shift+R` ですぐ操作可能）で確実に知らせる。
    3. **技術的な逃げ道（必要時）**: winit 経由の `Window::show()` が OS 更新等で壊れた場合、macOS は `NSPanel`（`NSWindowStyleMaskNonactivatingPanel`）、Windows は `WS_EX_NOACTIVATE | WS_EX_TOPMOST | WS_EX_TOOLWINDOW` のネイティブ専用サブウィンドウへ差し替える選択肢を残す。

---

### 0-8: `SystemTrayIcon` とメインウィンドウ閉鎖後のイベントループ継続

- **判定**: **できた**（macOS 実機確認済み ／ Windows 実装済み・未確認）
- **できたこと**:
  - Slint 1.19.0 の `SystemTrayIcon`（`ui/tray.slint`）をトレイへ表示し、動的メニュー再構築（「fuda を開く」「とりあえずに書く」「次の知らせ」「fuda を終わる」）、メインウィンドウ閉鎖後のイベントループと `slint::Timer` の継続、閉鎖中の知らせの窓表示、およびトレイからの復帰・完全終了を確認した。
  - `SystemTrayIcon` は非空の `icon` と `visible: true` を設定すると内部で自動的に `SlintContext::keep_alive()` を保持するため、`ui.run()` の代わりに `ui.show()?` / `tray_ui.show()?` / `slint::run_event_loop()?` だけで閉鎖後も安全に動き続けることを実証した。
- **できないこと・制約**:
  - `FudaTrayIcon` のようにコンポーネント継承した場合、`clicked` は外部へ自動転送されないため `ui/tray.slint` 内で `clicked => { root.open-app(); }` として明示転送が必要。
  - トレイが非表示（または作成失敗）の状態でメインウィンドウを閉じると、終了処理がない場合にバックグラウンドプロセスが残留する危険がある。
  - Linux の一部デスクトップ環境や、トレイ自体が無効な環境では `SystemTrayIcon` が表示できない場合がある。
- **回避策・本番設計への引き継ぎ**:
  - トレイ非表示中にメインウィンドウの閉じるイベントを受けたら `slint::quit_event_loop()` を呼ぶ終了ガードを必須とする。
- **【重要】「閉じてもうしろで動き続ける」ができない場合の代わりの方法**:
  - もしある OS・環境で `SystemTrayIcon` が利用できない、またはイベントループ継続に失敗した場合は、次の代替運用へ安全にフォールバックする:
    1. 起動時にトレイ初期化失敗を検知したら、設定「ウィンドウを閉じたら」を自動的に「アプリを終わる」扱いにし、**状態バーと設定画面に「この環境ではトレイを使えないため、fuda を開いているあいだだけ知らせが出ます」と明示**する（隠れたゾンビプロセスを作らない）。
    2. ユーザーがウィンドウを閉じたあと再び開いたときは、SPEC §5.9 の **「閉じているあいだの知らせ（過去 24 時間ぶん）」** で取りこぼしを確実に拾う。
    3. 必要に応じて「ウィンドウを閉じずに最小化しておく」案内（またはトレイなし環境向けの「閉じる＝最小化」オプション）を検討する。

---

### 0-8b: 二重起動防止（`fuda.lock` + ローカル IPC）

- **判定**: macOS **できた** ／ Windows **未確認（実装済み）**
- **できたこと**:
  - DB 接続および Slint 初期化より前に `fuda.lock` を `std::fs::File::try_lock` で排他取得し、`WouldBlock` のときはネットワークソケットを使わずローカル IPC（Unix: `AF_UNIX` `fuda.ipc`［権限 `0o600`］、Windows: Named Pipe）で既存プロセスへ `ACTIVATE <pid>` を送信し、2 つ目のプロセスが DB も UI も開かず終了することを確認した。
  - macOS 実機で「通常表示中」「トレイ待機中（メイン窓閉鎖中）」「別ターミナルからの再起動」のいずれでも二重起動せず既存ウィンドウが手前に復帰することを確認した。
- **できないこと・制約**:
  - Unix で `UnixListener::accept()` をブロッキングのままにすると `Drop` 時にデッドロックする。また macOS/BSD では非ブロッキングなリスナーから `accept()` したクライアントソケットへ非ブロッキング属性が継承される。
  - macOS の `sockaddr_un.sun_path` は 104 バイト上限があるため、データ保存先パスが長いと `fuda.ipc` の bind に失敗する。
  - 別スレッド（IPC 受信スレッド）から Slint の `Rc<RefCell<...>>` は直接触れない。
- **回避策・本番設計への引き継ぎ**:
  - Unix リスナーは `set_nonblocking(true)`＋25ms 間隔ループで停止フラグを監視し、`accept()` 後のクライアントソケットは `set_nonblocking(false)` へ戻す。
  - `data_dir/fuda.ipc` が 100 バイト以上の場合はパスハッシュ付きの `/tmp/fuda-<hash>.ipc` へ自動退避する。
  - IPC 受信スレッドからは `slint::invoke_from_event_loop` と中継コールバック経由でメインスレッドへ戻す。
- **【重要】ローカル IPC が「できない／失敗する」場合の代わりの方法**:
  - **最優先の防波堤は `fuda.lock` の OS 排他ロック** とする。ローカル IPC のソケット作成・接続に失敗しても、ロック取得に失敗した 2 つ目のプロセスは **絶対に DB を開かず、知らせタイマーも動かさない**（データ破損と知らせ重複を物理的に防ぐ）。
  - IPC 送信は最大 5 回 × 100ms（計 500ms）リトライし、それでも既存プロセスが応答しない場合（IPC 作成不可・既存プロセスが一時停止中など）はエラーをログにだけ残して静かに終了する（ユーザーはトレイや OS のアプリ切替から既存ウィンドウを開ける）。
  - もしある環境で Unix ソケットや Named Pipe 自体がサンドボックス制約等で一切使えない場合は、`fuda.lock` を維持したままデータディレクトリ内の軽量トリガーファイル（`activate.req`）の更新時刻を既存の `slint::Timer`（または短周期チェック）で監視して手前表示するファイルベース代替へ切り替えられる。

---

### 0-9: パソコンの通知（OS の通知センター）

- **判定**: macOS **できた（方式変更）** ／ Windows **未確認（実装済み）**
- **できたこと**:
  - macOS で Apple 公式 `UNUserNotificationCenter`（`objc2-user-notifications 0.3.2`）を直接呼び出し、`.app` バンドル実行時に初回通知許可（音・バッジなし、`Alert` のみ）・タイトルと時刻だけの無音通知・前面表示時でも `UNUserNotificationCenterDelegate` による無音バナー＋通知センター一覧表示を確認した。
  - 未バンドル実行時（`cargo run`）に Objective-C 例外でクラッシュせず安全にエラーログ記録し、主系である「知らせの窓」の表示を一切止めないことを確認した。
  - Windows / Linux 向けに `notify-rust 4.19.0`（`MIT OR Apache-2.0`、Windows の `tauri-winrt-notification 0.8.1` は `sound_name` 未指定で `<audio silent="true"/>` 無音）を `[target.'cfg(not(target_os = "macos"))'.dependencies]` として実装した。
- **できないこと・制約**:
  - macOS 27.2.1 実機で `notify-rust 4.19.0` の既定バックエンド（`mac-notification-sys` / 非推奨 `NSUserNotificationCenter`）は通知が一切表示されなかった。また `preview-macos-un` feature も存在しない `futures-timer ^3.0.4` を要求してビルド解決不能だった。
  - `UNUserNotificationCenter` は **`.app` バンドル（`CFBundleIdentifier` 付き）必須** であり、`cargo run` の生バイナリからは OS 通知を出せない。
  - Windows の独自 AppUserModelID はスタートメニュー `.lnk` 登録が必要（`0-9(Win)` で実機確認予定）。
- **回避策・本番設計への引き継ぎ**:
  - **OS 別バックエンド構成を確定**: macOS は `objc2-user-notifications`（`UNUserNotificationCenter` 直接呼出）、Windows / Linux は `notify-rust 4.19.0`。
  - 開発時の macOS 実機確認は `run-as-macos-app.sh` 相当の軽量 `.app` ラッパーで行う。本番配布（Phase 9-6）は `.app` バンドルおよび Windows インストーラー（`.lnk`＋AppUserModelID 登録）で完結させる。
  - OS 通知が失敗・拒否・集中モードで抑止されても、「知らせの窓」が主系として必ず出る設計を維持する。

---

### 0-10: パソコンの起動時に動かす（ログイン項目）

- **判定**: macOS **できた（候補 `auto-launch` 不採用）** ／ Windows **未確認（実装済み）**
- **できたこと**:
  - macOS で Apple 公式 `SMAppService.mainAppService()`（`objc2-service-management 0.3.2`、`.app` バンドル＋アドホック署名で `register`/`status`/`unregister` 実機確認済み）と、`LaunchAgent` plist（XML エスケープ＋`AssociatedBundleIdentifiers` 付き、未バンドル／`.app` 両方で生成・再照会・削除を実機確認済み）を実装・検証した。
  - Windows 向けに既存依存 `windows-sys`（`Win32_System_Registry`）で `HKCU\SOFTWARE\Microsoft\Windows\CurrentVersion\Run`（実行パスを必ず `"..."` で二重引用符クォート）と `Explorer\StartupApproved\Run` の直接読み書きを実装した。
  - Linux 向けに標準ライブラリのみで `$XDG_CONFIG_HOME/autostart/*.desktop` を実装した。
- **できないこと・制約**:
  - 当初候補の `auto-launch 0.6.0`（`MIT`）は非 Windows 依存の `dirs` → `dirs-sys` → `option-ext 0.2.0`（**`MPL-2.0`**）を引き込むため、`CLAUDE.md` / SPEC §11.2 の許可ライセンス基準に反する。さらに Windows `Run` 値の未クォート、macOS `SMAppService` の `RequiresApproval` 判定不可、plist の XML エスケープ欠落という品質課題も確認された。
- **回避策・本番設計への引き継ぎ**:
  - **`auto-launch` は不採用とする。**
  - macOS（13+）の配布版（`.app` バンドル＋コード署名）は `SMAppService` を主方式とし、開発時等の未バンドル環境では `LaunchAgent` plist フォールバック（または状態明示）を使う。`RequiresApproval` 状態（システム設定でオフにされている状態）も正確に読み戻してユーザーへ案内する。
  - Windows は `windows-sys` 直接実装、Linux は標準ライブラリ実装を採用する。

---

### 0-11: スリープ復帰時の `slint::Timer` 挙動

- **判定**: macOS **できた（設計補強）** ／ Windows **未確認（実装済み）**
- **できたこと**:
  - `i-slint-core 1.19.0` の `TimerList::activate_expired` をソース解析および macOS 実機スリープで検証し、期限切れの繰り返しタイマーは **1 回だけ発火して次回期限を `now + duration` で再計算する（スリープ中の未発火分が連打されない）** ことを確認した。
  - 壁時計の `last_checked_at` 差分判定・過去 24 時間打ち切り・`NSWorkspaceDidWakeNotification` による復帰直後の即時確認・`NoticeWindow` 表示が連動することを実機確認した。
- **できないこと・制約**:
  - `slint::Timer` が内部参照する `Platform::duration_since_start()` は `std::time::Instant::now()` に依存する。macOS（`CLOCK_UPTIME_RAW`）や Linux（`CLOCK_MONOTONIC`）ではスリープ中に単調時計が停止するため、復帰後の `slint::Timer` 発火が残り周期分（最大 30 秒）遅れる。また単調時計だけではスリープ時間を検知できない。
- **回避策・本番設計への引き継ぎ**:
  - Phase 4 本番の `notifier.rs` でも SPEC §8.8 どおり **壁時計の `last_checked_at` 差分（2 分超）** でスリープ復帰と「閉じているあいだの知らせ（過去 24 時間まで）」を判定する。
  - macOS では `NSWorkspaceDidWakeNotification`（既存依存 `objc2-app-kit` / `objc2-foundation` の feature 追加のみで新規クレートなし）を併用し、復帰直後の遅延なく即時確認を行える構成とする。
  - なお「閉じているあいだの知らせ」の見出し境界（`fire_at <= いま - 2分` 厳密適用か、スリープ区間内すべてか）は Phase 4 開始時までに SPEC §8.8 と整合させる（後述 §5.2）。

---

### 0-12: SQLite（接続、PRAGMA、`user_version`、`VACUUM INTO`、SPEC §8.3）

- **判定**: **できた**
- **できたこと**:
  - `rusqlite 0.43.0`（同梱 SQLite `3.54.1`）で、`docs/SPEC.md` §8.3 の `migrations/0001_init.sql`（9 テーブル・8 インデックス・`date(col) IS col`・`strftime('%Y-%m-%d %H:%M', ...) IS ...`・厳格 `weekdays` `GLOB`・部分ユニーク制約等）が **一字一句変更なしでそのまま通る** ことを確認した。
  - 毎接続の PRAGMA（`WAL`, `foreign_keys = ON`, `synchronous = NORMAL`, `busy_timeout = 3000`）、`PRAGMA user_version` の 1 マイグレーション＝1 トランザクション管理（失敗時ロールバック・将来版 DB 拒否）、初期ボード「わたしのボード」＋3 列作成を確認した。
  - `VACUUM INTO ?1` パラメータバインドにより、日本語・空白・シングルクォート `'` を含むパスでも `-wal` なしで安全にバックアップでき、同秒連番・7 世代ローテーション・5 段階安全復元が動作することを `--check-sqlite` と単体テスト 8 件で確認した。
- **できないこと・制約**:
  - `PRAGMA user_version = N` は SQLite 仕様上パラメータバインド不可。
  - バックアップファイル名 `fuda-YYYY-MM-DD-HHMMSS.sqlite3` と同秒連番 `fuda-YYYY-MM-DD-HHMMSS-1.sqlite3` は `'-'`(ASCII 45) < `'.'`(ASCII 46) のため、単純な辞書順ソートだと連番なしのほうが新しいと誤判定される。
  - Windows では DB 接続が開いたままファイルを置換すると `ERROR_SHARING_VIOLATION` で失敗する。
- **回避策・本番設計への引き継ぎ**:
  - `PRAGMA user_version` は `u32` 値のみを明示整形して設定する。
  - `prune_old_backups` は `fuda-YYYY-MM-DD-HHMMSS[-<1以上の整数>].sqlite3` に厳密一致するファイルだけを対象とし、`(stamp, seq: usize)` タプルキー降順で古い世代を削除する。
  - 復元関数は稼働中接続を `&mut Option<Connection>` で受け取り、復元前バックアップ後に確実ドロップしてから `-wal`/`-shm`（`OsString` 連結で算出）を削除して一時ファイル置換する。復元検査では `1..=CURRENT_SCHEMA_VERSION` を許可し、再接続時にマイグレーションを適用する。

---

### 0-13: 内閣府祝日 CSV 変換スクリプトと `data/holidays_jp.csv`

- **判定**: **できた**
- **できたこと**:
  - `tools/update_holidays_jp.py` と `tools/test_update_holidays_jp.py`（ユニットテスト 6 件）を Python 3 標準ライブラリのみで実装した。
  - `--input`（オフライン変換）と `--fetch`（内閣府公式 CSV 取得）の両方を提供し、`data/holidays_jp.csv`（UTF-8・BOM なし・LF・ヘッダなし・厳密昇順の `YYYY-MM-DD,名前`、1955 年〜2027 年・1,067 件、`2026-11-23,勤労感謝の日` を含む）を生成した。
  - 4 桁年（`1948` 年以降）・ヘッダ 2 列・収録年の連続性（歯抜けなし）検証、HTTPS 固定（リダイレクト先含む）・5MB サイズ上限、`flush`/`fsync`＋`0o644` のアトミック書き込み、README への出典・更新手順記載まで完了した。
- **できないこと・制約**:
  - macOS の Python.org 版 Python 等では OpenSSL の CA 証明書ストア未構成により `urllib` が証明書検証エラーになる環境がある。
- **回避策・本番設計への引き継ぎ**:
  - 証明書検証を無効化せず、証明書エラー発生時のみ OS 標準 `curl`（TLS 検証有効・HTTPS 固定・5MB 上限）へフォールバックする仕組みを組み込んだ。
  - `fuda-core` の `holidays.rs`（Phase 3-7）からは `include_str!` でオフライン読み込みし、アプリ本体は一切ネットワークを使わない。

---

### 0-14: Slint MCP サーバー接続

- **判定**: **できた（`claude` CLI 直接接続のみ未確認）**
- **できたこと**:
  - `dev-mcp = ["slint/mcp"]`、`SLINT_EMIT_DEBUG_INFO=1`、`SLINT_MCP_PORT=9315` で起動し、Streamable HTTP `http://127.0.0.1:9315/mcp` へ接続して 18 ツール一覧・2 ウィンドウ（メイン窓＋知らせの窓）の要素ツリー・日本語アクセシビリティ情報・PNG スクリーンショット取得・アクセシビリティアクションによるタブ切替と知らせ表示を確認した。
  - 判明した規約と注意点を `CLAUDE.md` へ反映し、スパイク UI の全自作操作部品に `accessible-enabled` / `accessible-checkable` / `accessible-checked` を統一した。
- **できないこと・制約**:
  - 現環境に `claude` CLI が未導入のため、`claude mcp add` 経由の Claude Code 本体接続は未実施（Python HTTP JSON-RPC クライアントでプロトコル・全機能を実機確認済み）。
  - MCP サーバーは最初のウィンドウが `show()` されて stderr に `Slint MCP server listening on ...` が出るまでポートを開かない。また `GET /mcp` は `404` を返し `Transfer-Encoding: chunked` 非対応。認証なしのため `127.0.0.1` 以外へ公開してはならない。
  - Slint 1.19.0 の `query_element_descendants` は内部で最初から子孫再帰（`query_descendants()`）で始まるため、`queryStack` 先頭に `{"matchDescendants": true}` を入れると直下の子が漏れ深さ分だけ重複する。
  - Slint は `TextInput` 以外に `accessible-enabled` を自動付与しない。
  - `BackendSelector` は `SLINT_BACKEND=headless` 非対応（`create_backend()` 経路のみ）かつ `SystemTrayIcon` は macOS で AppKit 依存のため、MCP 検証は通常デスクトップの `winit` バックエンドで行う必要がある。
- **回避策・本番設計への引き継ぎ**:
  - `dev-mcp` は開発専用 feature とし、リリースビルドでは `--all-features` を使わず絶対に含めない。
  - 本番 `fuda-app` の自作操作部品（`FocusScope` 等）では `accessible-role`・`accessible-label`・`accessible-enabled: root.enabled;`・`accessible-action-default`（選択部品は `accessible-checkable` / `accessible-checked` も）を必須契約とする（`CLAUDE.md` に明文化済み）。

---

### 0-15: Slint テスト用バックエンドによる自動 UI テスト

- **判定**: **できた**
- **できたこと**:
  - `i-slint-backend-testing = "=1.19.0"`（`slint` と同一ライセンス・`Cargo.lock` 既存・新規推移的依存ゼロ）を `[dev-dependencies]` へ追加し、`build.rs` で `PROFILE == "debug"` のときのみ `CompilerConfiguration::new().with_debug_info(true)` を有効化する構成を確立した（`release` ビルドにはデバッグ情報を含めない）。
  - 同期ヘッドレス UI テスト 8 件（`ui_testing_spike.rs`: a11y アクション・`mock_single_click`・`WindowEvent` キー入力／`Ctrl+Shift+R`・`mock_drag`・`mock_elapsed_time` による `slint::Timer` モック発火・`ElementQuery` 全操作要素 a11y 監査・`with_winit_window` / `FudaTrayIcon` 安全動作）と、イベントループ統合テスト 1 件（`tests/ui_event_loop_spike.rs`: `init_integration_test_with_system_time()`＋`single_click().await`＋ワーカースレッドからの `invoke_from_event_loop`）が、並列および `--test-threads=1` の両方で通ることを確認した。
- **できないこと・制約**:
  - `init_no_event_loop()` は `thread_local!` を初期化するため、`--test-threads=1` で同一スレッドに複数テストが載ると 2 回目で panic する。
  - `init_integration_test_with_system_time()` はプロセスグローバル `EventLoopProxy` を使うため、同一テストバイナリ内で他のテストと混在させると競合する。
  - `slint::slint!` マクロは `build.rs` を通らないためデバッグ情報が付与されない。
  - `ElementHandle::find_by_accessible_label` 単独では親 `FocusScope` と子 `Text` の 2 件が一致する。
  - IME 変換中表示・他アプリ入力中のフォーカス非奪取・OS 通知・実ピクセル描画（文字切れ／折り返し崩れ）はヘッドレスのテスト用バックエンドでは検証できない。
- **回避策・本番設計への引き継ぎ**:
  - 本番 `fuda-app` では以下のテスト規約と役割分担を採用する:
    1. **テスト用バックエンド（ヘッドレス自動テスト・CI 常時実行）**: ボタン押下・キー入力・ショートカット・ドラッグ・`slint::Timer`（300ms 自動保存／30 秒知らせ確認）・全画面の a11y 属性監査を担保。`init_no_event_loop()` は `thread_local!` 1 回初期化ガード経由で呼び、`ElementQuery` は role＋label 併用、非同期イベントループ検証は `tests/*.rs` へ独立分離、`include_modules!()` または公開 UI 経由でテストする。
    2. **Slint MCP サーバー（開発時）**: 実描画スクリーンショット（960×640・26px 文字切れ確認）と稼働中 2 ウィンドウの要素ツリー／a11y 確認。
    3. **実機手動確認（フェーズ完了時）**: 日本語 IME 変換確定・他アプリ入力中のフォーカス非奪取・OS 通知・ログイン項目・実機スリープ復帰。

---

## 4. SPEC §13（まだ決まっていないこと）の整理と決定事項

ROADMAP Phase 0 完了条件に基づき、SPEC §13 の `#1`・`#2`・`#5` を以下のとおり整理・確定した（`docs/SPEC.md` および `docs/PROGRESS.md` へ反映済み）。

| # | 項目 | 決定内容 | 決定日・根拠 |
|---|---|---|---|
| **1** | Slint のライセンス | **GNU GPLv3（`GPL-3.0-only`）** | 2026-11-19 決定済み。Slint に LGPL 版はないため `GPL-3.0-only` に統一。 |
| **2** | このアプリのコードのライセンス | **GNU GPLv3（`GPL-3.0-only`）** | 2026-11-19 決定済み。`LICENSE`・`Cargo.toml`・`README` 整備済み。BIZ UDPゴシック（SIL OFL 1.1）は外部独立ファイル同梱＋実行時読込で分離（0-2）。 |
| **5** | 知らせの窓のフォーカスを奪わない方法が、ある OS でできなかったとき | **原則 4 最優先。フォーカスを奪う窓は出さない。** 非アクティブ最前面表示ができない OS・環境では、他アプリ入力中に知らせの窓を自動表示せず、**メインウィンドウ上部「いま出ている知らせ」欄＋OS 通知（無音）＋トレイ未確認表示**へフォールバックする。 | 2026-12-20 決定（Phase 0-16）。macOS は 0-7a で実現確認済み、Windows は 0-7b 実装済み・実機確認予定。 |

---

## 5. Phase 1 以降への引き継ぎ事項

### 5.1 依存クレートとライセンスの確認結果

Phase 0 スパイクで追加・選定した直接依存はいずれも SPEC §11.2 の許可ライセンス範囲内である（`auto-launch` は `option-ext` が `MPL-2.0` のため除外）。

| 用途 | 採用（または候補） | ライセンス | 備考 |
|---|---|---|---|
| UI / ビルド / UI テスト | `slint`, `slint-build`, `i-slint-backend-testing` (`=1.19.0`) | `GPL-3.0-only OR ...` | `i-slint-backend-testing` は `[dev-dependencies]` 専用 |
| DB | `rusqlite` `0.43.0` (`bundled`) | `MIT` | 同梱 SQLite `3.54.1` |
| エラー | `anyhow` `1.0.104`（app） | `MIT OR Apache-2.0` | `fuda-core` は `thiserror` を使用予定 |
| ウィンドウ制御（共通） | `raw-window-handle` `0.6.2` | `MIT OR Apache-2.0 OR Zlib` | 作業領域取得・非アクティブ表示 |
| macOS 固有 API | `objc2`, `objc2-app-kit`, `objc2-foundation`, `objc2-service-management`, `objc2-user-notifications`, `block2` | `MIT` / `Zlib OR Apache-2.0 OR MIT` | 知らせ窓・OS 通知・ログイン項目・スリープ復帰 |
| Windows 固有 API | `windows-sys` `0.61.2` | `MIT OR Apache-2.0` | 知らせ窓・Named Pipe・`HKCU\...\Run` |
| Win/Linux OS 通知 | `notify-rust` `4.19.0` | `MIT OR Apache-2.0` | `[target.'cfg(not(target_os = "macos"))'.dependencies]` 限定 |

### 5.2 Phase 1 開始前〜Phase 4 開始前に解決すべき残課題

1. **間接依存ライセンスの `deny.toml` 許可リスト整理（Phase 1〜9）**:
   - `slint 1.19.0` の間接依存に `BSL-1.0`（`clipboard-win`, `error-code`）と `Unlicense`（`ksni`）が含まれる。SPEC §11.2 / `deny.toml` の許可リストへ追加するかを確定する。
2. **`directories` クレートのライセンス事前確認（Phase 1 開始前）**:
   - `CLAUDE.md` / SPEC §8.1 で予定している `directories` クレートも `dirs-sys` → `option-ext`（`MPL-2.0`）へ依存する可能性がある。Phase 1 で `fuda-app` を作る前に `cargo metadata` で確認し、`MPL-2.0` が混入する場合は `spike/fuda-spike/src/single_instance.rs` のように OS API／標準環境変数（macOS `HOME/Library/Application Support`、Windows `SHGetKnownFolderPath` / `APPDATA`、Linux `XDG_DATA_HOME`）で直接解決する方式へ切り替えるか、ライセンス方針を決める。
3. **（C-4）ボード削除・列削除と `is_done_column` 制約の整理（Phase 1-2 `0001_init.sql` 適用前）**:
   - SPEC §8.3 / §8.5 におけるボード削除・列削除時のゴミ箱／しまったカードを含む `column_id`（`ON DELETE RESTRICT`）と Undo 設計、最後の 1 ボード削除可否、および `is_done_column`（0 個・複数個）の部分ユニーク制約を Phase 1 実装前に確定する。
4. **「閉じているあいだの知らせ」の見出し判定の統一（Phase 4 開始前）**:
   - SPEC §8.8 の文言どおり `fire_at <= いま - 2分` にするか、スリープ区間内（`last_checked_at < fire_at < いま`）で到来したものすべてを「閉じているあいだの知らせ」にするかを統一する。
5. **Windows 実機確認 7 項目と `claude` CLI 接続確認の追跡**:
   - 未確認の Windows 項目: `0-1b`, `0-3b`, `0-7b`, `0-8b(Win)`, `0-9(Win)`, `0-10(Win)`, `0-11(Win)`。Windows 環境確保時にスパイクまたは本番 `fuda-app` 上で検証し、結果を本書と `docs/ROADMAP.md` へ反映する。
   - `0-14` の `claude mcp add` 接続確認は `claude` CLI 導入環境で実施する。
