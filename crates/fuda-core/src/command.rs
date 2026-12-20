//! 元に戻す／やり直す（Undo / Redo）のための操作記録（SPEC §6.4, §9.3）。
//!
//! 1 つのユーザー操作 = 1 つのトランザクション = 1 つの [`Command`]。
//! `undo`・`redo` はどちらも 1 トランザクションで DB を変更前／変更後の状態へ復元する。

use rusqlite::{Connection, Transaction, params};

use crate::error::{CoreError, CoreResult};
use crate::model::{Card, Recurrence, RecurrenceSkip, Reminder, ReminderLog, Step};
use crate::repo;

/// `service` 層の変更操作が返す結果（変更後の値 + 元に戻す用の [`Command`]）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ActionResult<T> {
    pub value: T,
    pub command: Command,
}

/// カード 1 枚と関連データ（ステップ・繰り返し・休み・知らせ）の写し（SPEC §9.3）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CardSnapshot {
    pub card: Card,
    pub steps: Vec<Step>,
    pub recurrence: Option<Recurrence>,
    pub recurrence_skips: Vec<RecurrenceSkip>,
    pub reminders: Vec<Reminder>,
}

impl CardSnapshot {
    /// 指定カードの現在の完全スナップショットを DB から読み込む。
    pub fn capture(conn: &Connection, card_id: i64) -> CoreResult<Self> {
        let card = repo::cards::get_card(conn, card_id)?.ok_or(CoreError::NotFound {
            entity: "カード",
            id: card_id,
        })?;
        let steps = repo::steps::list_by_card(conn, card_id)?;
        let recurrence = repo::recurrences::get_by_card(conn, card_id)?;
        let recurrence_skips = if recurrence.is_some() {
            repo::recurrences::list_skips_by_card(conn, card_id)?
        } else {
            Vec::new()
        };
        let reminders = repo::reminders::list_by_card(conn, card_id)?;
        Ok(Self {
            card,
            steps,
            recurrence,
            recurrence_skips,
            reminders,
        })
    }
}

/// テキスト編集前後の状態（SPEC §6.4 の 1 欄 1 単位まとめに対応）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CardTextState {
    pub title: String,
    pub body: String,
    pub search_text: String,
    pub updated_at: i64,
}

/// 操作に伴って `focus.card_id` が自動変更された場合の前後記録（SPEC §8.5 #13, §9.3）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FocusChange {
    pub before: Option<i64>,
    pub after: Option<i64>,
}

/// 並べ替え対象のカード位置エントリ。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CardPositionEntry {
    pub card_id: i64,
    pub position: i64,
    pub updated_at: i64,
}

/// 元に戻す／やり直す の 1 単位となる操作（SPEC §9.3）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Command {
    /// カードの新規作成。
    CreateCard { snapshot: CardSnapshot },
    /// カードのタイトル・本文の編集。
    UpdateCardText {
        card_id: i64,
        before: CardTextState,
        after: CardTextState,
    },
    /// カードの「できた」状態の切り替え。
    SetCardDone {
        before: CardSnapshot,
        after: CardSnapshot,
        focus: Option<FocusChange>,
        removed_logs: Vec<ReminderLog>,
    },
    /// カードの場所またはボード列の移動。
    MoveCard {
        before: CardSnapshot,
        after: CardSnapshot,
        focus: Option<FocusChange>,
        removed_logs: Vec<ReminderLog>,
        /// 知らせを残して繰り返しを外した日。Redo 時にも同じ境界でログを片付ける。
        recurrence_removed_on: Option<String>,
    },
    /// カードをゴミ箱へ入れる。
    TrashCard {
        before: CardSnapshot,
        after: CardSnapshot,
        focus: Option<FocusChange>,
        removed_logs: Vec<ReminderLog>,
    },
    /// ゴミ箱からカードを戻す。
    RestoreCardFromTrash {
        before: CardSnapshot,
        after: CardSnapshot,
    },
    /// カードをしまう。
    ArchiveCard {
        before: CardSnapshot,
        after: CardSnapshot,
        focus: Option<FocusChange>,
        removed_logs: Vec<ReminderLog>,
    },
    /// しまったカードを戻す。
    UnarchiveCard {
        before: CardSnapshot,
        after: CardSnapshot,
    },
    /// 入れ物内のカード並べ替え。
    ReorderCards {
        before: Vec<CardPositionEntry>,
        after: Vec<CardPositionEntry>,
    },
}

