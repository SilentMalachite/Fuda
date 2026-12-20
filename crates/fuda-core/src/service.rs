//! ユーザー操作ごとのビジネスロジック層（SPEC §8.5, §9.2）。
//!
//! データを変更する操作はすべてこのモジュールの関数を通し、
//! 1 操作 = 1 トランザクションで SPEC §8.5 の不変条件を必ず守る。

use std::collections::HashSet;

use rusqlite::{Connection, Transaction};

use crate::command::{
    ActionResult, CardPositionEntry, CardSnapshot, CardTextState, Command, FocusChange,
};
use crate::dates::{Clock, parse_date_iso, parse_time_hhmm};
use crate::error::{CoreError, CoreResult};
use crate::model::{Card, CardColor, Place};
use crate::repo;

/// カード新規作成時の入力（SPEC §8.5）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CreateCardInput {
    pub place: Place,
    /// `place == Place::Board` のときに指定（`None` なら先頭ボードの最左列を使う）。
    pub column_id: Option<i64>,
    pub title: String,
    pub body: String,
    pub date: Option<String>,
    pub start_time: Option<String>,
    pub end_time: Option<String>,
    pub location: String,
    pub color: CardColor,
    pub pinned: bool,
}

impl CreateCardInput {
    /// 場所とタイトルだけを指定した最小入力を作る。
    pub fn new(place: Place, title: impl Into<String>) -> Self {
        Self {
            place,
            column_id: None,
            title: title.into(),
            body: String::new(),
            date: None,
            start_time: None,
            end_time: None,
            location: String::new(),
            color: CardColor::None,
            pinned: false,
        }
    }
}

/// カードの場所移動先（SPEC §8.5 #3, #4）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MoveTarget {
    Inbox,
    Tasks,
    Events,
    Notes,
    /// ボードへ移す（`board_id == None` のときは先頭の既定ボード）。
    /// できていればできた列（なければ最左列＋done 解除）、未完了なら最左の非できた列へ入る。
    Board {
        board_id: Option<i64>,
    },
    /// ボードの特定の列へ直接移す（列の `is_done_column` に合わせて `done_at` を同期する）。
    BoardColumn {
        column_id: i64,
    },
}

/// 並べ替え対象の入れ物（SPEC §8.5 #9）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReorderScope {
    /// とりあえず・やること・予定・メモのいずれか（`Place::Board` は不可）。
    Place(Place),
    /// ボードの 1 列。
    BoardColumn(i64),
}

/// `search_text` を生成する（SPEC §8.5 #14, §8.6）。
///
/// Phase 6-4 で `search::normalize`（Unicode NFKC 付き）を導入する際にここへ統合する。
pub(crate) fn build_search_text(
    title: &str,
    body: &str,
    location: &str,
    step_texts: &[String],
) -> String {
    let mut combined = String::new();
    combined.push_str(title);
    combined.push('\n');
    combined.push_str(body);
    combined.push('\n');
    combined.push_str(location);
    for step in step_texts {
        combined.push('\n');
        combined.push_str(step);
    }

    combined
        .to_lowercase()
        .chars()
        .map(|ch| {
            let code = u32::from(ch);
            if (0x30A1..=0x30F6).contains(&code) {
                char::from_u32(code - 0x60).unwrap_or(ch)
            } else {
                ch
            }
        })
        .collect()
}

/// `focus.card_id` が指定カードを指している場合に解除し、変化があれば [`FocusChange`] を返す（SPEC §8.5 #13）。
pub(crate) fn clear_focus_if_matches(
    tx: &Transaction<'_>,
    card_id: i64,
) -> CoreResult<Option<FocusChange>> {
    if repo::settings::get_focus_card_id(tx)? == Some(card_id) {
        repo::settings::set_focus_card_id(tx, None)?;
        return Ok(Some(FocusChange {
            before: Some(card_id),
            after: None,
        }));
    }
    Ok(None)
}

fn validate_card_fields_for_place(
    place: Place,
    date: Option<&str>,
    start_time: Option<&str>,
    end_time: Option<&str>,
    location: &str,
    pinned: bool,
) -> CoreResult<()> {
    if !place.supports_date_and_time() && (date.is_some() || start_time.is_some()) {
        return Err(CoreError::InvalidValue {
            field: "date",
            reason: format!("「{}」では日付・時刻を持てません", place.label_ja()),
        });
    }
    if start_time.is_some() && date.is_none() {
        return Err(CoreError::InvalidValue {
            field: "start_time",
            reason: "日付がないカードには時刻を付けられません".to_owned(),
        });
    }
    if let Some(d) = date {
        parse_date_iso(d)?;
    }
    if let Some(st) = start_time {
        parse_time_hhmm(st)?;
    }
    if !place.supports_event_fields() && (end_time.is_some() || !location.is_empty()) {
        return Err(CoreError::InvalidValue {
            field: "end_time",
            reason: format!(
                "「{}」ではおわりの時刻や場所（どこで）を持てません",
                place.label_ja()
            ),
        });
    }
    if let Some(et) = end_time {
        let Some(st) = start_time else {
            return Err(CoreError::InvalidValue {
                field: "end_time",
                reason: "はじめの時刻がないときはおわりの時刻を付けられません".to_owned(),
            });
        };
        let start_parsed = parse_time_hhmm(st)?;
        let end_parsed = parse_time_hhmm(et)?;
        if end_parsed <= start_parsed {
            return Err(CoreError::InvalidValue {
                field: "end_time",
                reason: "おわりの時刻が、はじめより前です".to_owned(),
            });
        }
    }
    if pinned && !place.supports_pinned() {
        return Err(CoreError::InvalidValue {
            field: "pinned",
            reason: "固定できるのはメモのカードだけです".to_owned(),
        });
    }
    Ok(())
}

