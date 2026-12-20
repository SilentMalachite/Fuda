# PROGRESS（作業の続きのメモ）

> セッションの始めに、まずこのファイルを読む。作業の区切りごとに書き直す。
> 途中で止まっても、次の人（次のセッションの AI も）がこのファイルだけで続きを始められるように書く。

最終更新: 2026-12-21

## いまの状態（1行）

Phase 1（1-1〜1-13）と最終コードレビューまでの指摘の修正が完了。次は Phase 2-1（書く欄の部品）。

## 次にやること（1つだけ）

ROADMAP Phase 2-1（書く欄の部品: Enter で追加、カーソルは残る、日本語入力の確定 Enter で追加しない）を実施する。

## 最後にやったこと

- Phase 1 最終レビューの 2 件を修正。`FudaButton` の最小寸法に内側ラベル領域の下限を反映し、`DetailPanel` 見出しの `Text` に `min-width: 0px` を設定して、2 列表示で長い日本語・URL タイトルを開いても［閉じる］ボタンが潰れず画面内に収まるようにした（M-1）。保存失敗の警告後に未保存入力を破棄して閉じた際、状態バーのエラーと「未保存」表示をリセットするようにした（L-1）。
- 長文日本語・URL タイトルでの 2 列 `DetailPanel` 表示検証 UI テスト 1 件を追加し、破棄クローズ時の状態リセット検証を拡張。全 168 件のテスト、整形、Clippy（通常・全 feature）がすべて通過。

## 決まったこと（日付つき。新しいものを上に）

- 2026-12-21 Phase 1 最終レビュー修正（M-1、L-1）
  - `FlexboxLayout` 内でボタンが `Theme.touch-min`（44px）まで縮小されてラベル文字がはみ出すのを防ぐため、`FudaButton` は `max(Theme.touch-min, content.min-width)` / `content.min-height` を最小寸法とする。`FlexboxLayout` 横並びの折り返し `Text` には `min-width: 0px` を明記する。
  - `AutosaveController::finish_for_close` で警告後の再クローズにより未保存下書きを破棄したときは、`draft_save_status` を「保存済み」へ戻し状態バーのエラーも消去する（Phase 4 のトレイ常駐からの再表示に備える）。

- 2026-12-20 Phase 1 レビュー第3版（M-1、L-1）
  - 「設定」と「いまの1つ」へ移るときは幅によらずカードのパネルを閉じる。起動時にこれらの画面と一緒に保存されていた古い `resume.card_id` も解除する。1列・2列の切替では同じボタンの配置とラベルだけを変え、パネルを閉じるときと設定画面を離れるときにフォーカス状態を明示的に解除する。
  - 見た目と前回の画面の保存に成功したときのエラー解除条件を共通化した。下書きの保存に失敗したときの「未保存」と終了警告は、見た目の保存では解除しない。

- 2026-12-20 Phase 1 レビュー第2版（M-1〜L-2）
  - パネルや設定画面でフォーカス中の部品が消えるときだけ、キーの受け取り先を戻す。Phase 2 でパネルに入力欄を足すときも `Bridge.detail-focused` に反映する。
  - Undo では同じ知らせの同じ回に新しい記録があればそちらを優先し、消えた記録だけを戻す。しまったカードをゴミ箱に移す操作は引き続き可能（SPEC §8.5 #10）。

- 2026-12-20 Phase 1 再レビュー修正（H-1〜L-2）
  - 終了時の保存失敗では初回の終了を止める。警告中に再び閉じたときも保存を試し、失敗が続くときだけ未保存の入力を破棄する。追加入力や警告を閉じる操作で初回の保護に戻す。イベントループは再実行しない。
  - 文字編集を履歴に積むだけでは状態バーの［元に戻す］は出さない。履歴の有無は `History::can_undo`、表示中のメッセージに添えるボタンは `Bridge.status-can-undo` で扱う。
  - 起動時は `settings::load_for_startup` で不正な項目だけ既定値に戻す。`dev-clock` が有効なときだけ `FUDA_FAKE_NOW` を読み、形式が不正なら起動前にエラーを返す。

- 2026-12-20 Phase 1 レビュー修正
  - Phase 2 で入力欄を接続するときは、`schedule_card_text_edit` と `finish_editing_session` が `false` を返したら編集の切替を中止する。DB が書き込み可能になったら、同じ操作で保存を再試行できる。
  - 文字サイズの選択肢は `FlexboxLayout` で同じボタンを再配置する。標準 `ScrollView` のスクロールにも「動きを減らす」を適用するため、Slint の既存依存 `i-slint-core = "=1.19.0"` を直接参照する。Slint 更新時は `MotionPreference` の扱いも確認する。
  - しまったカード・ゴミ箱のカードは元の位置が埋まっているときだけ同じ場所・列の先頭に戻す。移動で消える知らせの記録を退避し、Undo 時は同じ回に新しい記録があればそちらを優先する。

- 2026-12-20 Phase 1-13（設定画面の「見た目」UI と共通 `ChoiceButton` 設計）:
  - 排他選択ボタンを `ui/components/choice_button.slint` として共通化し、`accessible-role: radio-button`・`accessible-enabled`・`accessible-checkable`・`accessible-checked`・`accessible-action-default`・Enter/Space キー操作・太字＋下部アクセント下線（3px フォーカス枠内側配置）を標準化した（Phase 2 以降の日付 3 択・設定の他項目でも再利用する）。
  - 設定画面の各選択ボタンは将来項目が増えても読み上げ名が重複しないよう、`a11y-label` に「項目名：選択肢」（例: `動きを減らす：オン`）を付与した。
  - 4 択の「文字の大きさ」は 960×640・最大 26px でも横溢れしないよう `root.width < Theme.settings-wide-row-width || Theme.is-xlarge-or-more`（`ScrollView` の外幅基準でスクロールバー振動を防止）で 2×2 へ折り返し、画面全体を `ScrollView` で縦スクロール可能とした。

