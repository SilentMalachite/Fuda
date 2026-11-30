use std::collections::VecDeque;

/// 知らせの窓を配置する画面隅
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum NoticeCorner {
    #[default]
    TopRight,
    BottomRight,
    TopLeft,
    BottomLeft,
}

impl NoticeCorner {
    /// UI 上のインデックス値から隅の種類へ変換する
    pub const fn from_index(index: i32) -> Option<Self> {
        match index {
            0 => Some(Self::TopRight),
            1 => Some(Self::BottomRight),
            2 => Some(Self::TopLeft),
            3 => Some(Self::BottomLeft),
            _ => None,
        }
    }

    /// UI 上のインデックス値を返す
    pub const fn to_index(self) -> i32 {
        match self {
            Self::TopRight => 0,
            Self::BottomRight => 1,
            Self::TopLeft => 2,
            Self::BottomLeft => 3,
        }
    }

    /// 画面表示・ログ出力用の日本語ラベルを返す
    pub const fn label(self) -> &'static str {
        match self {
            Self::TopRight => "右上",
            Self::BottomRight => "右下",
            Self::TopLeft => "左上",
            Self::BottomLeft => "左下",
        }
    }
}

/// メニューバー・Dock・タスクバーを除いた対象ディスプレイの作業領域（トップレフト原点・論理 px）
#[derive(Debug, Clone, PartialEq)]
pub struct WorkArea {
    pub left: f64,
    pub top: f64,
    pub width: f64,
    pub height: f64,
    pub full_width: f64,
    pub full_height: f64,
    pub scale_factor: f64,
    pub display_name: String,
    pub is_primary: bool,
}

impl WorkArea {
    /// 作業領域の文字列表現を返す
    pub fn summary_text(&self) -> String {
        let primary_label = if self.is_primary {
            "主画面"
        } else {
            "副画面"
        };
        format!(
            "{}（{} / scale {:.2}）: 作業領域 {}×{} (原点 {}, {}) / 全画面 {}×{}",
            self.display_name,
            primary_label,
            self.scale_factor,
            self.width.round() as i64,
            self.height.round() as i64,
            self.left.round() as i64,
            self.top.round() as i64,
            self.full_width.round() as i64,
            self.full_height.round() as i64,
        )
    }
}

/// 計算済みの知らせの窓の配置座標・サイズ（論理 px）
#[derive(Debug, Clone, PartialEq)]
pub struct NoticeGeometry {
    pub x: f64,
    pub y: f64,
    pub width: f32,
    pub height: f32,
    pub max_height: f32,
    pub needs_scroll: bool,
}

const NOTICE_MARGIN_PX: f32 = 16.0;
const MAX_NOTICE_LOGS: usize = 12;

/// 最低 1 件と下のボタン行（複数時は［全部わかった］を含む）が見える最小必要高さを概算する
fn estimate_min_usable_height(font_base: f32, has_footer: bool) -> f32 {
    let single_card = font_base * 6.5 + 88.0;
    let footer = if has_footer { 60.0 } else { 0.0 };
    (single_card + footer + 32.0).ceil()
}

/// 実測高さが未取得のときに使う見込みコンテンツ高さを概算する
fn estimate_content_height(font_base: f32, item_count: usize, has_missed: bool) -> f32 {
    let count = item_count.max(1) as f32;
    let card_height = font_base * 6.0 + 76.0;
    let spacing = (item_count.saturating_sub(1) as f32) * 8.0;
    let missed_header = if has_missed {
        font_base * 1.6 + 24.0
    } else {
        0.0
    };
    let footer = if item_count >= 2 { 60.0 } else { 0.0 };
    (32.0 + missed_header + card_height * count + spacing + footer).ceil()
}