impl Command {
    /// 状態バーや履歴表示に使える短い日本語ラベルを返す。
    pub const fn label_ja(&self) -> &'static str {
        match self {
            Self::CreateCard { .. } => "カードを追加しました",
            Self::UpdateCardText { .. } => "カードの内容を変えました",
            Self::SetCardDone { .. } => "できた状態を切り替えました",
            Self::MoveCard { .. } => "カードを移しました",
            Self::TrashCard { .. } => "ゴミ箱へ入れました",
            Self::RestoreCardFromTrash { .. } => "ゴミ箱から戻しました",
            Self::ArchiveCard { .. } => "カードをしまいました",
            Self::UnarchiveCard { .. } => "しまったカードを戻しました",
            Self::ReorderCards { .. } => "順番を変えました",
        }
    }

    /// 同じカードの連続したテキスト編集を 1 つの `Command` へまとめる（SPEC §6.4）。
    ///
    /// 両者が同じ `card_id` の `UpdateCardText` であれば、`self` の `after` を新しい値で上書きして
    /// `true` を返す（`before` は最初の値のまま保つ）。
    pub fn try_merge_text_edit(&mut self, newer: &Self) -> bool {
        if let (
            Self::UpdateCardText {
                card_id: id_a,
                after: after_a,
                ..
            },
            Self::UpdateCardText {
                card_id: id_b,
                after: after_b,
                ..
            },
        ) = (self, newer)
            && id_a == id_b
        {
            *after_a = after_b.clone();
            return true;
        }
        false
    }

    /// この操作を取り消す（1 トランザクションで変更前の状態へ戻す）。
    pub fn undo(&self, conn: &mut Connection) -> CoreResult<()> {
        let tx = conn.transaction()?;
        match self {
            Self::CreateCard { snapshot } => {
                crate::service::clear_focus_if_matches(&tx, snapshot.card.id)?;
                repo::cards::delete_card_permanently(&tx, snapshot.card.id)?;
            }
            Self::UpdateCardText {
                card_id, before, ..
            } => {
                apply_card_text_state(&tx, *card_id, before)?;
            }
            Self::SetCardDone {
                before,
                focus,
                removed_logs,
                ..
            }
            | Self::MoveCard {
                before,
                focus,
                removed_logs,
                ..
            }
            | Self::TrashCard {
                before,
                focus,
                removed_logs,
                ..
            }
            | Self::ArchiveCard {
                before,
                focus,
                removed_logs,
                ..
            } => {
                restore_card_snapshot(&tx, before)?;
                repo::reminders::restore_missing_logs(&tx, removed_logs)?;
                if let Some(fc) = focus {
                    repo::settings::set_focus_card_id(&tx, fc.before)?;
                }
            }
            Self::RestoreCardFromTrash { before, .. } | Self::UnarchiveCard { before, .. } => {
                restore_card_snapshot(&tx, before)?;
            }
            Self::ReorderCards { before, .. } => {
                apply_positions(&tx, before)?;
            }
        }
        tx.commit()?;
        Ok(())
    }

    /// 取り消した操作をやり直す（1 トランザクションで変更後の状態へ戻す）。
    pub fn redo(&self, conn: &mut Connection) -> CoreResult<()> {
        let tx = conn.transaction()?;
        match self {
            Self::CreateCard { snapshot } => {
                restore_card_snapshot(&tx, snapshot)?;
            }
            Self::UpdateCardText { card_id, after, .. } => {
                apply_card_text_state(&tx, *card_id, after)?;
            }
            Self::SetCardDone { after, focus, .. }
            | Self::MoveCard { after, focus, .. }
            | Self::TrashCard { after, focus, .. }
            | Self::ArchiveCard { after, focus, .. } => {
                restore_card_snapshot(&tx, after)?;
                if let Self::MoveCard {
                    recurrence_removed_on: Some(today),
                    ..
                } = self
                {
                    repo::reminders::take_logs_for_move(&tx, &after.card, Some(today))?;
                }
                if let Some(fc) = focus {
                    repo::settings::set_focus_card_id(&tx, fc.after)?;
                }
            }
            Self::RestoreCardFromTrash { after, .. } | Self::UnarchiveCard { after, .. } => {
                restore_card_snapshot(&tx, after)?;
            }
            Self::ReorderCards { after, .. } => {
                apply_positions(&tx, after)?;
            }
        }
        tx.commit()?;
        Ok(())
    }
}