/// カードを新規作成する（SPEC §8.5 #1, #2, #4, #8, #11, #14）。
pub fn create_card(
    conn: &mut Connection,
    clock: &dyn Clock,
    input: CreateCardInput,
) -> CoreResult<ActionResult<Card>> {
    validate_card_fields_for_place(
        input.place,
        input.date.as_deref(),
        input.start_time.as_deref(),
        input.end_time.as_deref(),
        &input.location,
        input.pinned,
    )?;

    if input.place != Place::Board && input.column_id.is_some() {
        return Err(CoreError::InvalidValue {
            field: "column_id",
            reason: "ボード以外のカードには列を指定できません".to_owned(),
        });
    }

    let now_ms = clock.now_utc_ms();
    let tx = conn.transaction()?;

    let (column_id, done_at, position) = if input.place == Place::Board {
        let column = match input.column_id {
            Some(col_id) => repo::boards::get_column(&tx, col_id)?.ok_or(CoreError::NotFound {
                entity: "列",
                id: col_id,
            })?,
            None => {
                let board_id = repo::boards::find_default_board_id(&tx)?.ok_or_else(|| {
                    CoreError::InvariantViolation("既定のボードが見つかりません".to_owned())
                })?;
                repo::boards::find_leftmost_column(&tx, board_id)?.ok_or_else(|| {
                    CoreError::InvariantViolation("ボードに列がありません".to_owned())
                })?
            }
        };
        let done_at = column.is_done_column.then_some(now_ms);
        let pos = repo::cards::next_top_position_for_column(&tx, column.id)?;
        (Some(column.id), done_at, pos)
    } else {
        let pos = repo::cards::next_top_position_for_place(&tx, input.place)?;
        (None, None, pos)
    };

    let search_text = build_search_text(&input.title, &input.body, &input.location, &[]);
    let mut card = Card {
        id: 0,
        place: input.place,
        column_id,
        position,
        title: input.title,
        body: input.body,
        date: input.date,
        start_time: input.start_time,
        end_time: input.end_time,
        location: input.location,
        done_at,
        color: input.color,
        pinned: input.pinned,
        search_text,
        created_at: now_ms,
        updated_at: now_ms,
        archived_at: None,
        deleted_at: None,
    };

    let id = repo::cards::insert_card(&tx, &card)?;
    card.id = id;
    let snapshot = CardSnapshot {
        card: card.clone(),
        steps: Vec::new(),
        recurrence: None,
        recurrence_skips: Vec::new(),
        reminders: Vec::new(),
    };
    tx.commit()?;
    Ok(ActionResult {
        value: card,
        command: Command::CreateCard { snapshot },
    })
}

fn ensure_active(card: &Card) -> CoreResult<()> {
    if card.is_active() {
        return Ok(());
    }
    let reason = if card.is_deleted() {
        "ゴミ箱にあるカードは変更できません"
    } else {
        "しまったカードは変更できません"
    };
    Err(CoreError::InvariantViolation(reason.to_owned()))
}

/// カードのタイトルと本文を更新する（SPEC §8.5 #14）。
pub fn update_card_text(
    conn: &mut Connection,
    clock: &dyn Clock,
    card_id: i64,
    title: String,
    body: String,
) -> CoreResult<ActionResult<Card>> {
    let now_ms = clock.now_utc_ms();
    let tx = conn.transaction()?;

    let mut card = repo::cards::get_card(&tx, card_id)?.ok_or(CoreError::NotFound {
        entity: "カード",
        id: card_id,
    })?;
    ensure_active(&card)?;

    let before = CardTextState {
        title: card.title.clone(),
        body: card.body.clone(),
        search_text: card.search_text.clone(),
        updated_at: card.updated_at,
    };

    let step_texts = repo::steps::list_step_texts(&tx, card_id)?;
    card.title = title;
    card.body = body;
    card.search_text = build_search_text(&card.title, &card.body, &card.location, &step_texts);
    card.updated_at = now_ms;

    let after = CardTextState {
        title: card.title.clone(),
        body: card.body.clone(),
        search_text: card.search_text.clone(),
        updated_at: card.updated_at,
    };

    repo::cards::update_card(&tx, &card)?;
    tx.commit()?;
    Ok(ActionResult {
        value: card,
        command: Command::UpdateCardText {
            card_id,
            before,
            after,
        },
    })
}

/// カードの「できた」状態を切り替える（SPEC §8.5 #2, #7, #13）。
///
/// - `Place::Tasks`: `done_at` を設定／解除する。
/// - `Place::Board`: 「できた列にある ⇔ `done_at` がある」を保つため、対応する列へ移動する。
pub fn set_card_done(
    conn: &mut Connection,
    clock: &dyn Clock,
    card_id: i64,
    done: bool,
) -> CoreResult<ActionResult<Card>> {
    let now_ms = clock.now_utc_ms();
    let tx = conn.transaction()?;

    let before = CardSnapshot::capture(&tx, card_id)?;
    ensure_active(&before.card)?;
    let mut card = before.card.clone();

    if !card.place.supports_done() {
        return Err(CoreError::InvariantViolation(format!(
            "「{}」のカードはできた状態にできません",
            card.place.label_ja()
        )));
    }

    match card.place {
        Place::Tasks => {
            card.done_at = if done {
                Some(card.done_at.unwrap_or(now_ms))
            } else {
                None
            };
        }
        Place::Board => {
            let current_col_id = card.column_id.ok_or_else(|| {
                CoreError::InvariantViolation("ボードのカードに列がありません".to_owned())
            })?;
            let current_col =
                repo::boards::get_column(&tx, current_col_id)?.ok_or(CoreError::NotFound {
                    entity: "列",
                    id: current_col_id,
                })?;

            if done {
                if !current_col.is_done_column {
                    let done_col = repo::boards::find_done_column(&tx, current_col.board_id)?
                        .ok_or_else(|| {
                            CoreError::InvariantViolation(
                                "このボードには「できた列」がありません".to_owned(),
                            )
                        })?;
                    card.column_id = Some(done_col.id);
                    card.position = repo::cards::next_top_position_for_column(&tx, done_col.id)?;
                }
                card.done_at = Some(card.done_at.unwrap_or(now_ms));
            } else {
                if current_col.is_done_column {
                    let target_col =
                        repo::boards::find_leftmost_non_done_column(&tx, current_col.board_id)?
                            .ok_or_else(|| {
                                CoreError::InvariantViolation(
                                    "このボードには「できた列」以外の列がありません".to_owned(),
                                )
                            })?;
                    card.column_id = Some(target_col.id);
                    card.position = repo::cards::next_top_position_for_column(&tx, target_col.id)?;
                }
                card.done_at = None;
            }
        }
        Place::Inbox | Place::Events | Place::Notes => unreachable!(),
    }

    card.updated_at = now_ms;
    repo::cards::update_card(&tx, &card)?;

    let (removed_logs, focus) = if card.is_done() {
        (
            repo::reminders::take_active_logs_by_card(&tx, card.id)?,
            clear_focus_if_matches(&tx, card.id)?,
        )
    } else {
        (Vec::new(), None)
    };

    let after = CardSnapshot::capture(&tx, card.id)?;
    tx.commit()?;
    Ok(ActionResult {
        value: card,
        command: Command::SetCardDone {
            before,
            after,
            focus,
            removed_logs,
        },
    })
}