/// 対象ディスプレイの作業領域・設定隅・文字サイズ・件数から知らせの窓の位置と大きさを計算する
pub fn compute_notice_geometry(
    work_area: &WorkArea,
    corner: NoticeCorner,
    font_base: f32,
    item_count: usize,
    has_missed: bool,
    measured_content_height: Option<f32>,
) -> NoticeGeometry {
    let safe_font = if font_base.is_finite() && font_base >= 12.0 {
        font_base
    } else {
        16.0
    };
    let max_width = (work_area.width as f32 - NOTICE_MARGIN_PX * 2.0).max(280.0);
    let desired_width = (safe_font * 26.5).max(420.0);
    let width = desired_width.min(max_width).round();

    let hard_max = (work_area.height as f32 - NOTICE_MARGIN_PX * 2.0).max(180.0);
    let min_usable = estimate_min_usable_height(safe_font, item_count >= 2).min(hard_max);
    let max_height = (work_area.height as f32 * 0.6)
        .floor()
        .max(min_usable)
        .min(hard_max);

    let content_height = measured_content_height
        .filter(|h| h.is_finite() && *h > 1.0)
        .unwrap_or_else(|| estimate_content_height(safe_font, item_count, has_missed));

    let height = content_height
        .min(max_height)
        .max(120.0_f32.min(max_height))
        .round();
    let needs_scroll = content_height > max_height + 1.0;

    let margin = f64::from(NOTICE_MARGIN_PX);
    let min_x = work_area.left + margin;
    let max_x = (work_area.left + work_area.width - margin - f64::from(width)).max(min_x);
    let min_y = work_area.top + margin;
    let max_y = (work_area.top + work_area.height - margin - f64::from(height)).max(min_y);

    let (x, y) = match corner {
        NoticeCorner::TopRight => (max_x, min_y),
        NoticeCorner::BottomRight => (max_x, max_y),
        NoticeCorner::TopLeft => (min_x, min_y),
        NoticeCorner::BottomLeft => (min_x, max_y),
    };

    NoticeGeometry {
        x: x.round(),
        y: y.round(),
        width,
        height,
        max_height,
        needs_scroll,
    }
}

/// 有効な基準文字サイズ（16 / 18 / 22 / 26）へ正規化する
pub fn normalize_font_base(px: f32) -> f32 {
    match px.round() as i32 {
        18 => 18.0,
        22 => 22.0,
        26 => 26.0,
        _ => 16.0,
    }
}

/// 知らせ 1 件の表示データ
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NoticeItem {
    pub id: i32,
    pub header_text: String,
    pub title: String,
    pub detail_text: String,
    pub is_task: bool,
    pub is_missed: bool,
}

/// RefCell 借用解放後に Slint 側へ反映するためのスナップショット
#[derive(Debug, Clone)]
pub struct NoticeViewSnapshot {
    pub items: Vec<NoticeItem>,
    pub has_missed: bool,
    pub corner: NoticeCorner,
    pub font_base: f32,
    pub pending_timer_message: String,
    pub last_opened_text: String,
    pub last_focus_check_text: String,
    pub display_info_text: String,
    pub geometry_info_text: String,
    pub log_text: String,
}

/// Phase 0-7 の知らせの窓確認用状態
#[derive(Debug)]
pub struct NoticeSpikeState {
    next_id: i32,
    sample_cursor: usize,
    items: Vec<NoticeItem>,
    corner: NoticeCorner,
    font_base: f32,
    pending_timer_message: String,
    last_opened_text: String,
    last_focus_check_text: String,
    display_info_text: String,
    geometry_info_text: String,
    seq: usize,
    logs: VecDeque<String>,
}

impl Default for NoticeSpikeState {
    fn default() -> Self {
        Self::new()
    }
}

impl NoticeSpikeState {
    /// 初期状態を生成する
    pub fn new() -> Self {
        Self {
            next_id: 1,
            sample_cursor: 0,
            items: Vec::new(),
            corner: NoticeCorner::TopRight,
            font_base: 16.0,
            pending_timer_message: String::new(),
            last_opened_text: "まだ開いたカードはありません".to_string(),
            last_focus_check_text: "まだ知らせを表示していません".to_string(),
            display_info_text: "表示時にディスプレイと作業領域を計測します".to_string(),
            geometry_info_text: "未配置（知らせを出すと計算値を表示します）".to_string(),
            seq: 0,
            logs: VecDeque::new(),
        }
    }

    fn push_log(&mut self, msg: impl FnOnce(usize) -> String) -> String {
        self.seq = self.seq.saturating_add(1);
        let line = msg(self.seq);
        self.logs.push_front(line.clone());
        self.logs.truncate(MAX_NOTICE_LOGS);
        line
    }

    fn alloc_id(&mut self) -> i32 {
        let id = self.next_id;
        self.next_id = self.next_id.saturating_add(1);
        id
    }

