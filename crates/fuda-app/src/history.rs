//! 元に戻す／やり直す（Undo / Redo）の履歴スタック管理（SPEC §6.4, §9.3）。
//!
//! 最大 100 操作を保持し、新しい操作が積まれたらやり直す履歴を空にする。
//! アプリを閉じると履歴はメモリ上から消える（ゴミ箱は DB に残る）。

use std::collections::VecDeque;

use fuda_core::{Command, Connection, CoreResult};

/// 履歴の最大保持数（SPEC §6.4, §9.3）
pub const MAX_HISTORY_LEN: usize = 100;

/// 元に戻す／やり直す の 2 つの積み重ねを管理する
#[derive(Debug)]
pub struct History {
    max_len: usize,
    undo_stack: VecDeque<Command>,
    redo_stack: Vec<Command>,
}

impl Default for History {
    fn default() -> Self {
        Self::new()
    }
}

impl History {
    /// 既定上限（[`MAX_HISTORY_LEN`] = 100）の空履歴を作成する
    pub fn new() -> Self {
        Self::with_capacity(MAX_HISTORY_LEN)
    }

    /// 任意の最大保持数で空履歴を作成する（0 は 1 に丸める）
    pub fn with_capacity(max_len: usize) -> Self {
        let cap = max_len.max(1);
        Self {
            max_len: cap,
            undo_stack: VecDeque::with_capacity(cap),
            redo_stack: Vec::new(),
        }
    }

    /// 新しい操作を積み、やり直す履歴を空にする（SPEC §9.3）
    pub fn push(&mut self, command: Command) {
        self.redo_stack.clear();
        if self.undo_stack.len() >= self.max_len {
            self.undo_stack.pop_front();
        }
        self.undo_stack.push_back(command);
    }

    /// 同じカードの連続テキスト編集であれば直前の履歴へまとめ、そうでなければ新規に積む（SPEC §6.4）
    pub fn push_or_merge_text_edit(&mut self, command: Command, merge_with_top: bool) {
        if merge_with_top
            && let Some(top) = self.undo_stack.back_mut()
            && top.try_merge_text_edit(&command)
        {
            self.redo_stack.clear();
            return;
        }
        self.push(command);
    }

    /// 直前の操作を 1 つ元に戻す。履歴が空なら `Ok(None)`。
    ///
    /// DB 側の取り消しに失敗した場合はスタックを壊さずにエラーを返す。
    pub fn undo(&mut self, conn: &mut Connection) -> CoreResult<Option<Command>> {
        let Some(cmd) = self.undo_stack.back() else {
            return Ok(None);
        };
        cmd.undo(conn)?;
        if let Some(popped) = self.undo_stack.pop_back() {
            let returned = popped.clone();
            self.redo_stack.push(popped);
            Ok(Some(returned))
        } else {
            Ok(None)
        }
    }

    /// 取り消した操作を 1 つやり直す。履歴が空なら `Ok(None)`。
    ///
    /// DB 側のやり直しに失敗した場合はスタックを壊さずにエラーを返す。
    pub fn redo(&mut self, conn: &mut Connection) -> CoreResult<Option<Command>> {
        let Some(cmd) = self.redo_stack.last() else {
            return Ok(None);
        };
        cmd.redo(conn)?;
        if let Some(popped) = self.redo_stack.pop() {
            let returned = popped.clone();
            if self.undo_stack.len() >= self.max_len {
                self.undo_stack.pop_front();
            }
            self.undo_stack.push_back(popped);
            Ok(Some(returned))
        } else {
            Ok(None)
        }
    }

    /// 元に戻せる操作が 1 件以上あるか
    pub fn can_undo(&self) -> bool {
        !self.undo_stack.is_empty()
    }

    /// やり直せる操作が 1 件以上あるか
    pub fn can_redo(&self) -> bool {
        !self.redo_stack.is_empty()
    }

    /// 元に戻せる件数を返す
    pub fn undo_len(&self) -> usize {
        self.undo_stack.len()
    }

    /// やり直せる件数を返す
    pub fn redo_len(&self) -> usize {
        self.redo_stack.len()
    }

