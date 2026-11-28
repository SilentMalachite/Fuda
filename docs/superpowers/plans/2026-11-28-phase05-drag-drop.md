# Phase 0-5（DragArea / DropArea）実装計画

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** `spike/fuda-spike` に 4 つ目のタブ「0-5 ドラッグ」を追加し、Slint 1.19.0 の `DragArea` / `DropArea` による 2 列間・同一列内のカード移動、挿入線表示、キーボード・ボタン代替操作を動作検証できるようにする。

**Architecture:** カード配列・無操作境界判定・同一列インデックス補正・`DataTransfer` ペイロード変換・操作ログを純粋な Rust モジュール `src/board_drag.rs`（`BoardDragSpikeState`）へ分離して単体テストで固める。UI 層（`ui/phase05_drag_drop.slint` と `ui/main.slint`）は案 A（各カード全体＋列末尾空き領域を `DropArea` とし、カード上は `event.position.y >= self.height / 2` で上下の 3px 挿入線を切替）を実装し、`src/main.rs` では `RefCell` の借用を解放してからモデルを再構築する。

**Tech Stack:** Rust (edition 2024), Slint `=1.19.0` (`DragArea`, `DropArea`, `DataTransfer`, `ModelRc`, `VecModel`), `anyhow`

**Spec:** `docs/superpowers/specs/2026-11-28-phase05-drag-drop-design.md`

## Global Constraints

- `slint = "=1.19.0"` を使用し、新規クレートは追加しない。
- `#![deny(clippy::unwrap_used, clippy::expect_used)]` を維持する（テスト外で `unwrap` / `expect` / `panic!` を使わない）。
- 色・余白・文字サイズ・角丸・枠幅・不透明度はすべて `ui/theme.slint` の `Theme` トークンから参照し、`.slint` 内に数値・色を直書きしない。
- 画面文字列はすべて `@tr("...")`、全操作要素に `accessible-role` / `accessible-label` を付け、押せる場所は最小 44×44px（`Theme.touch-min`）・フォーカス枠は 3px（`Theme.focus-width`）とする。
- `DragArea` には `set_user_data` のみを設定し（`plain_text` 等は設定しない）、`drag-image` とアニメーションは一切入れない。
- コールバック内では `RefCell::borrow_mut()` の借用を解放してから Slint のモデル・プロパティを更新する（既存 H-4 パターンを踏襲）。
- サンドボックス内の `cargo` 実行は `PATH="$HOME/.rustup/toolchains/stable-aarch64-apple-darwin/bin:$PATH"` を先頭に付けて実行する（`docs/PROGRESS.md` の既知事項）。
- 1 タスク（Phase 0-5）完了時に `cargo fmt --all`、`cargo clippy --workspace --all-targets -- -D warnings`、`cargo test --workspace`、macOS 実機確認をすべて通す。

## Review Focus

1. **外部アプリ由来の `DataTransfer`（`plain_text` のみ／空／別型の `user_data`）**: `extract_dragged_card_id` が `None` を返し、`can-drop-card` / `drop-card` が `false` で拒否し、状態やログを変更しないこと（Task 1 でテスト）。
2. **無操作境界へのホバー・ドロップ（自分自身の上・直上カードの下半分・直下カードの上半分・末尾カードの末尾空き領域）**: `can_drop` が `false` を返して挿入線を出さず、`move_card` も状態・ログを変えないこと（Task 1 でテスト）。
3. **同一列内の前方→後方移動と後方→前方移動のインデックス補正**: `from < insert_at` の `insert_at - 1` 補正が末尾（`insert_at == len`）を含めて 1 つズレやパニックなく動作すること（Task 1 でテスト）。
4. **範囲外の引数（存在しない `card_id`、不正な `column_index`、範囲外の `insert_at`）**: `unwrap`/`expect` なしで安全に `false`（または `None`）を返すこと（Task 1 でテスト）。
5. **列の最後の 1 枚を移して空列にした後の再ドロップ＆端ボタン操作**: 空列への `insert_at = 0` ドロップが成功し、先頭カードの［上へ］・末尾カードの［下へ］・同一列指定の `move_to_column` が安全に無操作になること（Task 1 でテスト）。

## File Structure