    /// 予定・やるこの通常サンプル知らせを先頭に 1 件追加する
    pub fn push_single_event(&mut self) -> (NoticeItem, String) {
        let id = self.alloc_id();
        let idx = self.sample_cursor;
        self.sample_cursor = self.sample_cursor.wrapping_add(1);
        let item = match idx % 3 {
            0 => NoticeItem {
                id,
                header_text: "9:30 の知らせ".to_string(),
                title: "歯医者".to_string(),
                detail_text: "10:00〜11:00（あと30分）・○○歯科".to_string(),
                is_task: false,
                is_missed: false,
            },
            1 => NoticeItem {
                id,
                header_text: "13:00 の知らせ".to_string(),
                title: "処方薬を受け取る".to_string(),
                detail_text: "今日・駅前薬局（やること）".to_string(),
                is_task: true,
                is_missed: false,
            },
            _ => NoticeItem {
                id,
                header_text: "15:30 の知らせ".to_string(),
                title: "市役所で書類提出".to_string(),
                detail_text: "16:00〜16:30（あと30分）・市民課窓口".to_string(),
                is_task: false,
                is_missed: false,
            },
        };
        self.items.insert(0, item.clone());
        let log = self.push_log(|seq| format!("#{seq} 知らせを追加: 「{}」", item.title));
        (item, log)
    }

    /// 「閉じているあいだの知らせ」サンプルを先頭に 1 件追加する
    pub fn push_missed_notice(&mut self) -> (NoticeItem, String) {
        let id = self.alloc_id();
        let item = NoticeItem {
            id,
            header_text: "8:00 の知らせ（閉じているあいだ）".to_string(),
            title: "燃えるゴミを出す".to_string(),
            detail_text: "今日・終日（朝8時の知らせ）".to_string(),
            is_task: true,
            is_missed: true,
        };
        self.items.insert(0, item.clone());
        let log = self
            .push_log(|seq| format!("#{seq} 閉じているあいだの知らせを追加: 「{}」", item.title));
        (item, log)
    }

    /// 外部指定の内容（Phase 0-11 のスリープ復帰知らせなど）を先頭に 1 件追加する
    pub fn push_custom_notice(
        &mut self,
        header_text: impl Into<String>,
        title: impl Into<String>,
        detail_text: impl Into<String>,
        is_task: bool,
        is_missed: bool,
    ) -> (NoticeItem, String) {
        let id = self.alloc_id();
        let item = NoticeItem {
            id,
            header_text: header_text.into(),
            title: title.into(),
            detail_text: detail_text.into(),
            is_task,
            is_missed,
        };
        self.items.insert(0, item.clone());
        let kind_label = if is_missed {
            "閉じているあいだの知らせ"
        } else {
            "知らせ"
        };
        let log = self.push_log(|seq| format!("#{seq} {kind_label}を追加: 「{}」", item.title));
        (item, log)
    }

    /// スクロールと 60% 高さ上限を確認するための 6 件バッチを追加する
    pub fn push_batch_six(&mut self) -> String {
        let presets = [
            (
                "8:00 の知らせ（閉じているあいだ）",
                "朝の服薬と体温記録",
                "今日・毎日",
                true,
                true,
            ),
            (
                "9:30 の知らせ",
                "歯医者の定期検診",
                "10:00〜11:00（あと30分）・○○歯科",
                false,
                false,
            ),
            (
                "11:00 の知らせ",
                "銀行で振込の手続きをする",
                "今日（やること）",
                true,
                false,
            ),
            (
                "13:30 の知らせ",
                "訪問サポートの面談",
                "14:00〜15:00（あと30分）・相談室 B",
                false,
                false,
            ),
            (
                "16:00 の知らせ",
                "買い物（牛乳・食パン・洗剤）",
                "今日（やること）",
                true,
                false,
            ),
            (
                "20:00 の知らせ",
                "明日の持ち物を確認する（保険証・診察券・メモ）",
                "明日 9:00〜10:00・地域センター",
                false,
                false,
            ),
        ];
        // 新しいものを上に並べるため末尾から先頭へ挿入する
        for (header, title, detail, is_task, is_missed) in presets.into_iter().rev() {
            let id = self.alloc_id();
            self.items.insert(
                0,
                NoticeItem {
                    id,
                    header_text: header.to_string(),
                    title: title.to_string(),
                    detail_text: detail.to_string(),
                    is_task,
                    is_missed,
                },
            );
        }
        let total = self.items.len();
        self.push_log(|seq| format!("#{seq} 確認用に 6 件をまとめて追加（合計 {total} 件）"))
    }

