use std::collections::VecDeque;
use std::rc::Rc;

const MAX_BOARD_LOGS: usize = 12;

/// ボードの列を表す識別子（0: まだ、1: やっている）
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BoardColumn {
    Todo = 0,
    Doing = 1,
}

impl BoardColumn {
    /// 整数インデックスから列識別子へ変換する
    pub fn from_index(index: i32) -> Option<Self> {
        match index {
            0 => Some(Self::Todo),
            1 => Some(Self::Doing),
            _ => None,
        }
    }

    /// 数値インデックスを返す
    #[cfg(test)]
    pub fn as_index(self) -> i32 {
        self as i32
    }

    /// 画面・ログ表示用の日本語列名を返す
    pub fn label(self) -> &'static str {
        match self {
            Self::Todo => "まだ",
            Self::Doing => "やっている",
        }
    }

    /// 反対側の列を返す
    pub fn opposite(self) -> Self {
        match self {
            Self::Todo => Self::Doing,
            Self::Doing => Self::Todo,
        }
    }
}

/// ボード上に表示するカードデータ
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BoardCard {
    pub id: i32,
    pub title: String,
    pub meta: String,
}

/// RefCell 借用解放後に Slint 側へ反映するための表示スナップショット
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BoardViewSnapshot {
    pub todo_cards: Vec<BoardCard>,
    pub doing_cards: Vec<BoardCard>,
    pub log_text: String,
}

/// インウィンドウドラッグ専用に DataTransfer の user_data へ格納する識別子
struct DraggedCardPayload {
    card_id: i32,
}

/// カード ID のみを user_data に格納したインウィンドウ専用 DataTransfer を生成する
///
/// `plain_text` 等のネイティブ形式を設定しないことで、`has_native_data()` を `false` に保ち、
/// OS ドラッグではなく Slint のインウィンドウドラッグとして動作させる。
pub fn make_card_drag_data(card_id: i32) -> slint::DataTransfer {
    let mut transfer = slint::DataTransfer::default();
    transfer.set_user_data(Rc::new(DraggedCardPayload { card_id }));
    transfer
}

/// DataTransfer の user_data から自アプリ内のカード ID のみを安全に取り出す
pub fn extract_dragged_card_id(data: &slint::DataTransfer) -> Option<i32> {
    let user_data = data.user_data()?;
    user_data
        .downcast_ref::<DraggedCardPayload>()
        .map(|payload| payload.card_id)
}

/// 初期サンプルカード 5 枚を生成する（長いタイトルの折り返し確認用を 1 件含む）
fn initial_cards() -> (Vec<BoardCard>, Vec<BoardCard>) {
    let todo = vec![
        BoardCard {
            id: 1,
            title: "保険証と診察券をかばんに入れる".to_string(),
            meta: "今日 09:00".to_string(),
        },
        BoardCard {
            id: 2,
            title: "市役所で手続きする書類を確認して、必要な控えをファイルにまとめておく"
                .to_string(),
            meta: "明日 14:00 ／ ステップ 1/3".to_string(),
        },
        BoardCard {
            id: 3,
            title: "牛乳とパンを買う".to_string(),
            meta: "期限なし".to_string(),
        },
    ];
    let doing = vec![
        BoardCard {
            id: 4,
            title: "歯医者の予約日時をメモする".to_string(),
            meta: "今日 15:30 ／ 知らせあり".to_string(),
        },
        BoardCard {
            id: 5,
            title: "洗濯物をたたむ".to_string(),
            meta: "ステップ 2/4".to_string(),
        },
    ];
    (todo, doing)
}

/// Phase 0-5 の 2 列ボード移動・並び替え・操作ログを管理する状態
#[derive(Debug)]
pub struct BoardDragSpikeState {
    todo_cards: Vec<BoardCard>,
    doing_cards: Vec<BoardCard>,
    seq: usize,
    logs: VecDeque<String>,
}

impl Default for BoardDragSpikeState {
    fn default() -> Self {
        Self::new()
    }
}

impl BoardDragSpikeState {
    /// 初期サンプルカード 5 枚で状態を構築する
    pub fn new() -> Self {
        let (todo_cards, doing_cards) = initial_cards();
        Self {
            todo_cards,
            doing_cards,
            seq: 0,
            logs: VecDeque::new(),
        }
    }

    fn column_vec(&self, col: BoardColumn) -> &Vec<BoardCard> {
        match col {
            BoardColumn::Todo => &self.todo_cards,
            BoardColumn::Doing => &self.doing_cards,
        }
    }

    fn column_vec_mut(&mut self, col: BoardColumn) -> &mut Vec<BoardCard> {
        match col {
            BoardColumn::Todo => &mut self.todo_cards,
            BoardColumn::Doing => &mut self.doing_cards,
        }
    }