- Create: `spike/fuda-spike/src/board_drag.rs` — ボード移動ロジック、`DraggedCardPayload`、`DataTransfer` 変換、初期カード 5 枚、スナップショット生成、単体テスト
- Modify: `spike/fuda-spike/ui/theme.slint` — ドラッグ・挿入線・無効ボタン・ボード列用のトークン追加
- Create: `spike/fuda-spike/ui/phase05_drag_drop.slint` — `SpikeBoardCard`、`CardActionButton`、`BoardCardItem`、`BoardColumnView`、`Phase05DragDropView`
- Modify: `spike/fuda-spike/ui/main.slint` — タブバー余白の微調整、4 つ目のタブ「0-5 ドラッグ」追加、`active-tab: 3`、Phase 0-5 用プロパティ・コールバック公開
- Modify: `spike/fuda-spike/src/main.rs` — `mod board_drag;`、`sync_board_view`、Phase 0-5 コールバック配線
- Modify: `docs/ROADMAP.md`, `docs/PROGRESS.md` — Phase 0-5 完了記録（実機確認後）

---

### Task 1: 純粋 Rust のボード移動ロジックと `DataTransfer` 変換（`board_drag.rs`）

**Files:**
- Create: `spike/fuda-spike/src/board_drag.rs`
- Modify: `spike/fuda-spike/src/main.rs`（`mod board_drag;` の宣言追加のみ）

**Interfaces:**
- Consumes: `slint::DataTransfer`
- Produces（`spike/fuda-spike/src/board_drag.rs`）:
  - `pub enum BoardColumn { Todo = 0, Doing = 1 }`
    - `pub fn from_index(index: i32) -> Option<Self>`
    - `pub fn as_index(self) -> i32`
    - `pub fn label(self) -> &'static str`（`"まだ"` / `"やっている"`）
    - `pub fn opposite(self) -> Self`
  - `pub struct BoardCard { pub id: i32, pub title: String, pub meta: String }`
  - `pub struct BoardViewSnapshot { pub todo_cards: Vec<BoardCard>, pub doing_cards: Vec<BoardCard>, pub log_text: String }`
  - `pub fn make_card_drag_data(card_id: i32) -> slint::DataTransfer`
  - `pub fn extract_dragged_card_id(data: &slint::DataTransfer) -> Option<i32>`
  - `pub struct BoardDragSpikeState`
    - `pub fn new() -> Self`
    - `pub fn reset(&mut self) -> String`
    - `pub fn can_drop(&self, card_id: i32, target_col: BoardColumn, insert_at: usize) -> bool`
    - `pub fn move_card(&mut self, card_id: i32, target_col: BoardColumn, insert_at: usize, via: &str) -> bool`
    - `pub fn move_up(&mut self, card_id: i32, via: &str) -> bool`
    - `pub fn move_down(&mut self, card_id: i32, via: &str) -> bool`
    - `pub fn move_to_column(&mut self, card_id: i32, target_col: BoardColumn, via: &str) -> bool`
    - `pub fn move_to_other_column(&mut self, card_id: i32, via: &str) -> bool`
    - `pub fn snapshot(&self) -> BoardViewSnapshot`

初期サンプルカード 5 枚（`BoardDragSpikeState::new` の固定値）:
- `BoardColumn::Todo`（3 枚）:
  1. `id: 1`, `title: "保険証と診察券をかばんに入れる"`, `meta: "今日 09:00"`
  2. `id: 2`, `title: "市役所で手続きする書類を確認して、必要な控えをファイルにまとめておく"`, `meta: "明日 14:00 ／ ステップ 1/3"`（26px 折り返し確認用）
  3. `id: 3`, `title: "牛乳とパンを買う"`, `meta: "期限なし"`
- `BoardColumn::Doing`（2 枚）:
  4. `id: 4`, `title: "歯医者の予約日時をメモする"`, `meta: "今日 15:30 ／ 知らせあり"`
  5. `id: 5`, `title: "洗濯物をたたむ"`, `meta: "ステップ 2/4"`

- [ ] **Step 1: `board_drag.rs` に最小スケルトンと失敗する単体テストを書く**

`spike/fuda-spike/src/main.rs` 先頭に `mod board_drag;` を追加し、`spike/fuda-spike/src/board_drag.rs` に上記公開型・スタブ実装と、Review Focus 5 件をすべて含む以下の単体テストを作成する。