    /// 指定 ID の知らせを「わかった」で消す
    pub fn acknowledge(&mut self, id: i32, source: &str) -> Option<String> {
        let pos = self.items.iter().position(|item| item.id == id)?;
        let removed = self.items.remove(pos);
        Some(
            self.push_log(|seq| format!("#{seq} [{source}] わかった: 「{}」を消去", removed.title)),
        )
    }

    /// 指定 ID の知らせを「10分後にもう一度」として一時消去し、再表示用アイテムを返す
    pub fn remind_again(&mut self, id: i32, source: &str) -> Option<(NoticeItem, String)> {
        let pos = self.items.iter().position(|item| item.id == id)?;
        let removed = self.items.remove(pos);
        let log = self.push_log(|seq| {
            format!(
                "#{seq} [{source}] 10分後にもう一度（確認用に5秒後再表示）: 「{}」",
                removed.title
            )
        });
        Some((removed, log))
    }

    /// 「10分後にもう一度」で退避した知らせを新しい ID で先頭に再表示する
    pub fn re_show_reminded_item(&mut self, mut item: NoticeItem) -> String {
        item.id = self.alloc_id();
        item.header_text = "再表示（10分後にもう一度）".to_string();
        item.is_missed = false;
        let title = item.title.clone();
        self.items.insert(0, item);
        self.push_log(|seq| format!("#{seq} 再通知を表示: 「{title}」"))
    }

    /// 指定 ID の知らせを「開く」で選択して消す
    pub fn open_card(&mut self, id: i32, source: &str) -> Option<(String, String)> {
        let pos = self.items.iter().position(|item| item.id == id)?;
        let removed = self.items.remove(pos);
        self.last_opened_text = format!(
            "最後に開いたカード: 「{}」（{}から）",
            removed.title, source
        );
        let log = self.push_log(|seq| {
            format!(
                "#{seq} [{source}] 開く: 「{}」をメイン窓へ表示して消去",
                removed.title
            )
        });
        Some((removed.title, log))
    }

    /// やることカードの知らせを「あとで（明日）」へ移して消す
    pub fn postpone_tomorrow(&mut self, id: i32, source: &str) -> Option<String> {
        let pos = self.items.iter().position(|item| item.id == id)?;
        let removed = self.items.remove(pos);
        Some(self.push_log(|seq| {
            format!(
                "#{seq} [{source}] あとで（明日）: 「{}」を明日へ移して消去",
                removed.title
            )
        }))
    }

    /// 出ている知らせをすべて消す
    pub fn acknowledge_all(&mut self, source: &str) -> Option<String> {
        if self.items.is_empty() {
            return None;
        }
        let count = self.items.len();
        self.items.clear();
        Some(self.push_log(|seq| format!("#{seq} [{source}] 全部わかった: {count} 件をすべて消去")))
    }

    /// 配置する画面隅を変更する
    pub fn set_corner(&mut self, corner: NoticeCorner) -> String {
        self.corner = corner;
        self.push_log(|seq| format!("#{seq} 知らせの窓の隅を変更: {}", corner.label()))
    }

    /// 基準文字サイズを変更する
    pub fn set_font_base(&mut self, font_base: f32) -> String {
        let normalized = normalize_font_base(font_base);
        self.font_base = normalized;
        self.push_log(|seq| format!("#{seq} 文字の大きさを変更: {}px", normalized.round() as i32))
    }

    /// 遅延テストや再表示タイマーの状態メッセージを書き換える
    pub fn set_pending_timer_message(&mut self, msg: impl Into<String>) {
        self.pending_timer_message = msg.into();
    }

    /// 操作ログへ任意の観測メッセージを追加する
    pub fn record_event_log(&mut self, msg: impl Into<String>) -> String {
        let text = msg.into();
        self.push_log(|seq| format!("#{seq} {text}"))
    }