    fn find_card(&self, card_id: i32) -> Option<(BoardColumn, usize)> {
        if let Some(idx) = self.todo_cards.iter().position(|c| c.id == card_id) {
            return Some((BoardColumn::Todo, idx));
        }
        if let Some(idx) = self.doing_cards.iter().position(|c| c.id == card_id) {
            return Some((BoardColumn::Doing, idx));
        }
        None
    }

    fn push_log(&mut self, message: impl FnOnce(usize) -> String) -> String {
        self.seq = self.seq.saturating_add(1);
        let line = message(self.seq);
        self.logs.push_front(line.clone());
        self.logs.truncate(MAX_BOARD_LOGS);
        line
    }

    /// カード一覧を初期状態に戻し、記録したログを返す
    pub fn reset(&mut self) -> String {
        let (todo_cards, doing_cards) = initial_cards();
        self.todo_cards = todo_cards;
        self.doing_cards = doing_cards;
        self.push_log(|seq| format!("#{seq} [リセット] 最初の状態に戻しました"))
    }

    /// 指定位置へのドロップが有効な移動になるか判定する（無操作境界・範囲外・存在しないカードは false）
    pub fn can_drop(&self, card_id: i32, target_col: BoardColumn, insert_at: usize) -> bool {
        let Some((from_col, from_idx)) = self.find_card(card_id) else {
            return false;
        };
        let target_len = self.column_vec(target_col).len();
        if insert_at > target_len {
            return false;
        }
        // 同じ列で自分自身の直前・直後の境界に置く場合は並びが変わらないため無操作として除外する
        !(from_col == target_col && (insert_at == from_idx || insert_at == from_idx + 1))
    }

    /// 指定列・挿入位置へカードを移動し、成否を返す
    pub fn move_card(
        &mut self,
        card_id: i32,
        target_col: BoardColumn,
        insert_at: usize,
        via: &str,
    ) -> bool {
        if !self.can_drop(card_id, target_col, insert_at) {
            return false;
        }
        let Some((from_col, from_idx)) = self.find_card(card_id) else {
            return false;
        };
        let card = self.column_vec_mut(from_col).remove(from_idx);
        // 同一列内で後ろへ移動するときは remove により後ろの要素が 1 つ詰まるため補正する
        let final_idx = if from_col == target_col && from_idx < insert_at {
            insert_at.saturating_sub(1)
        } else {
            insert_at
        };
        let target = self.column_vec_mut(target_col);
        let clamped_idx = final_idx.min(target.len());
        let title = card.title.clone();
        target.insert(clamped_idx, card);

        self.push_log(|seq| {
            format!(
                "#{seq} [{via}] 「{title}」を {} → {}（{}番目）へ移動",
                from_col.label(),
                target_col.label(),
                clamped_idx + 1
            )
        });
        true
    }

    /// 列内でカードを 1 つ上へ移動する
    pub fn move_up(&mut self, card_id: i32, via: &str) -> bool {
        let Some((from_col, from_idx)) = self.find_card(card_id) else {
            return false;
        };
        if from_idx == 0 {
            return false;
        }
        self.move_card(card_id, from_col, from_idx - 1, via)
    }

    /// 列内でカードを 1 つ下へ移動する
    pub fn move_down(&mut self, card_id: i32, via: &str) -> bool {
        let Some((from_col, from_idx)) = self.find_card(card_id) else {
            return false;
        };
        let col_len = self.column_vec(from_col).len();
        if from_idx + 1 >= col_len {
            return false;
        }
        self.move_card(card_id, from_col, from_idx + 2, via)
    }

    /// 指定した列の末尾へカードを移動する
    pub fn move_to_column(&mut self, card_id: i32, target_col: BoardColumn, via: &str) -> bool {
        let Some((from_col, _)) = self.find_card(card_id) else {
            return false;
        };
        if from_col == target_col {
            return false;
        }
        let target_len = self.column_vec(target_col).len();
        self.move_card(card_id, target_col, target_len, via)
    }

    /// 反対側の列の末尾へカードを移動する
    pub fn move_to_other_column(&mut self, card_id: i32, via: &str) -> bool {
        let Some((from_col, _)) = self.find_card(card_id) else {
            return false;
        };
        self.move_to_column(card_id, from_col.opposite(), via)
    }

    /// 現在の盤面とログのスナップショットを返す
    pub fn snapshot(&self) -> BoardViewSnapshot {
        BoardViewSnapshot {
            todo_cards: self.todo_cards.clone(),
            doing_cards: self.doing_cards.clone(),
            log_text: self.logs.iter().cloned().collect::<Vec<_>>().join("\n"),
        }
    }
}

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
        assert_eq!(
            extract_dragged_card_id(&slint::DataTransfer::default()),
            None
        );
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
        assert_eq!(BoardColumn::Todo.as_index(), 0);
        assert_eq!(BoardColumn::Doing.as_index(), 1);
        assert_eq!(BoardColumn::Todo.label(), "まだ");
        assert_eq!(BoardColumn::Doing.label(), "やっている");
        assert_eq!(BoardColumn::Todo.opposite(), BoardColumn::Doing);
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
