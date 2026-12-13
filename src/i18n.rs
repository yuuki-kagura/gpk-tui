use serde::{Deserialize, Serialize};

/// UI languages supported by the app: English, Vietnamese, Japanese.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Lang {
    #[default]
    En,
    Vi,
    Ja,
}

impl Lang {
    /// All supported languages in cycle order.
    #[allow(dead_code)] // used by tests; cycling uses next()/prev()
    pub const ALL: [Lang; 3] = [Lang::En, Lang::Vi, Lang::Ja];

    pub fn code(self) -> &'static str {
        match self {
            Lang::En => "en",
            Lang::Vi => "vi",
            Lang::Ja => "ja",
        }
    }

    pub fn next(self) -> Lang {
        match self {
            Lang::En => Lang::Vi,
            Lang::Vi => Lang::Ja,
            Lang::Ja => Lang::En,
        }
    }

    pub fn prev(self) -> Lang {
        match self {
            Lang::En => Lang::Ja,
            Lang::Vi => Lang::En,
            Lang::Ja => Lang::Vi,
        }
    }
}

/// Every i18n key used by the UI. A key must have a translation in all
/// three languages (enforced by tests) — English is the fallback.
#[allow(dead_code)] // referenced by tests
pub const KEYS: &[&str] = &[
    "app.title",
    "tab.cherry_pick",
    "tab.graph",
    "tab.settings",
    "tab.log",
    "tab.about",
    "footer.hints",
    "cherry.source_branch",
    "cherry.base_branch",
    "cherry.new_branch",
    "cherry.value_unset",
    "cherry.placeholder",
    "cherry.branches",
    "cherry.items",
    "cherry.flow_pick",
    "cherry.based_on",
    "cherry.flow_sentence",
    "cherry.from_hash",
    "cherry.to_hash",
    "cherry.merge_hash",
    "cherry.in_base",
    "cherry.duplicate",
    "cherry.carried",
    "cherry.suggested",
    "cherry.add_hint",
    "cherry.action_range",
    "cherry.action_merge",
    "cherry.execute_button",
    "graph.placeholder",
    "graph.hint",
    "settings.language",
    "settings.show_remote_branches",
    "settings.ask_before_push",
    "settings.pull_blocked",
    "settings.pull.ask",
    "settings.pull.skip",
    "settings.pull.rebase",
    "settings.hint",
    "settings.details",
    "settings.desc.language",
    "settings.desc.show_remote_branches",
    "settings.desc.ask_before_push",
    "settings.desc.pull_blocked",
    "settings.icon_style",
    "settings.icon_style.unicode",
    "settings.icon_style.emoji",
    "settings.icon_style.ascii",
    "settings.icon_style.nerd_font",
    "settings.desc.icon_style",
    "settings.log_mode",
    "settings.log_mode.follow",
    "settings.log_mode.clear",
    "settings.desc.log_mode",
    "common.on",
    "common.off",
    "log.empty",
    "log.started",
    "log.config_loaded",
    "log.config_load_failed",
    "log.config_save_failed",
    "log.settings_saved",
    "log.repo_opened",
    "log.repo_failed",
    "log.item_added",
    "log.item_removed",
    "log.invalid_item",
    "log.repo_not_open",
    "log.execute_started",
    "log.execute_done",
    "log.execute_failed",
    "log.execute_rolled_back",
    "log.dirty_tree",
    "log.branch_exists",
    "log.new_branch_required",
    "log.detached_head",
    "log.no_items",
    "pull.title",
    "pull.manual",
    "pull.reason.dirty",
    "pull.reason.diverged",
    "pull.reason.no_upstream",
    "pull.reason.fetch_failed",
    "pull.reason.pull_failed",
    "push.title",
    "push.branch",
    "push.hint",
    "push.remote",
    "common.cancel",
    "log.pull_updated",
    "log.pull_skipped",
    "log.pull_rebase_failed",
    "log.manual_pull_done",
    "log.manual_shell_failed",
    "log.operation_cancelled",
    "log.push_started",
    "log.push_done",
    "log.push_failed",
    "log.push_skipped",
    "log.no_remote",
    "conflict.title",
    "conflict.theirs",
    "conflict.ours",
    "conflict.skip",
    "conflict.abort",
    "conflict.abort_title",
    "conflict.abort_hint",
    "resume.title",
    "resume.hint",
    "log.conflict_detected",
    "log.manual_conflict_done",
    "log.operation_resumed",
    "log.new_branch_set",
    "picker.title",
    "picker.no_match",
    "picker.hint",
    "picker.commit_title",
    "picker.from_title",
    "picker.to_title",
    "picker.from_chosen",
    "picker.create_branch",
    "graph.anchor_line",
    "log.items_cleared",
    "about.tagline",
    "about.author_label",
    "about.license_label",
    "about.github_label",
    "about.quote",
    "about.version",
    "about.stack",
    "about.update_available",
    "update.title",
    "update.version_line",
    "update.button_update",
    "update.downloading",
    "update.scroll_hint",
    "update.installed",
    "update.no_asset",
    "update.download_failed",
    "update.install_failed",
    "log.update_available",
    "progress.title",
    "progress.pull_step",
    "progress.cherry_step",
    "progress.preparing",
    "progress.done_title",
    "progress.report_pick",
    "progress.dismiss_hint",
    "progress.created",
    "conflict.ai_fix",
    "ai.title",
    "ai.instructions",
    "ai.done",
    "ai.prompt_template",
    "log.ai_prompt_copied",
    "log.clipboard_failed",
    "log.ai_still_conflicting",
    "log.copied_to_clipboard",
    "error.title",
    "error.guidance",
];

/// Translate `key` for `lang`, falling back to English, then to the key itself.
pub fn translate(lang: Lang, key: &str) -> &str {
    lookup(lang, key)
        .or_else(|| lookup(Lang::En, key))
        .unwrap_or(key)
}