- 2026-12-20 Phase 1-12（`autosave.rs` の 300ms デバウンスと 1 欄 1 単位 Undo 設計）:
  - 入力中の 300ms 自動保存では `service::update_card_text` で DB へ即座に永続化しつつ、返却された `Command` を `AutosaveController` 内の `session_command` へ `try_merge_text_edit` で集約し、欄のフォーカス喪失・別カード切替・画面切替・Undo/Redo・アプリ終了時の `finish_editing_session()` で実質差分がある場合のみ 1 単位として `History` へ積む設計とした（SPEC §6.4, §10.2）。
  - 状態バー右端の「保存済み」は入力や 300ms 保存のたびに書き換えず、1 秒以上（`SAVING_INDICATOR_THRESHOLD`）かかったときだけ「保存中…」へ切り替える規則を `save_status_label_for_elapsed` として明文化した（SPEC §6.5）。
  - `AutosaveController` は `Rc<dyn Clock>` を受け取り、時刻依存テストも `FixedClock`＋`mock_elapsed_time` で実時間待ちなしに決定的に検証できる構成とした。

- 2026-12-20 Phase 1-11（`history.rs` と Undo / Redo ショートカット設計）:
  - `History::undo` / `redo` は `Command::undo` / `redo` の DB トランザクションが成功したときだけスタックを移動させ、失敗時はスタックを壊さずに状態バーへエラーメッセージを出す安全設計とした。
  - SPEC §6.1 の「文字の入力欄にフォーカスがあり、その欄の中で編集した内容があるあいだは欄の文字編集だけを戻す／やり直す」要件に備え、`Bridge.text-input-editing` が `true` のあいだは `capture-key-pressed` が `Ctrl/⌘+Z`・`Ctrl/⌘+Shift+Z`・`Ctrl+Y` を `EventResult.reject` で入力欄へ通す設計とした。
  - Undo / Redo 後は `sync_opened_card_from_db` で開いているカードのタイトルを最新値へ同期し、カードが作成取り消し等で消えた・非アクティブになった場合は右パネルを自動で閉じて `resume.card_id` もクリアする。

- 2026-12-20 Phase 1-10（データ保存先解決と `resume.rs` 設計）:
  - アプリのデータ保存先は `directories` クレート（`dirs-sys` → `option-ext` の `MPL-2.0` 依存）を使わず、`resume::resolve_data_dir()` で OS 標準の環境変数（macOS `$HOME/Library/Application Support/fuda`、Windows `%APPDATA%\fuda`、Linux `$XDG_DATA_HOME/fuda` / `$HOME/.local/share/fuda`、テスト・隔離用に `FUDA_DATA_DIR` 最優先）から直接解決する方針を確定した。
  - `fuda-core` が `pub use rusqlite::Connection;` を再公開し、`fuda-app` から `rusqlite` クレートへ直接依存しない構成とした（UI 層で生 SQL を書かない境界を維持）。
  - ウィンドウ寸法（`resume.window`）は Retina 等の倍率で膨らまないよう `Window::size().to_logical(scale_factor)` で論理ピクセルへ変換し、最小 960×640 以上・異常値上限以下に丸めて保存する。また前回開いていたカードが削除済み・しまったもの・不在になっていた場合は起動時に安全に閉じて `resume.card_id` を片付ける。

- 2026-12-20 Phase 1-9（グローバルショートカットと画面切替の設計）:
  - Slint 1.19.0 は macOS の ⌘ を `control`、物理 Control を `meta` に変換する。主修飾キーには全 OS で `event.modifiers.control` を使い、`Bridge.is-macos` は ⌘+Y を除外するために使う（Phase 1 レビューで訂正）。
  - `AppWindow` のルート `FocusScope` は `init => { root-focus.focus(); }` で起動直後からキーボードショートカットを受けられるようにし、`focus-on-click: false` にして背景クリックで意図せずフォーカスが外れないようにした。
  - 狭い 1 列表示中に別画面へ切り替えたときは開いていた右パネルを自動的に閉じ、移動先の画面見出しが必ず見えるようにした。

- 2026-12-20 Phase 1-8（全体配置と Slint レイアウト規約）:
  - `AppWindow` の `is-narrow`（`self.width < Theme.narrow-threshold || Theme.is-xlarge-or-more`）で子レイアウトを切り替える場合、ルート `VerticalLayout` に `x: 0px; y: 0px; width: 100%; height: 100%;` を明示してレイアウト最小幅から `Window.width` へのバインディングループを断つ（最小寸法は `Window` の `min-width` / `min-height` で保証する）。
  - `StatusBar` は `vertical-stretch: 0` を明示して下部の帯高さを保ち、`DetailPanel` は狭いとき `horizontal-stretch: 1`、通常時は `width: Theme.detail-panel-width`（360px）と分岐させてサイドバーを圧迫しない構成とした。
  - `Theme.sidebar-width: max(200px, root.font-base * 8.5)`（16〜22px は 200px、26px は 221px）とし、最小ウィンドウ 960×640・最大文字 26px でもサイドバー 9 項目すべてが 44px 以上かつスクロールなしで 1 画面内に収まることを確認した。

- 2026-12-20 Phase 1-7（`fuda-app` クレートと `Theme` / `Bridge` の設計）:
  - `crates/fuda-app` は `src/lib.rs`（`bridge`, `fonts`, `ui`）と `src/main.rs` を分離し、`#![deny(clippy::unwrap_used, clippy::expect_used)]`（Slint 生成領域とテストのみ局所許可）を適用した。新規クレート追加や `Cargo.lock` への外部依存追加はゼロ（既存の `fuda-core`・`slint`・`slint-build`・`anyhow`・`i-slint-backend-testing` のみ使用）。
  - `ui/theme.slint` に SPEC §7.1〜§7.5 の全トークン（3 配色 × 12 色、カード色 7 種の `card-color-brush`、4 文字サイズ、`is-xlarge-or-more`、`motion-duration`）を集約し、`ui/bridge.slint` には `PlaceKind` に加えて 9 画面用の `ViewKind` を定義した（`CardRow.color` は型安全な `CardColorKind` とした）。
  - `fuda-app/Cargo.toml` に開発専用フィーチャー `dev-preview = ["slint/live-preview"]`、`dev-mcp = ["slint/mcp"]`、`dev-clock = []` を配置し、いずれも既定ビルド（リリース）には含めない構成とした。

