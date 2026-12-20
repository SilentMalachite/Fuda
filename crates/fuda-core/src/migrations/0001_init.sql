CREATE TABLE boards (
  id          INTEGER PRIMARY KEY,
  name        TEXT    NOT NULL,
  position    INTEGER NOT NULL,
  created_at  INTEGER NOT NULL,
  updated_at  INTEGER NOT NULL
);

CREATE TABLE columns (
  id              INTEGER PRIMARY KEY,
  board_id        INTEGER NOT NULL REFERENCES boards(id) ON DELETE CASCADE,
  name            TEXT    NOT NULL,
  position        INTEGER NOT NULL,
  wip_limit       INTEGER CHECK (wip_limit IS NULL OR wip_limit > 0),
  is_done_column  INTEGER NOT NULL DEFAULT 0 CHECK (is_done_column IN (0, 1)),
  created_at      INTEGER NOT NULL,
  updated_at      INTEGER NOT NULL
);
CREATE INDEX idx_columns_board ON columns(board_id, position);
CREATE UNIQUE INDEX idx_columns_one_done_per_board
  ON columns(board_id) WHERE is_done_column = 1;

CREATE TABLE cards (
  id           INTEGER PRIMARY KEY,
  place        TEXT    NOT NULL CHECK (place IN ('inbox', 'tasks', 'events', 'notes', 'board')),
  column_id    INTEGER REFERENCES columns(id) ON DELETE RESTRICT,
  position     INTEGER NOT NULL,
  title        TEXT    NOT NULL DEFAULT '',
  body         TEXT    NOT NULL DEFAULT '',
  date         TEXT    CHECK (date IS NULL OR (length(date) = 10 AND date(date) IS date)),
  start_time   TEXT    CHECK (start_time IS NULL OR (start_time GLOB '[0-2][0-9]:[0-5][0-9]' AND start_time < '24:00')),
  end_time     TEXT    CHECK (end_time IS NULL OR (end_time GLOB '[0-2][0-9]:[0-5][0-9]' AND end_time < '24:00')),
  location     TEXT    NOT NULL DEFAULT '',
  done_at      INTEGER,
  color        TEXT    NOT NULL DEFAULT 'none'
               CHECK (color IN ('none', 'sora', 'midori', 'suna', 'sakura', 'fuji', 'ishi')),
  pinned       INTEGER NOT NULL DEFAULT 0 CHECK (pinned IN (0, 1)),
  search_text  TEXT    NOT NULL DEFAULT '',
  created_at   INTEGER NOT NULL,
  updated_at   INTEGER NOT NULL,
  archived_at  INTEGER,
  deleted_at   INTEGER,
  -- 場所ごとの決まり（§8.5）
  CHECK ((place = 'board') = (column_id IS NOT NULL)),
  CHECK (place IN ('tasks', 'board') OR done_at IS NULL),
  CHECK (place = 'notes' OR pinned = 0),
  CHECK (place IN ('tasks', 'events', 'board') OR (date IS NULL AND start_time IS NULL)),
  CHECK (start_time IS NULL OR date IS NOT NULL),
  CHECK (end_time IS NULL OR (place = 'events' AND start_time IS NOT NULL AND end_time > start_time)),
  CHECK (place = 'events' OR location = ''),
  CHECK (archived_at IS NULL OR deleted_at IS NULL)
);
CREATE INDEX idx_cards_place  ON cards(place, deleted_at, archived_at, position);
CREATE INDEX idx_cards_column ON cards(column_id, position);
CREATE INDEX idx_cards_date   ON cards(date, start_time);

CREATE TABLE steps (
  id          INTEGER PRIMARY KEY,
  card_id     INTEGER NOT NULL REFERENCES cards(id) ON DELETE CASCADE,
  text        TEXT    NOT NULL,
  done_at     INTEGER,
  position    INTEGER NOT NULL,
  created_at  INTEGER NOT NULL,
  updated_at  INTEGER NOT NULL
);
CREATE INDEX idx_steps_card ON steps(card_id, position);