fn apply_card_text_state(
    tx: &Transaction<'_>,
    card_id: i64,
    state: &CardTextState,
) -> CoreResult<()> {
    let affected = tx.execute(
        "UPDATE cards
         SET title = ?1, body = ?2, search_text = ?3, updated_at = ?4
         WHERE id = ?5",
        params![
            state.title,
            state.body,
            state.search_text,
            state.updated_at,
            card_id
        ],
    )?;
    if affected == 0 {
        return Err(CoreError::NotFound {
            entity: "カード",
            id: card_id,
        });
    }
    Ok(())
}

fn apply_positions(tx: &Transaction<'_>, entries: &[CardPositionEntry]) -> CoreResult<()> {
    for entry in entries {
        let affected =
            repo::cards::update_position(tx, entry.card_id, entry.position, entry.updated_at)?;
        if affected == 0 {
            return Err(CoreError::NotFound {
                entity: "カード",
                id: entry.card_id,
            });
        }
    }
    Ok(())
}

fn restore_card_snapshot(tx: &Transaction<'_>, snap: &CardSnapshot) -> CoreResult<()> {
    if repo::cards::get_card(tx, snap.card.id)?.is_some() {
        repo::cards::update_card(tx, &snap.card)?;
    } else {
        repo::cards::insert_card_with_id(tx, &snap.card)?;
    }
    repo::steps::replace_all_for_card(tx, snap.card.id, &snap.steps)?;
    repo::recurrences::replace_for_card(
        tx,
        snap.card.id,
        snap.recurrence.as_ref(),
        &snap.recurrence_skips,
    )?;
    repo::reminders::replace_all_for_card(tx, snap.card.id, &snap.reminders)?;

    // 復元後の状態が完了・ゴミ箱・しまう・知らせ対象外ならアクティブな reminder_log を片付ける
    if snap.card.is_done()
        || snap.card.is_deleted()
        || snap.card.is_archived()
        || !snap.card.place.supports_reminder()
    {
        repo::reminders::clear_active_logs_by_card(tx, snap.card.id)?;
    }
    Ok(())
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use rusqlite::params;

    use super::*;
    use crate::dates::{Clock, FixedClock};
    use crate::db;
    use crate::model::{CardColor, Place};
    use crate::service::{self, CreateCardInput, MoveTarget, ReorderScope};

    fn setup() -> (Connection, FixedClock) {
        let clock = FixedClock::parse_local("2026-11-19 09:00").unwrap();
        let conn = db::open_in_memory(clock.now_utc_ms()).unwrap();
        (conn, clock)
    }

    #[test]
    fn create_card_undo_and_redo() {
        let (mut conn, clock) = setup();
        let res = service::create_card(
            &mut conn,
            &clock,
            CreateCardInput::new(Place::Inbox, "買うもの"),
        )
        .unwrap();
        let card_id = res.value.id;
        assert!(repo::cards::get_card(&conn, card_id).unwrap().is_some());

        res.command.undo(&mut conn).unwrap();
        assert!(repo::cards::get_card(&conn, card_id).unwrap().is_none());

        res.command.redo(&mut conn).unwrap();
        assert_eq!(
            repo::cards::get_card(&conn, card_id).unwrap().unwrap(),
            res.value
        );
    }

    #[test]
    fn undo_creation_clears_only_the_deleted_cards_focus() {
        let (mut conn, clock) = setup();
        let task = service::create_card(&mut conn, &clock, CreateCardInput::new(Place::Tasks, "A"))
            .unwrap();
        repo::settings::set_focus_card_id(&conn, Some(task.value.id)).unwrap();
        let other =
            service::create_card(&mut conn, &clock, CreateCardInput::new(Place::Tasks, "B"))
                .unwrap();
        other.command.undo(&mut conn).unwrap();
        assert_eq!(
            repo::settings::get_focus_card_id(&conn).unwrap(),
            Some(task.value.id)
        );
        task.command.undo(&mut conn).unwrap();
        assert_eq!(repo::settings::get_focus_card_id(&conn).unwrap(), None);
    }

    #[test]
    fn update_card_text_undo_redo_and_merge() {
        let (mut conn, mut clock) = setup();
        let created = service::create_card(
            &mut conn,
            &clock,
            CreateCardInput::new(Place::Notes, "元のタイトル"),
        )
        .unwrap()
        .value;

        clock.advance_minutes(1);
        let mut edit1 = service::update_card_text(
            &mut conn,
            &clock,
            created.id,
            "途中のタイトル".to_owned(),
            "本文1".to_owned(),
        )
        .unwrap();

        clock.advance_minutes(1);
        let edit2 = service::update_card_text(
            &mut conn,
            &clock,
            created.id,
            "最終タイトル".to_owned(),
            "本文2".to_owned(),
        )
        .unwrap();

        // 1 欄の連続編集を 1 単位へまとめる（SPEC §6.4）
        assert!(edit1.command.try_merge_text_edit(&edit2.command));

        // 1 回の Undo で最初の状態へ戻る
        edit1.command.undo(&mut conn).unwrap();
        let after_undo = repo::cards::get_card(&conn, created.id).unwrap().unwrap();
        assert_eq!(after_undo.title, "元のタイトル");
        assert_eq!(after_undo.body, "");
        assert_eq!(after_undo.search_text, created.search_text);

        // Redo で最終状態へ戻る
        edit1.command.redo(&mut conn).unwrap();
        let after_redo = repo::cards::get_card(&conn, created.id).unwrap().unwrap();
        assert_eq!(after_redo.title, "最終タイトル");
        assert_eq!(after_redo.body, "本文2");
    }

    #[test]
    fn move_card_undo_restores_hidden_fields_recurrence_skips_reminders_and_focus() {
        let (mut conn, mut clock) = setup();

        // 予定カードに繰り返し・休み・知らせを付与
        let mut input = CreateCardInput::new(Place::Events, "通所");
        input.date = Some("2026-11-20".to_owned());
        input.start_time = Some("09:00".to_owned());
        input.end_time = Some("15:00".to_owned());
        input.location = "事業所A".to_owned();
        input.color = CardColor::Sora;
        let event = service::create_card(&mut conn, &clock, input)
            .unwrap()
            .value;

        conn.execute(
            "INSERT INTO recurrences (card_id, freq, interval, weekdays, until_date)
             VALUES (?1, 'weekly', 1, '2,4', '2026-12-31')",
            params![event.id],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO recurrence_skips (card_id, date) VALUES (?1, '2026-11-26')",
            params![event.id],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO reminders (card_id, kind, minutes_before, created_at, updated_at)
             VALUES (?1, 'before_start', 30, ?2, ?2)",
            params![event.id, clock.now_utc_ms()],
        )
        .unwrap();
        let before_snap = CardSnapshot::capture(&conn, event.id).unwrap();

        // とりあえずへ移すと日付・時刻・どこで・繰り返し・休み・知らせが全部消える
        clock.advance_minutes(5);
        let moved = service::move_card(&mut conn, &clock, event.id, MoveTarget::Inbox).unwrap();
        assert_eq!(moved.value.place, Place::Inbox);
        assert_eq!(moved.value.date, None);
        assert!(
            repo::recurrences::get_by_card(&conn, event.id)
                .unwrap()
                .is_none()
        );
        assert!(
            repo::reminders::list_by_card(&conn, event.id)
                .unwrap()
                .is_empty()
        );

        // Undo で全部元どおりに戻る（SPEC §9.3）
        moved.command.undo(&mut conn).unwrap();
        let restored_snap = CardSnapshot::capture(&conn, event.id).unwrap();
        assert_eq!(restored_snap, before_snap);

        // Redo で再び Inbox へ戻る
        moved.command.redo(&mut conn).unwrap();
        let after_redo = CardSnapshot::capture(&conn, event.id).unwrap();
        assert_eq!(after_redo.card, moved.value);
        assert!(after_redo.recurrence.is_none());
        assert!(after_redo.reminders.is_empty());

        // focus.card_id が自動解除された移動も Undo で focus.card_id ごと復元される（SPEC §8.5 #13）
        let task = service::create_card(
            &mut conn,
            &clock,
            CreateCardInput::new(Place::Tasks, "いまの1つ"),
        )
        .unwrap()
        .value;
        conn.execute(
            "INSERT INTO settings (key, value) VALUES ('focus.card_id', ?1)",
            params![task.id.to_string()],
        )
        .unwrap();

        let moved_focus =
            service::move_card(&mut conn, &clock, task.id, MoveTarget::Notes).unwrap();
        assert_eq!(repo::settings::get_focus_card_id(&conn).unwrap(), None);

        moved_focus.command.undo(&mut conn).unwrap();
        assert_eq!(
            repo::settings::get_focus_card_id(&conn).unwrap(),
            Some(task.id)
        );

        moved_focus.command.redo(&mut conn).unwrap();
        assert_eq!(repo::settings::get_focus_card_id(&conn).unwrap(), None);
    }

    #[test]
    fn moving_recurring_event_cleans_logs_and_undo_restores_only_missing_rows() {
        let (mut conn, clock) = setup();
        let mut input = CreateCardInput::new(Place::Events, "毎朝");
        input.date = Some("2026-11-16".into());
        input.start_time = Some("08:00".into());
        let id = service::create_card(&mut conn, &clock, input)
            .unwrap()
            .value
            .id;
        conn.execute(
            "INSERT INTO recurrences (card_id, freq) VALUES (?1, 'daily')",
            [id],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO reminders (card_id, kind, minutes_before, created_at, updated_at)
             VALUES (?1, 'before_start', 0, 1, 1)",
            [id],
        )
        .unwrap();
        let rem_id = conn.last_insert_rowid();
        conn.execute(
            "INSERT INTO reminder_log (reminder_id, occurrence_date, fire_at, state, show_again_at, updated_at)
             VALUES (?1, '2026-11-16', '2026-11-16 08:00', 'done', NULL, 1),
                    (?1, '2026-11-17', '2026-11-17 08:00', 'showing', NULL, 1),
                    (?1, '2026-11-18', '2026-11-18 08:00', 'again', '2026-11-19 09:05', 1),
                    (?1, '2026-11-19', '2026-11-19 08:00', 'done', NULL, 1)", [rem_id],
        ).unwrap();
        let logs = |conn: &Connection| {
            conn.prepare("SELECT occurrence_date, state FROM reminder_log WHERE reminder_id = ?1 ORDER BY occurrence_date")
                .unwrap().query_map([rem_id], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))
                .unwrap().collect::<Result<Vec<_>, _>>().unwrap()
        };
        let original = logs(&conn);
        let move_task = service::move_card(&mut conn, &clock, id, MoveTarget::Tasks).unwrap();
        assert_eq!(logs(&conn), original[..1]);
        move_task.command.undo(&mut conn).unwrap();
        assert_eq!(logs(&conn), original);
        move_task.command.redo(&mut conn).unwrap();
        assert_eq!(logs(&conn), original[..1]);
        move_task.command.undo(&mut conn).unwrap();

        let move_note = service::move_card(&mut conn, &clock, id, MoveTarget::Notes).unwrap();
        assert!(logs(&conn).is_empty());
        move_note.command.undo(&mut conn).unwrap();
        assert_eq!(logs(&conn), original);

        // 無関係な操作の後で行った「わかった」を Undo で巻き戻さない。
        let edit = service::archive_card(&mut conn, &clock, id).unwrap();
        let back = service::unarchive_card(&mut conn, &clock, id).unwrap();
        conn.execute(
            "INSERT INTO reminder_log (reminder_id, occurrence_date, fire_at, state, updated_at)
             VALUES (?1, '2026-11-17', '2026-11-17 08:00', 'done', 2)",
            [rem_id],
        )
        .unwrap();
        let mut expected = original;
        expected[1].1 = "done".into(); // 17 日は新しい確認を優先し、18 日の再通知待ちは戻す。
        back.command.undo(&mut conn).unwrap();
        edit.command.undo(&mut conn).unwrap();
        assert_eq!(logs(&conn), expected);
    }

    fn check_active_logs_undo_redo(
        change: fn(&mut Connection, &dyn Clock, i64) -> CoreResult<ActionResult<Card>>,
    ) {
        let (mut conn, clock) = setup();
        let mut input = CreateCardInput::new(Place::Tasks, "出かける");
        input.date = Some("2026-11-19".into());
        input.start_time = Some("09:00".into());
        let id = service::create_card(&mut conn, &clock, input)
            .unwrap()
            .value
            .id;
        conn.execute(
            "INSERT INTO reminders (id, card_id, kind, minutes_before, created_at, updated_at)
             VALUES (1, ?1, 'before_start', 15, 1, 1),
                    (2, ?1, 'before_start', 10, 1, 1),
                    (3, ?1, 'before_start',  0, 1, 1)",
            [id],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO reminder_log (reminder_id, occurrence_date, fire_at, state, show_again_at, updated_at)
             VALUES (1, '2026-11-19', '2026-11-19 08:45', 'done', NULL, 2),
                    (2, '2026-11-19', '2026-11-19 08:50', 'again', '2026-11-19 09:08', 3),
                    (3, '2026-11-19', '2026-11-19 09:00', 'showing', NULL, 4)",
            [],
        ).unwrap();
        // 行 ID は再利用されるため、知らせと回をキーにして全項目を比較する。
        type Log = (i64, String, String, String, Option<String>, i64);
        let logs = |conn: &Connection| {
            conn.prepare(
                "SELECT reminder_id, occurrence_date, fire_at, state, show_again_at, updated_at
                 FROM reminder_log ORDER BY reminder_id",
            )
            .unwrap()
            .query_map([], |row| Log::try_from(row))
            .unwrap()
            .collect::<Result<Vec<_>, _>>()
            .unwrap()
        };
        let original = logs(&conn);
        let command = change(&mut conn, &clock, id).unwrap().command;
        assert_eq!(logs(&conn), original[..1]);
        command.undo(&mut conn).unwrap();
        assert_eq!(logs(&conn), original);
        command.redo(&mut conn).unwrap();
        assert_eq!(logs(&conn), original[..1]);
    }

    #[test]
    fn set_done_undo_restores_active_reminder_logs() {
        check_active_logs_undo_redo(|conn, clock, id| {
            service::set_card_done(conn, clock, id, true)
        });
    }

    #[test]
    fn trash_undo_restores_active_reminder_logs() {
        check_active_logs_undo_redo(service::trash_card);
    }

    #[test]
    fn archive_undo_restores_active_reminder_logs() {
        check_active_logs_undo_redo(service::archive_card);
    }

    #[test]
    fn set_card_done_undo_restores_board_column_focus_and_preserves_done_reminder_log() {
        let (mut conn, mut clock) = setup();
        let board_id = repo::boards::find_default_board_id(&conn).unwrap().unwrap();
        let cols = repo::boards::list_columns_by_board(&conn, board_id).unwrap();
        let todo_col = cols[0].id;
        let done_col = cols[2].id;

        let mut input = CreateCardInput::new(Place::Board, "作業A");
        input.column_id = Some(todo_col);
        input.date = Some("2026-11-19".to_owned());
        input.start_time = Some("10:00".to_owned());
        let card = service::create_card(&mut conn, &clock, input)
            .unwrap()
            .value;

        conn.execute(
            "INSERT INTO settings (key, value) VALUES ('focus.card_id', ?1)",
            params![card.id.to_string()],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO reminders (card_id, kind, minutes_before, created_at, updated_at)
             VALUES (?1, 'before_start', 10, ?2, ?2)",
            params![card.id, clock.now_utc_ms()],
        )
        .unwrap();
        let rem_id = conn.last_insert_rowid();
        conn.execute(
            "INSERT INTO reminder_log (reminder_id, occurrence_date, fire_at, state, updated_at)
             VALUES (?1, '2026-11-19', '2026-11-19 09:50', 'done', ?2)",
            params![rem_id, clock.now_utc_ms()],
        )
        .unwrap();

        clock.advance_minutes(10);
        let done_res = service::set_card_done(&mut conn, &clock, card.id, true).unwrap();
        assert_eq!(done_res.value.column_id, Some(done_col));
        assert!(done_res.value.is_done());
        assert_eq!(repo::settings::get_focus_card_id(&conn).unwrap(), None);

        // Undo で元の列・未完了・focus.card_id が復元され、done 済みの reminder_log も残る
        done_res.command.undo(&mut conn).unwrap();
        let undone = repo::cards::get_card(&conn, card.id).unwrap().unwrap();
        assert_eq!(undone.column_id, Some(todo_col));
        assert!(!undone.is_done());
        assert_eq!(
            repo::settings::get_focus_card_id(&conn).unwrap(),
            Some(card.id)
        );
        let done_log_count: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM reminder_log WHERE reminder_id = ?1 AND state = 'done'",
                [rem_id],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(done_log_count, 1);

        done_res.command.redo(&mut conn).unwrap();
        let redone = repo::cards::get_card(&conn, card.id).unwrap().unwrap();
        assert_eq!(redone.column_id, Some(done_col));
        assert!(redone.is_done());
        assert_eq!(repo::settings::get_focus_card_id(&conn).unwrap(), None);
    }

    #[test]
    fn trash_restore_archive_unarchive_undo_and_redo() {
        let (mut conn, mut clock) = setup();
        let card = service::create_card(
            &mut conn,
            &clock,
            CreateCardInput::new(Place::Tasks, "片付け対象"),
        )
        .unwrap()
        .value;
        conn.execute(
            "INSERT INTO settings (key, value) VALUES ('focus.card_id', ?1)",
            params![card.id.to_string()],
        )
        .unwrap();

        // しまう → Undo で通常＆focus 復元 → Redo でしまう
        clock.advance_minutes(1);
        let archived = service::archive_card(&mut conn, &clock, card.id).unwrap();
        assert!(archived.value.is_archived());
        assert_eq!(repo::settings::get_focus_card_id(&conn).unwrap(), None);

        archived.command.undo(&mut conn).unwrap();
        assert!(
            repo::cards::get_card(&conn, card.id)
                .unwrap()
                .unwrap()
                .is_active()
        );
        assert_eq!(
            repo::settings::get_focus_card_id(&conn).unwrap(),
            Some(card.id)
        );

        archived.command.redo(&mut conn).unwrap();
        assert!(
            repo::cards::get_card(&conn, card.id)
                .unwrap()
                .unwrap()
                .is_archived()
        );

        // しまったカードをゴミ箱へ入れる（archived_at が消える）→ Undo でしまった状態へ戻る
        clock.advance_minutes(1);
        let trashed = service::trash_card(&mut conn, &clock, card.id).unwrap();
        assert!(trashed.value.is_deleted());
        assert!(!trashed.value.is_archived());

        trashed.command.undo(&mut conn).unwrap();
        let back_archived = repo::cards::get_card(&conn, card.id).unwrap().unwrap();
        assert!(back_archived.is_archived());
        assert!(!back_archived.is_deleted());

        trashed.command.redo(&mut conn).unwrap();
        assert!(
            repo::cards::get_card(&conn, card.id)
                .unwrap()
                .unwrap()
                .is_deleted()
        );

        // ゴミ箱から戻す → Undo でゴミ箱へ戻る → Redo で通常へ戻る
        clock.advance_minutes(1);
        let restored = service::restore_card_from_trash(&mut conn, &clock, card.id).unwrap();
        assert!(restored.value.is_active());
        restored.command.undo(&mut conn).unwrap();
        assert!(
            repo::cards::get_card(&conn, card.id)
                .unwrap()
                .unwrap()
                .is_deleted()
        );
        restored.command.redo(&mut conn).unwrap();
        assert!(
            repo::cards::get_card(&conn, card.id)
                .unwrap()
                .unwrap()
                .is_active()
        );

        // しまってから unarchive → Undo で再びしまった状態へ戻る
        let archived2 = service::archive_card(&mut conn, &clock, card.id).unwrap();
        assert!(archived2.value.is_archived());
        let unarchived = service::unarchive_card(&mut conn, &clock, card.id).unwrap();
        assert!(unarchived.value.is_active());
        unarchived.command.undo(&mut conn).unwrap();
        assert!(
            repo::cards::get_card(&conn, card.id)
                .unwrap()
                .unwrap()
                .is_archived()
        );
        unarchived.command.redo(&mut conn).unwrap();
        assert!(
            repo::cards::get_card(&conn, card.id)
                .unwrap()
                .unwrap()
                .is_active()
        );
    }

    #[test]
    fn reorder_cards_undo_and_redo() {
        let (mut conn, mut clock) = setup();
        let c3 = service::create_card(&mut conn, &clock, CreateCardInput::new(Place::Tasks, "C"))
            .unwrap()
            .value;
        let c2 = service::create_card(&mut conn, &clock, CreateCardInput::new(Place::Tasks, "B"))
            .unwrap()
            .value;
        let c1 = service::create_card(&mut conn, &clock, CreateCardInput::new(Place::Tasks, "A"))
            .unwrap()
            .value;

        let before_ids: Vec<(i64, i64)> = repo::cards::list_active_by_place(&conn, Place::Tasks)
            .unwrap()
            .into_iter()
            .map(|c| (c.id, c.position))
            .collect();
        assert_eq!(before_ids, vec![(c1.id, -2), (c2.id, -1), (c3.id, 0)]);

        clock.advance_minutes(1);
        let reordered = service::reorder_cards(
            &mut conn,
            &clock,
            ReorderScope::Place(Place::Tasks),
            &[c3.id, c1.id, c2.id],
        )
        .unwrap();

        reordered.command.undo(&mut conn).unwrap();
        let after_undo: Vec<(i64, i64)> = repo::cards::list_active_by_place(&conn, Place::Tasks)
            .unwrap()
            .into_iter()
            .map(|c| (c.id, c.position))
            .collect();
        assert_eq!(after_undo, before_ids);

        reordered.command.redo(&mut conn).unwrap();
        let after_redo: Vec<(i64, i64)> = repo::cards::list_active_by_place(&conn, Place::Tasks)
            .unwrap()
            .into_iter()
            .map(|c| (c.id, c.position))
            .collect();
        assert_eq!(after_redo, vec![(c3.id, 0), (c1.id, 1), (c2.id, 2)]);
    }

    #[test]
    fn multi_step_inbox_triage_undo_sequence() {
        let (mut conn, mut clock) = setup();
        // ROADMAP Phase 2 完了条件 1 相当:
        // とりあえずに 3 枚書き、1 枚をやることへ・1 枚をメモへ・1 枚をゴミ箱へ → Undo 3 回で全部とりあえずへ戻る
        let a = service::create_card(&mut conn, &clock, CreateCardInput::new(Place::Inbox, "A"))
            .unwrap()
            .value;
        let b = service::create_card(&mut conn, &clock, CreateCardInput::new(Place::Inbox, "B"))
            .unwrap()
            .value;
        let c = service::create_card(&mut conn, &clock, CreateCardInput::new(Place::Inbox, "C"))
            .unwrap()
            .value;

        clock.advance_minutes(1);
        let cmd1 = service::move_card(&mut conn, &clock, a.id, MoveTarget::Tasks)
            .unwrap()
            .command;
        let cmd2 = service::move_card(&mut conn, &clock, b.id, MoveTarget::Notes)
            .unwrap()
            .command;
        let cmd3 = service::trash_card(&mut conn, &clock, c.id)
            .unwrap()
            .command;

        assert!(
            repo::cards::list_active_by_place(&conn, Place::Inbox)
                .unwrap()
                .is_empty()
        );

        cmd3.undo(&mut conn).unwrap();
        cmd2.undo(&mut conn).unwrap();
        cmd1.undo(&mut conn).unwrap();

        let inbox_ids: Vec<i64> = repo::cards::list_active_by_place(&conn, Place::Inbox)
            .unwrap()
            .into_iter()
            .map(|card| card.id)
            .collect();
        assert_eq!(inbox_ids, vec![c.id, b.id, a.id]);
    }
}