/// カードの場所またはボード列を移す（SPEC §8.5 #1, #2, #3, #4, #7, #8, #11, #13, #14）。
pub fn move_card(
    conn: &mut Connection,
    clock: &dyn Clock,
    card_id: i64,
    target: MoveTarget,
) -> CoreResult<ActionResult<Card>> {
    let now_ms = clock.now_utc_ms();
    let tx = conn.transaction()?;

    let before = CardSnapshot::capture(&tx, card_id)?;
    ensure_active(&before.card)?;
    let mut card = before.card.clone();

    let prev_place = card.place;
    let prev_column_id = card.column_id;
    let was_done = card.is_done();

    let (new_place, new_column_id, new_done_at) = match target {
        MoveTarget::Inbox => (Place::Inbox, None, None),
        MoveTarget::Tasks => {
            let done_at = if prev_place.supports_done() {
                card.done_at
            } else {
                None
            };
            (Place::Tasks, None, done_at)
        }
        MoveTarget::Events => (Place::Events, None, None),
        MoveTarget::Notes => (Place::Notes, None, None),
        MoveTarget::Board { board_id } => {
            let resolved_board_id = match board_id {
                Some(id) => {
                    if repo::boards::get_board(&tx, id)?.is_none() {
                        return Err(CoreError::NotFound {
                            entity: "ボード",
                            id,
                        });
                    }
                    id
                }
                None => repo::boards::find_default_board_id(&tx)?.ok_or_else(|| {
                    CoreError::InvariantViolation("既定のボードが見つかりません".to_owned())
                })?,
            };

            if was_done {
                if let Some(done_col) = repo::boards::find_done_column(&tx, resolved_board_id)? {
                    (
                        Place::Board,
                        Some(done_col.id),
                        Some(card.done_at.unwrap_or(now_ms)),
                    )
                } else {
                    // C-4 確定仕様: できた列がないボードへ移すときは最左列へ移し done_at を外す
                    let left = repo::boards::find_leftmost_column(&tx, resolved_board_id)?
                        .ok_or_else(|| {
                            CoreError::InvariantViolation("ボードに列がありません".to_owned())
                        })?;
                    (Place::Board, Some(left.id), None)
                }
            } else if let Some(left_open) =
                repo::boards::find_leftmost_non_done_column(&tx, resolved_board_id)?
            {
                (Place::Board, Some(left_open.id), None)
            } else {
                let left = repo::boards::find_leftmost_column(&tx, resolved_board_id)?.ok_or_else(
                    || CoreError::InvariantViolation("ボードに列がありません".to_owned()),
                )?;
                let done_at = left.is_done_column.then_some(now_ms);
                (Place::Board, Some(left.id), done_at)
            }
        }
        MoveTarget::BoardColumn { column_id } => {
            let col = repo::boards::get_column(&tx, column_id)?.ok_or(CoreError::NotFound {
                entity: "列",
                id: column_id,
            })?;
            let done_at = if col.is_done_column {
                Some(card.done_at.unwrap_or(now_ms))
            } else {
                None
            };
            (Place::Board, Some(col.id), done_at)
        }
    };

    // 同じ入れ物への移動でなければ先頭（最小値 - 1）へ配置する（SPEC §8.5 #8）
    if prev_place != new_place || prev_column_id != new_column_id {
        card.position = match new_column_id {
            Some(col_id) => repo::cards::next_top_position_for_column(&tx, col_id)?,
            None => repo::cards::next_top_position_for_place(&tx, new_place)?,
        };
    }

    card.place = new_place;
    card.column_id = new_column_id;
    card.done_at = new_done_at;

    // 知らせの削除・繰り返し解除・完了で片付ける記録を Undo 用に退避する（§8.5 #7）。
    let recurrence_removed_on = (before.recurrence.is_some()
        && !new_place.supports_event_fields()
        && new_place.supports_reminder())
    .then(|| clock.today_str());
    let removed_logs =
        repo::reminders::take_logs_for_move(&tx, &card, recurrence_removed_on.as_deref())?;

    // 不変条件 #4: 移動先で使えない値は残さない
    if !new_place.supports_event_fields() {
        card.end_time = None;
        card.location.clear();
        repo::recurrences::delete_by_card(&tx, card.id)?;
    }
    if !new_place.supports_date_and_time() {
        card.date = None;
        card.start_time = None;
        repo::reminders::delete_all_by_card(&tx, card.id)?;
    }

    // 不変条件 #11: pinned はメモだけ
    if !new_place.supports_pinned() {
        card.pinned = false;
    }

    // 不変条件 #13: focus.card_id がやること/ボード以外へ移るか完了になったら解除
    let focus = if !new_place.supports_done() || card.is_done() {
        clear_focus_if_matches(&tx, card.id)?
    } else {
        None
    };

    // 不変条件 #14: location が消えた可能性を踏まえて search_text を更新
    let step_texts = repo::steps::list_step_texts(&tx, card.id)?;
    card.search_text = build_search_text(&card.title, &card.body, &card.location, &step_texts);
    card.updated_at = now_ms;

    repo::cards::update_card(&tx, &card)?;
    let after = CardSnapshot::capture(&tx, card.id)?;
    tx.commit()?;
    Ok(ActionResult {
        value: card,
        command: Command::MoveCard {
            before,
            after,
            focus,
            removed_logs,
            recurrence_removed_on,
        },
    })
}