/// Raw lookup with no fallback; `None` means the language has no entry.
pub fn lookup(lang: Lang, key: &str) -> Option<&'static str> {
    Some(match (lang, key) {
        // --- app / tabs / footer ---
        (_, "app.title") => "GPK-TUI",
        (_, "tab.cherry_pick") => match lang {
            Lang::En => "Cherry-pick",
            Lang::Vi => "Cherry-pick",
            Lang::Ja => "チェリーピック",
        },
        (_, "tab.graph") => match lang {
            Lang::En => "Graph",
            Lang::Vi => "Đồ thị",
            Lang::Ja => "グラフ",
        },
        (_, "tab.settings") => match lang {
            Lang::En => "Settings",
            Lang::Vi => "Cài đặt",
            Lang::Ja => "設定",
        },
        (_, "tab.log") => match lang {
            Lang::En => "Log",
            Lang::Vi => "Nhật ký",
            Lang::Ja => "ログ",
        },
        (_, "tab.about") => match lang {
            Lang::En => "About",
            Lang::Vi => "Giới thiệu",
            Lang::Ja => "概要",
        },
        (_, "about.tagline") => match lang {
            Lang::En => "Selective cherry-pick workflows for long-lived branches",
            Lang::Vi => "Quy trình cherry-pick chọn lọc cho các nhánh lâu dài",
            Lang::Ja => "長期ブランチ向けの選択的チェリーピック",
        },
        (_, "about.author_label") => match lang {
            Lang::En => "Author",
            Lang::Vi => "Tác giả",
            Lang::Ja => "作者",
        },
        (_, "about.license_label") => match lang {
            Lang::En => "License",
            Lang::Vi => "Giấy phép",
            Lang::Ja => "ライセンス",
        },
        (_, "about.github_label") => "GitHub",
        (_, "about.quote") => match lang {
            Lang::En => {
                "Created while waiting for the intro to the anime *Kage no Jitsuryokusha ni Naritakute!*"
            }
            Lang::Vi => {
                "Được tạo trong lúc chờ intro của anime *Kage no Jitsuryokusha ni Naritakute!*"
            }
            Lang::Ja => "アニメ『陰の実力者になりたくて！』のOPを待つ間に作りました",
        },
        (_, "about.version") => match lang {
            Lang::En => "Version {version}",
            Lang::Vi => "Phiên bản {version}",
            Lang::Ja => "バージョン {version}",
        },
        (_, "about.stack") => match lang {
            Lang::En => "Built with Rust, ratatui, crossterm and gix",
            Lang::Vi => "Xây dựng bằng Rust, ratatui, crossterm và gix",
            Lang::Ja => "Rust、ratatui、crossterm、gixで構築",
        },
        (_, "about.update_available") => match lang {
            Lang::En => {
                "● New version {version} available — press Enter or click to view release notes"
            }
            Lang::Vi => {
                "● Có phiên bản mới {version} — nhấn Enter hoặc click để xem ghi chú phát hành"
            }
            Lang::Ja => {
                "● 新しいバージョン {version} が利用可能 — Enterまたはクリックでリリースノートを表示"
            }
        },
        (_, "update.title") => match lang {
            Lang::En => "Update available",
            Lang::Vi => "Có bản cập nhật",
            Lang::Ja => "アップデート可能",
        },
        (_, "update.version_line") => match lang {
            Lang::En => "Version {version} is available (installed: {current})",
            Lang::Vi => "Đã có phiên bản {version} (đang dùng: {current})",
            Lang::Ja => "バージョン {version} が利用可能です（インストール済み: {current}）",
        },
        (_, "update.button_update") => match lang {
            Lang::En => "Update",
            Lang::Vi => "Cập nhật",
            Lang::Ja => "更新",
        },
        (_, "update.downloading") => match lang {
            Lang::En => "Downloading update…",
            Lang::Vi => "Đang tải bản cập nhật…",
            Lang::Ja => "アップデートをダウンロード中…",
        },
        (_, "update.scroll_hint") => match lang {
            Lang::En => "↑↓ Scroll · ←→ Button · Enter Confirm · Esc Cancel",
            Lang::Vi => "↑↓ Cuộn · ←→ Nút · Enter Xác nhận · Esc Hủy",
            Lang::Ja => "↑↓ スクロール · ←→ ボタン · Enter 確認 · Esc キャンセル",
        },
        (_, "update.installed") => match lang {
            Lang::En => "Update {version} installed. Restart gpk-tui to use the new version.",
            Lang::Vi => {
                "Đã cài bản cập nhật {version}. Khởi động lại gpk-tui để dùng phiên bản mới."
            }
            Lang::Ja => {
                "アップデート {version} をインストールしました。新しいバージョンを使うには gpk-tui を再起動してください。"
            }
        },
        (_, "update.no_asset") => match lang {
            Lang::En => "No downloadable binary for this platform in release {version}",
            Lang::Vi => "Bản phát hành {version} không có binary tải được cho nền tảng này",
            Lang::Ja => "リリース {version} にはこのプラットフォーム用バイナリがありません",
        },
        (_, "update.download_failed") => match lang {
            Lang::En => "Update download failed: {error}",
            Lang::Vi => "Tải bản cập nhật thất bại: {error}",
            Lang::Ja => "アップデートのダウンロードに失敗: {error}",
        },
        (_, "update.install_failed") => match lang {
            Lang::En => "Update install failed: {error}",
            Lang::Vi => "Cài bản cập nhật thất bại: {error}",
            Lang::Ja => "アップデートのインストールに失敗: {error}",
        },
        (_, "log.update_available") => match lang {
            Lang::En => "New version available: {version} (open the About tab)",
            Lang::Vi => "Có phiên bản mới: {version} (mở tab Giới thiệu)",
            Lang::Ja => "新しいバージョンが利用可能: {version}（概要タブを開いてください）",
        },
        (_, "footer.hints") => match lang {
            Lang::En => "q Quit · Tab Field/Tab · 1-5 Tab · ↑↓ Select · ←→ Change",
            Lang::Vi => "q Thoát · Tab Ô trường/tab · 1-5 Chọn tab · ↑↓ Chọn · ←→ Đổi",
            Lang::Ja => "q 終了 · Tab フィールド/タブ · 1-5 タブ · ↑↓ 選択 · ←→ 変更",
        },
        // --- cherry-pick tab ---
        (_, "cherry.source_branch") => match lang {
            Lang::En => "Source branch",
            Lang::Vi => "Nhánh nguồn",
            Lang::Ja => "ソースブランチ",
        },
        (_, "cherry.base_branch") => match lang {
            Lang::En => "Base branch",
            Lang::Vi => "Nhánh gốc",
            Lang::Ja => "ベースブランチ",
        },
        (_, "cherry.new_branch") => match lang {
            Lang::En => "New branch",
            Lang::Vi => "Nhánh mới",
            Lang::Ja => "新規ブランチ",
        },
        (_, "cherry.value_unset") => match lang {
            Lang::En => "(not set)",
            Lang::Vi => "(chưa đặt)",
            Lang::Ja => "（未設定）",
        },
        (_, "cherry.placeholder") => match lang {
            Lang::En => "No items yet. Add a From-To range or a merge commit to build the preview.",
            Lang::Vi => {
                "Chưa có item nào. Thêm một khoảng From-To hoặc merge commit để xem preview."
            }
            Lang::Ja => {
                "アイテムはまだありません。From-To範囲またはマージコミットを追加してプレビューを作成してください。"
            }
        },
        (_, "cherry.branches") => match lang {
            Lang::En => "Branches",
            Lang::Vi => "Nhánh",
            Lang::Ja => "ブランチ",
        },
        (_, "cherry.items") => match lang {
            Lang::En => "Items & Preview",
            Lang::Vi => "Danh sách item & Preview",
            Lang::Ja => "アイテムとプレビュー",
        },
        (_, "cherry.flow_pick") => match lang {
            Lang::En => "cherry-pick",
            Lang::Vi => "cherry-pick",
            Lang::Ja => "チェリーピック",
        },
        (_, "cherry.based_on") => match lang {
            Lang::En => "based on",
            Lang::Vi => "dựa trên",
            Lang::Ja => "ベース",
        },
        (_, "cherry.flow_sentence") => match lang {
            Lang::En => {
                "New branch '{new}' will be created from '{base}'{base_tip}, then bring the commits listed below from source branch '{source}' into the new branch."
            }
            Lang::Vi => {
                "Nhánh mới '{new}' sẽ được tạo từ '{base}'{base_tip}, rồi mang các commit liệt kê bên dưới từ nhánh nguồn '{source}' vào nhánh mới."
            }
            Lang::Ja => {
                "新しいブランチ'{new}'は'{base}'{base_tip}から作成され、ソースブランチ'{source}'からの下記コミットを新しいブランチに取り込みます。"
            }
        },
        (_, "cherry.from_hash") => match lang {
            Lang::En => "From (exclusive)",
            Lang::Vi => "Từ (không gồm)",
            Lang::Ja => "From（除外）",
        },
        (_, "cherry.to_hash") => match lang {
            Lang::En => "To (inclusive)",
            Lang::Vi => "Đến (gồm)",
            Lang::Ja => "To（含む）",
        },
        (_, "cherry.merge_hash") => match lang {
            Lang::En => "Merge commit hash",
            Lang::Vi => "Hash merge commit",
            Lang::Ja => "マージコミットハッシュ",
        },
        (_, "cherry.in_base") => match lang {
            Lang::En => "(in base)",
            Lang::Vi => "(đã có trên base)",
            Lang::Ja => "（ベースにあり）",
        },
        (_, "cherry.duplicate") => match lang {
            Lang::En => "(duplicate)",
            Lang::Vi => "(trùng)",
            Lang::Ja => "（重複）",
        },
        (_, "cherry.carried") => match lang {
            Lang::En => "carried commits",
            Lang::Vi => "commit mang theo",
            Lang::Ja => "持ち込まれたコミット",
        },
        (_, "cherry.suggested") => match lang {
            Lang::En => "suggested",
            Lang::Vi => "gợi ý",
            Lang::Ja => "候補",
        },
        (_, "cherry.add_hint") => match lang {
            Lang::En => {
                "s/b/n branches · f From-To · m Merge · Enter execute · x remove · t marker · Alt+↑↓ reorder"
            }
            Lang::Vi => {
                "s/b/n nhánh · f From-To · m Merge · Enter thực thi · x xoá · t marker · Alt+↑↓ đổi thứ tự"
            }
            Lang::Ja => {
                "s/b/n ブランチ · f From-To · m マージ · Enter 実行 · x 削除 · t マーカー · Alt+↑↓ 並べ替え"
            }
        },
        (_, "cherry.action_range") => match lang {
            Lang::En => "Press f to add a commit range (From → To)",
            Lang::Vi => "Nhấn f để thêm một khoảng commit (From → To)",
            Lang::Ja => "fを押してコミット範囲を追加（From → To）",
        },
        (_, "cherry.action_merge") => match lang {
            Lang::En => "Press m to add a merge commit item",
            Lang::Vi => "Nhấn m để thêm item merge commit",
            Lang::Ja => "mを押してマージコミットアイテムを追加",
        },
        (_, "cherry.execute_button") => match lang {
            Lang::En => "Execute (Enter)",
            Lang::Vi => "Thực thi (Enter)",
            Lang::Ja => "実行（Enter）",
        },
        (_, "graph.placeholder") => match lang {
            Lang::En => "No commits to display. Open a repository with commits.",
            Lang::Vi => "Không có commit nào để hiển thị. Hãy mở repo có commit.",
            Lang::Ja => "表示するコミットがありません。コミットのあるリポジトリを開いてください。",
        },
        (_, "graph.hint") => match lang {
            Lang::En => "Enter: pick From-To endpoints · m: add Merge item · Up/Down: select",
            Lang::Vi => "Enter: chọn 2 đầu From-To · m: thêm item Merge · Up/Down: chọn",
            Lang::Ja => "Enter: From-To端点を選択 · m: マージアイテムを追加 · Up/Down: 選択",
        },
        (_, "graph.anchor_line") => match lang {
            Lang::En => "Picked first endpoint: {short} {subject} — move and press Enter again",
            Lang::Vi => "Đã chọn đầu thứ nhất: {short} {subject} — di chuyển và nhấn Enter lần nữa",
            Lang::Ja => "最初の端点を選択: {short} {subject} — 移動してEnterをもう一度",
        },
        // --- settings tab ---
        (_, "settings.language") => match lang {
            Lang::En => "Language",
            Lang::Vi => "Ngôn ngữ",
            Lang::Ja => "言語",
        },
        (_, "settings.show_remote_branches") => match lang {
            Lang::En => "Show remote branches",
            Lang::Vi => "Hiện nhánh remote",
            Lang::Ja => "リモートブランチを表示",
        },
        (_, "settings.ask_before_push") => match lang {
            Lang::En => "Ask before push",
            Lang::Vi => "Hỏi trước khi push",
            Lang::Ja => "プッシュ前に確認",
        },
        (_, "settings.pull_blocked") => match lang {
            Lang::En => "When pull is blocked",
            Lang::Vi => "Khi pull bị chặn",
            Lang::Ja => "pullがブロックされたとき",
        },
        (_, "settings.pull.ask") => match lang {
            Lang::En => "Ask every time",
            Lang::Vi => "Hỏi mỗi lần",
            Lang::Ja => "毎回確認",
        },
        (_, "settings.pull.skip") => match lang {
            Lang::En => "Skip pull and continue",
            Lang::Vi => "Bỏ qua pull và tiếp tục",
            Lang::Ja => "pullをスキップして続行",
        },
        (_, "settings.pull.rebase") => match lang {
            Lang::En => "Pull --rebase",
            Lang::Vi => "Pull --rebase",
            Lang::Ja => "pull --rebase",
        },
        (_, "settings.hint") => match lang {
            Lang::En => {
                "Up/Down or click to select a row, click it again or Left/Right/Enter to change (saved automatically)."
            }
            Lang::Vi => {
                "Up/Down hoặc click để chọn hàng, click lần nữa hoặc Left/Right/Enter để đổi (tự lưu)."
            }
            Lang::Ja => {
                "Up/Downまたはクリックで行を選択、再度クリックまたはLeft/Right/Enterで変更（自動保存）。"
            }
        },
        (_, "settings.details") => match lang {
            Lang::En => "Details",
            Lang::Vi => "Chi tiết",
            Lang::Ja => "詳細",
        },
        (_, "settings.desc.language") => match lang {
            Lang::En => "Interface language: English, Vietnamese, or Japanese.",
            Lang::Vi => "Ngôn ngữ giao diện: English, Vietnamese hoặc Japanese.",
            Lang::Ja => "インターフェース言語：English、Vietnamese、Japanese。",
        },
        (_, "settings.desc.show_remote_branches") => match lang {
            Lang::En => "Show remote-tracking branches such as origin/<branch> in branch lists.",
            Lang::Vi => "Hiện các nhánh remote-tracking như origin/<nhánh> trong danh sách nhánh.",
            Lang::Ja => "origin/<ブランチ> のようなリモート追跡ブランチを一覧に表示します。",
        },
        (_, "settings.desc.ask_before_push") => match lang {
            Lang::En => "Ask for confirmation before pushing the new branch.",
            Lang::Vi => "Xác nhận trước khi push nhánh mới.",
            Lang::Ja => "新しいブランチをプッシュする前に確認します。",
        },
        (_, "settings.desc.pull_blocked") => match lang {
            Lang::En => {
                "Default action when a pull cannot proceed normally (dirty, diverged, no upstream)."
            }
            Lang::Vi => {
                "Hành động mặc định khi không pull bình thường được (dirty, diverged, thiếu upstream)."
            }
            Lang::Ja => "通常のpullができないときの既定動作（dirty、diverged、upstreamなし）。",
        },
        (_, "settings.icon_style") => match lang {
            Lang::En => "Icon style",
            Lang::Vi => "Kiểu icon",
            Lang::Ja => "アイコンスタイル",
        },
        (_, "settings.icon_style.unicode") => "Unicode",
        (_, "settings.icon_style.emoji") => "Emoji",
        (_, "settings.icon_style.ascii") => "ASCII",
        (_, "settings.icon_style.nerd_font") => "Nerd Font",
        (_, "settings.desc.icon_style") => match lang {
            Lang::En => {
                "Icon set for tabs, branches, and settings. Unicode needs no special font; Nerd Font requires a Nerd Font."
            }
            Lang::Vi => {
                "Bộ icon cho tab, nhánh và cài đặt. Unicode không cần font đặc biệt; Nerd Font cần terminal có Nerd Font."
            }
            Lang::Ja => {
                "タブ、ブランチ、設定のアイコンセット。Unicodeは特殊フォント不要。Nerd FontはNerd Fontが必要です。"
            }
        },
        (_, "settings.log_mode") => match lang {
            Lang::En => "Log display",
            Lang::Vi => "Hiển thị nhật ký",
            Lang::Ja => "ログ表示",
        },
        (_, "settings.log_mode.follow") => match lang {
            Lang::En => "Follow (terminal)",
            Lang::Vi => "Theo dõi (terminal)",
            Lang::Ja => "追従（ターミナル）",
        },
        (_, "settings.log_mode.clear") => match lang {
            Lang::En => "Clear each run",
            Lang::Vi => "Xoá mỗi lần chạy",
            Lang::Ja => "実行ごとにクリア",
        },
        (_, "settings.desc.log_mode") => match lang {
            Lang::En => {
                "Follow keeps every line and stays at the bottom like a terminal. Clear starts a fresh log on each execution."
            }
            Lang::Vi => {
                "Theo dõi giữ mọi dòng và luôn ở đáy như terminal. Xoá bắt đầu nhật ký mới mỗi lần thực thi."
            }
            Lang::Ja => {
                "追従は全行を保持しターミナル同様に最下部に留まります。クリアは実行ごとに新しいログを開始します。"
            }
        },
        (_, "common.on") => match lang {
            Lang::En => "On",
            Lang::Vi => "Bật",
            Lang::Ja => "オン",
        },
        (_, "common.off") => match lang {
            Lang::En => "Off",
            Lang::Vi => "Tắt",
            Lang::Ja => "オフ",
        },
        // --- log ---
        (_, "log.empty") => match lang {
            Lang::En => "No log entries.",
            Lang::Vi => "Chưa có dòng log nào.",
            Lang::Ja => "ログエントリはありません。",
        },
        (_, "log.started") => match lang {
            Lang::En => "GPK-TUI started.",
            Lang::Vi => "GPK-TUI đã khởi động.",
            Lang::Ja => "GPK-TUIを起動しました。",
        },
        (_, "log.config_loaded") => match lang {
            Lang::En => "Config loaded",
            Lang::Vi => "Đã tải cấu hình",
            Lang::Ja => "設定を読み込みました",
        },
        (_, "log.config_load_failed") => match lang {
            Lang::En => "Failed to load config",
            Lang::Vi => "Tải cấu hình thất bại",
            Lang::Ja => "設定の読み込みに失敗しました",
        },
        (_, "log.config_save_failed") => match lang {
            Lang::En => "Failed to save config",
            Lang::Vi => "Lưu cấu hình thất bại",
            Lang::Ja => "設定の保存に失敗しました",
        },
        (_, "log.settings_saved") => match lang {
            Lang::En => "Settings saved.",
            Lang::Vi => "Đã lưu cài đặt.",
            Lang::Ja => "設定を保存しました。",
        },
        (_, "log.repo_opened") => match lang {
            Lang::En => "Repository opened, branches",
            Lang::Vi => "Đã mở repo, số nhánh",
            Lang::Ja => "リポジトリを開きました、ブランチ数",
        },
        (_, "log.repo_failed") => match lang {
            Lang::En => "Failed to open repository",
            Lang::Vi => "Mở repo thất bại",
            Lang::Ja => "リポジトリを開けませんでした",
        },
        (_, "log.item_added") => match lang {
            Lang::En => "Item added.",
            Lang::Vi => "Đã thêm item.",
            Lang::Ja => "アイテムを追加しました。",
        },
        (_, "log.item_removed") => match lang {
            Lang::En => "Item removed.",
            Lang::Vi => "Đã xoá item.",
            Lang::Ja => "アイテムを削除しました。",
        },
        (_, "log.invalid_item") => match lang {
            Lang::En => "Invalid item",
            Lang::Vi => "Item không hợp lệ",
            Lang::Ja => "無効なアイテム",
        },
        (_, "log.repo_not_open") => match lang {
            Lang::En => "No Git repository is open",
            Lang::Vi => "Chưa mở repo Git nào",
            Lang::Ja => "Gitリポジトリが開かれていません",
        },
        (_, "log.execute_started") => match lang {
            Lang::En => "Executing cherry-pick",
            Lang::Vi => "Đang cherry-pick",
            Lang::Ja => "チェリーピックを実行中",
        },
        (_, "log.execute_done") => match lang {
            Lang::En => "Cherry-pick completed on branch",
            Lang::Vi => "Cherry-pick xong trên nhánh",
            Lang::Ja => "チェリーピックが完了したブランチ",
        },
        (_, "log.execute_failed") => match lang {
            Lang::En => "Cherry-pick failed",
            Lang::Vi => "Cherry-pick thất bại",
            Lang::Ja => "チェリーピックに失敗しました",
        },
        (_, "log.execute_rolled_back") => match lang {
            Lang::En => "Rolled back to",
            Lang::Vi => "Đã rollback về",
            Lang::Ja => "ロールバックしました",
        },
        (_, "log.dirty_tree") => match lang {
            Lang::En => "Working tree is not clean; execution aborted",
            Lang::Vi => "Working tree chưa sạch; đã huỷ thực thi",
            Lang::Ja => "ワークツリーがクリーンではないため中止しました",
        },
        (_, "log.branch_exists") => match lang {
            Lang::En => "Branch already exists",
            Lang::Vi => "Nhánh đã tồn tại",
            Lang::Ja => "ブランチは既に存在します",
        },
        (_, "log.new_branch_required") => match lang {
            Lang::En => "Set a new branch name first (press n)",
            Lang::Vi => "Hãy đặt tên nhánh mới trước (phím n)",
            Lang::Ja => "先に新しいブランチ名を設定してください（nキー）",
        },
        (_, "log.detached_head") => match lang {
            Lang::En => "Detached HEAD; execution aborted",
            Lang::Vi => "Đang ở detached HEAD; đã huỷ thực thi",
            Lang::Ja => "デタッチHEADのため中止しました",
        },
        (_, "log.no_items") => match lang {
            Lang::En => "No items to execute",
            Lang::Vi => "Chưa có item nào để thực thi",
            Lang::Ja => "実行するアイテムがありません",
        },
        (_, "log.items_cleared") => match lang {
            Lang::En => "Cleared selected items",
            Lang::Vi => "Đã xoá danh sách đã chọn",
            Lang::Ja => "選択したアイテムをクリアしました",
        },
        (_, "pull.title") => match lang {
            Lang::En => "Update blocked",
            Lang::Vi => "Không cập nhật được",
            Lang::Ja => "更新できません",
        },
        (_, "pull.manual") => match lang {
            Lang::En => "Manual (suspend, fix in a shell, then resume)",
            Lang::Vi => "Tự xử lý (tạm rời TUI, sửa trong shell rồi tiếp tục)",
            Lang::Ja => "手動（TUIを離れてシェルで修正し再開）",
        },
        (_, "pull.reason.dirty") => match lang {
            Lang::En => "Working tree has local changes",
            Lang::Vi => "Working tree có thay đổi chưa commit",
            Lang::Ja => "ワークツリーにローカル変更があります",
        },
        (_, "pull.reason.diverged") => match lang {
            Lang::En => "Local and remote have diverged",
            Lang::Vi => "Nhánh local và remote đã phân kỳ",
            Lang::Ja => "ローカルとリモートが分岐しています",
        },
        (_, "pull.reason.no_upstream") => match lang {
            Lang::En => "No upstream is configured for this branch",
            Lang::Vi => "Nhánh này chưa có upstream",
            Lang::Ja => "このブランチにはアップストリームがありません",
        },
        (_, "pull.reason.fetch_failed") => match lang {
            Lang::En => "Fetch failed",
            Lang::Vi => "Fetch thất bại",
            Lang::Ja => "フェッチに失敗しました",
        },
        (_, "pull.reason.pull_failed") => match lang {
            Lang::En => "Pull failed",
            Lang::Vi => "Pull thất bại",
            Lang::Ja => "プルに失敗しました",
        },
        (_, "push.title") => match lang {
            Lang::En => "Push new branch?",
            Lang::Vi => "Push nhánh mới lên không?",
            Lang::Ja => "新しいブランチをプッシュしますか？",
        },
        (_, "push.branch") => match lang {
            Lang::En => "Branch",
            Lang::Vi => "Nhánh",
            Lang::Ja => "ブランチ",
        },
        (_, "push.hint") => match lang {
            Lang::En => "y: Push · n/Esc: Not now",
            Lang::Vi => "y: Push · n/Esc: Để sau",
            Lang::Ja => "y: プッシュ · n/Esc: 後で",
        },
        (_, "push.remote") => match lang {
            Lang::En => "Push to (remote/branch)",
            Lang::Vi => "Push tới (remote/branch)",
            Lang::Ja => "プッシュ先（remote/branch）",
        },
        (_, "common.cancel") => match lang {
            Lang::En => "Cancel",
            Lang::Vi => "Huỷ",
            Lang::Ja => "キャンセル",
        },
        (_, "log.pull_updated") => match lang {
            Lang::En => "Updated branch",
            Lang::Vi => "Đã cập nhật nhánh",
            Lang::Ja => "ブランチを更新しました",
        },
        (_, "log.pull_skipped") => match lang {
            Lang::En => "Skipped update of branch",
            Lang::Vi => "Đã bỏ qua cập nhật nhánh",
            Lang::Ja => "ブランチの更新をスキップしました",
        },
        (_, "log.pull_rebase_failed") => match lang {
            Lang::En => "Pull --rebase failed",
            Lang::Vi => "Pull --rebase thất bại",
            Lang::Ja => "pull --rebaseに失敗しました",
        },
        (_, "log.manual_pull_done") => match lang {
            Lang::En => "Manual handling finished; rechecked update of branch",
            Lang::Vi => "Đã xử lý tay xong; kiểm tra lại việc cập nhật nhánh",
            Lang::Ja => "手動対応が終わりました。ブランチ更新を再確認します",
        },
        (_, "log.manual_shell_failed") => match lang {
            Lang::En => "Failed to open a shell for manual handling",
            Lang::Vi => "Không mở được shell để xử lý tay",
            Lang::Ja => "手動対応用のシェルを開けませんでした",
        },
        (_, "log.operation_cancelled") => match lang {
            Lang::En => "Operation cancelled.",
            Lang::Vi => "Đã huỷ thao tác.",
            Lang::Ja => "操作をキャンセルしました。",
        },
        (_, "log.push_started") => match lang {
            Lang::En => "Pushing",
            Lang::Vi => "Đang push",
            Lang::Ja => "プッシュ中",
        },
        (_, "log.push_done") => match lang {
            Lang::En => "Pushed",
            Lang::Vi => "Đã push",
            Lang::Ja => "プッシュしました",
        },
        (_, "log.push_failed") => match lang {
            Lang::En => "Push failed",
            Lang::Vi => "Push thất bại",
            Lang::Ja => "プッシュに失敗しました",
        },
        (_, "log.push_skipped") => match lang {
            Lang::En => "Push skipped.",
            Lang::Vi => "Đã bỏ qua push.",
            Lang::Ja => "プッシュをスキップしました。",
        },
        (_, "log.no_remote") => match lang {
            Lang::En => "No remote configured; cannot push",
            Lang::Vi => "Chưa cấu hình remote nào; không push được",
            Lang::Ja => "リモートが未設定のためプッシュできません",
        },
        (_, "conflict.title") => match lang {
            Lang::En => "Cherry-pick conflict",
            Lang::Vi => "Xung đột khi cherry-pick",
            Lang::Ja => "チェリーピックの競合",
        },
        (_, "conflict.theirs") => match lang {
            Lang::En => "Take the picked commit's version (theirs)",
            Lang::Vi => "Lấy bản từ commit được cherry-pick (theirs)",
            Lang::Ja => "取り込むコミットのバージョンを使う（theirs）",
        },
        (_, "conflict.ours") => match lang {
            Lang::En => "Keep the new branch's version (ours)",
            Lang::Vi => "Giữ bản trên nhánh mới (ours)",
            Lang::Ja => "新しいブランチのバージョンを保持（ours）",
        },
        (_, "conflict.skip") => match lang {
            Lang::En => "Skip this commit",
            Lang::Vi => "Bỏ qua commit này",
            Lang::Ja => "このコミットをスキップ",
        },
        (_, "conflict.abort") => match lang {
            Lang::En => "Abort the whole operation",
            Lang::Vi => "Huỷ toàn bộ thao tác",
            Lang::Ja => "操作全体を中止",
        },
        (_, "conflict.abort_title") => match lang {
            Lang::En => "Abort operation?",
            Lang::Vi => "Huỷ thao tác?",
            Lang::Ja => "操作を中止しますか？",
        },
        (_, "conflict.abort_hint") => match lang {
            Lang::En => "y: Abort and delete the new branch · n/Esc: Back",
            Lang::Vi => "y: Huỷ và xoá nhánh mới · n/Esc: Quay lại",
            Lang::Ja => "y: 中止して新しいブランチを削除 · n/Esc: 戻る",
        },
        (_, "resume.title") => match lang {
            Lang::En => "Resume unfinished operation?",
            Lang::Vi => "Tiếp tục thao tác chưa xong?",
            Lang::Ja => "未完了の操作を再開しますか？",
        },
        (_, "resume.hint") => match lang {
            Lang::En => "y/Enter: Continue · n/Esc: Abandon and roll back",
            Lang::Vi => "y/Enter: Tiếp tục · n/Esc: Bỏ và rollback",
            Lang::Ja => "y/Enter: 続行 · n/Esc: 破棄してロールバック",
        },
        (_, "log.conflict_detected") => match lang {
            Lang::En => "Conflict while cherry-picking",
            Lang::Vi => "Xung đột khi cherry-pick",
            Lang::Ja => "チェリーピック中に競合が発生しました",
        },
        (_, "log.manual_conflict_done") => match lang {
            Lang::En => "Manual conflict fix finished; rechecked conflicts",
            Lang::Vi => "Đã sửa xung đột tay xong; kiểm tra lại",
            Lang::Ja => "競合の手動修正が終わりました。再確認します",
        },
        (_, "log.operation_resumed") => match lang {
            Lang::En => "Resuming operation",
            Lang::Vi => "Đang tiếp tục thao tác",
            Lang::Ja => "操作を再開します",
        },
        (_, "conflict.ai_fix") => match lang {
            Lang::En => "Let AI fix it (copy prompt to clipboard)",
            Lang::Vi => "Để AI tự sửa (chép prompt vào clipboard)",
            Lang::Ja => "AIに修正させる（プロンプトをコピー）",
        },
        (_, "ai.title") => match lang {
            Lang::En => "Let AI fix it",
            Lang::Vi => "Để AI tự sửa",
            Lang::Ja => "AIに修正させる",
        },
        (_, "ai.instructions") => match lang {
            Lang::En => {
                "Paste the prompt into your AI tool, apply its fix in this repo, then git add the resolved files."
            }
            Lang::Vi => {
                "Dán prompt vào công cụ AI của bạn, áp dụng bản sửa vào repo này, rồi git add các file đã xử lý."
            }
            Lang::Ja => {
                "プロンプトをAIツールに貼り付け、修正をこのリポジトリに適用し、解決したファイルをgit addしてください。"
            }
        },
        (_, "ai.done") => match lang {
            Lang::En => "Done — check and continue",
            Lang::Vi => "Đã xong — kiểm tra và tiếp tục",
            Lang::Ja => "完了 — 確認して続行",
        },
        (_, "ai.prompt_template") => match lang {
            Lang::En => {
                "You are helping me resolve a git cherry-pick conflict in this repository.\n\nNew branch: {new_branch}\nCommit being cherry-picked: {commit} {subject}\nConflicting files:\n{files}\n\nGit status (--short):\n{status}\n\nConflict diff (git diff):\n{diff}\n\nPlease give me the exact fixed content or commands to resolve this conflict. I will apply the fix myself, git add the resolved files, and then continue the cherry-pick."
            }
            Lang::Vi => {
                "Bạn hãy giúp tôi xử lý xung đột cherry-pick trong repo này.\n\nNhánh mới: {new_branch}\nCommit đang được cherry-pick: {commit} {subject}\nCác file xung đột:\n{files}\n\nTrạng thái git status --short:\n{status}\n\nDiff xung đột (git diff):\n{diff}\n\nHãy cho tôi nội dung đã sửa chính xác hoặc lệnh cụ thể để xử lý xung đột này. Tôi sẽ tự áp dụng bản sửa, chạy git add các file đã xử lý rồi tiếp tục cherry-pick."
            }
            Lang::Ja => {
                "このリポジトリのgit cherry-pickの競合を解決するのを手伝ってください。\n\n新しいブランチ: {new_branch}\n取り込み中のコミット: {commit} {subject}\n競合ファイル:\n{files}\n\ngit status --short:\n{status}\n\n競合diff（git diff）:\n{diff}\n\nこの競合を解決するための正確な修正内容またはコマンドを教えてください。私は自分で修正を適用し、解決したファイルをgit addして、cherry-pickを続行します。"
            }
        },
        (_, "log.ai_prompt_copied") => match lang {
            Lang::En => "AI prompt copied to clipboard",
            Lang::Vi => "Đã chép prompt AI vào clipboard",
            Lang::Ja => "AIプロンプトをクリップボードにコピーしました",
        },
        (_, "log.clipboard_failed") => match lang {
            Lang::En => "Could not copy to clipboard",
            Lang::Vi => "Không chép được vào clipboard",
            Lang::Ja => "クリップボードにコピーできませんでした",
        },
        (_, "log.ai_still_conflicting") => match lang {
            Lang::En => "Still conflicting",
            Lang::Vi => "Vẫn còn xung đột",
            Lang::Ja => "まだ競合しています",
        },
        (_, "log.copied_to_clipboard") => match lang {
            Lang::En => "Copied to clipboard",
            Lang::Vi => "Đã chép vào clipboard",
            Lang::Ja => "クリップボードにコピーしました",
        },
        (_, "error.title") => match lang {
            Lang::En => "Execution failed",
            Lang::Vi => "Thực thi thất bại",
            Lang::Ja => "実行に失敗しました",
        },
        (_, "error.guidance") => match lang {
            Lang::En => {
                "Check the Log tab for the full git output, fix the cause, then try again. Enter/Esc dismisses this popup; c copies the error text."
            }
            Lang::Vi => {
                "Xem tab Nhật ký để biết đầy đủ output của git, sửa nguyên nhân rồi thử lại. Enter/Esc đóng popup này; phím c chép nội dung lỗi."
            }
            Lang::Ja => {
                "git出力の全文はログタブを確認し、原因を直して再試行してください。Enter/Escで閉じ、cでエラー文をコピーします。"
            }
        },
        (_, "log.new_branch_set") => match lang {
            Lang::En => "New branch set to",
            Lang::Vi => "Đã đặt nhánh mới thành",
            Lang::Ja => "新しいブランチを設定しました",
        },
        (_, "picker.title") => match lang {
            Lang::En => "Select branch",
            Lang::Vi => "Chọn nhánh",
            Lang::Ja => "ブランチを選択",
        },
        (_, "picker.no_match") => match lang {
            Lang::En => "No branches match",
            Lang::Vi => "Không có nhánh phù hợp",
            Lang::Ja => "一致するブランチはありません",
        },
        (_, "picker.hint") => match lang {
            Lang::En => "↑↓ select · Enter pick · Alt+Enter typed · Esc",
            Lang::Vi => "↑↓ chọn · Enter xác nhận · Alt+Enter: chữ đã gõ · Esc",
            Lang::Ja => "↑↓選択 · Enter確定 · Alt+Enterは入力分 · Esc",
        },
        (_, "picker.commit_title") => match lang {
            Lang::En => "Select commit",
            Lang::Vi => "Chọn commit",
            Lang::Ja => "コミットを選択",
        },
        (_, "picker.from_title") => match lang {
            Lang::En => "Select From commit (exclusive)",
            Lang::Vi => "Chọn commit From (không gồm)",
            Lang::Ja => "Fromコミットを選択（除外）",
        },
        (_, "picker.to_title") => match lang {
            Lang::En => "Select To commit (inclusive)",
            Lang::Vi => "Chọn commit To (gồm)",
            Lang::Ja => "Toコミットを選択（含む）",
        },
        (_, "picker.from_chosen") => match lang {
            Lang::En => "From: {from} {subject}",
            Lang::Vi => "From: {from} {subject}",
            Lang::Ja => "From: {from} {subject}",
        },
        (_, "picker.create_branch") => match lang {
            Lang::En => "Create new branch '{name}'",
            Lang::Vi => "Tạo nhánh mới '{name}'",
            Lang::Ja => "新しいブランチ'{name}'を作成",
        },
        (_, "progress.title") => match lang {
            Lang::En => "Executing…",
            Lang::Vi => "Đang thực thi…",
            Lang::Ja => "実行中…",
        },
        (_, "progress.pull_step") => match lang {
            Lang::En => "Updating branch '{branch}' ({current} of {total})",
            Lang::Vi => "Đang cập nhật nhánh '{branch}' ({current}/{total})",
            Lang::Ja => "ブランチ'{branch}'を更新中（{current}/{total}）",
        },
        (_, "progress.cherry_step") => match lang {
            Lang::En => "Cherry-pick step {current} of {total}: {desc}",
            Lang::Vi => "Bước cherry-pick {current}/{total}: {desc}",
            Lang::Ja => "チェリーピック手順 {current}/{total}: {desc}",
        },
        (_, "progress.preparing") => match lang {
            Lang::En => "Preparing…",
            Lang::Vi => "Đang chuẩn bị…",
            Lang::Ja => "準備中…",
        },
        (_, "progress.done_title") => match lang {
            Lang::En => "Execution complete",
            Lang::Vi => "Đã thực thi xong",
            Lang::Ja => "実行完了",
        },
        (_, "progress.report_pick") => match lang {
            Lang::En => {
                "Picked {picked} commit(s) and created {markers} marker commit(s) on '{new}' (from '{base}')."
            }
            Lang::Vi => {
                "Đã cherry-pick {picked} commit và tạo {markers} marker commit trên '{new}' (từ '{base}')."
            }
            Lang::Ja => {
                "{picked}件のコミットを取り込み、'{new}'上に{markers}件のマーカーコミットを作成（起点は'{base}'）。"
            }
        },
        (_, "progress.dismiss_hint") => match lang {
            Lang::En => "dismiss",
            Lang::Vi => "đóng",
            Lang::Ja => "閉じる",
        },
        (_, "progress.created") => match lang {
            Lang::En => "Created branch '{new}' from '{base}'",
            Lang::Vi => "Đã tạo nhánh '{new}' từ '{base}'",
            Lang::Ja => "ブランチ'{new}'を'{base}'から作成しました",
        },
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_key_exists_in_all_languages() {
        for key in KEYS {
            for lang in Lang::ALL {
                assert!(
                    lookup(lang, key).is_some(),
                    "missing translation for key '{key}' in language {}",
                    lang.code()
                );
            }
        }
    }

    #[test]
    fn fallback_is_english() {
        assert_eq!(translate(Lang::Vi, "settings.language"), "Ngôn ngữ");
        assert_eq!(translate(Lang::Ja, "settings.language"), "言語");
        assert_eq!(translate(Lang::En, "settings.language"), "Language");
    }

    #[test]
    fn language_cycle_wraps() {
        assert_eq!(Lang::En.next(), Lang::Vi);
        assert_eq!(Lang::Vi.next(), Lang::Ja);
        assert_eq!(Lang::Ja.next(), Lang::En);
        assert_eq!(Lang::En.prev(), Lang::Ja);
        assert_eq!(Lang::Vi.prev(), Lang::En);
        assert_eq!(Lang::Ja.prev(), Lang::Vi);
    }

    #[test]
    fn unknown_key_falls_back_to_key_text() {
        assert_eq!(translate(Lang::En, "no.such.key"), "no.such.key");
    }
}