- 2026-12-20 Phase 1-6（`repo/settings.rs` の設計）:
  - SPEC §8.4 の全 20 キーを `repo::settings` の定数・型付き getter/setter・`load_all() -> CoreResult<AppSettings>` として実装し、未設定キーは SPEC §5.12 の既定値（標準 16px、やさしい、動きを減らす ON、月曜始まり、右上、OS 通知 ON、朝 08:00、夜 20:00、うしろで動き続ける、ログイン起動 OFF、初回画面 `inbox`、週間表示 `week`）を返す設計とした。
  - `serde_json` 1.0.154（`MIT OR Apache-2.0`、既存 `Cargo.lock` と同一）を `fuda-core` の `[dev-dependencies]` から `[dependencies]` へ昇格させ、`resume.window`（`{"w":1280,"h":800}`）の読み書きに使用した（新規推移的依存ゼロ）。

- 2026-12-20 Phase 1-5（`command.rs` と Undo / Redo 復元設計）:
  - `service.rs` のすべての変更関数は `CoreResult<ActionResult<T>>`（`value` と `command` の組）を 1 トランザクションで返す設計に統一した（SPEC §9.2）。
  - `CardSnapshot` は `Card` に加えて `steps`・`recurrence`・`recurrence_skips`・`reminders` を元 ID ごと保持し、場所移動やゴミ箱操作の Undo で消えた付帯データまで完全に復元できるようにした。また `repo::reminders::replace_all_for_card` は一覧に差分がない場合にテーブルを書き換えないことで、無関係な操作の Undo で既存 `reminder_log` が CASCADE 削除されるのを防ぐ。
  - `Command::UpdateCardText` に `try_merge_text_edit` を用意し、Phase 1-11 / 1-12 で 300ms 自動保存中の連続入力を「1 欄に入ってから出るまで＝1 単位」（SPEC §6.4）へまとめられるようにした。

- 2026-12-20 Phase 1-4（`repo/` と `service.rs` の基本設計）:
  - `reorder_cards` は `ReorderScope::Place` / `ReorderScope::BoardColumn` の全件指定だけでなく、「やること」のまとまり内など部分集合の ID 列も受け取れる設計とした。元の全体順で部分集合が占めていた位置へ新しい順序をはめ込み、入れ物全体の全アクティブカードへ重複のない `position`（`0..N`）を 1 トランザクションで振り直す（SPEC §8.5 #9）。
  - `search_text` の再構築は `service::build_search_text` に 1 か所へ集約し、現段階では小文字化＋カタカナ→ひらがな変換を実施（Phase 6-4 で `unicode-normalization` の NFKC を `search::normalize` として統合する）。
  - `set_card_done`・`move_card`・`trash_card`・`archive_card` は 1 トランザクション内で不変条件 #7（アクティブな `reminder_log` の片付け）および #13（`focus.card_id` の自動解除）まで一貫して適用する。

- 2026-12-20 Phase 1-3（`dates.rs` と `Clock` 設計）:
  - テスト用の `FixedClock` に加え、`dev-clock`（`FUDA_FAKE_NOW`）向けに指定時刻から実時間に合わせて進む `OffsetClock` を `dates.rs` に用意した。`Local::now()` は `SystemClock` と `OffsetClock` の内部に閉じ込め、他のコア処理は必ず `&dyn Clock`（または `C: Clock`）経由で時刻を受け取る。
  - `format_date_relative` は年またぎの「明日」「昨日」（例: 12/31 基準の 1/1 は「明日」）を年判定より先に判定し、それ以外は同年「11月25日（水）」・別年「2027年1月5日（火）」とした（SPEC §6.6）。
  - 依存追加（`[workspace.dependencies]` および `crates/fuda-core`）: `chrono` 0.4.45（`MIT OR Apache-2.0`、既存 `Cargo.lock` と同一で新規推移的依存ゼロ）。

- 2026-12-20 Phase 1-2（C-4 確定・`0001_init.sql`・`db.rs` 実装）:
  - （C-4 確定）`columns.is_done_column` は `CREATE UNIQUE INDEX idx_columns_one_done_per_board ON columns(board_id) WHERE is_done_column = 1;` で 1 ボード最大 1 列（0 個または 1 個）に制限した。できた列がないボードへ「できた」のやることカードを移すときは、いちばん左の列へ入れ `done_at` を外す（元に戻すで復元）。
  - （C-4 確定）`cards.column_id` の `ON DELETE RESTRICT` を安全網として維持し、列削除時は **しまったもの・ゴミ箱を含む** 対象列の全カードを残るいちばん左の列へ移動（移先列の `is_done_column` に合わせて `done_at` を整合）、ボード削除時は対象ボードの全カードを「やること」へ移動（できた列は `done_at` 保持、`archived_at`/`deleted_at` 保持）したうえで削除し、Undo 時に元 ID ごと完全復元する方針とした。また、最後の 1 ボードは最後の 1 列と同様に削除不可（メニューに出さない）とした。
  - `fuda-core` に `rusqlite`（workspace の `0.43.0`, `features = ["bundled"]`, `MIT`、既存 `Cargo.lock` と同一）を追加し、初回起動の既定ボード作成は `now_ms: i64` 引数で時刻を受け取る形にして `Clock` 依存規約を保った。

- 2026-12-20 Phase 1-1（`fuda-core` 土台・`model.rs` 設計）:
  - `crates/fuda-core` は Slint に依存せず、`#![deny(clippy::unwrap_used, clippy::expect_used)]`（テストモジュールのみ局所許可）で運用する。
  - `ReminderKind` は不正な組み合わせを型で防ぐタグ付き enum（`BeforeStart { minutes_before: u16 }` / `DayTime { day_offset: i8, at_time: String }`）とし、`Column::wip_limit` は `Option<u32>`、`position` は先頭追加（最小値 − 1）で負数を取り得るため `i64`、`Weekday` は ISO 1〜7 の enum として CSV の厳密パースと昇順・重複除去フォーマットを提供する。
  - 依存追加（`[workspace.dependencies]` および `crates/fuda-core`）: `serde` 1.0.229（`features = ["derive"]`）、`thiserror` 2.0.21、`serde_json` 1.0.154（`fuda-core` の `[dev-dependencies]`）— いずれも `MIT OR Apache-2.0`、既存 `Cargo.lock` と同一で新規推移的依存ゼロ。