```rust
#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;

    fn ids(cards: &[BoardCard]) -> Vec<i32> {
        cards.iter().map(|c| c.id).collect()
    }

    #[test]
    fn drag_data_roundtrip_and_rejects_external_or_wrong_user_data() {
        let dt = make_card_drag_data(2);
        assert!(!dt.is_empty());
        assert!(!dt.has_plain_text());
        assert!(!dt.has_image());
        assert!(!dt.has_file_paths());
        assert_eq!(extract_dragged_card_id(&dt), Some(2));

        // 外部アプリ由来の plain_text / 空 / 別型 user_data はすべて拒否
        assert_eq!(extract_dragged_card_id(&slint::DataTransfer::default()), None);
        let mut ext = slint::DataTransfer::default();
        ext.set_plain_text("外部テキスト".into());
        assert_eq!(extract_dragged_card_id(&ext), None);
        let mut wrong_type = slint::DataTransfer::default();
        wrong_type.set_user_data(Rc::new(String::from("not-a-card")));
        assert_eq!(extract_dragged_card_id(&wrong_type), None);
    }

    #[test]
    fn can_drop_rejects_noop_boundaries_and_invalid_inputs() {
        let mut state = BoardDragSpikeState::new();
        // 初期: Todo=[1, 2, 3], Doing=[4, 5]
        // 自分自身の上(idx=1)・直下(idx=2)は無操作境界
        assert!(!state.can_drop(2, BoardColumn::Todo, 1));
        assert!(!state.can_drop(2, BoardColumn::Todo, 2));
        // 先頭(0)と末尾(3)は有効
        assert!(state.can_drop(2, BoardColumn::Todo, 0));
        assert!(state.can_drop(2, BoardColumn::Todo, 3));
        // 末尾カード(3, idx=2)を末尾空き(3)へ置くのは無操作
        assert!(!state.can_drop(3, BoardColumn::Todo, 3));
        // 存在しないカード・範囲外 insert_at は false
        assert!(!state.can_drop(999, BoardColumn::Todo, 0));
        assert!(!state.can_drop(1, BoardColumn::Todo, 4));
        assert_eq!(BoardColumn::from_index(-1), None);
        assert_eq!(BoardColumn::from_index(2), None);
        // 無操作 move_card は状態もログも変えない
        assert!(!state.move_card(2, BoardColumn::Todo, 1, "ドラッグ"));
        assert!(state.snapshot().log_text.is_empty());
    }

    #[test]
    fn same_column_move_adjusts_index_forward_and_backward() {
        let mut state = BoardDragSpikeState::new();
        // 前方→後方: id=1 (idx=0) を insert_at=3 (末尾) へ → [2, 3, 1]
        assert!(state.move_card(1, BoardColumn::Todo, 3, "ドラッグ"));
        assert_eq!(ids(&state.snapshot().todo_cards), vec![2, 3, 1]);
        // 後方→前方: id=1 (idx=2) を insert_at=0 (先頭) へ → [1, 2, 3]
        assert!(state.move_card(1, BoardColumn::Todo, 0, "ドラッグ"));
        assert_eq!(ids(&state.snapshot().todo_cards), vec![1, 2, 3]);
        // 前方→中間: id=1 (idx=0) を insert_at=2 へ → [2, 1, 3]
        assert!(state.move_card(1, BoardColumn::Todo, 2, "ドラッグ"));
        assert_eq!(ids(&state.snapshot().todo_cards), vec![2, 1, 3]);
    }

    #[test]
    fn cross_column_move_including_empty_column_roundtrip() {
        let mut state = BoardDragSpikeState::new();
        // Doing=[4, 5] をすべて Todo へ移して空列を作る
        assert!(state.move_card(4, BoardColumn::Todo, 0, "ドラッグ"));
        assert!(state.move_card(5, BoardColumn::Todo, 2, "ドラッグ"));
        let snap = state.snapshot();
        assert_eq!(ids(&snap.todo_cards), vec![4, 1, 5, 2, 3]);
        assert!(snap.doing_cards.is_empty());
        // 空列への insert_at=0 ドロップが成功する
        assert!(state.can_drop(3, BoardColumn::Doing, 0));
        assert!(state.move_card(3, BoardColumn::Doing, 0, "ドラッグ"));
        assert_eq!(ids(&state.snapshot().doing_cards), vec![3]);
    }

    #[test]
    fn keyboard_and_button_moves_respect_boundaries_and_log_limit() {
        let mut state = BoardDragSpikeState::new();
        // 先頭の上移動・末尾の下移動・同じ列への移動は無操作
        assert!(!state.move_up(1, "ボタン"));
        assert!(!state.move_down(3, "ボタン"));
        assert!(!state.move_to_column(1, BoardColumn::Todo, "キーボード"));
        // 上下・列移動
        assert!(state.move_down(1, "ボタン"));
        assert_eq!(ids(&state.snapshot().todo_cards), vec![2, 1, 3]);
        assert!(state.move_up(1, "キーボード"));
        assert_eq!(ids(&state.snapshot().todo_cards), vec![1, 2, 3]);
        assert!(state.move_to_other_column(1, "ボタン"));
        assert_eq!(ids(&state.snapshot().todo_cards), vec![2, 3]);
        assert_eq!(ids(&state.snapshot().doing_cards), vec![4, 5, 1]);
        // ログ最大 12 件上限と reset
        for _ in 0..15 {
            let _ = state.move_to_other_column(1, "キーボード");
        }
        assert_eq!(state.snapshot().log_text.lines().count(), 12);
        let reset_log = state.reset();
        assert!(reset_log.contains("最初の状態"));
        assert_eq!(ids(&state.snapshot().todo_cards), vec![1, 2, 3]);
        assert_eq!(ids(&state.snapshot().doing_cards), vec![4, 5]);
    }
}
```