/// カードをゴミ箱へ入れる（SPEC §8.5 #7, #10, #13）。
///
/// しまわれていたカードをゴミ箱へ入れる場合は `archived_at` を消す。
pub fn trash_card(
    conn: &mut Connection,
    clock: &dyn Clock,
    card_id: i64,
) -> CoreResult<ActionResult<Card>> {
    let now_ms = clock.now_utc_ms();
    let tx = conn.transaction()?;

    let before = CardSnapshot::capture(&tx, card_id)?;
    if before.card.is_deleted() {
        return Err(CoreError::InvariantViolation(
            "このカードはすでにゴミ箱に入っています".to_owned(),
        ));
    }
    let mut card = before.card.clone();

    card.archived_at = None;
    card.deleted_at = Some(now_ms);
    card.updated_at = now_ms;

    repo::cards::update_card(&tx, &card)?;
    let removed_logs = repo::reminders::take_active_logs_by_card(&tx, card.id)?;
    let focus = clear_focus_if_matches(&tx, card.id)?;
    let after = CardSnapshot::capture(&tx, card.id)?;

    tx.commit()?;
    Ok(ActionResult {
        value: card,
        command: Command::TrashCard {
            before,
            after,
            focus,
            removed_logs,
        },
    })
}

/// ゴミ箱からカードを元の場所へ戻す（SPEC §8.5 #10）。
pub fn restore_card_from_trash(
    conn: &mut Connection,
    clock: &dyn Clock,
    card_id: i64,
) -> CoreResult<ActionResult<Card>> {
    let now_ms = clock.now_utc_ms();
    let tx = conn.transaction()?;

    let before = CardSnapshot::capture(&tx, card_id)?;
    let mut card = before.card.clone();

    if !card.is_deleted() {
        return Err(CoreError::InvariantViolation(
            "このカードはゴミ箱に入っていません".to_owned(),
        ));
    }

    card.position = repo::cards::position_for_restore(&tx, &card)?;
    card.deleted_at = None;
    card.updated_at = now_ms;

    repo::cards::update_card(&tx, &card)?;
    let after = CardSnapshot::capture(&tx, card.id)?;
    tx.commit()?;
    Ok(ActionResult {
        value: card,
        command: Command::RestoreCardFromTrash { before, after },
    })
}

/// カードをしまう（SPEC §8.5 #7, #10, #13）。
pub fn archive_card(
    conn: &mut Connection,
    clock: &dyn Clock,
    card_id: i64,
) -> CoreResult<ActionResult<Card>> {
    let now_ms = clock.now_utc_ms();
    let tx = conn.transaction()?;

    let before = CardSnapshot::capture(&tx, card_id)?;
    ensure_active(&before.card)?;
    let mut card = before.card.clone();

    card.archived_at = Some(now_ms);
    card.updated_at = now_ms;

    repo::cards::update_card(&tx, &card)?;
    let removed_logs = repo::reminders::take_active_logs_by_card(&tx, card.id)?;
    let focus = clear_focus_if_matches(&tx, card.id)?;
    let after = CardSnapshot::capture(&tx, card.id)?;

    tx.commit()?;
    Ok(ActionResult {
        value: card,
        command: Command::ArchiveCard {
            before,
            after,
            focus,
            removed_logs,
        },
    })
}

/// しまったカードを元の場所へ戻す（SPEC §8.5 #10）。
pub fn unarchive_card(
    conn: &mut Connection,
    clock: &dyn Clock,
    card_id: i64,
) -> CoreResult<ActionResult<Card>> {
    let now_ms = clock.now_utc_ms();
    let tx = conn.transaction()?;

    let before = CardSnapshot::capture(&tx, card_id)?;
    let mut card = before.card.clone();

    if !card.is_archived() {
        return Err(CoreError::InvariantViolation(
            "このカードはしまわれていません".to_owned(),
        ));
    }

    card.position = repo::cards::position_for_restore(&tx, &card)?;
    card.archived_at = None;
    card.updated_at = now_ms;

    repo::cards::update_card(&tx, &card)?;
    let after = CardSnapshot::capture(&tx, card.id)?;
    tx.commit()?;
    Ok(ActionResult {
        value: card,
        command: Command::UnarchiveCard { before, after },
    })
}