- 2026-12-20 Phase 0-16（`docs/spike-report.md` まとめ・SPEC §13 #5 確定・Phase 0 技術選定の仕様反映）:
  - SPEC §13 #5（知らせの窓のフォーカス非奪取がある OS でできない場合）は **SPEC §2 原則 4 を最優先し、フォーカスを奪う窓は出さない** 方針で確定した。非アクティブ最前面表示ができない OS・環境では他アプリ入力中に知らせの窓を自動表示せず、メインウィンドウ上部「いま出ている知らせ」欄＋OS 通知（無音）＋トレイ未確認表示へフォールバックする（macOS は 0-7a で実現確認済み、Windows は 0-7b 実装済み・実機確認予定）。
  - 0-8（閉鎖後の継続）ができない環境では設定を「アプリを終わる」扱いにし状態バー・設定画面で明示＋次回起動時「閉じているあいだの知らせ（24時間）」で補う。0-8b（二重起動防止）は `fuda.lock` 排他ロックを最優先の防波堤とし、ローカル IPC 失敗時は DB・タイマーを開かず静かに終了する。
  - Phase 0 の技術選定（0-6: 自作 `PopupWindow`＋`Theme` ピッカー、0-9: macOS `UNUserNotificationCenter` / Win・Linux `notify-rust`、0-10: `auto-launch` 不採用・OS API 直接操作、0-15: `i-slint-backend-testing` 採用）を `docs/SPEC.md` と `CLAUDE.md` に反映した。

- 2026-12-20 Phase 0-15（Slint 1.19.0 テスト用バックエンドによるヘッドレス UI テスト方針の確定）: `i-slint-backend-testing = "=1.19.0"`（`slint` と厳密一致の内部クレート、`[dev-dependencies]` 専用）により、ディスプレイなしの CI 環境でもボタン押下・文字入力・ショートカット・`DragArea`/`DropArea` ドラッグ・`slint::Timer` モック時間発火・全操作要素の a11y 自動監査を自動テストできることを確定した。本番 `fuda-app` では以下の規約を採用する: (1) `build.rs` で `PROFILE == "debug"` のみ `with_debug_info(true)` を有効化する（`slint::slint!` マクロは `build.rs` を通らないため統合テストも `include_modules!()` または `fuda-app` の公開 UI 経由でテストする）、(2) 通常の同期テストは `init_no_event_loop()` を `thread_local!` フラグでスレッド当たり 1 回だけ初期化するラッパー経由で呼び出し（`--test-threads=1` 時の 2 回目 panic 防止）、`mock_elapsed_time` で動的要素ツリー確定と `slint::Timer`（300ms 自動保存／30秒知らせ確認）を実時間待ちなしで検証する、(3) `ElementHandle::find_by_accessible_label` 単独では親 `FocusScope` と子 `Text` の 2 件が一致するため `ElementQuery` で `match_accessible_role` と `match_accessible_label` を必ず併用する、(4) `capture-key-pressed` は子孫フォーカス時のみ発火するためショートカット検証前に要素へフォーカスを当てる、(5) `init_integration_test_with_system_time()` による非同期 `single_click().await` やワーカースレッドからの `invoke_from_event_loop` 検証はプロセスグローバル `EventLoopProxy` 制約のため `tests/*.rs` の独立統合テストに 1 テストとして分離する、(6) IME 変換中表示・他アプリ入力中のフォーカス非奪取・OS 通知・実ピクセル描画／文字切れはテスト用バックエンドでは検証できないため、Slint MCP サーバーおよび手動実機確認と役割分担する。
- 2026-12-20 依存追加（`spike/fuda-spike` `[dev-dependencies]`）: `i-slint-backend-testing` `=1.19.0`（`GPL-3.0-only OR LicenseRef-Slint-Royalty-free-2.0 OR LicenseRef-Slint-Software-3.0`、`slint` と同一ライセンス・`Cargo.lock` 既存・新規推移的依存ゼロ・リリースバイナリ非混入）をヘッドレス UI テスト用に `[dev-dependencies]` へ追加。

- 2026-12-01 Phase 0-14（Slint 1.19.0 MCP サーバーの接続仕様・罠・自作部品 a11y 契約）: `dev-mcp = ["slint/mcp"]` は開発専用（リリースビルドでは `--all-features` を使わず含めない）とし、ビルド時 `SLINT_EMIT_DEBUG_INFO=1`（`slint-build` が自動再ビルド）＋実行時 `SLINT_MCP_PORT=9315` で Streamable HTTP `http://127.0.0.1:9315/mcp` を使う（`localhost` は IPv6 `::1` 優先で失敗しうるため `127.0.0.1` 推奨、認証なしのため `SLINT_MCP_HOST` を `0.0.0.0` 等へ公開禁止、PowerShell では `try ... finally { Remove-Item ... }` で環境変数残留を防ぐ）。MCP サーバーは `set_window_shown_hook` により最初のウィンドウが `show()` されて `Slint MCP server listening on ...` が出たあとにポートを開く（HTTP 実装は `GET /mcp` に `404` 返却・`Transfer-Encoding: chunked` 非対応）。また Slint 1.19.0 の `query_element_descendants` は内部で最初から `query_descendants()`（子孫再帰）で始まるため、サーバー説明文と異なり `queryStack` 先頭に `{"matchDescendants": true}` を入れずフィルタ条件のみ渡す（入れると直下の子が漏れ深さ分だけ重複する）。さらに Slint は `TextInput` 以外に `accessible-enabled` を自動付与しないため、本番 `fuda-app` の自作操作部品（`FocusScope` 等）では `accessible-role`・`accessible-label`・`accessible-enabled: root.enabled;`・`accessible-action-default`（選択部品は `accessible-checkable` / `accessible-checked` も）を必須とする。`BackendSelector` は `SLINT_BACKEND=headless` 非対応（`create_backend()` 経路のみ対応）かつ `SystemTrayIcon` は macOS で AppKit 依存のため、MCP 実機検証は通常デスクトップの `winit`＋FemtoVG OpenGL バックエンドで行う。