- [ ] **Step 2: テストが失敗することを確認する**

Run: `PATH="$HOME/.rustup/toolchains/stable-aarch64-apple-darwin/bin:$PATH" cargo test -p fuda-spike board_drag`
Expected: テスト失敗（スタブ実装のため `FAILED`）

- [ ] **Step 3: `board_drag.rs` の全ロジックを実装する**

- `struct DraggedCardPayload { card_id: i32 }` を定義し、`make_card_drag_data` は `DataTransfer::default()` に `set_user_data(Rc::new(DraggedCardPayload { card_id }))` のみ設定する（`plain_text` 等は設定しない）。
- `extract_dragged_card_id` は `data.user_data().and_then(|rc| rc.downcast_ref::<DraggedCardPayload>().map(|p| p.card_id))` で抽出する。
- `can_drop` は `find_card(card_id)` で `(from_col, from_idx)` を探し、`insert_at <= target_len` かつ `!(from_col == target_col && (insert_at == from_idx || insert_at == from_idx + 1))` を返す。
- `move_card` は `can_drop` を先に確認し、同一列で `from_idx < insert_at` なら `let final_idx = insert_at - 1;` に補正してから remove & insert する。移動ログは `VecDeque` の先頭へ追加して 12 件に `truncate` する（`#{seq} [{via}] 「{title}」を {from} → {to}（{pos}番目）へ移動` の形式）。
- `move_up` は `from_idx > 0` のとき `move_card(card_id, from_col, from_idx - 1, via)`、`move_down` は `from_idx + 1 < len` のとき `move_card(card_id, from_col, from_idx + 2, via)`、`move_to_column` は `from_col != target_col` のとき末尾 `target_len` へ移動、`move_to_other_column` は `move_to_column(card_id, from_col.opposite(), via)` を呼ぶ。
- `reset` は初期 5 枚に戻し、ログをクリアせず（または初期化後に）「最初の状態に戻しました」の 1 行を記録してその文字列を返す。

- [ ] **Step 4: テスト通過と clippy ゼロ警告を確認する**

Run: `PATH="$HOME/.rustup/toolchains/stable-aarch64-apple-darwin/bin:$PATH" cargo test -p fuda-spike board_drag && PATH="$HOME/.rustup/toolchains/stable-aarch64-apple-darwin/bin:$PATH" cargo clippy --workspace --all-targets -- -D warnings`
Expected: `board_drag::tests::*` 5 件すべて `ok`、clippy 警告 0 件。

---

### Task 2: `Theme` 拡張・`Phase05DragDropView` 作成・`main.slint` / `main.rs` 接続

**Files:**
- Modify: `spike/fuda-spike/ui/theme.slint`
- Create: `spike/fuda-spike/ui/phase05_drag_drop.slint`
- Modify: `spike/fuda-spike/ui/main.slint`
- Modify: `spike/fuda-spike/src/main.rs`