    /// 実測配置結果とフォーカス非奪取確認結果を保存する
    pub fn record_placement(
        &mut self,
        work_area: &WorkArea,
        geometry: &NoticeGeometry,
        focus_report: Option<&str>,
    ) {
        self.display_info_text = work_area.summary_text();
        let scroll_text = if geometry.needs_scroll {
            "スクロールあり（［全部わかった］固定）"
        } else {
            "スクロールなし"
        };
        self.geometry_info_text = format!(
            "{} 隅 / 位置 ({}, {}) / サイズ {}×{}px（60%上限 {}px / {}）",
            self.corner.label(),
            geometry.x.round() as i64,
            geometry.y.round() as i64,
            geometry.width.round() as i64,
            geometry.height.round() as i64,
            geometry.max_height.round() as i64,
            scroll_text,
        );
        if let Some(report) = focus_report {
            self.last_focus_check_text = report.to_string();
        }
    }

    /// フォーカス確認表示のみを更新する
    pub fn set_focus_check_text(&mut self, report: impl Into<String>) {
        self.last_focus_check_text = report.into();
    }

    /// すべての知らせ・待機メッセージ・ログを初期化する
    pub fn reset(&mut self) -> String {
        self.items.clear();
        self.pending_timer_message.clear();
        self.last_opened_text = "まだ開いたカードはありません".to_string();
        self.last_focus_check_text = "リセットしました（まだ知らせを表示していません）".to_string();
        self.geometry_info_text = "未配置（知らせを出すと計算値を表示します）".to_string();
        self.seq = 0;
        self.logs.clear();
        self.push_log(|seq| format!("#{seq} 状態をリセットしました"))
    }

    /// 現在のリストに「閉じているあいだの知らせ」が含まれるかを返す
    pub fn has_missed(&self) -> bool {
        self.items.iter().any(|item| item.is_missed)
    }