- 2026-11-30 Phase 0-13（祝日 CSV 変換方式と `data/holidays_jp.csv` 形式の確定）: 変換スクリプト `tools/update_holidays_jp.py` は Python 3 標準ライブラリのみで実装し、`--input`（オフライン変換）と `--fetch`（内閣府公式 CSV 取得）の両方を提供する。出力 `data/holidays_jp.csv` は UTF-8・BOM なし・LF 改行・ヘッダなし・厳密昇順の `YYYY-MM-DD,名前` 形式（現時点で 1955年〜2027年・1,067 件）とし、`fuda-core` から `include_str!` でオフライン読み込みする。変換時は 4 桁年（`1948` 年以降）・ヘッダ 2 列・収録年の連続性（歯抜けなし）を検証し、`flush`/`fsync`＋`0o644` のアトミック書き込みを行う。`--fetch` は初期 URL・リダイレクト先とも `https://` に固定＋5 MB 上限とし、macOS の Python.org 版 Python で OpenSSL の CA 証明書検証エラーが出た場合のみ、証明書検証を無効化せず OS 標準 `curl` へフォールバックする。

- 2026-11-30 Phase 0-11・0-12 レビュー反映（本番移植時の安全契約の確定）: バックアップ復元関数は稼働中の接続を `&mut Option<Connection>` で受け取って復元前バックアップ後に確実ドロップする形とし（Windows `ERROR_SHARING_VIOLATION` 回避）、`-wal`/`-shm`/`.restoring` は `OsString` 連結で扱う。また自動バックアップのローテーション対象は `fuda-YYYY-MM-DD-HHMMSS[-<1以上の整数>].sqlite3` に厳密一致するファイルだけに限定し、復元検査では `1..=CURRENT_SCHEMA_VERSION` を許可して再接続時にマイグレーションを適用する。UI の選択ボタンは `accessible-checkable` / `accessible-checked` と非色覚視覚区別（下線・ウェイト）を必須とする。

- 2026-11-30 Phase 0-12（SPEC §8.3 スキーマの無改変適用と `VACUUM INTO ?1`・世代管理の確定）: `rusqlite 0.43.0`（SQLite 3.54.1）で `docs/SPEC.md` §8.3 の `0001_init.sql`（`date(col) IS col`、`strftime('%Y-%m-%d %H:%M', ...) IS ...`、厳格 `weekdays` `GLOB`、部分ユニーク制約等）が一字一句変更なしでそのまま通ることを確認した。`PRAGMA user_version` は SQLite 仕様上パラメータバインド不可のため `u32` 値を明示整形して設定し、バックアップの `VACUUM INTO ?1` はパラメータバインドのみで日本語・空白・`'` を含むパスでも `-wal` なしで安全に動作することを確認した。また `prune_old_backups` では `'-'`（ASCII 45）< `'.'`（ASCII 46）により辞書順ソートだと `fuda-YYYY-MM-DD-HHMMSS.sqlite3` が同秒連番 `-1`, `-2` より新しいと誤判定されるため、`(stamp, seq: usize)` タプルキーの降順で古いものを落とす方式に確定した。

- 2026-11-30 Phase 0-11（スリープ復帰時の `slint::Timer` 設計と壁時計 `last_checked_at`＋`NSWorkspaceDidWakeNotification` 併用方針）: `i-slint-core 1.19.0` の `TimerList::activate_expired` は期限切れの繰り返しタイマーを 1 回だけコールバック実行し次回期限を `self.now() + duration` で再計算するため、スリープ中の未発火分が復帰時にまとめて連打されない。一方 `Platform::duration_since_start()` は `std::time::Instant::now()` に依存し、macOS（`CLOCK_UPTIME_RAW`）や Linux（`CLOCK_MONOTONIC`）ではスリープ中に時計が停止して復帰後のタイマー発火が残り周期分だけ遅れる。そのため Phase 4 本番の `notifier.rs` でも SPEC §8.8 どおり壁時計の `last_checked_at` 差分（2分超）でスリープ復帰と「閉じているあいだの知らせ（過去24時間まで）」を判定し、必要に応じて macOS の `NSWorkspaceDidWakeNotification` で復帰直後の即時確認を行える構成とする。
- 2026-11-30 依存フィーチャー追加（`spike/fuda-spike`）: 既存依存 `objc2-app-kit` に `NSWorkspace`、既存依存 `objc2-foundation` に `NSNotification`・`NSOperation`・`block2` のフィーチャーのみを追加（新規クレート・新規ライセンス追加なし）。

- 2026-11-30 Phase 0-10（起動時自動起動の方式確定・`auto-launch` 不採用）: `auto-launch 0.6.0`（`MIT`）は非 Windows 依存の `dirs` → `dirs-sys` → `option-ext 0.2.0`（`MPL-2.0`）が `CLAUDE.md` / SPEC §11.2 の許可ライセンス外であり、さらに Windows `Run` 値の未クォート・macOS `SMAppService` の `RequiresApproval` 判定不可・XML エスケープ欠落の課題があるため不採用とした。代わりに macOS（13+）の配布版（`.app` バンドル＋コード署名）は Apple 公式 `SMAppService.mainAppService()`（`objc2-service-management 0.3.2`）を主方式とし、開発時等の未バンドルフォールバックや診断用に `LaunchAgent` plist（XML エスケープ＋`AssociatedBundleIdentifiers` 付き）を用意する。Windows は既存の `windows-sys`（`Win32_System_Registry`）で `HKCU\SOFTWARE\Microsoft\Windows\CurrentVersion\Run`（実行パスを必ず `"..."` でクォート）と `Explorer\StartupApproved\Run` を直接操作し、Linux は標準ライブラリのみで `$XDG_CONFIG_HOME/autostart/*.desktop` を扱う構成とする。
- 2026-11-30 依存追加（`spike/fuda-spike`）: macOS 向けに `objc2-service-management` 0.3.2（`Zlib OR Apache-2.0 OR MIT`、推移的に追加された `objc2-security` 0.3.2 も `Zlib OR Apache-2.0 OR MIT`）を追加し、Windows 向け既存 `windows-sys` 0.61.2 に `Win32_System_Registry` feature を追加した（`auto-launch`・`option-ext` 等の `MPL-2.0` 依存は追加しない）。