**Interfaces:**
- Consumes: Task 1 の `board_drag` 公開 API
- Produces:
  - `ui/theme.slint` 追加トークン:
    - `out property <float> drag-opacity: 0.4;`
    - `out property <float> disabled-opacity: 0.45;`
    - `out property <length> drop-line-height: 3px;`
    - `out property <length> drop-tail-min-height: 64px;`
    - `out property <length> board-col-min-height: 280px;`
  - `ui/phase05_drag_drop.slint` 公開型・コンポーネント:
    - `export struct SpikeBoardCard { card-id: int, title: string, meta: string, can-move-up: bool, can-move-down: bool }`
    - `export component Phase05DragDropView inherits Rectangle`
  - `ui/main.slint`（`SpikeWindow`）追加プロパティ・コールバック:
    - `in property <[SpikeBoardCard]> board-todo-cards;`
    - `in property <[SpikeBoardCard]> board-doing-cards;`
    - `in property <string> board-log-text: "";`
    - `pure callback make-card-drag-data(int) -> data-transfer;`
    - `callback can-drop-card(data-transfer, int, int) -> bool;`
    - `callback drop-card(data-transfer, int, int) -> bool;`
    - `callback move-card-up(int);`
    - `callback move-card-down(int);`
    - `callback move-card-to-col(int, int);`
    - `callback move-card-other-col(int);`
    - `callback reset-board();`

- [ ] **Step 1: `spike/fuda-spike/ui/theme.slint` に Phase 0-5 用トークンを追加する**

上記の 5 トークン（`drag-opacity`, `disabled-opacity`, `drop-line-height`, `drop-tail-min-height`, `board-col-min-height`）を `Theme` に追加する。既存の余白（固定論理 px）・配色トークンは変更しない。

- [ ] **Step 2: `spike/fuda-spike/ui/phase05_drag_drop.slint` を作成する**

以下の構成をすべて `Theme.*` トークンと `@tr("...")` のみで実装する（アニメーション・`drag-image` なし）。

1. `CardActionButton inherits FocusScope`:
   - `in property <string> label;`, `in property <string> accessible-name;`, `callback clicked();`
   - `min-height: Theme.touch-min; min-width: Theme.touch-min;`
   - `accessible-role: button; accessible-label: root.accessible-name != "" ? root.accessible-name : root.label; accessible-enabled: root.enabled;`
   - `enabled == false` のときは `opacity: Theme.disabled-opacity;` かつクリック・Enter/Space 押下を無視する。
   - ボタン文字は `font-size: Theme.font-small; line-height-factor: Theme.line-height;`、左右 padding は `Theme.space-2`（960×640・26px でも 1 行に 3 ボタンが余裕で収まる）。
   - 3px フォーカス枠（`root.has-focus ? Theme.focus-width : 1px`、`Theme.focus` / `Theme.border-control`）。
2. `BoardCardItem inherits FocusScope`:
   - 外側 `FocusScope` に `accessible-role: list-item;`、`accessible-label: @tr("{}（{}）", root.card.title, root.card.meta);`、3px フォーカス枠（`root.has-focus ? Theme.focus-width : 1px`）。
   - `key-pressed(event)` で `(event.modifiers.control || event.modifiers.meta)` 押下時の `Key.UpArrow`（`move-card-up`）、`Key.DownArrow`（`move-card-down`）、`Key.LeftArrow`（`move-card-to-col(id, 0)`）、`Key.RightArrow`（`move-card-to-col(id, 1)`）を処理して `EventResult.accept` を返す。
   - 内側に `drop_area := DropArea`（カード全体がドロップ領域）と `private property <bool> drop-after: false;` を配置する:
     - `can-drop(event) => { root.drop-after = event.position.y >= self.height / 2; root.can-drop-card(event.data, root.column-index, root.drop-after ? root.card-index + 1 : root.card-index) ? DragAction.move : DragAction.none }`
     - `dropped(event) => { root.drop-after = event.position.y >= self.height / 2; root.drop-card(event.data, root.column-index, root.drop-after ? root.card-index + 1 : root.card-index) ? DragAction.move : DragAction.none }`
   - `drop_area` の中に `drag_area := DragArea { allow-move: true; data: root.make-card-drag-data(root.card.card-id); ... }` を配置する（`drag-image` は設定しない）。
   - カード本体 `Rectangle` は `opacity: drag_area.dragging ? Theme.drag-opacity : 1.0;` とし、背景クリック用 `TouchArea { clicked => { root.focus(); } }` の上にカード内容（タイトル `font-base` Bold `word-wrap`、メタ `font-small` `word-wrap`、ボタン行［上へ］［下へ］［やっているへ → / ← まだへ］）を配置する。
   - 各ボタンの `accessible-name` にはカードタイトルを含めて一意に識別できるようにする（例: `@tr("「{}」を上へ", root.card.title)`）。
   - 挿入線オーバーレイ（`drop_area` 内の最前面、動きなし）:
     - `if drop_area.has-drag && !root.drop-after`: `y: 0px; width: 100%; height: Theme.drop-line-height; background: Theme.accent;`
     - `if drop_area.has-drag && root.drop-after`: `y: parent.height - Theme.drop-line-height; width: 100%; height: Theme.drop-line-height; background: Theme.accent;`