    /// RefCell 借用解放後に UI 同期するためのスナップショットを作る
    pub fn snapshot(&self) -> NoticeViewSnapshot {
        NoticeViewSnapshot {
            items: self.items.clone(),
            has_missed: self.has_missed(),
            corner: self.corner,
            font_base: self.font_base,
            pending_timer_message: self.pending_timer_message.clone(),
            last_opened_text: self.last_opened_text.clone(),
            last_focus_check_text: self.last_focus_check_text.clone(),
            display_info_text: self.display_info_text.clone(),
            geometry_info_text: self.geometry_info_text.clone(),
            log_text: self.logs.iter().cloned().collect::<Vec<_>>().join("\n"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mac_primary_work_area() -> WorkArea {
        // 1440×900 画面で上 25px メニューバー、下 75px Dock を除いた作業領域を模す
        WorkArea {
            left: 0.0,
            top: 25.0,
            width: 1440.0,
            height: 800.0,
            full_width: 1440.0,
            full_height: 900.0,
            scale_factor: 2.0,
            display_name: "Built-in Retina Display".to_string(),
            is_primary: true,
        }
    }

    #[test]
    fn compute_notice_geometry_places_window_in_all_four_corners_with_16px_margin() {
        let area = mac_primary_work_area();
        let measured = Some(220.0);

        let tr = compute_notice_geometry(&area, NoticeCorner::TopRight, 16.0, 1, false, measured);
        assert!((tr.x - (1440.0 - 16.0 - f64::from(tr.width))).abs() < 1.0);
        assert!((tr.y - (25.0 + 16.0)).abs() < 1.0);
        assert!(!tr.needs_scroll);

        let br =
            compute_notice_geometry(&area, NoticeCorner::BottomRight, 16.0, 1, false, measured);
        assert!((br.x - (1440.0 - 16.0 - f64::from(br.width))).abs() < 1.0);
        assert!((br.y - (25.0 + 800.0 - 16.0 - f64::from(br.height))).abs() < 1.0);

        let tl = compute_notice_geometry(&area, NoticeCorner::TopLeft, 16.0, 1, false, measured);
        assert!((tl.x - 16.0).abs() < 1.0);
        assert!((tl.y - 41.0).abs() < 1.0);

        let bl = compute_notice_geometry(&area, NoticeCorner::BottomLeft, 16.0, 1, false, measured);
        assert!((bl.x - 16.0).abs() < 1.0);
        assert!((bl.y - (25.0 + 800.0 - 16.0 - f64::from(bl.height))).abs() < 1.0);
    }

    #[test]
    fn compute_notice_geometry_supports_negative_secondary_display_origin() {
        let secondary = WorkArea {
            left: -1920.0,
            top: -120.0,
            width: 1920.0,
            height: 1040.0,
            full_width: 1920.0,
            full_height: 1080.0,
            scale_factor: 1.0,
            display_name: "External Display".to_string(),
            is_primary: false,
        };

        let geom = compute_notice_geometry(
            &secondary,
            NoticeCorner::TopRight,
            16.0,
            1,
            false,
            Some(200.0),
        );
        assert!((geom.x - (-16.0 - f64::from(geom.width))).abs() < 1.0);
        assert!((geom.y - (-120.0 + 16.0)).abs() < 1.0);

        let left_bottom = compute_notice_geometry(
            &secondary,
            NoticeCorner::BottomLeft,
            16.0,
            1,
            false,
            Some(200.0),
        );
        assert!((left_bottom.x - (-1920.0 + 16.0)).abs() < 1.0);
        assert!(
            (left_bottom.y - (-120.0 + 1040.0 - 16.0 - f64::from(left_bottom.height))).abs() < 1.0
        );
    }

    #[test]
    fn compute_notice_geometry_caps_height_at_60_percent_and_enables_scroll_for_26px_six_items() {
        let area = mac_primary_work_area();
        let geom = compute_notice_geometry(&area, NoticeCorner::TopRight, 26.0, 6, true, None);
        assert!(geom.max_height <= (area.height as f32 * 0.6).floor() + 1.0);
        assert!(geom.height <= geom.max_height);
        assert!(geom.height <= area.height as f32 - 32.0);
        assert!(geom.needs_scroll);
    }

    #[test]
    fn compute_notice_geometry_clamps_width_on_narrow_work_area() {
        let narrow = WorkArea {
            left: 0.0,
            top: 0.0,
            width: 520.0,
            height: 600.0,
            full_width: 520.0,
            full_height: 600.0,
            scale_factor: 1.0,
            display_name: "Small Display".to_string(),
            is_primary: true,
        };
        let geom =
            compute_notice_geometry(&narrow, NoticeCorner::TopRight, 26.0, 1, false, Some(220.0));
        assert!(geom.width <= 520.0 - 32.0);
        assert!(geom.x >= 16.0);
    }

    #[test]
    fn notice_state_handles_all_actions_and_sync_invariants() {
        let mut state = NoticeSpikeState::new();
        assert_eq!(state.snapshot().corner, NoticeCorner::TopRight);
        assert_eq!(state.snapshot().font_base, 16.0);

        let (first, _) = state.push_single_event();
        let (missed, _) = state.push_missed_notice();
        assert_eq!(state.snapshot().items.len(), 2);
        assert!(state.has_missed());

        // 新しいものが先頭に入る
        assert_eq!(state.snapshot().items[0].id, missed.id);
        assert_eq!(state.snapshot().items[1].id, first.id);

        // 「10分後にもう一度」で一時消去し、再表示時は先頭へ戻る
        let (again_item, _) = state
            .remind_again(first.id, "知らせの窓")
            .unwrap_or_else(|| unreachable!("先ほど追加した知らせが見つかりません"));
        assert_eq!(state.snapshot().items.len(), 1);
        state.re_show_reminded_item(again_item);
        assert_eq!(state.snapshot().items.len(), 2);
        assert!(state.snapshot().items[0].header_text.contains("再表示"));

        // 「開く」と「あとで（明日）」
        let top_id = state.snapshot().items[0].id;
        let (opened_title, _) = state
            .open_card(top_id, "メイン上部")
            .unwrap_or_else(|| unreachable!("先頭カードが見つかりません"));
        assert_eq!(opened_title, first.title);
        assert!(state.snapshot().last_opened_text.contains(&first.title));

        assert!(state.postpone_tomorrow(missed.id, "メイン上部").is_some());
        assert_eq!(state.snapshot().items.len(), 0);
        assert!(!state.has_missed());

        // 6 件追加後に「全部わかった」
        state.push_batch_six();
        assert_eq!(state.snapshot().items.len(), 6);
        assert!(state.acknowledge_all("知らせの窓").is_some());
        assert_eq!(state.snapshot().items.len(), 0);

        // ログ上限 12 件とリセット
        for _ in 0..15 {
            state.push_single_event();
        }
        assert_eq!(state.logs.len(), MAX_NOTICE_LOGS);

        state.reset();
        assert_eq!(state.snapshot().items.len(), 0);
        assert_eq!(state.logs.len(), 1);
    }
}