/// 入れ物内のカード順序を 1 トランザクションで `0, 1, 2, ...` に振り直す（SPEC §8.5 #9）。
///
/// `ordered_card_ids` には入れ物全体の全 ID、または一部まとまり（例: 「やること」の「今日」まとまり）の
/// ID だけを渡せる。一部だけを渡した場合、元の全体順でその部分集合が占めていた位置へ新しい順序を
/// はめ込み、入れ物全体の全アクティブカードへ重複のない `position`（`0..N`）を振り直す。
pub fn reorder_cards(
    conn: &mut Connection,
    clock: &dyn Clock,
    scope: ReorderScope,
    ordered_card_ids: &[i64],
) -> CoreResult<ActionResult<Vec<Card>>> {
    if matches!(scope, ReorderScope::Place(Place::Board)) {
        return Err(CoreError::InvalidValue {
            field: "scope",
            reason: "ボードの並べ替えは ReorderScope::BoardColumn を指定してください".to_owned(),
        });
    }

    let now_ms = clock.now_utc_ms();
    let tx = conn.transaction()?;

    let active_cards = match scope {
        ReorderScope::Place(place) => repo::cards::list_active_by_place(&tx, place)?,
        ReorderScope::BoardColumn(column_id) => {
            if repo::boards::get_column(&tx, column_id)?.is_none() {
                return Err(CoreError::NotFound {
                    entity: "列",
                    id: column_id,
                });
            }
            repo::cards::list_active_by_column(&tx, column_id)?
        }
    };

    let active_id_set: HashSet<i64> = active_cards.iter().map(|c| c.id).collect();
    let mut selected_set = HashSet::with_capacity(ordered_card_ids.len());
    for &id in ordered_card_ids {
        if !selected_set.insert(id) {
            return Err(CoreError::InvalidValue {
                field: "ordered_card_ids",
                reason: format!("並べ替え対象に重複したカード ID があります: {id}"),
            });
        }
        if !active_id_set.contains(&id) {
            return Err(CoreError::InvalidValue {
                field: "ordered_card_ids",
                reason: format!("指定された入れ物に存在しないカード ID です: {id}"),
            });
        }
    }

    let mut replacement = ordered_card_ids.iter().copied();
    let mut final_ids = Vec::with_capacity(active_cards.len());
    for card in &active_cards {
        if selected_set.contains(&card.id) {
            if let Some(next_id) = replacement.next() {
                final_ids.push(next_id);
            }
        } else {
            final_ids.push(card.id);
        }
    }

    let before_entries: Vec<CardPositionEntry> = active_cards
        .iter()
        .map(|c| CardPositionEntry {
            card_id: c.id,
            position: c.position,
            updated_at: c.updated_at,
        })
        .collect();

    let mut after_entries = Vec::with_capacity(final_ids.len());
    for (idx, &card_id) in final_ids.iter().enumerate() {
        let pos = i64::try_from(idx).map_err(|_| CoreError::InvalidValue {
            field: "position",
            reason: "カード件数が position の範囲を超えています".to_owned(),
        })?;
        repo::cards::update_position(&tx, card_id, pos, now_ms)?;
        after_entries.push(CardPositionEntry {
            card_id,
            position: pos,
            updated_at: now_ms,
        });
    }

    let updated = match scope {
        ReorderScope::Place(place) => repo::cards::list_active_by_place(&tx, place)?,
        ReorderScope::BoardColumn(column_id) => repo::cards::list_active_by_column(&tx, column_id)?,
    };

    tx.commit()?;
    Ok(ActionResult {
        value: updated,
        command: Command::ReorderCards {
            before: before_entries,
            after: after_entries,
        },
    })
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use rusqlite::params;

    use super::*;
    use crate::dates::FixedClock;
    use crate::db;

    fn setup() -> (Connection, FixedClock) {
        let clock = FixedClock::parse_local("2026-11-19 09:00").unwrap();
        let conn = db::open_in_memory(clock.now_utc_ms()).unwrap();
        (conn, clock)
    }

    fn default_board_columns(conn: &Connection) -> (i64, i64, i64, i64) {
        let board_id = repo::boards::find_default_board_id(conn).unwrap().unwrap();
        let cols = repo::boards::list_columns_by_board(conn, board_id).unwrap();
        assert_eq!(cols.len(), 3);
        // (board_id, まだ, やっている, できた)
        (board_id, cols[0].id, cols[1].id, cols[2].id)
    }

    #[test]
    fn invariant_1_place_and_column_id_coupling() {
        let (mut conn, clock) = setup();
        let (_board_id, todo_col, _doing_col, _done_col) = default_board_columns(&conn);

        // ボード以外への column_id 指定は拒否
        let mut bad = CreateCardInput::new(Place::Inbox, "不正");
        bad.column_id = Some(todo_col);
        assert!(create_card(&mut conn, &clock, bad).is_err());

        // ボードへ列省略で作成すると既定ボードの最左列に入る
        let board_card = create_card(
            &mut conn,
            &clock,
            CreateCardInput::new(Place::Board, "ボードカード"),
        )
        .unwrap()
        .value;
        assert_eq!(board_card.place, Place::Board);
        assert_eq!(board_card.column_id, Some(todo_col));

        // ボード以外へ移すと column_id は必ず None
        let moved = move_card(&mut conn, &clock, board_card.id, MoveTarget::Inbox)
            .unwrap()
            .value;
        assert_eq!(moved.place, Place::Inbox);
        assert_eq!(moved.column_id, None);
    }

    #[test]
    fn invariant_2_and_3_done_state_across_tasks_board_and_other_places() {
        let (mut conn, mut clock) = setup();
        let (board_id, todo_col, doing_col, done_col) = default_board_columns(&conn);

        // やること → できた → ボードへ移すと「できた列」へ入り done_at を保つ
        let task = create_card(
            &mut conn,
            &clock,
            CreateCardInput::new(Place::Tasks, "書類を出す"),
        )
        .unwrap()
        .value;
        clock.advance_minutes(5);
        let done_task = set_card_done(&mut conn, &clock, task.id, true)
            .unwrap()
            .value;
        assert!(done_task.is_done());

        let on_board = move_card(
            &mut conn,
            &clock,
            done_task.id,
            MoveTarget::Board {
                board_id: Some(board_id),
            },
        )
        .unwrap()
        .value;
        assert_eq!(on_board.place, Place::Board);
        assert_eq!(on_board.column_id, Some(done_col));
        assert_eq!(on_board.done_at, done_task.done_at);

        // ボードのできた列 → 別の列へ移すと done_at が消える
        let moved_out = move_card(
            &mut conn,
            &clock,
            on_board.id,
            MoveTarget::BoardColumn {
                column_id: doing_col,
            },
        )
        .unwrap()
        .value;
        assert_eq!(moved_out.column_id, Some(doing_col));
        assert!(!moved_out.is_done());

        // ボードの通常列 → set_card_done(true) でできた列へ移り done_at が付く
        clock.advance_minutes(10);
        let redone = set_card_done(&mut conn, &clock, moved_out.id, true)
            .unwrap()
            .value;
        assert_eq!(redone.column_id, Some(done_col));
        assert!(redone.is_done());

        // ボードのできた列 → set_card_done(false) で最左の非できた列へ戻り done_at が消える
        let undone_board = set_card_done(&mut conn, &clock, redone.id, false)
            .unwrap()
            .value;
        assert_eq!(undone_board.column_id, Some(todo_col));
        assert!(!undone_board.is_done());

        // 再度できた列へ移してからやることへ移すと done_at を保つ
        let redone = set_card_done(&mut conn, &clock, undone_board.id, true)
            .unwrap()
            .value;
        let back_to_tasks = move_card(&mut conn, &clock, redone.id, MoveTarget::Tasks)
            .unwrap()
            .value;
        assert_eq!(back_to_tasks.place, Place::Tasks);
        assert_eq!(back_to_tasks.column_id, None);
        assert_eq!(back_to_tasks.done_at, redone.done_at);

        // やること（できた） → 予定・メモ・とりあえず へ移すと done_at は消える
        let to_notes = move_card(&mut conn, &clock, back_to_tasks.id, MoveTarget::Notes)
            .unwrap()
            .value;
        assert!(!to_notes.is_done());
        assert!(set_card_done(&mut conn, &clock, to_notes.id, true).is_err());

        // 未完了のやること → ボードへ移すと最左列へ入り未完了のまま
        let open_task = create_card(
            &mut conn,
            &clock,
            CreateCardInput::new(Place::Tasks, "未完了タスク"),
        )
        .unwrap()
        .value;
        let open_on_board = move_card(
            &mut conn,
            &clock,
            open_task.id,
            MoveTarget::Board { board_id: None },
        )
        .unwrap()
        .value;
        assert_eq!(open_on_board.column_id, Some(todo_col));
        assert!(!open_on_board.is_done());

        // C-4: できた列がないボードへ「できた」のやることを移すと最左列に入り done_at が外れる
        conn.execute(
            "INSERT INTO boards (name, position, created_at, updated_at) VALUES ('できた列なし', 1, ?1, ?1)",
            params![clock.now_utc_ms()],
        )
        .unwrap();
        let no_done_board = conn.last_insert_rowid();
        conn.execute(
            "INSERT INTO columns (board_id, name, position, wip_limit, is_done_column, created_at, updated_at)
             VALUES (?1, 'メモ列', 0, NULL, 0, ?2, ?2)",
            params![no_done_board, clock.now_utc_ms()],
        )
        .unwrap();
        let no_done_col = conn.last_insert_rowid();

        let task2 = create_card(
            &mut conn,
            &clock,
            CreateCardInput::new(Place::Tasks, "完了2"),
        )
        .unwrap()
        .value;
        let done_task2 = set_card_done(&mut conn, &clock, task2.id, true)
            .unwrap()
            .value;
        let moved_no_done = move_card(
            &mut conn,
            &clock,
            done_task2.id,
            MoveTarget::Board {
                board_id: Some(no_done_board),
            },
        )
        .unwrap()
        .value;
        assert_eq!(moved_no_done.column_id, Some(no_done_col));
        assert!(!moved_no_done.is_done());
    }

    #[test]
    fn invariant_4_and_11_hidden_fields_are_cleared_on_place_move() {
        let (mut conn, clock) = setup();

        // 予定カードに date / start_time / end_time / location + 繰り返し + 知らせを付ける
        let mut input = CreateCardInput::new(Place::Events, "歯医者");
        input.date = Some("2026-11-20".to_owned());
        input.start_time = Some("10:00".to_owned());
        input.end_time = Some("11:00".to_owned());
        input.location = "○○歯科".to_owned();
        let event = create_card(&mut conn, &clock, input).unwrap().value;

        conn.execute(
            "INSERT INTO recurrences (card_id, freq, interval, weekdays) VALUES (?1, 'weekly', 1, '5')",
            params![event.id],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO reminders (card_id, kind, minutes_before, created_at, updated_at)
             VALUES (?1, 'before_start', 30, ?2, ?2)",
            params![event.id, clock.now_utc_ms()],
        )
        .unwrap();

        // 予定 → やること: end_time / location / recurrence は消え、date / start_time / reminder は残る
        let as_task = move_card(&mut conn, &clock, event.id, MoveTarget::Tasks)
            .unwrap()
            .value;
        assert_eq!(as_task.date.as_deref(), Some("2026-11-20"));
        assert_eq!(as_task.start_time.as_deref(), Some("10:00"));
        assert_eq!(as_task.end_time, None);
        assert!(as_task.location.is_empty());
        assert!(
            repo::recurrences::get_by_card(&conn, event.id)
                .unwrap()
                .is_none()
        );
        assert_eq!(
            repo::reminders::list_by_card(&conn, event.id)
                .unwrap()
                .len(),
            1
        );

        // やること → とりあえず: date / start_time / reminder もすべて消える
        let as_inbox = move_card(&mut conn, &clock, as_task.id, MoveTarget::Inbox)
            .unwrap()
            .value;
        assert_eq!(as_inbox.date, None);
        assert_eq!(as_inbox.start_time, None);
        assert!(
            repo::reminders::list_by_card(&conn, event.id)
                .unwrap()
                .is_empty()
        );

        // メモの pinned=true → とりあえず へ移すと pinned=false（不変条件 #11）
        let mut note_input = CreateCardInput::new(Place::Notes, "固定メモ");
        note_input.pinned = true;
        let note = create_card(&mut conn, &clock, note_input).unwrap().value;
        assert!(note.pinned);
        let moved_note = move_card(&mut conn, &clock, note.id, MoveTarget::Inbox)
            .unwrap()
            .value;
        assert!(!moved_note.pinned);
    }

    #[test]
    fn moving_recurring_event_keeps_the_next_days_reminder_states() {
        let (mut conn, clock) = setup();
        let (_, _, _, done_col) = default_board_columns(&conn);
        let mut input = CreateCardInput::new(Place::Events, "明日からの予定");
        input.date = Some("2026-11-20".into());
        let id = create_card(&mut conn, &clock, input).unwrap().value.id;
        conn.execute(
            "INSERT INTO recurrences (card_id, freq) VALUES (?1, 'daily')",
            [id],
        )
        .unwrap();
        for (time, state, again) in [
            ("08:00", "done", None),
            ("08:50", "showing", None),
            ("08:55", "again", Some("2026-11-19 09:05")),
        ] {
            conn.execute(
                "INSERT INTO reminders (card_id, kind, day_offset, at_time, created_at, updated_at)
                 VALUES (?1, 'day_time', -1, ?2, 1, 1)",
                params![id, time],
            )
            .unwrap();
            conn.execute(
                "INSERT INTO reminder_log (reminder_id, occurrence_date, fire_at, state, show_again_at, updated_at)
                 VALUES (?1, '2026-11-20', '2026-11-19 ' || ?2, ?3, ?4, 1)",
                params![conn.last_insert_rowid(), time, state, again],
            )
            .unwrap();
        }

        let states = |conn: &Connection| {
            conn.query_row(
                "SELECT group_concat(state ORDER BY fire_at) FROM reminder_log WHERE occurrence_date = '2026-11-20'",
                [],
                |r| r.get::<_, Option<String>>(0),
            )
            .unwrap()
        };
        for target in [
            MoveTarget::Tasks,
            MoveTarget::Board { board_id: None },
            MoveTarget::BoardColumn {
                column_id: done_col,
            },
        ] {
            let moved = move_card(&mut conn, &clock, id, target).unwrap();
            let expected = if moved.value.is_done() {
                "done"
            } else {
                "done,showing,again"
            };
            assert_eq!(states(&conn).as_deref(), Some(expected));
            moved.command.undo(&mut conn).unwrap();
            assert_eq!(states(&conn).as_deref(), Some("done,showing,again"));
            moved.command.redo(&mut conn).unwrap();
            assert_eq!(states(&conn).as_deref(), Some(expected));
            moved.command.undo(&mut conn).unwrap();
        }
    }

    #[test]
    fn invariant_8_new_cards_insert_at_top_per_container() {
        let (mut conn, clock) = setup();
        let c1 = create_card(
            &mut conn,
            &clock,
            CreateCardInput::new(Place::Inbox, "1枚目"),
        )
        .unwrap()
        .value;
        let c2 = create_card(
            &mut conn,
            &clock,
            CreateCardInput::new(Place::Inbox, "2枚目"),
        )
        .unwrap()
        .value;
        let c3 = create_card(
            &mut conn,
            &clock,
            CreateCardInput::new(Place::Inbox, "3枚目"),
        )
        .unwrap()
        .value;

        assert_eq!(c1.position, 0);
        assert_eq!(c2.position, -1);
        assert_eq!(c3.position, -2);

        let list = repo::cards::list_active_by_place(&conn, Place::Inbox).unwrap();
        let titles: Vec<&str> = list.iter().map(|c| c.title.as_str()).collect();
        assert_eq!(titles, vec!["3枚目", "2枚目", "1枚目"]);

        // 別の入れ物（メモ）は独立して 0 から始まる
        let note = create_card(
            &mut conn,
            &clock,
            CreateCardInput::new(Place::Notes, "メモ1"),
        )
        .unwrap()
        .value;
        assert_eq!(note.position, 0);
    }

    #[test]
    fn invariant_9_reorder_assigns_dense_positions_for_full_and_partial_groups() {
        let (mut conn, mut clock) = setup();

        // 「やること」に 今日(A, C, E) と 明日(B, D) が混在した状態を作る
        let mut mk = |title: &str, date: Option<&str>| {
            let mut input = CreateCardInput::new(Place::Tasks, title);
            input.date = date.map(str::to_owned);
            create_card(&mut conn, &clock, input).unwrap().value
        };
        // 先頭挿入されるため逆順で作ると初期順は A, B, C, D, E になる
        let e = mk("E_今日", Some("2026-11-19"));
        let d = mk("D_明日", Some("2026-11-20"));
        let c = mk("C_今日", Some("2026-11-19"));
        let b = mk("B_明日", Some("2026-11-20"));
        let a = mk("A_今日", Some("2026-11-19"));

        // 「今日」のまとまり（A, C, E）だけを [E, A, C] に並べ替える
        clock.advance_minutes(1);
        let reordered = reorder_cards(
            &mut conn,
            &clock,
            ReorderScope::Place(Place::Tasks),
            &[e.id, a.id, c.id],
        )
        .unwrap()
        .value;

        // 他のまとまり（B, D）の位置を保ちつつ、tasks 全体で 0..5 が重複なく振られる
        let titles: Vec<&str> = reordered.iter().map(|card| card.title.as_str()).collect();
        let positions: Vec<i64> = reordered.iter().map(|card| card.position).collect();
        assert_eq!(
            titles,
            vec!["E_今日", "B_明日", "A_今日", "D_明日", "C_今日"]
        );
        assert_eq!(positions, vec![0, 1, 2, 3, 4]);

        // 全件並べ替えも 0..N で確定する
        let full = reorder_cards(
            &mut conn,
            &clock,
            ReorderScope::Place(Place::Tasks),
            &[a.id, b.id, c.id, d.id, e.id],
        )
        .unwrap()
        .value;
        let full_ids: Vec<i64> = full.iter().map(|card| card.id).collect();
        assert_eq!(full_ids, vec![a.id, b.id, c.id, d.id, e.id]);

        // 重複 ID や別場所の ID・Board Place 直接指定は拒否
        assert!(reorder_cards(&mut conn, &clock, ReorderScope::Place(Place::Board), &[],).is_err());
        // ボード列内の並べ替えも 0..N で確定する
        let (_board_id, todo_col, _doing_col, _done_col) = default_board_columns(&conn);
        let b1 = create_card(&mut conn, &clock, CreateCardInput::new(Place::Board, "B1"))
            .unwrap()
            .value;
        let b2 = create_card(&mut conn, &clock, CreateCardInput::new(Place::Board, "B2"))
            .unwrap()
            .value;
        let reordered_col = reorder_cards(
            &mut conn,
            &clock,
            ReorderScope::BoardColumn(todo_col),
            &[b1.id, b2.id],
        )
        .unwrap()
        .value;
        assert_eq!(
            reordered_col
                .iter()
                .map(|c| (c.id, c.position))
                .collect::<Vec<_>>(),
            vec![(b1.id, 0), (b2.id, 1)]
        );

        assert!(
            reorder_cards(
                &mut conn,
                &clock,
                ReorderScope::Place(Place::Tasks),
                &[a.id, a.id],
            )
            .is_err()
        );
        let inbox = create_card(
            &mut conn,
            &clock,
            CreateCardInput::new(Place::Inbox, "別場所"),
        )
        .unwrap()
        .value;
        assert!(
            reorder_cards(
                &mut conn,
                &clock,
                ReorderScope::Place(Place::Tasks),
                &[inbox.id],
            )
            .is_err()
        );
    }

    #[test]
    fn restore_reuses_free_positions_and_avoids_collisions_with_active_cards() {
        for place in [Place::Tasks, Place::Board] {
            let (mut conn, clock) = setup();
            let a = create_card(&mut conn, &clock, CreateCardInput::new(place, "A"))
                .unwrap()
                .value;
            archive_card(&mut conn, &clock, a.id).unwrap();
            let b = create_card(&mut conn, &clock, CreateCardInput::new(place, "B"))
                .unwrap()
                .value;
            let restored = unarchive_card(&mut conn, &clock, a.id).unwrap();
            assert_eq!(restored.value.position, b.position - 1);
            restored.command.undo(&mut conn).unwrap();
            assert_eq!(
                repo::cards::get_card(&conn, a.id)
                    .unwrap()
                    .unwrap()
                    .position,
                a.position
            );
            restored.command.redo(&mut conn).unwrap();

            trash_card(&mut conn, &clock, a.id).unwrap();
            let c = create_card(&mut conn, &clock, CreateCardInput::new(place, "C"))
                .unwrap()
                .value;
            let back = restore_card_from_trash(&mut conn, &clock, a.id)
                .unwrap()
                .value;
            assert_eq!(back.position, c.position - 1);
            // 先頭以外の空いた位置はそのまま使う。
            trash_card(&mut conn, &clock, b.id).unwrap();
            let unchanged = restore_card_from_trash(&mut conn, &clock, b.id)
                .unwrap()
                .value;
            assert_eq!(unchanged.position, b.position);
        }
    }

    #[test]
    fn inactive_cards_reject_text_completion_and_move_changes() {
        for put_away in [trash_card, archive_card] {
            let (mut conn, clock) = setup();
            let input = CreateCardInput::new(Place::Tasks, "元のカード");
            let id = create_card(&mut conn, &clock, input).unwrap().value.id;
            let inactive = put_away(&mut conn, &clock, id).unwrap().value;

            for result in [
                update_card_text(&mut conn, &clock, id, "変更".into(), "本文".into()),
                set_card_done(&mut conn, &clock, id, true),
                move_card(&mut conn, &clock, id, MoveTarget::Notes),
            ] {
                assert!(matches!(result, Err(CoreError::InvariantViolation(_))));
            }
            assert_eq!(repo::cards::get_card(&conn, id).unwrap(), Some(inactive));
        }
    }

    #[test]
    fn repeated_archive_and_trash_are_rejected_without_changing_the_card() {
        let (mut conn, mut clock) = setup();
        let input = CreateCardInput::new(Place::Tasks, "元のカード");
        let id = create_card(&mut conn, &clock, input).unwrap().value.id;
        // しまったカードをゴミ箱へ移す操作は有効（§8.5 #10）。
        for put_away in [archive_card, trash_card] {
            let inactive = put_away(&mut conn, &clock, id).unwrap().value;
            clock.advance_minutes(1);
            assert!(matches!(
                put_away(&mut conn, &clock, id),
                Err(CoreError::InvariantViolation(_))
            ));
            assert_eq!(repo::cards::get_card(&conn, id).unwrap(), Some(inactive));
        }
    }

    #[test]
    fn invariant_10_trash_restore_and_archive_exclusivity() {
        let (mut conn, mut clock) = setup();
        let card = create_card(
            &mut conn,
            &clock,
            CreateCardInput::new(Place::Notes, "大事なメモ"),
        )
        .unwrap()
        .value;

        // ゴミ箱へ入れると通常一覧から消え、ゴミ箱一覧にだけ出る
        clock.advance_minutes(1);
        let trashed = trash_card(&mut conn, &clock, card.id).unwrap().value;
        assert!(trashed.is_deleted());
        assert!(!trashed.is_archived());
        assert!(
            repo::cards::list_active_by_place(&conn, Place::Notes)
                .unwrap()
                .is_empty()
        );
        assert_eq!(repo::cards::list_trashed(&conn).unwrap().len(), 1);

        // ゴミ箱から戻すと元の場所に戻る
        clock.advance_minutes(1);
        let restored = restore_card_from_trash(&mut conn, &clock, card.id)
            .unwrap()
            .value;
        assert!(restored.is_active());
        assert_eq!(restored.place, Place::Notes);
        assert_eq!(
            repo::cards::list_active_by_place(&conn, Place::Notes)
                .unwrap()
                .len(),
            1
        );
        assert!(repo::cards::list_trashed(&conn).unwrap().is_empty());

        // しまったカードをゴミ箱へ入れると archived_at が消える（SPEC §8.5 #10）
        clock.advance_minutes(1);
        let archived = archive_card(&mut conn, &clock, card.id).unwrap().value;
        assert!(archived.is_archived());
        assert_eq!(repo::cards::list_archived(&conn).unwrap().len(), 1);

        clock.advance_minutes(1);
        let trashed_from_archive = trash_card(&mut conn, &clock, card.id).unwrap().value;
        assert!(trashed_from_archive.is_deleted());
        assert!(!trashed_from_archive.is_archived());
        assert!(repo::cards::list_archived(&conn).unwrap().is_empty());
        assert_eq!(repo::cards::list_trashed(&conn).unwrap().len(), 1);
    }

    #[test]
    fn update_text_updates_search_text_and_trash_clears_focus_and_active_reminder_logs() {
        let (mut conn, mut clock) = setup();
        let mut input = CreateCardInput::new(Place::Tasks, "カタカナ予定");
        input.date = Some("2026-11-19".to_owned());
        input.start_time = Some("15:00".to_owned());
        let card = create_card(&mut conn, &clock, input).unwrap().value;
        assert!(card.search_text.contains("かたかな予定"));

        // テキスト更新で search_text が更新される（ステップ文字列も含む）
        conn.execute(
            "INSERT INTO steps (card_id, text, position, created_at, updated_at)
             VALUES (?1, 'ステップ確認', 0, ?2, ?2)",
            params![card.id, clock.now_utc_ms()],
        )
        .unwrap();
        clock.advance_minutes(2);
        let edited = update_card_text(
            &mut conn,
            &clock,
            card.id,
            "テストタイトル".to_owned(),
            "本文メモ".to_owned(),
        )
        .unwrap()
        .value;
        assert_eq!(edited.title, "テストタイトル");
        assert_eq!(edited.body, "本文メモ");
        assert!(edited.search_text.contains("てすとたいとる"));
        assert!(edited.search_text.contains("本文めも"));
        assert!(edited.search_text.contains("すてっぷ確認"));

        // focus.card_id と showing ログがある状態でゴミ箱へ入れると両方片付く（§8.5 #7, #13）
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
             VALUES (?1, '2026-11-19', '2026-11-19 14:50', 'showing', ?2)",
            params![rem_id, clock.now_utc_ms()],
        )
        .unwrap();

        trash_card(&mut conn, &clock, card.id).unwrap();

        let focus_count: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM settings WHERE key = 'focus.card_id'",
                [],
                |row| row.get(0),
            )
            .unwrap();
        let active_logs: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM reminder_log WHERE state IN ('showing', 'again')",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(focus_count, 0);
        assert_eq!(active_logs, 0);
    }
}