3. `BoardColumnView inherits Rectangle`:
   - `horizontal-stretch: 1; min-height: Theme.board-col-min-height;`
   - 見出し: `@tr("{}（{}枚）", root.column-name, root.cards.length)`
   - `for card[idx] in root.cards: BoardCardItem { ... }`
   - 列末尾の空きドロップ領域（`tail_drop := DropArea { min-height: Theme.drop-tail-min-height; vertical-stretch: 1; }`）:
     - `can-drop` / `dropped` とも `insert-index = root.cards.length` で呼び出し、`DragAction.move` / `DragAction.none` を返す。
     - `if tail_drop.has-drag`: 上端に 3px の `Theme.accent` 横線を表示。
     - `root.cards.length == 0` のとき `@tr("カードはありません（ここへドロップできます）")` を表示。
4. `Phase05DragDropView inherits Rectangle`:
   - `ScrollView` 内に見出し（`@tr("Phase 0-5: DragArea / DropArea による 2 列間カード移動")`）、短い操作ガイド（ドラッグ・`Ctrl/⌘+↑↓←→`・ボタンの 3 通り）、2 列横並び（`spacing: Theme.space-4`）の `BoardColumnView`（`0: まだ`, `1: やっている`）、下部に操作ログ枠（最新が上・最大 12 件）と［最初の状態に戻す］ボタンを配置する。

- [ ] **Step 3: `spike/fuda-spike/ui/main.slint` に 4 つ目のタブ「0-5 ドラッグ」を組み込む**

- `Phase05DragDropView` と `SpikeBoardCard` を import する。
- タイトルを `@tr("fuda 技術確認 (Phase 0-5: DragArea と DropArea)")`、`active-tab` 初期値を `3` に変更する。
- 4 タブが 960×640・26px で横溢れしないよう、タブバーの `HorizontalLayout` の `padding-left`/`padding-right` を `Theme.space-3`、`spacing` を `Theme.space-2`、`TabButton` の左右 padding を `Theme.space-2` に調整する。
- 4 つ目の `TabButton { label: @tr("0-5 ドラッグ"); selected: root.active-tab == 3; ... }` と `if root.active-tab == 3: Phase05DragDropView { ... }` を追加し、上記の公開プロパティ・コールバックを配線する。

- [ ] **Step 4: `spike/fuda-spike/src/main.rs` にモデル同期とコールバック配線を実装する**

- `use slint::{ComponentHandle, ModelRc, VecModel};` および `use ui::{SpikeBoardCard, SpikeWindow};` をインポートする。
- `to_ui_cards(cards: &[board_drag::BoardCard]) -> ModelRc<SpikeBoardCard>` と `sync_board_view(ui: &SpikeWindow, snapshot: &board_drag::BoardViewSnapshot)` を実装する（`can_move_up: idx > 0`, `can_move_down: idx + 1 < len` を設定）。
- `main()` で `let board_state = Rc::new(RefCell::new(board_drag::BoardDragSpikeState::new()));` を生成し、初期スナップショットを `sync_board_view(&ui, &snapshot)` で反映する。
- 全 8 コールバックを接続する:
  - `on_make_card_drag_data`: `board_drag::make_card_drag_data`（`RefCell` 借用なし）
  - `on_can_drop_card`: `extract_dragged_card_id` + `BoardColumn::from_index` + `usize::try_from(insert_idx)` を検証し、`board_state.borrow().can_drop(...)` のみ呼ぶ
  - `on_drop_card`: 検証後に `{ let mut st = board_state.borrow_mut(); ... }` 内で移動＆スナップショット作成し、借用解放後に `sync_board_view` を呼んで `moved` を返す
  - `on_move_card_up`, `on_move_card_down`, `on_move_card_to_col`, `on_move_card_other_col`, `on_reset_board`: 同様に `RefCell::borrow_mut()` をスコープ解放してから `sync_board_view` を呼ぶ（`via` はキーボード由来の `move_card_to_col` には `"キーボード"`、ボタン・キーボード共用の `move_card_up`/`down`/`other_col` には `"ボタン/キーボード"` または Slint から `string` の操作種別を渡してもよいが、インターフェースを簡潔に保つため `move-card-up(int, string)` 等にするか固定文言 `"操作"` とする — 実装時は上記シグネチャどおり引数増加なし・固定文言 `"キーボード/ボタン"` で統一する）。