-- 予定の繰り返し（予定のカードだけ。1枚に1つ）
CREATE TABLE recurrences (
  card_id     INTEGER PRIMARY KEY REFERENCES cards(id) ON DELETE CASCADE,
  freq        TEXT    NOT NULL CHECK (freq IN ('daily', 'weekly', 'monthly', 'yearly')),
  interval    INTEGER NOT NULL DEFAULT 1 CHECK (interval IN (1, 2)),
  weekdays    TEXT    CHECK (
    weekdays IS NULL OR (
      weekdays GLOB '[1-7]*'
      AND weekdays GLOB '*[1-7]'
      AND weekdays NOT GLOB '*[^1-7,]*'
      AND weekdays NOT GLOB '*,,*'
      AND weekdays NOT GLOB '*[1-7][1-7]*'
    )
  ),  -- 例 '2,4'（1=月 … 7=日。昇順・重複なしは service で正規化）
  until_date  TEXT    CHECK (until_date IS NULL OR (length(until_date) = 10 AND date(until_date) IS until_date)),
  CHECK ((freq = 'weekly') = (weekdays IS NOT NULL)),
  CHECK (freq = 'weekly' OR interval = 1)
);

-- 「この回だけ休み」
CREATE TABLE recurrence_skips (
  card_id  INTEGER NOT NULL REFERENCES recurrences(card_id) ON DELETE CASCADE,
  date     TEXT    NOT NULL CHECK (length(date) = 10 AND date(date) IS date),
  PRIMARY KEY (card_id, date)
);

-- 知らせの決まり（1枚に3つまで。数は service で守る）
CREATE TABLE reminders (
  id              INTEGER PRIMARY KEY,
  card_id         INTEGER NOT NULL REFERENCES cards(id) ON DELETE CASCADE,
  kind            TEXT    NOT NULL CHECK (kind IN ('before_start', 'day_time')),
  minutes_before  INTEGER,   -- before_start: はじめの時刻の何分前か
  day_offset      INTEGER,   -- day_time: その日 0、前の日 -1、2日前 -2
  at_time         TEXT,      -- day_time: 'HH:MM'
  created_at      INTEGER NOT NULL,
  updated_at      INTEGER NOT NULL,
  CHECK (
    (kind = 'before_start' AND minutes_before BETWEEN 0 AND 1440
       AND day_offset IS NULL AND at_time IS NULL)
    OR
    (kind = 'day_time' AND minutes_before IS NULL AND day_offset BETWEEN -2 AND 0
       AND at_time GLOB '[0-2][0-9]:[0-5][0-9]' AND at_time < '24:00')
  )
);
CREATE INDEX idx_reminders_card ON reminders(card_id);
CREATE UNIQUE INDEX idx_reminders_unique_before_start
  ON reminders(card_id, minutes_before) WHERE kind = 'before_start';
CREATE UNIQUE INDEX idx_reminders_unique_day_time
  ON reminders(card_id, day_offset, at_time) WHERE kind = 'day_time';

-- 出した知らせの記録（回ごとに1行）
CREATE TABLE reminder_log (
  id               INTEGER PRIMARY KEY,
  reminder_id      INTEGER NOT NULL REFERENCES reminders(id) ON DELETE CASCADE,
  occurrence_date  TEXT    NOT NULL CHECK (length(occurrence_date) = 10 AND date(occurrence_date) IS occurrence_date),   -- どの回か（繰り返しでない予定は cards.date と同じ）
  fire_at          TEXT    NOT NULL CHECK (length(fire_at) = 16 AND strftime('%Y-%m-%d %H:%M', fire_at) IS fire_at AND substr(fire_at, 12, 5) < '24:00'),   -- 'YYYY-MM-DD HH:MM'
  state            TEXT    NOT NULL CHECK (state IN ('showing', 'again', 'done')),
  show_again_at    TEXT    CHECK (show_again_at IS NULL OR (length(show_again_at) = 16 AND strftime('%Y-%m-%d %H:%M', show_again_at) IS show_again_at AND substr(show_again_at, 12, 5) < '24:00')),   -- again のとき、次に出す日時
  updated_at       INTEGER NOT NULL,
  UNIQUE (reminder_id, occurrence_date),
  CHECK ((state = 'again') = (show_again_at IS NOT NULL))
);

CREATE TABLE settings (
  key    TEXT PRIMARY KEY,
  value  TEXT NOT NULL
);