- 2026-11-30 Phase 0-9（macOS OS 通知の方式確定）: macOS 27.2.1 実機で `notify-rust 4.19.0` 既定バックエンド（`mac-notification-sys` / 非推奨 `NSUserNotificationCenter`）では通知が出ず、`preview-macos-un` feature も `mac-usernotifications 0.3.1` が存在しない `futures-timer ^3.0.4` を要求して解決不能だった。そのため macOS は Apple 公式の `UNUserNotificationCenter` を `objc2-user-notifications` 経由で直接呼び出す方式（`.app` バンドル必須、未バンドル時は ObjC 例外クラッシュを避けて安全にエラー記録し「知らせの窓」のみで通知、前面表示でも無音バナー＋一覧表示できるよう `UNUserNotificationCenterDelegate` を登録し `Alert` のみ権限要求・`sound = None`）を採用し、Windows / Linux は `notify-rust 4.19.0` を使う構成とする。
- 2026-11-30 依存追加（`spike/fuda-spike`）: macOS 向けに `objc2-user-notifications` 0.3.2（`Zlib OR Apache-2.0 OR MIT`）と `block2` 0.6.2（`MIT`、既存 `Cargo.lock` と同一）を直接依存へ追加し、`objc2-foundation` に `NSBundle`・`NSError` を追加。Windows / Linux 向けには `notify-rust` 4.19.0（`MIT OR Apache-2.0`、推移的依存もすべて `MIT` / `MIT OR Apache-2.0` を `cargo metadata` で確認済み）を `[target.'cfg(not(target_os = "macos"))'.dependencies]` として配置（Windows の `tauri-winrt-notification 0.8.1` は `sound_name` 未指定で `<audio silent="true"/>` 無音、独自 AppUserModelID はスタートメニュー `.lnk` 登録が必要）。

- 2026-11-30 Phase 0-8b（二重起動防止と非ブロッキングローカル IPC）: DB・Slint 初期化より前に `fuda.lock` を `std::fs::File::try_lock` で排他取得し、`WouldBlock` 時はネットワークを使わないローカル IPC（Unix は `AF_UNIX` `fuda.ipc`［`0o600`、macOS 104 バイト制限超過時は `/tmp` へ退避］、Windows は Named Pipe）へ最大 5 回×100ms リトライで通知して静かに終了する構成を採用。Unix 側は `Drop` 時のデッドロックを防ぐため `UnixListener::set_nonblocking(true)`＋25ms 間隔ループとし、`accept()` 後のクライアントソケットは macOS/BSD の継承対策で `set_nonblocking(false)` へ戻す。また別スレッドから `Rc<RefCell<...>>` を触らないよう `SpikeWindow` の中継コールバック＋`slint::invoke_from_event_loop` でメインスレッドへ戻す方針を確定。

- 2026-11-29 Phase 0-8（`SystemTrayIcon` とイベントループ継続）: Slint 1.19.0 の `SystemTrayIcon` は非空の `icon` 設定＋`visible: true` で自動的に `SlintContext::keep_alive()` を保持するため、`ui.run()` の代わりに `ui.show()?` / `tray_ui.show()?` / `slint::run_event_loop()?` を呼ぶだけでメインウィンドウ閉鎖後もイベントループと `slint::Timer` が動き続ける設計を実装。また `FudaTrayIcon` 継承時の `clicked` は `ui/tray.slint` 内で `clicked => { root.open-app(); }` として転送し、トレイ非表示中にメイン窓を閉じた場合は終了漏れ防止のため `quit_event_loop()` するガードを採用。

- 2026-11-29 Phase 0-7（`i-slint-backend-winit 1.19.0` / `winit 0.30.13` のフォーカス・配置設計）: Slint の `Window::show()` は内部で `winit_window.set_visible(true)`（macOS は無条件に `makeKeyAndOrderFront`、Windows は 2 回目以降 `SW_SHOW`）を呼ぶため、`with_active(false)` だけではフォーカス奪取を防げない。macOS では `WinitWindow` の `canBecomeKeyWindow`/`canBecomeMainWindow` を `show()` 実行中のみ一時抑止して `orderFrontRegardless()`＋`NSFloatingWindowLevel`＋`CanJoinAllSpaces | FullScreenAuxiliary` で前面表示し、Windows では `show()` 中のみ `WS_EX_NOACTIVATE` と `SetWindowPos(HWND_TOPMOST, ..., SWP_NOACTIVATE)` を使う方式をスパイク実装。また macOS の `set_outer_position` が現窓高さで Y 反転するため `set_size` を必ず先行させること、`global Theme` はトップレベル `Window` ごとに別インスタンスのため `SpikeWindow` と `NoticeWindow` 双方へ `font-base` を同期すること、および `slint::fontique_012::shared_collection()` がプラットフォームを暗黙初期化するため `BackendSelector::select()` はフォント登録より先に呼ぶ必要があることを確定。
- 2026-11-29 依存追加（`spike/fuda-spike`）: `slint` に `unstable-winit-030`・`raw-window-handle-06` を有効化し、`raw-window-handle` 0.6.2（`MIT OR Apache-2.0 OR Zlib`）、`objc2` 0.6.5（`MIT`）、`objc2-app-kit` 0.3.2（`Zlib OR Apache-2.0 OR MIT`）、`objc2-foundation` 0.3.2（`MIT`）、`windows-sys` 0.61.2（`MIT OR Apache-2.0`）を直接依存に追加（いずれも既存 `Cargo.lock` 内の間接依存と同一で、作業領域取得・非アクティブ最前面表示制御に使用）。