    /// 元に戻す／やり直す履歴をすべて空にする（バックアップ復元時 SPEC §8.10 等）
    pub fn clear(&mut self) {
        self.undo_stack.clear();
        self.redo_stack.clear();
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;
    use fuda_core::repo::cards;
    use fuda_core::service::{self, CreateCardInput};
    use fuda_core::{Clock, FixedClock, Place, db};

    fn setup() -> (Connection, FixedClock) {
        let clock = FixedClock::parse_local("2026-11-19 09:00").unwrap();
        let conn = db::open_in_memory(clock.now_utc_ms()).unwrap();
        (conn, clock)
    }

    #[test]
    fn push_undo_redo_and_clear_redo_on_new_push() {
        let (mut conn, clock) = setup();
        let mut history = History::new();
        assert!(!history.can_undo());
        assert!(!history.can_redo());

        let r1 = service::create_card(
            &mut conn,
            &clock,
            CreateCardInput::new(Place::Inbox, "1枚目"),
        )
        .unwrap();
        history.push(r1.command);

        let r2 = service::update_card_text(
            &mut conn,
            &clock,
            r1.value.id,
            "1枚目（更新）".to_owned(),
            "本文".to_owned(),
        )
        .unwrap();
        history.push(r2.command);

        assert_eq!(history.undo_len(), 2);
        assert_eq!(history.redo_len(), 0);

        // 1 回目 Undo: テキスト更新が戻る
        let undone = history.undo(&mut conn).unwrap().unwrap();
        assert_eq!(undone.label_ja(), "カードの内容を変えました");
        assert_eq!(
            cards::get_card(&conn, r1.value.id).unwrap().unwrap().title,
            "1枚目"
        );
        assert_eq!(history.undo_len(), 1);
        assert_eq!(history.redo_len(), 1);

        // Redo で再び更新後へ戻る
        let redone = history.redo(&mut conn).unwrap().unwrap();
        assert_eq!(redone.label_ja(), "カードの内容を変えました");
        assert_eq!(
            cards::get_card(&conn, r1.value.id).unwrap().unwrap().title,
            "1枚目（更新）"
        );
        assert_eq!(history.undo_len(), 2);
        assert_eq!(history.redo_len(), 0);

        // Undo 後に新しい操作を積むと Redo 履歴は空になる（SPEC §9.3）
        history.undo(&mut conn).unwrap();
        assert!(history.can_redo());
        let r3 = service::create_card(
            &mut conn,
            &clock,
            CreateCardInput::new(Place::Tasks, "2枚目"),
        )
        .unwrap();
        history.push(r3.command);
        assert!(!history.can_redo());
        assert_eq!(history.redo_len(), 0);
        assert_eq!(history.undo_len(), 2);
    }

    #[test]
    fn history_caps_at_max_100_entries() {
        let (mut conn, clock) = setup();
        let mut history = History::new();

        for i in 1..=105 {
            let res = service::create_card(
                &mut conn,
                &clock,
                CreateCardInput::new(Place::Inbox, format!("カード{i}")),
            )
            .unwrap();
            history.push(res.command);
        }

        assert_eq!(history.undo_len(), MAX_HISTORY_LEN);

        // 最大 100 回まで戻せる（古い 5 枚は DB に残る）
        let mut undone_count = 0;
        while history.undo(&mut conn).unwrap().is_some() {
            undone_count += 1;
        }
        assert_eq!(undone_count, MAX_HISTORY_LEN);
        assert_eq!(
            cards::list_active_by_place(&conn, Place::Inbox)
                .unwrap()
                .len(),
            5
        );
    }

    #[test]
    fn merge_text_edit_combines_consecutive_edits_for_same_card() {
        let (mut conn, clock) = setup();
        let mut history = History::new();

        let card1 = service::create_card(
            &mut conn,
            &clock,
            CreateCardInput::new(Place::Notes, "初期"),
        )
        .unwrap();
        let card2 =
            service::create_card(&mut conn, &clock, CreateCardInput::new(Place::Notes, "別"))
                .unwrap();

        let e1 = service::update_card_text(
            &mut conn,
            &clock,
            card1.value.id,
            "途中1".to_owned(),
            String::new(),
        )
        .unwrap();
        history.push_or_merge_text_edit(e1.command, false);
        let e2 = service::update_card_text(
            &mut conn,
            &clock,
            card1.value.id,
            "途中2".to_owned(),
            "メモ".to_owned(),
        )
        .unwrap();
        history.push_or_merge_text_edit(e2.command, true);
        assert_eq!(history.undo_len(), 1);

        // 別カードへの編集はマージされず新しい単位になる
        let e3 = service::update_card_text(
            &mut conn,
            &clock,
            card2.value.id,
            "別・更新".to_owned(),
            String::new(),
        )
        .unwrap();
        history.push_or_merge_text_edit(e3.command, true);
        assert_eq!(history.undo_len(), 2);

        // card2 を戻したあと、card1 は 1 回の Undo で「初期」まで戻る
        history.undo(&mut conn).unwrap();
        history.undo(&mut conn).unwrap();
        assert_eq!(
            cards::get_card(&conn, card1.value.id)
                .unwrap()
                .unwrap()
                .title,
            "初期"
        );
    }

    #[test]
    fn empty_undo_redo_and_clear_behave_safely() {
        let (mut conn, clock) = setup();
        let mut history = History::new();

        assert_eq!(history.undo(&mut conn).unwrap(), None);
        assert_eq!(history.redo(&mut conn).unwrap(), None);

        let r1 = service::create_card(&mut conn, &clock, CreateCardInput::new(Place::Inbox, "A"))
            .unwrap();
        history.push(r1.command);
        history.undo(&mut conn).unwrap();
        assert!(history.can_redo());

        history.clear();
        assert!(!history.can_undo());
        assert!(!history.can_redo());
    }
}