- [ ] **Step 5: フォーマット・clippy・全テストの通過を確認する**

Run:
```sh
PATH="$HOME/.rustup/toolchains/stable-aarch64-apple-darwin/bin:$PATH" cargo fmt --all && \
PATH="$HOME/.rustup/toolchains/stable-aarch64-apple-darwin/bin:$PATH" cargo clippy --workspace --all-targets -- -D warnings && \
PATH="$HOME/.rustup/toolchains/stable-aarch64-apple-darwin/bin:$PATH" cargo test --workspace
```
Expected: フォーマット差分なし、clippy 警告 0 件、既存 10 件＋新規 5 件＝全 15 件のテストが `ok`。

---

### Task 3: 実機検証（macOS）・ドキュメント更新・コミット

**Files:**
- Modify: `docs/ROADMAP.md`
- Modify: `docs/PROGRESS.md`

- [ ] **Step 1: アプリを起動し、macOS 実機で以下を目視・操作確認する**

Run: `PATH="$HOME/.rustup/toolchains/stable-aarch64-apple-darwin/bin:$PATH" cargo run -p fuda-spike`

確認項目（すべて合格すること）:
1. 起動直後に「0-5 ドラッグ」タブが開き、左列「まだ（3枚）」・右列「やっている（2枚）」が表示される。
2. ドラッグ中の元カードが薄く表示され、`drag-image` やアニメーション・揺れが発生しない。
3. カードの上半分／下半分ホバーで上端／下端に 3px 横線（`Theme.accent`）が出て、無操作境界（自分自身・直上の下半分・直下の上半分・末尾カードの末尾空き領域）では横線が出ない。
4. 2 列間移動（先頭・中間・末尾・空列へのドロップと復帰）および同一列内移動（前方→後方・後方→前方）がすべて期待どおりに並び替わり、ログに記録される。
5. カードにフォーカスを当てて `⌘+↑↓←→` で移動でき、各カードの［上へ］［下へ］［やっているへ →］／［← まだへ］ボタンでも移動でき、端ボタンが無効表示・無操作になる。
6. 「0-4 テーマ・行間」タブで文字サイズを「最大（26px）」へ切り替え、ウィンドウ最小サイズ（960×640）で 4 タブすべて（0-2〜0-5）に横溢れ・文字切れ・重なりがない。
7. 外部アプリ（テキストエディタ等）からテキストをドラッグしても受け入れられず、挿入線も出ない。

- [ ] **Step 2: `docs/ROADMAP.md` と `docs/PROGRESS.md` を更新する**

- `docs/ROADMAP.md`: `0-5` のチェックボックスを `[x]` にし、確認結果（macOS 確認済み・インウィンドウドラッグ・挿入線・キーボード／ボタン代替操作）を簡潔に追記する。
- `docs/PROGRESS.md`: 最終更新日、「いまの状態」「次にやること（0-6 `DatePickerPopup` / `TimePickerPopup`）」「最後にやったこと」「決まったこと（Slint 1.19.0 の `DragArea`/`DropArea` における `set_user_data` 専用インウィンドウドラッグと案 A の確認結果）」を更新する。

- [ ] **Step 3: 最終チェックとコミット（1 タスク = 1 コミット）**

Run:
```sh
PATH="$HOME/.rustup/toolchains/stable-aarch64-apple-darwin/bin:$PATH" cargo fmt --all && \
PATH="$HOME/.rustup/toolchains/stable-aarch64-apple-darwin/bin:$PATH" cargo clippy --workspace --all-targets -- -D warnings && \
PATH="$HOME/.rustup/toolchains/stable-aarch64-apple-darwin/bin:$PATH" cargo test --workspace && \
git status -s
```
Expected: 警告 0 件・全テスト通過・意図しない変更ファイルなし。その後 Phase 0-5 の変更をまとめて 1 コミットする（`docs/superpowers/` の設計書・計画書をコミットに含めるかは実行前に確認する）。