- 2026-11-29 Phase 0-6（`DatePickerPopup` / `TimePickerPopup` 調査）: Slint 1.19.0 標準の `DatePickerPopup` は `month_offset()` が日曜はじまり固定・英語固定・`mm/dd/yyyy` 入力固定・年リスト `2024..=2043` 固定で `Theme` 配色／26px 非追従、`TimePickerPopup` は 24時間表示（`use-24-hour-format: true`）は可能だが 2 重円アナログ時計盤がキーボード非対応・英語・`Theme` 非追従かつ入力モードに負数入力許可の制約がある。外部クレートは増やさず、本番（Phase 2〜3）では Slint の `PopupWindow`＋`Theme` による自作ピッカー部品へ差し替える回避策を 0-16 で確定する方針。

- 2026-11-28 Phase 0-5（`DragArea` / `DropArea`）: Slint 1.19.0 の `DragArea` は `DataTransfer::set_user_data` のみ設定すると `has_native_data()==false` となり、OS ネイティブドラッグを介さないインウィンドウ専用ドラッグ（外部テキスト等自動拒否）として動作する。各カード全体＋列末尾空き領域を `DropArea` として `event.position.y >= self.height / 2` で上下 3px 挿入線を切替（無操作境界は `DragAction.none`）、`DropArea`/`DragArea` 内の高さは `min-height`/`preferred-height` で明示伝播、モデル再構築時のキーボード／ボタン操作フォーカスは `pending-focus-card-id` / `pending-focus-role` と `init =>` で復元する方式を macOS 実機（960×640・26px 含む）で確認。

- 2026-11-20 Medium（M-1〜M-11）仕様確定: 予定の同時刻順は `created_at ASC, id ASC`、やること並び替えは `place = 'tasks'` 全体の `position` 振り直し、繰り返し起点日の「この回から先をやめる」はゴミ箱へ移す（曜日最低 1 つ必須）、入力欄の Undo（300ms 自動保存と連動＋テキスト入力欄内 `Ctrl/⌘+Z` 優先）、SQLite `CHECK` に `date(col) IS col`・厳格 `weekdays`・`strftime` 採用、さがすは空白区切り AND 検索、0:00 日付またぎは状態バー案内、時刻入力の午前/午後・桁数・区切り境界確定、状態バーの閉じる表記は［閉じる］（行・列の「…」は `accessible-label` 必須の例外）、`focus.card_id` 自動解除の Undo 復元および予定画面でのチェック済み表示維持を確定。
- 2026-11-20 H-4（スパイク品質・レイアウト修正）: `Theme` の余白は SPEC §7.1 どおり固定論理 px（`4/8/12/16/24/32`）とし、3px フォーカス枠の内側に選択下線を配置、コールバックでは `ImeViewSnapshot` を取り出して `RefCell` 借用解放後に Slint を更新、複数行文字数カウントは `\r\n` を `\n` に正規化する方式へ統一。
- 2026-11-20 H-3（バックアップ命名・復元安全化）: バックアップは `backups/fuda-YYYY-MM-DD-HHMMSS.sqlite3`＋`VACUUM INTO ?1` パラメータバインド、復元は設定画面内の 2 段階インライン操作とし、事前整合チェック・復元前バックアップ・接続クローズ・`-wal`/`-shm` 削除・一時ファイル置換の手順を確定。
- 2026-11-20 H-2（知らせアルゴリズム・不変条件 #7）: `reminder_log` の `state IN ('showing', 'again')` は 24時間窓外でも別経路で取得して「10分後にもう一度」の消失を防止、スリープ復帰は `last_checked_at` で判定、表示中に完了・移動された場合は即消去、同一条件・同時刻の重複知らせを DB 部分ユニーク制約と `service` で禁止し、知らせ追加時は他ログを消さないよう不変条件 #7 を改訂。
- 2026-11-20 H-1（WCAG 配色・トークン追加）: 操作要素用枠線 `border-control`（やさしい `#7D7A72` / くらい `#8E9C98` / はっきり `#000000`）と `danger` / `on-danger` を追加し、`hakkiri` の `accent` を `#083E7D`、カード色 `suna`（やさしい）を `#9E7B3A` に調整して全組合わせのコントラスト基準を満たすよう改訂。

- 2026-11-19 C-3（知らせの窓の到達性と配置）: 独立ウィンドウ間の `Tab` 移動仕様（旧 §6.1）を改訂し、知らせ表示中はメインウィンドウ上部にも「いま出ている知らせ」欄（Tab 順・`Ctrl/⌘+Shift+R` 到達）を同期表示するとともに、別窓は対象ディスプレイの作業領域（16px 余白、高さ上限 60%・スクロール＋［全部わかった］固定）へ配置する方針を確定。
- 2026-11-19 C-2（二重起動防止）: `fuda.lock` の OS 排他ロック（`std::fs::File::try_lock`）とローカル IPC（ネットワークソケット非使用、macOS/Linux は `fuda.ipc`、Windows は Named Pipe 等）で既存ウィンドウを手前に出し、DB 二重オープンと知らせ重複を防ぐ方針を確定（ROADMAP `0-8b` / `4-7b`）。
- 2026-11-19 C-1（GPLv3 × SIL OFL 1.1 分離）: `.slint` の `.ttf` 静的 `import`（`include_bytes!` 埋め込み）を廃止し、`BIZUDPGothic-Regular/Bold.ttf` と `OFL.txt` を独立ファイル（macOS `.app/Contents/Resources/fonts/`、Windows `<exe_dir>/fonts/`）として同梱して起動時に `slint::fontique_012::shared_collection()` 経由で読み込む方針を確定・`spike/fuda-spike` へ実装。
- 2026-11-19 ライセンスを GNU GPLv3（`GPL-3.0-only`）に統一して確定（Slint に LGPL 版はなく、オープンソース向けライセンス `GPL-3.0-only` にそろえる。`LICENSE`・`Cargo.toml`・`README.md`・`README.ja.md`・`SPEC.md` §11/§13 を整備済み）。
- 2026-11-19 Slint 1.19.0 は Text の line-height-factor をサポート。BIZ UDPゴシック（Regular/Bold とも unitsPerEm=2048, asc=1802, desc=-246, gap=0）の natural line height は厳密に 1.0000em のため、line-height-factor: 1.6 で SPEC §7.1 の目安 1.6 倍になる。
- 2026-11-19 Slint 1.19.0 の LineEdit / TextEdit は macOS の日本語 IME で変換中表示・変換確定 Enter 時の accepted 非発火・複数行改行とも正常動作を確認（Windows 確認は 0-3b として別途実施）。
- 2026-11-19 BIZ UDPゴシック（`googlefonts/morisawa-biz-ud-gothic` Version 1.051、SIL OFL 1.1）は `default-font-family: "BIZ UDPGothic"` で Regular(400) / Bold(700) とも参照可能。数字 `1` のみ幅が狭く（`1290` vs `1556/2048`）`tnum` も非搭載（Slint 1.19 側も OpenType feature 指定なし）のため、SPEC §7.4 に従い時刻欄を固定幅にして桁を揃える。
- 2026-11-19 `Cargo.toml` の `[workspace.dependencies]` で主要クレートを一元管理し、`slint` と `slint-build` は `=1.19.0` で完全一致させる。
- 2026-11-19 `rust-toolchain.toml` は当面 `channel = "stable"`（現環境 `rustc 1.100.0`、edition 2024）とし、Windows / CI 導入時に具体バージョン固定へ切り替える。
- 2026-11-19 依存追加（`spike/fuda-spike`）: `slint` 1.19.0 / `slint-build` 1.19.0 — UI フレームワークと `.slint` ビルド（実測 SPDX: `GPL-3.0-only OR LicenseRef-Slint-Royalty-free-2.0 OR LicenseRef-Slint-Software-3.0`）。
- 2026-11-19 依存追加（`spike/fuda-spike`）: `rusqlite` 0.43.0（`features = ["bundled"]`）— 同梱 SQLite（v3.54.1）の読み書き（MIT）。
- 2026-11-19 依存追加（`spike/fuda-spike`）: `anyhow` 1.0.104 — アプリ・スパイク側のエラー処理（MIT OR Apache-2.0）。
- 2026-11-19 Phase 0 の Windows 確認項目は macOS 先行で実装・検証し、Windows 固有の確認は別途 Windows 環境で行う。
- 2026-11-19 知らせは「知らせの窓」（いつも手前・フォーカスを奪わない・消すまで残る）が主。パソコンの通知は補助。音は MVP では作らない（P2、既定オフ）。
- 2026-11-19 知らせは fuda が動いているあいだだけ。ウィンドウを閉じてもトレイでうしろで動き続けるのを既定にする。閉じているあいだの知らせは、次に動いたとき 24時間ぶんまで出す。
- 2026-11-19 予定は5つ目の場所。予定の画面（スケジュール帳）は1日・1週間・1か月。日付のある やること・ボード のカードも、その日に見せる（置き場所は変えない）。
- 2026-11-19 予定の繰り返しは MVP（毎日／毎週／2週間ごと／毎月／毎年、この回だけ休み）。やることの繰り返しは P2。
- 2026-11-19 祝日は内閣府の CSV を同梱（毎年更新）。土日・祝日は色でなく文字で示す。
- 2026-11-19 アプリ名は **fuda**。
- 2026-11-19 扱うのは「カード」1種類。カードはいつも1か所にある。
- 2026-11-19 Slint には LGPL 版がない。Royalty-free License 2.0 を既定案にする（SPEC §11.1。Phase 0 のあとで最終決定）。
- 2026-11-19 フォントは BIZ UDPゴシックを同梱する。
- 2026-11-19 音・アニメーションは既定でオフ。確認ダイアログは「ゴミ箱を空にする」だけ。

## まだ決まっていないこと・質問

- SPEC §13 を見る。
- 敵対的レビューで判明した要検討事項（SPEC 反映・該当フェーズまでに判断）:
  - `slint 1.19.0` の間接依存に含まれる `BSL-1.0`（`clipboard-win`, `error-code`）と `Unlicense`（`ksni`）を SPEC §11.2 / `deny.toml` の許可リストへ追加するか（Phase 9 まで）。
  - Phase 4 開始時までに統一: 「閉じているあいだの知らせ」の見出し判定を SPEC §8.8 の文言どおり `fire_at <= いま - 2分` にするか、スリープ区間内（`last_checked_at < fire_at < いま`）で到来したものすべてにするかを確定する。

## わかっている問題

- エージェントのサンドボックス内で通常の `/Users/hiro/.cargo/bin/cargo` を実行すると、`~/.cargo/bin/rustup-init` の削除試行エラー（`Operation not permitted`）や、間接依存 `convert_case 0.10.0` に同梱された `rust-toolchain.toml`（`channel = "1.83.0"`）への `rustup` 同期エラーが発生する。回避策としてツールチェーン直下（`~/.rustup/toolchains/stable-aarch64-apple-darwin/bin`）を `PATH` の先頭に置いて実行している。
- `0-14`（Claude Code 本体［`claude mcp add`］からの接続確認）は現環境に `claude` CLI が未導入のため未実施（Python HTTP JSON-RPC クライアントによる Streamable HTTP 接続・全ツール動作は実機確認済み）。
- `0-11`（Windows での実機スリープ復帰挙動確認）は未確認。
- `0-10`（Windows での `HKCU\...\Run`・`StartupApproved\Run` 実機確認）は未確認。
- `0-9`（Windows での `notify-rust` 無音トースト・AppUserModelID 登録確認）は未確認。
- `0-8b`（Windows での二重起動防止・Named Pipe ローカル IPC 確認）は未確認。
- `0-7b`（Windows での知らせの窓のフォーカス非奪取・作業領域配置確認）は未確認。
- `0-3b`（Windows 日本語入力確認）は未確認。
- `0-1b`（Windows ビルド）は未確認。

## 測った数字

（Phase 3 以降で、予定の表示・さがす の速さなどを書く）
