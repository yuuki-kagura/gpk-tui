use ratatui::{
    Frame,
    layout::{Alignment, Constraint, Direction, Layout, Rect},
    style::{Color, Modifier, Style},
    text::{Line, Span},
    widgets::{Block, BorderType, Borders, Clear, List, ListItem, Paragraph, Tabs, Wrap},
};

use crossterm::event::{MouseButton, MouseEvent, MouseEventKind};
use unicode_width::{UnicodeWidthChar, UnicodeWidthStr};

use crate::app::{App, SETTINGS_ROWS, Tab};
use crate::config::IconStyle;

/// Width at/above which tab bodies split into side-by-side flex panes;
/// below it they stack vertically instead.
const WIDE: u16 = 72;

fn tab_accent(tab: Tab) -> Color {
    match tab {
        Tab::CherryPick => Color::Cyan,
        Tab::Graph => Color::Blue,
        Tab::Settings => Color::Yellow,
        Tab::Log => Color::Green,
        Tab::About => Color::White,
    }
}

fn tab_icon(tab: Tab, style: IconStyle) -> &'static str {
    match style {
        IconStyle::Unicode => match tab {
            Tab::CherryPick => "⎇",
            Tab::Graph => "◆",
            Tab::Settings => "⚙︎",
            Tab::Log => "≡",
            Tab::About => "ⓘ",
        },
        IconStyle::Emoji => match tab {
            Tab::CherryPick => "🍒",
            Tab::Graph => "🔀",
            Tab::Settings => "⚙️",
            Tab::Log => "📜",
            Tab::About => "ℹ️",
        },
        IconStyle::Ascii => match tab {
            Tab::CherryPick => "[CP]",
            Tab::Graph => "[GR]",
            Tab::Settings => "[ST]",
            Tab::Log => "[LG]",
            Tab::About => "[AB]",
        },
        IconStyle::NerdFont => match tab {
            Tab::CherryPick => "\u{f126}",
            Tab::Graph => "\u{f1e0}",
            Tab::Settings => "\u{f013}",
            Tab::Log => "\u{f03a}",
            Tab::About => "\u{f129}",
        },
    }
}

fn branch_icon(style: IconStyle) -> &'static str {
    match style {
        IconStyle::Unicode => "⎇",
        IconStyle::Emoji => "🌿",
        IconStyle::Ascii => "|",
        IconStyle::NerdFont => "\u{f126}",
    }
}

/// Distinct icon per branch role so source/base/new rows are tellable
/// apart at a glance, not just by label and color.
#[derive(Clone, Copy)]
enum BranchRole {
    Source,
    Base,
    New,
}

fn branch_role_icon(role: BranchRole, style: IconStyle) -> &'static str {
    match style {
        IconStyle::Unicode => match role {
            BranchRole::Source => "↓",
            BranchRole::Base => "⌂",
            BranchRole::New => "✚",
        },
        IconStyle::Emoji => match role {
            BranchRole::Source => "📥",
            BranchRole::Base => "🏠",
            BranchRole::New => "✨",
        },
        IconStyle::Ascii => match role {
            BranchRole::Source => "v",
            BranchRole::Base => "o",
            BranchRole::New => "+",
        },
        IconStyle::NerdFont => match role {
            BranchRole::Source => "\u{f019}",
            BranchRole::Base => "\u{f015}",
            BranchRole::New => "\u{f067}",
        },
    }
}

fn setting_icon(row: usize, style: IconStyle) -> &'static str {
    match style {
        IconStyle::Unicode => ["◎", "◉", "↑", "↓", "✦", "≡"][row],
        IconStyle::Emoji => ["🌐", "👀", "⬆️", "⬇️", "🎨", "📜"][row],
        IconStyle::Ascii => ["Aa", "o", "^", "v", "*", "#"][row],
        IconStyle::NerdFont => [
            "\u{f0ac}", "\u{f06e}", "\u{f062}", "\u{f063}", "\u{f1fc}", "\u{f03a}",
        ][row],
    }
}

fn details_icon(style: IconStyle) -> &'static str {
    match style {
        IconStyle::Unicode => "ⓘ",
        IconStyle::Emoji => "ℹ️",
        IconStyle::Ascii => "[i]",
        IconStyle::NerdFont => "\u{f05a}",
    }
}

fn footer_icon(style: IconStyle) -> &'static str {
    match style {
        IconStyle::Unicode => "»",
        IconStyle::Emoji => "⌨️",
        IconStyle::Ascii => ">",
        IconStyle::NerdFont => "\u{f11c}",
    }
}

fn log_bullet(style: IconStyle) -> &'static str {
    match style {
        IconStyle::Ascii => ">",
        IconStyle::NerdFont => "\u{f0da}",
        _ => "▸",
    }
}

fn selection_symbol(style: IconStyle) -> &'static str {
    match style {
        IconStyle::Ascii => "> ",
        IconStyle::NerdFont => "\u{f0da} ",
        _ => "▸ ",
    }
}

fn bold_fg(color: Color) -> Style {
    Style::default().fg(color).add_modifier(Modifier::BOLD)
}

fn dim() -> Style {
    Style::default().fg(Color::DarkGray)
}

/// A rounded panel whose border and title share an accent color.
fn panel<'a>(title: Line<'a>, accent: Color) -> Block<'a> {
    Block::default()
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(Style::default().fg(accent))
        .title(title)
}

fn tab_block(app: &App, tab: Tab) -> Block<'_> {
    let accent = tab_accent(tab);
    panel(
        Line::from(vec![
            Span::raw(format!("{} ", tab_icon(tab, app.config.icon_style))),
            Span::styled(app.t(tab.title_key()).to_string(), bold_fg(accent)),
        ]),
        accent,
    )
}

pub fn render(frame: &mut Frame, app: &App) {
    // Flex column: fixed header, single-line footer, body takes the rest.
    let chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(3),
            Constraint::Min(0),
            Constraint::Length(1),
        ])
        .split(frame.area());

    render_tabs(frame, app, chunks[0]);
    match app.tab {
        Tab::CherryPick => render_cherry_pick(frame, app, chunks[1]),
        Tab::Graph => render_graph(frame, app, chunks[1]),
        Tab::Settings => render_settings(frame, app, chunks[1]),
        Tab::Log => render_log(frame, app, chunks[1]),
        Tab::About => render_about(frame, app, chunks[1]),
    }
    if app.stage == crate::app::ExecStage::PullBlocked
        && let Some(block) = &app.pull_block
    {
        render_pull_dialog(frame, app, chunks[1], block);
    }
    if app.stage == crate::app::ExecStage::PushPrompt
        && let Some(name) = &app.push_new_branch
    {
        render_push_dialog(frame, app, chunks[1], name);
    }
    match app.stage {
        crate::app::ExecStage::Conflict | crate::app::ExecStage::ConfirmAbort => {
            if let Some(op) = &app.operation {
                if app.stage == crate::app::ExecStage::ConfirmAbort {
                    render_abort_dialog(frame, app, chunks[1], op);
                } else if let Some(conflict) = &op.conflict {
                    render_conflict_dialog(frame, app, chunks[1], conflict);
                }
            }
        }
        crate::app::ExecStage::ResumePrompt => {
            if let Some(op) = &app.operation {
                render_resume_dialog(frame, app, chunks[1], op);
            }
        }
        crate::app::ExecStage::AiFixWait => {
            if let Some(op) = &app.operation {
                render_ai_fix_dialog(frame, app, chunks[1], op);
            }
        }
        crate::app::ExecStage::DoneReport => {
            if let Some(report) = &app.last_report {
                render_done_report(frame, app, chunks[1], report);
            }
        }
        _ => {}
    }
    if app.stage == crate::app::ExecStage::Pulling {
        render_progress_popup(frame, app, chunks[1]);
    }
    if app.error_popup.is_some() {
        render_error_popup(frame, app, chunks[1]);
    }
    if app.branch_picker.is_some() {
        render_branch_picker(frame, app, chunks[1]);
    }
    if app.commit_picker.is_some() {
        render_commit_picker(frame, app, chunks[1]);
    }
    if app.update_popup_open && app.update_info.is_some() {
        render_update_popup(frame, app, chunks[1]);
    }
    render_footer(frame, app, chunks[2]);
}

fn render_tabs(frame: &mut Frame, app: &App, area: Rect) {
    // Narrow terminals: drop icons and truncate titles to a per-tab budget
    // (divider + spacing take 5 cells per gap) so all four tabs stay visible.
    let compact = area.width < 64;
    let budget = (area
        .width
        .saturating_sub(2 + 5 * (Tab::ALL.len() as u16 - 1))
        / Tab::ALL.len() as u16) as usize;
    let titles: Vec<Line> = Tab::ALL
        .iter()
        .enumerate()
        .map(|(index, tab)| {
            let selected = *tab == app.tab;
            let title_style = if selected {
                bold_fg(Color::White)
            } else {
                Style::default().fg(Color::DarkGray)
            };
            let show_dot = *tab == Tab::About && app.update_info.is_some();
            if compact {
                let text_budget = budget.saturating_sub(2);
                let text = truncate_width(app.t(tab.title_key()), text_budget);
                let mut spans = vec![
                    Span::styled(format!("{}.", index + 1), bold_fg(tab_accent(*tab))),
                    Span::styled(text, title_style),
                ];
                if show_dot {
                    spans.push(Span::styled(" ●", bold_fg(Color::Yellow)));
                }
                Line::from(spans)
            } else {
                let mut spans = vec![
                    Span::styled(
                        format!("{} ", tab_icon(*tab, app.config.icon_style)),
                        bold_fg(tab_accent(*tab)),
                    ),
                    Span::styled(app.t(tab.title_key()).to_string(), title_style),
                ];
                if show_dot {
                    spans.push(Span::styled(" ●", bold_fg(Color::Yellow)));
                }
                Line::from(spans)
            }
        })
        .collect();
    let header_title = Line::from(vec![
        Span::styled(
            format!("{} ", tab_icon(Tab::CherryPick, app.config.icon_style)),
            bold_fg(Color::Cyan),
        ),
        Span::styled(app.t("app.title").to_string(), bold_fg(Color::Cyan)),
    ]);
    let tabs = Tabs::new(titles)
        .block(panel(header_title, Color::DarkGray))
        .select(app.tab.index())
        .divider(" │ ")
        .highlight_style(
            Style::default()
                .bg(Color::DarkGray)
                .add_modifier(Modifier::BOLD),
        );
    frame.render_widget(tabs, area);
}

fn branch_line<'a>(
    icon: &'a str,
    label: &'a str,
    value: &str,
    is_set: bool,
    color: Color,
    key_hint: &str,
    focused: bool,
) -> Line<'a> {
    let value_style = if is_set {
        bold_fg(Color::White)
    } else {
        Style::default()
            .fg(Color::DarkGray)
            .add_modifier(Modifier::ITALIC)
    };
    let mut spans = vec![
        if focused {
            Span::styled("▸ ", bold_fg(Color::Yellow))
        } else {
            Span::raw("  ")
        },
        Span::styled(format!("{icon} "), bold_fg(color)),
        Span::styled(format!("{label}: "), Style::default().fg(Color::Gray)),
        Span::styled(value.to_string(), value_style),
        Span::styled(
            format!(" [{key_hint}]"),
            Style::default().fg(Color::DarkGray),
        ),
    ];
    if focused {
        for span in &mut spans {
            span.style = span.style.bg(Color::DarkGray);
        }
    }
    Line::from(spans)
}

/// Display text for a branch field: the effective name plus its tip hash,
/// with a "(suggested)" marker when it came from the test/staging fallback
/// rather than saved config. Returns `(text, is_set)`.
fn branch_display(app: &App, effective: Option<&str>, configured: Option<&str>) -> (String, bool) {
    match effective {
        Some(name) => {
            let mut text = name.to_string();
            if let Some(tip) = app.branch_tip_short(name) {
                text.push_str(&format!(" @{tip}"));
            }
            if configured.is_none() {
                text.push_str(&format!(" ({})", app.t("cherry.suggested")));
            }
            (text, true)
        }
        None => (app.t("cherry.value_unset").to_string(), false),
    }
}

fn render_cherry_pick(frame: &mut Frame, app: &App, area: Rect) {
    let (first, second) = split_panes(area, cherry_stacked_branches_height(area.width), 1, 1);
    let bicon = branch_icon(app.config.icon_style);

    let source_eff = app.effective_source_branch();
    let base_eff = app.effective_base_branch();
    let (source_text, source_set) = branch_display(
        app,
        source_eff.as_deref(),
        app.config.source_branch.as_deref(),
    );
    let (base_text, base_set) =
        branch_display(app, base_eff.as_deref(), app.config.base_branch.as_deref());
    let (new_text, new_set) = match &app.config.last_new_branch {
        Some(name) => (name.clone(), true),
        None => (app.t("cherry.value_unset").to_string(), false),
    };

    let branches = Paragraph::new(vec![
        branch_line(
            branch_role_icon(BranchRole::Source, app.config.icon_style),
            app.t("cherry.source_branch"),
            &source_text,
            source_set,
            Color::Cyan,
            "s",
            app.focused_branch == Some(crate::app::BranchTarget::Source),
        ),
        branch_line(
            branch_role_icon(BranchRole::Base, app.config.icon_style),
            app.t("cherry.base_branch"),
            &base_text,
            base_set,
            Color::Green,
            "b",
            app.focused_branch == Some(crate::app::BranchTarget::Base),
        ),
        branch_line(
            branch_role_icon(BranchRole::New, app.config.icon_style),
            app.t("cherry.new_branch"),
            &new_text,
            new_set,
            Color::Yellow,
            "n",
            app.focused_branch == Some(crate::app::BranchTarget::NewBranch),
        ),
    ])
    .wrap(Wrap { trim: true })
    .block(panel(
        Line::from(vec![
            Span::styled(format!("{bicon} "), bold_fg(Color::Cyan)),
            Span::styled(app.t("cherry.branches").to_string(), bold_fg(Color::Cyan)),
        ]),
        Color::Cyan,
    ));
    frame.render_widget(branches, first);

    let unset = || app.t("cherry.value_unset").to_string();
    let source_name = source_eff.clone().unwrap_or_else(unset);
    let base_name = base_eff.clone().unwrap_or_else(unset);
    let new_name = new_text.clone();

    // Plain-text explanation (instead of an arrow diagram): where the new
    // branch is created from, and where its commits will come from. The
    // prose is bold white; each branch name carries its role color, and
    // the base tip hash is italic.
    let base_tip = app
        .branch_tip_short(&base_name)
        .map(|tip| format!(" (@{tip})"))
        .unwrap_or_default();
    let flow = Line::from(styled_template(
        app.t("cherry.flow_sentence"),
        &[
            ("{new}", new_name.clone(), bold_fg(Color::Yellow)),
            ("{base}", base_name.clone(), bold_fg(Color::Green)),
            (
                "{base_tip}",
                base_tip,
                Style::default()
                    .fg(Color::Green)
                    .add_modifier(Modifier::ITALIC),
            ),
            ("{source}", source_name.clone(), bold_fg(Color::Cyan)),
        ],
    ));
    let mut item_lines: Vec<Line> = vec![flow];
    if let Some(status) = &app.status_message {
        let (icon, style) = if app.status_is_error {
            (
                "✕ ",
                Style::default()
                    .fg(Color::White)
                    .bg(Color::Red)
                    .add_modifier(Modifier::BOLD),
            )
        } else {
            (
                "✓ ",
                Style::default()
                    .fg(Color::Black)
                    .bg(Color::Green)
                    .add_modifier(Modifier::BOLD),
            )
        };
        item_lines.push(Line::from(vec![
            Span::styled(icon.to_string(), style),
            Span::styled(status.clone(), style),
        ]));
    }
    item_lines.push(Line::from(""));
    if let Some(note) = &app.preview_note {
        item_lines
            .push(Span::styled(format!("! {note}"), Style::default().fg(Color::Yellow)).into());
    }
    if app.items.is_empty() {
        item_lines.push(
            Span::styled(
                app.t("cherry.placeholder").to_string(),
                Style::default().fg(Color::Gray),
            )
            .into(),
        );
        // The add-range/add-merge actions live in the pinned bottom strip
        // below (with the Execute button) so they stay visible on short
        // terminals instead of scrolling off with the preview text.
    } else {
        for (index, group) in app.preview.iter().enumerate() {
            let selected = index == app.selected_item;
            let title_style = if selected {
                Style::default()
                    .bg(Color::DarkGray)
                    .fg(Color::White)
                    .add_modifier(Modifier::BOLD)
            } else {
                bold_fg(Color::Gray)
            };
            let marker = if selected {
                selection_symbol(app.config.icon_style).to_string()
            } else {
                "  ".to_string()
            };
            item_lines.push(Line::from(vec![
                Span::styled(marker, bold_fg(Color::Yellow)),
                Span::styled(format!("{}. {}", index + 1, group.title), title_style),
            ]));
            if let Some(error) = &group.error {
                item_lines.push(
                    Span::styled(format!("  ✕ {error}"), Style::default().fg(Color::Red)).into(),
                );
            }
            for commit in &group.commits {
                let (dot, subject_style, suffix) = match commit.status {
                    crate::app::PreviewStatus::Include => {
                        (Color::Green, Style::default().fg(Color::White), None)
                    }
                    crate::app::PreviewStatus::Duplicate => (
                        Color::Yellow,
                        Style::default()
                            .fg(Color::DarkGray)
                            .add_modifier(Modifier::CROSSED_OUT),
                        Some(app.t("cherry.duplicate")),
                    ),
                    crate::app::PreviewStatus::InBase => (
                        Color::Blue,
                        Style::default()
                            .fg(Color::DarkGray)
                            .add_modifier(Modifier::ITALIC),
                        Some(app.t("cherry.in_base")),
                    ),
                };
                let mut spans = vec![
                    Span::raw("  "),
                    Span::styled("● ", bold_fg(dot)),
                    Span::styled(commit.info.short_id.clone(), bold_fg(Color::Cyan)),
                    Span::styled(format!(" {} ", commit.info.subject), subject_style),
                ];
                if let Some(suffix) = suffix {
                    spans.push(Span::styled(
                        suffix.to_string(),
                        Style::default().fg(Color::DarkGray),
                    ));
                }
                item_lines.push(Line::from(spans));
            }
            if let Some(marker) = &group.marker {
                item_lines.push(Line::from(vec![
                    Span::styled("  ◆ ", bold_fg(Color::Yellow)),
                    Span::styled(marker.merge.subject.clone(), bold_fg(Color::White)),
                    Span::styled(
                        format!(" ({} {})", marker.carried.len(), app.t("cherry.carried")),
                        Style::default().fg(Color::DarkGray),
                    ),
                ]));
            }
            item_lines.push(Line::from(""));
        }
    }
    if !app.items.is_empty() {
        item_lines.push(
            Span::styled(
                app.t("cherry.add_hint").to_string(),
                Style::default().fg(Color::DarkGray),
            )
            .into(),
        );
    }
    let preview_scroll = app.preview_scroll.min(item_lines.len()) as u16;
    // Panel frame first, then the scrolling preview above an always-visible
    // Execute button pinned to the panel's bottom inner row.
    frame.render_widget(
        Paragraph::new("").block(panel(
            Line::from(vec![
                Span::styled(
                    format!("{} ", tab_icon(Tab::CherryPick, app.config.icon_style)),
                    bold_fg(Color::Blue),
                ),
                Span::styled(app.t("cherry.items").to_string(), bold_fg(Color::Blue)),
            ]),
            Color::Blue,
        )),
        second,
    );
    let inner = Rect::new(
        second.x + 1,
        second.y + 1,
        second.width.saturating_sub(2),
        second.height.saturating_sub(2),
    );
    let bottom_height = if app.items.is_empty() { 3 } else { 1 }.min(inner.height);
    let chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([Constraint::Min(0), Constraint::Length(bottom_height)])
        .split(inner);
    let items = Paragraph::new(item_lines)
        .wrap(Wrap { trim: true })
        .scroll((preview_scroll, 0));
    frame.render_widget(items, chunks[0]);
    let ready = !app.items.is_empty()
        && app.config.last_new_branch.is_some()
        && app.effective_base_branch().is_some();
    let (button_bg, button_fg) = if ready {
        (Color::Green, Color::Black)
    } else {
        (Color::DarkGray, Color::Gray)
    };
    let mut bottom_lines: Vec<Line> = Vec::new();
    if app.items.is_empty() {
        bottom_lines.push(
            Span::styled(
                format!("▸ {}", app.t("cherry.action_range")),
                bold_fg(Color::Yellow),
            )
            .into(),
        );
        bottom_lines.push(
            Span::styled(
                format!("▸ {}", app.t("cherry.action_merge")),
                Style::default().fg(Color::Gray),
            )
            .into(),
        );
    }
    bottom_lines.push(Line::from(Span::styled(
        format!("  ▶ {}  ", app.t("cherry.execute_button")),
        Style::default()
            .bg(button_bg)
            .fg(button_fg)
            .add_modifier(Modifier::BOLD),
    )));
    frame.render_widget(Paragraph::new(bottom_lines), chunks[1]);
}

fn render_graph(frame: &mut Frame, app: &App, area: Rect) {
    let block = tab_block(app, Tab::Graph);
    if app.graph_commits.is_empty() {
        let widget = Paragraph::new(Span::styled(app.t("graph.placeholder").to_string(), dim()))
            .wrap(Wrap { trim: true })
            .block(block);
        frame.render_widget(widget, area);
        return;
    }
    let mut lines: Vec<Line> = vec![
        match app.graph_anchor.and_then(|a| app.graph_commits.get(a)) {
            Some(anchor) => Span::styled(
                app.t("graph.anchor_line")
                    .replace("{short}", &anchor.info.short_id)
                    .replace("{subject}", &anchor.info.subject),
                bold_fg(Color::Yellow),
            )
            .into(),
            None => Span::styled(
                app.t("graph.hint").to_string(),
                Style::default().fg(Color::DarkGray),
            )
            .into(),
        },
        Line::from(""),
    ];
    for row in &app.graph_rows {
        let commit = &app.graph_commits[row.commit_index];
        let selected = row.commit_index == app.graph_selected;
        let anchored = app.graph_anchor == Some(row.commit_index);
        let mut spans: Vec<Span> = Vec::new();
        spans.push(if anchored {
            Span::styled("◉ ", bold_fg(Color::Yellow))
        } else {
            Span::raw("  ")
        });
        // Each lane keeps its own color down the graph, like `git log
        // --graph` branch coloring, so branches are easy to trace.
        const LANE_COLORS: [Color; 4] = [Color::Cyan, Color::Green, Color::Yellow, Color::Blue];
        for (col, cell) in row.lanes.iter().enumerate() {
            let lane_color = LANE_COLORS[col % LANE_COLORS.len()];
            let (symbol, style) = match cell {
                crate::git::GraphLaneCell::Commit => ("● ", bold_fg(lane_color)),
                crate::git::GraphLaneCell::Merge => ("◆ ", bold_fg(lane_color)),
                crate::git::GraphLaneCell::Lane => ("│ ", Style::default().fg(lane_color)),
                crate::git::GraphLaneCell::Empty => ("  ", Style::default()),
            };
            spans.push(Span::styled(symbol.to_string(), style));
        }
        spans.push(Span::styled(
            commit.info.short_id.clone(),
            bold_fg(Color::Cyan),
        ));
        let subject_style = if commit.info.parents.len() > 1 {
            bold_fg(Color::White)
        } else {
            Style::default().fg(Color::Gray)
        };
        spans.push(Span::styled(
            format!(" {}", commit.info.subject),
            subject_style,
        ));
        if commit.is_head || !commit.decorations.is_empty() {
            spans.push(Span::styled(" (", Style::default().fg(Color::DarkGray)));
            let mut first = true;
            if commit.is_head {
                spans.push(Span::styled("HEAD", bold_fg(Color::Yellow)));
                first = false;
            }
            for decoration in &commit.decorations {
                if !first {
                    spans.push(Span::styled(", ", Style::default().fg(Color::DarkGray)));
                }
                first = false;
                let color = if decoration.contains('/') {
                    Color::Blue
                } else {
                    Color::Cyan
                };
                spans.push(Span::styled(decoration.clone(), bold_fg(color)));
            }
            spans.push(Span::styled(")", Style::default().fg(Color::DarkGray)));
        }
        let mut line = Line::from(spans);
        if selected {
            line = line.style(Style::default().bg(Color::DarkGray));
        }
        lines.push(line);
    }
    let scroll = app.graph_scroll.min(u16::MAX as usize) as u16;
    let widget = Paragraph::new(lines).scroll((scroll, 0)).block(block);
    frame.render_widget(widget, area);
}

fn setting_rows() -> [(&'static str, &'static str, Color); SETTINGS_ROWS] {
    // (label key, description key, accent color); the icon comes from
    // `setting_icon(row, app.config.icon_style)`.
    [
        ("settings.language", "settings.desc.language", Color::Cyan),
        (
            "settings.show_remote_branches",
            "settings.desc.show_remote_branches",
            Color::Green,
        ),
        (
            "settings.ask_before_push",
            "settings.desc.ask_before_push",
            Color::Blue,
        ),
        (
            "settings.pull_blocked",
            "settings.desc.pull_blocked",
            Color::Yellow,
        ),
        (
            "settings.icon_style",
            "settings.desc.icon_style",
            Color::Cyan,
        ),
        ("settings.log_mode", "settings.desc.log_mode", Color::White),
    ]
}

fn setting_value_style(app: &App, row: usize) -> Style {
    match row {
        0 => bold_fg(Color::Cyan),
        1 => bold_fg(if app.config.show_remote_branches {
            Color::Green
        } else {
            Color::Red
        }),
        2 => bold_fg(if app.config.ask_before_push {
            Color::Green
        } else {
            Color::Red
        }),
        3 => bold_fg(match app.config.pull_blocked {
            crate::config::PullBlocked::Ask => Color::Yellow,
            crate::config::PullBlocked::Skip => Color::Blue,
            crate::config::PullBlocked::Rebase => Color::Cyan,
        }),
        4 => bold_fg(Color::Cyan),
        _ => bold_fg(Color::White),
    }
}

fn render_settings(frame: &mut Frame, app: &App, area: Rect) {
    // The settings list gets more width than the details pane so long
    // labels/values are not clipped on an 80-column terminal.
    let (first, second) = split_panes(area, 9, 3, 2);
    let rows = setting_rows();

    let items: Vec<ListItem> = rows
        .iter()
        .enumerate()
        .map(|(i, (key, _, color))| {
            ListItem::new(Line::from(vec![
                Span::styled(
                    format!("{} ", setting_icon(i, app.config.icon_style)),
                    bold_fg(*color),
                ),
                Span::styled(
                    format!("{}: ", app.t(key)),
                    Style::default().fg(Color::Gray),
                ),
                Span::styled(app.setting_value(i), setting_value_style(app, i)),
            ]))
        })
        .collect();
    let list = List::new(items)
        .block(tab_block(app, Tab::Settings))
        .highlight_style(
            Style::default()
                .bg(Color::DarkGray)
                .add_modifier(Modifier::BOLD),
        )
        .highlight_symbol(selection_symbol(app.config.icon_style));
    frame.render_stateful_widget(
        list,
        first,
        &mut ratatui::widgets::ListState::default().with_selected(Some(app.settings_index)),
    );

    let (label_key, desc_key, color) = rows[app.settings_index];
    let details = Paragraph::new(vec![
        Line::from(Span::styled(
            app.t(label_key).to_string(),
            bold_fg(Color::White),
        )),
        Line::from(Span::styled(
            app.setting_value(app.settings_index),
            setting_value_style(app, app.settings_index),
        )),
        Line::from(""),
        Span::styled(
            app.t(desc_key).to_string(),
            Style::default().fg(Color::Gray),
        )
        .into(),
        Line::from(""),
        Span::styled(
            app.t("settings.hint").to_string(),
            Style::default().fg(Color::Yellow),
        )
        .into(),
    ])
    .wrap(Wrap { trim: true })
    .block(panel(
        Line::from(vec![
            Span::styled(
                format!("{} ", details_icon(app.config.icon_style)),
                bold_fg(color),
            ),
            Span::styled(app.t("settings.details").to_string(), bold_fg(color)),
        ]),
        color,
    ));
    frame.render_widget(details, second);
}

fn render_log(frame: &mut Frame, app: &App, area: Rect) {
    let last = app.log.len().saturating_sub(1);
    let lines: Vec<Line> = if app.log.is_empty() {
        vec![Line::from(Span::styled(
            app.t("log.empty").to_string(),
            dim(),
        ))]
    } else {
        app.log
            .iter()
            .enumerate()
            .map(|(i, entry)| {
                let is_error = entry.contains("Failed")
                    || entry.contains("thất bại")
                    || entry.contains("失敗");
                let style = if is_error {
                    Style::default().fg(Color::Red)
                } else if i == last {
                    Style::default().fg(Color::White)
                } else {
                    Style::default().fg(Color::Gray)
                };
                Line::from(vec![
                    Span::styled(
                        format!("{} ", log_bullet(app.config.icon_style)),
                        bold_fg(Color::Green),
                    ),
                    Span::styled(entry.clone(), style),
                ])
            })
            .collect()
    };
    // Follow mode sticks to the newest line (terminal-style) until the
    // user scrolls up; Clear mode always shows from the manual scroll.
    let inner_h = (area.height.saturating_sub(2) as usize).max(1);
    let max_scroll = lines.len().saturating_sub(inner_h);
    let effective_scroll = if app.config.log_mode == crate::config::LogMode::Follow && app.log_stuck
    {
        max_scroll
    } else {
        app.log_scroll.min(max_scroll)
    };
    let widget = Paragraph::new(lines)
        .wrap(Wrap { trim: false })
        .scroll((effective_scroll.min(u16::MAX as usize) as u16, 0))
        .block(tab_block(app, Tab::Log));
    frame.render_widget(widget, area);
}

fn popup_area(area: Rect, height: u16) -> Rect {
    let vertical = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Fill(1),
            Constraint::Length(height.min(area.height)),
            Constraint::Fill(1),
        ])
        .split(area);
    // Narrow terminals get a wider popup so list rows/dialog text fit.
    let margins = if area.width < 60 { 5 } else { 15 };
    let horizontal = Layout::default()
        .direction(Direction::Horizontal)
        .constraints([
            Constraint::Percentage(margins),
            Constraint::Percentage(100 - 2 * margins),
            Constraint::Percentage(margins),
        ])
        .split(vertical[1]);
    horizontal[1]
}

fn render_pull_dialog(frame: &mut Frame, app: &App, area: Rect, block: &crate::app::PullBlock) {
    let rect = popup_area(area, 11);
    frame.render_widget(Clear, rect);
    let branch_text = match &block.remote_spec {
        Some(spec) => format!("{} ({spec})", block.branch),
        None => block.branch.clone(),
    };
    let choice = |key: &str, label: &str| {
        Line::from(vec![
            Span::styled(format!("{key} "), bold_fg(Color::Yellow)),
            Span::styled(label.to_string(), Style::default().fg(Color::White)),
        ])
    };
    let lines = vec![
        Line::from(vec![
            Span::styled(
                format!("{}: ", app.t("push.branch")),
                Style::default().fg(Color::Gray),
            ),
            Span::styled(branch_text, bold_fg(Color::Cyan)),
        ]),
        Span::styled(
            app.t(block.reason.key()).to_string(),
            Style::default().fg(Color::Yellow),
        )
        .into(),
        Span::styled(block.detail.clone(), Style::default().fg(Color::DarkGray)).into(),
        Line::from(""),
        choice("1", app.t("settings.pull.skip")),
        choice("2", app.t("settings.pull.rebase")),
        choice("3", app.t("pull.manual")),
        Line::from(vec![
            Span::styled("✕ ", bold_fg(Color::Red)),
            Span::styled(
                app.t("common.cancel").to_string(),
                Style::default().fg(Color::Gray),
            ),
        ]),
    ];
    let widget = Paragraph::new(lines).wrap(Wrap { trim: true }).block(panel(
        Line::from(vec![
            Span::styled("! ", bold_fg(Color::Red)),
            Span::styled(app.t("pull.title").to_string(), bold_fg(Color::Red)),
        ]),
        Color::Red,
    ));
    frame.render_widget(widget, rect);
}

fn render_push_dialog(frame: &mut Frame, app: &App, area: Rect, new_branch: &str) {
    let rect = popup_area(area, 6);
    frame.render_widget(Clear, rect);
    let lines = vec![
        Line::from(vec![
            Span::styled(
                format!("{}: ", app.t("push.branch")),
                Style::default().fg(Color::Gray),
            ),
            Span::styled(new_branch.to_string(), bold_fg(Color::Green)),
        ]),
        Line::from(""),
        Span::styled(
            app.t("push.hint").to_string(),
            Style::default().fg(Color::Gray),
        )
        .into(),
    ];
    let widget = Paragraph::new(lines).wrap(Wrap { trim: true }).block(panel(
        Line::from(vec![
            Span::styled(
                format!("{} ", setting_icon(2, app.config.icon_style)),
                bold_fg(Color::Green),
            ),
            Span::styled(app.t("push.title").to_string(), bold_fg(Color::Green)),
        ]),
        Color::Green,
    ));
    frame.render_widget(widget, rect);
}

fn dialog_choice(key: &str, label: &str, color: Color) -> Line<'static> {
    Line::from(vec![
        Span::styled(format!("{key} "), bold_fg(color)),
        Span::styled(label.to_string(), Style::default().fg(Color::White)),
    ])
}

fn render_conflict_dialog(
    frame: &mut Frame,
    app: &App,
    area: Rect,
    conflict: &crate::app::ConflictState,
) {
    let rect = popup_area(area, 14);
    frame.render_widget(Clear, rect);
    let mut lines = vec![Line::from(vec![
        Span::styled(
            format!("{} ", conflict.commit.short_id),
            bold_fg(Color::Cyan),
        ),
        Span::styled(
            conflict.commit.subject.clone(),
            Style::default().fg(Color::White),
        ),
    ])];
    for file in &conflict.files {
        lines.push(Span::styled(format!("  ✕ {file}"), Style::default().fg(Color::Red)).into());
    }
    lines.push(Line::from(""));
    lines.push(dialog_choice("1", app.t("conflict.theirs"), Color::Cyan));
    lines.push(dialog_choice("2", app.t("conflict.ours"), Color::Green));
    lines.push(dialog_choice("3", app.t("conflict.skip"), Color::Yellow));
    lines.push(dialog_choice("4", app.t("conflict.abort"), Color::Red));
    lines.push(dialog_choice("5", app.t("pull.manual"), Color::Blue));
    lines.push(dialog_choice("6", app.t("conflict.ai_fix"), Color::Yellow));
    let widget = Paragraph::new(lines).wrap(Wrap { trim: true }).block(panel(
        Line::from(vec![
            Span::styled("! ", bold_fg(Color::Red)),
            Span::styled(app.t("conflict.title").to_string(), bold_fg(Color::Red)),
        ]),
        Color::Red,
    ));
    frame.render_widget(widget, rect);
}

fn render_abort_dialog(frame: &mut Frame, app: &App, area: Rect, op: &crate::app::OperationState) {
    let rect = popup_area(area, 6);
    frame.render_widget(Clear, rect);
    let lines = vec![
        Line::from(vec![
            Span::styled(
                format!("{}: ", app.t("push.branch")),
                Style::default().fg(Color::Gray),
            ),
            Span::styled(op.new_branch.clone(), bold_fg(Color::Red)),
        ]),
        Line::from(""),
        Span::styled(
            app.t("conflict.abort_hint").to_string(),
            Style::default().fg(Color::Gray),
        )
        .into(),
    ];
    let widget = Paragraph::new(lines).wrap(Wrap { trim: true }).block(panel(
        Line::from(vec![
            Span::styled("! ", bold_fg(Color::Red)),
            Span::styled(
                app.t("conflict.abort_title").to_string(),
                bold_fg(Color::Red),
            ),
        ]),
        Color::Red,
    ));
    frame.render_widget(widget, rect);
}

fn render_resume_dialog(frame: &mut Frame, app: &App, area: Rect, op: &crate::app::OperationState) {
    let rect = popup_area(area, 8);
    frame.render_widget(Clear, rect);
    let lines = vec![
        Line::from(vec![
            Span::styled(
                format!("{}: ", app.t("push.branch")),
                Style::default().fg(Color::Gray),
            ),
            Span::styled(op.new_branch.clone(), bold_fg(Color::Cyan)),
        ]),
        Line::from(vec![
            Span::styled(
                format!("{}: ", app.t("cherry.based_on")),
                Style::default().fg(Color::Gray),
            ),
            Span::styled(op.base_branch.clone(), bold_fg(Color::Green)),
        ]),
        Line::from(vec![
            Span::styled(
                format!("{}: ", app.t("cherry.items")),
                Style::default().fg(Color::Gray),
            ),
            Span::styled(
                format!("{} / {}", op.index + 1, op.steps.len()),
                Style::default().fg(Color::White),
            ),
        ]),
        Line::from(""),
        Span::styled(
            app.t("resume.hint").to_string(),
            Style::default().fg(Color::Gray),
        )
        .into(),
    ];
    let widget = Paragraph::new(lines).wrap(Wrap { trim: true }).block(panel(
        Line::from(vec![
            Span::styled("↻ ", bold_fg(Color::Cyan)),
            Span::styled(app.t("resume.title").to_string(), bold_fg(Color::Cyan)),
        ]),
        Color::Cyan,
    ));
    frame.render_widget(widget, rect);
}

fn picker_popup_rect(app: &App, body: Rect) -> Rect {
    let count = app.branch_picker_entries().len();
    let height = ((count + 4).min(15) as u16).max(5).min(body.height.max(5));
    popup_area(body, height)
}

fn render_branch_picker(frame: &mut Frame, app: &App, area: Rect) {
    let Some(picker) = &app.branch_picker else {
        return;
    };
    let rect = picker_popup_rect(app, area);
    frame.render_widget(Clear, rect);
    let title = Line::from(vec![
        Span::styled(
            format!("{} ", branch_icon(app.config.icon_style)),
            bold_fg(Color::Cyan),
        ),
        Span::styled(app.t("picker.title").to_string(), bold_fg(Color::Cyan)),
    ]);
    frame.render_widget(Paragraph::new("").block(panel(title, Color::Cyan)), rect);
    let inner = Rect::new(
        rect.x + 1,
        rect.y + 1,
        rect.width.saturating_sub(2),
        rect.height.saturating_sub(2),
    );
    let chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(1),
            Constraint::Min(0),
            Constraint::Length(1),
        ])
        .split(inner);

    let query_line = Line::from(vec![
        Span::styled("› ", bold_fg(Color::Yellow)),
        Span::styled(picker.query.clone(), Style::default().fg(Color::White)),
        Span::styled("▌", bold_fg(Color::Cyan)),
    ]);
    frame.render_widget(Paragraph::new(query_line), chunks[0]);

    let entries = app.branch_picker_entries();
    if entries.is_empty() {
        frame.render_widget(
            Paragraph::new(Span::styled(app.t("picker.no_match").to_string(), dim())),
            chunks[1],
        );
    } else {
        let current = match picker.target {
            crate::app::BranchTarget::Source => app.effective_source_branch(),
            crate::app::BranchTarget::Base => app.effective_base_branch(),
            crate::app::BranchTarget::NewBranch => app.config.last_new_branch.clone(),
        };
        let items: Vec<ListItem> = entries
            .iter()
            .map(|entry| match entry {
                crate::app::PickerEntry::CreateNew(name) => ListItem::new(Line::from(vec![
                    Span::styled(
                        format!(
                            "{} ",
                            branch_role_icon(BranchRole::New, app.config.icon_style)
                        ),
                        bold_fg(Color::Yellow),
                    ),
                    Span::styled(
                        app.t("picker.create_branch").replace("{name}", name),
                        bold_fg(Color::Yellow),
                    ),
                ])),
                crate::app::PickerEntry::Branch(branch) => {
                    let (icon, icon_color) = if branch.remote {
                        ("☁ ".to_string(), Color::Yellow)
                    } else {
                        (
                            format!("{} ", branch_icon(app.config.icon_style)),
                            Color::Cyan,
                        )
                    };
                    let mut spans = vec![
                        Span::styled(icon, bold_fg(icon_color)),
                        Span::styled(branch.name.clone(), bold_fg(Color::White)),
                        Span::styled(
                            format!(" @{}", branch.tip_short),
                            Style::default().fg(Color::DarkGray),
                        ),
                    ];
                    if let Some(upstream) = &branch.upstream {
                        spans.push(Span::styled(
                            format!(" ({upstream})"),
                            Style::default().fg(Color::DarkGray),
                        ));
                    }
                    if current.as_deref() == Some(branch.name.as_str()) {
                        spans.push(Span::styled(" ●", bold_fg(Color::Green)));
                    }
                    ListItem::new(Line::from(spans))
                }
            })
            .collect();
        let selected = picker.selected.min(entries.len() - 1);
        let list = List::new(items)
            .highlight_style(
                Style::default()
                    .bg(Color::DarkGray)
                    .add_modifier(Modifier::BOLD),
            )
            .highlight_symbol(selection_symbol(app.config.icon_style));
        frame.render_stateful_widget(
            list,
            chunks[1],
            &mut ratatui::widgets::ListState::default().with_selected(Some(selected)),
        );
    }

    frame.render_widget(
        Paragraph::new(Span::styled(app.t("picker.hint").to_string(), dim())),
        chunks[2],
    );
}

fn commit_popup_rect(app: &App, body: Rect) -> Rect {
    let count = app.commit_picker_options().len();
    let has_context = app
        .commit_picker
        .as_ref()
        .is_some_and(|p| p.target == crate::app::CommitTarget::To)
        && app.pending_from_id().is_some();
    let height = ((count + 4 + usize::from(has_context)).min(16) as u16)
        .max(5)
        .min(body.height.max(5));
    popup_area(body, height)
}

fn render_commit_picker(frame: &mut Frame, app: &App, area: Rect) {
    let Some(picker) = &app.commit_picker else {
        return;
    };
    let rect = commit_popup_rect(app, area);
    frame.render_widget(Clear, rect);
    let title = Line::from(vec![
        Span::styled(
            format!("{} ", tab_icon(Tab::Graph, app.config.icon_style)),
            bold_fg(Color::Blue),
        ),
        Span::styled(
            app.t(match picker.target {
                crate::app::CommitTarget::From => "picker.from_title",
                crate::app::CommitTarget::To => "picker.to_title",
                crate::app::CommitTarget::Merge => "picker.commit_title",
            })
            .to_string(),
            bold_fg(Color::Blue),
        ),
    ]);
    frame.render_widget(Paragraph::new("").block(panel(title, Color::Blue)), rect);
    let inner = Rect::new(
        rect.x + 1,
        rect.y + 1,
        rect.width.saturating_sub(2),
        rect.height.saturating_sub(2),
    );
    // When choosing the To endpoint, the already-chosen From commit is
    // shown as a context line so the range being built is visible.
    let from_context: Option<String> = if picker.target == crate::app::CommitTarget::To {
        app.pending_from_id().map(|from_id| {
            let found = app.graph_commits.iter().find(|c| c.info.id == from_id);
            let short: String = from_id.chars().take(7).collect();
            let subject = found.map(|c| c.info.subject.clone()).unwrap_or_default();
            app.t("picker.from_chosen")
                .replace("{from}", &short)
                .replace("{subject}", &subject)
                .trim_end()
                .to_string()
        })
    } else {
        None
    };
    let has_context = from_context.is_some();
    let mut constraints = Vec::new();
    if has_context {
        constraints.push(Constraint::Length(1));
    }
    constraints.push(Constraint::Length(1));
    constraints.push(Constraint::Min(0));
    constraints.push(Constraint::Length(1));
    let chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints(constraints)
        .split(inner);
    let query_i = if has_context { 1 } else { 0 };
    let list_i = query_i + 1;
    let hint_i = list_i + 1;
    if let Some(context) = &from_context {
        frame.render_widget(
            Paragraph::new(Span::styled(context.clone(), bold_fg(Color::Cyan))),
            chunks[0],
        );
    }
    let query_line = Line::from(vec![
        Span::styled("› ", bold_fg(Color::Yellow)),
        Span::styled(picker.query.clone(), Style::default().fg(Color::White)),
        Span::styled("▌", bold_fg(Color::Cyan)),
    ]);
    frame.render_widget(Paragraph::new(query_line), chunks[query_i]);

    let options = app.commit_picker_options();
    if options.is_empty() {
        frame.render_widget(
            Paragraph::new(Span::styled(app.t("picker.no_match").to_string(), dim())),
            chunks[list_i],
        );
    } else {
        let items: Vec<ListItem> = options
            .iter()
            .map(|commit| {
                let (symbol, color) = if commit.info.parents.len() > 1 {
                    ("◆ ", Color::Blue)
                } else {
                    ("● ", Color::Cyan)
                };
                let mut spans = vec![
                    Span::styled(symbol.to_string(), bold_fg(color)),
                    Span::styled(commit.info.short_id.clone(), bold_fg(Color::Cyan)),
                    Span::styled(
                        format!(" {}", commit.info.subject),
                        Style::default().fg(Color::White),
                    ),
                ];
                let mut decorations: Vec<String> = Vec::new();
                if commit.is_head {
                    decorations.push("HEAD".to_string());
                }
                decorations.extend(commit.decorations.iter().cloned());
                if !decorations.is_empty() {
                    spans.push(Span::styled(
                        format!(" ({})", decorations.join(", ")),
                        bold_fg(Color::Blue),
                    ));
                }
                ListItem::new(Line::from(spans))
            })
            .collect();
        let selected = picker.selected.min(options.len() - 1);
        let list = List::new(items)
            .highlight_style(
                Style::default()
                    .bg(Color::DarkGray)
                    .add_modifier(Modifier::BOLD),
            )
            .highlight_symbol(selection_symbol(app.config.icon_style));
        frame.render_stateful_widget(
            list,
            chunks[list_i],
            &mut ratatui::widgets::ListState::default().with_selected(Some(selected)),
        );
    }

    frame.render_widget(
        Paragraph::new(Span::styled(app.t("picker.hint").to_string(), dim())),
        chunks[hint_i],
    );
}

/// Estimated wrapped line count of `lines` at inner width `width`.
fn est_wrapped_lines(lines: &[Line], width: usize) -> usize {
    let width = width.max(1);
    lines
        .iter()
        .map(|line| {
            let w: usize = line
                .spans
                .iter()
                .map(|s| UnicodeWidthStr::width(s.content.as_ref()))
                .sum();
            w.div_ceil(width).max(1)
        })
        .sum()
}

fn popup_inner_width(area: Rect) -> usize {
    let popup_w = if area.width < 60 {
        (area.width as usize * 90) / 100
    } else {
        (area.width as usize * 70) / 100
    };
    popup_w.saturating_sub(2).max(10)
}

fn render_progress_popup(frame: &mut Frame, app: &App, area: Rect) {
    // Accumulating log: every completed step stays on its own line; the
    // in-flight step is appended at the bottom. Nothing is replaced.
    let mut texts: Vec<String> = app.progress_lines.clone();
    let current = app.progress_text();
    if texts.last() != Some(&current) {
        texts.push(current);
    }
    let last_index = texts.len() - 1;
    let lines: Vec<Line> = texts
        .into_iter()
        .enumerate()
        .map(|(i, text)| {
            let style = if i == last_index {
                bold_fg(Color::White)
            } else {
                Style::default().fg(Color::Gray)
            };
            Line::from(Span::styled(text, style))
        })
        .collect();
    let est = est_wrapped_lines(&lines, popup_inner_width(area));
    let height = ((est + 2) as u16).clamp(6, 15).min(area.height.max(6));
    let rect = popup_area(area, height);
    frame.render_widget(Clear, rect);
    let inner_h = (height.saturating_sub(2)) as usize;
    let scroll = est.saturating_sub(inner_h);
    let widget = Paragraph::new(lines)
        .wrap(Wrap { trim: true })
        .scroll((scroll.min(u16::MAX as usize) as u16, 0))
        .block(panel(
            Line::from(vec![
                Span::styled("▶ ", bold_fg(Color::Cyan)),
                Span::styled(app.t("progress.title").to_string(), bold_fg(Color::Cyan)),
            ]),
            Color::Cyan,
        ));
    frame.render_widget(widget, rect);
}

fn render_ai_fix_dialog(
    frame: &mut Frame,
    app: &App,
    area: Rect,
    _op: &crate::app::OperationState,
) {
    let rect = popup_area(area, 9);
    frame.render_widget(Clear, rect);
    let lines = vec![
        Span::styled(
            format!("✓ {}", app.t("log.ai_prompt_copied")),
            bold_fg(Color::Green),
        )
        .into(),
        Span::styled(
            app.t("ai.instructions").to_string(),
            Style::default().fg(Color::Gray),
        )
        .into(),
        Line::from(""),
        dialog_choice("Enter", app.t("ai.done"), Color::Green),
        dialog_choice("Esc", app.t("common.cancel"), Color::Gray),
    ];
    let widget = Paragraph::new(lines).wrap(Wrap { trim: true }).block(panel(
        Line::from(vec![
            Span::styled("✦ ", bold_fg(Color::Yellow)),
            Span::styled(app.t("ai.title").to_string(), bold_fg(Color::Yellow)),
        ]),
        Color::Yellow,
    ));
    frame.render_widget(widget, rect);
}

fn render_error_popup(frame: &mut Frame, app: &App, area: Rect) {
    let Some(text) = &app.error_popup else {
        return;
    };
    // Estimate wrapped height from the same width rule popup_area uses.
    let popup_width = if area.width < 60 {
        (area.width as usize * 90) / 100
    } else {
        (area.width as usize * 70) / 100
    };
    let inner_w = popup_width.saturating_sub(2).max(10);
    let est_lines: usize = text
        .lines()
        .map(|l| UnicodeWidthStr::width(l).div_ceil(inner_w).max(1))
        .sum();
    let height = ((est_lines + 2) as u16)
        .clamp(6, 15)
        .min(area.height.max(6));
    let rect = popup_area(area, height);
    frame.render_widget(Clear, rect);
    let widget = Paragraph::new(text.clone())
        .wrap(Wrap { trim: true })
        .block(panel(
            Line::from(vec![
                Span::styled("! ", bold_fg(Color::Red)),
                Span::styled(app.t("error.title").to_string(), bold_fg(Color::Red)),
            ]),
            Color::Red,
        ));
    frame.render_widget(widget, rect);
}

fn render_done_report(
    frame: &mut Frame,
    app: &App,
    area: Rect,
    report: &crate::app::ExecutionReport,
) {
    let summary = app
        .t("progress.report_pick")
        .replace("{picked}", &report.picked.to_string())
        .replace("{markers}", &report.markers.to_string())
        .replace("{new}", &report.new_branch)
        .replace("{base}", &report.base_branch);
    // The report keeps the whole accumulated progress log, then the
    // summary and dismiss choices below it.
    let mut lines: Vec<Line> = app
        .progress_lines
        .iter()
        .map(|text| Line::from(Span::styled(text.clone(), Style::default().fg(Color::Gray))))
        .collect();
    lines.push(
        Span::styled(
            format!("✓ {}: {}", app.t("log.execute_done"), report.new_branch),
            bold_fg(Color::Green),
        )
        .into(),
    );
    lines.push(Span::styled(summary, Style::default().fg(Color::White)).into());
    lines.push(Line::from(""));
    lines.push(dialog_choice(
        "Enter",
        app.t("progress.dismiss_hint"),
        Color::Green,
    ));
    lines.push(dialog_choice("Esc", app.t("common.cancel"), Color::Gray));
    let est = est_wrapped_lines(&lines, popup_inner_width(area));
    let height = ((est + 2) as u16).clamp(7, 15).min(area.height.max(7));
    let rect = popup_area(area, height);
    frame.render_widget(Clear, rect);
    let inner_h = (height.saturating_sub(2)) as usize;
    let scroll = est.saturating_sub(inner_h);
    let widget = Paragraph::new(lines)
        .wrap(Wrap { trim: true })
        .scroll((scroll.min(u16::MAX as usize) as u16, 0))
        .block(panel(
            Line::from(vec![
                Span::styled("✓ ", bold_fg(Color::Green)),
                Span::styled(
                    app.t("progress.done_title").to_string(),
                    bold_fg(Color::Green),
                ),
            ]),
            Color::Green,
        ));
    frame.render_widget(widget, rect);
}

fn render_about(frame: &mut Frame, app: &App, area: Rect) {
    let version = app
        .t("about.version")
        .replace("{version}", env!("CARGO_PKG_VERSION"));
    let quote = app.t("about.quote").to_string();
    let quote_line = if let Some(start) = quote.find('*') {
        if let Some(end_rel) = quote[start + 1..].find('*') {
            let end = start + 1 + end_rel;
            Line::from(vec![
                Span::styled(
                    quote[..start].to_string(),
                    Style::default()
                        .fg(Color::Gray)
                        .add_modifier(Modifier::ITALIC),
                ),
                Span::styled(
                    quote[start + 1..end].to_string(),
                    Style::default()
                        .fg(Color::White)
                        .add_modifier(Modifier::ITALIC),
                ),
                Span::styled(
                    quote[end + 1..].to_string(),
                    Style::default()
                        .fg(Color::Gray)
                        .add_modifier(Modifier::ITALIC),
                ),
            ])
        } else {
            Line::from(Span::styled(
                quote,
                Style::default()
                    .fg(Color::Gray)
                    .add_modifier(Modifier::ITALIC),
            ))
        }
    } else {
        Line::from(Span::styled(
            quote,
            Style::default()
                .fg(Color::Gray)
                .add_modifier(Modifier::ITALIC),
        ))
    };
    let label =
        |text: &str| Span::styled(format!("{text}: "), Style::default().fg(Color::DarkGray));
    let lines = vec![
        Line::from(Span::styled(
            app.t("app.title").to_string(),
            bold_fg(Color::White),
        )),
        Line::from(Span::styled(version, Style::default().fg(Color::DarkGray))),
        Span::styled(
            app.t("about.tagline").to_string(),
            Style::default().fg(Color::White),
        )
        .into(),
        Line::from(""),
        Line::from(vec![
            label(app.t("about.author_label")),
            Span::styled("Tachibana Shin", bold_fg(Color::White)),
            Span::styled(" <tachibshin@duck.com>", bold_fg(Color::Cyan)),
        ]),
        Line::from(vec![
            label(app.t("about.license_label")),
            Span::styled("AGNU GPL v3", bold_fg(Color::Yellow)),
        ]),
        Line::from(vec![label(app.t("about.github_label"))]),
        Line::from(Span::styled(
            "https://github.com/yuuki-kagura/gpk-tui",
            Style::default()
                .fg(Color::Cyan)
                .add_modifier(Modifier::UNDERLINED),
        )),
        Line::from(Span::styled(
            "https://github.com/tachibana-shin/gpk-tui",
            Style::default()
                .fg(Color::Cyan)
                .add_modifier(Modifier::UNDERLINED),
        )),
        Line::from(""),
        quote_line,
        Span::styled(app.t("about.stack").to_string(), dim()).into(),
    ];
    let block = tab_block(app, Tab::About);
    let inner = block.inner(area);
    frame.render_widget(block, area);
    if let Some(info) = &app.update_info {
        // The update banner is pinned to the panel's bottom inner row so
        // it stays clickable regardless of wrapping above it.
        let chunks = Layout::default()
            .direction(Direction::Vertical)
            .constraints([Constraint::Min(0), Constraint::Length(1)])
            .split(inner);
        frame.render_widget(Paragraph::new(lines).wrap(Wrap { trim: true }), chunks[0]);
        let banner = app
            .t("about.update_available")
            .replace("{version}", &info.version);
        frame.render_widget(
            Paragraph::new(Line::from(Span::styled(
                banner,
                bold_fg(Color::Yellow).bg(Color::DarkGray),
            ))),
            chunks[1],
        );
    } else {
        frame.render_widget(Paragraph::new(lines).wrap(Wrap { trim: true }), inner);
    }
}

/// Rect of the update popup inside the body `area` (about 3/4 height).
pub fn update_popup_rect(area: Rect) -> Rect {
    let height = ((area.height as u32 * 3 / 4) as u16)
        .max(5)
        .min(area.height.max(5));
    popup_area(area, height)
}

/// Button rects (Update, Cancel) along the popup's bottom inner row.
pub fn update_button_rects(popup: Rect) -> (Rect, Rect) {
    let row = Rect::new(
        popup.x + 1,
        popup.y + popup.height.saturating_sub(2),
        popup.width.saturating_sub(2),
        1,
    );
    let halves = Layout::default()
        .direction(Direction::Horizontal)
        .constraints([Constraint::Percentage(50), Constraint::Percentage(50)])
        .split(row);
    (halves[0], halves[1])
}

fn render_update_popup(frame: &mut Frame, app: &App, area: Rect) {
    let Some(info) = &app.update_info else {
        return;
    };
    let rect = update_popup_rect(area);
    frame.render_widget(Clear, rect);
    let title = Line::from(vec![
        Span::styled("⬆ ", bold_fg(Color::Yellow)),
        Span::styled(
            format!("{} v{}", app.t("update.title"), info.version),
            bold_fg(Color::Yellow),
        ),
    ]);
    frame.render_widget(Paragraph::new("").block(panel(title, Color::Yellow)), rect);
    let inner = Rect::new(
        rect.x + 1,
        rect.y + 1,
        rect.width.saturating_sub(2),
        rect.height.saturating_sub(2),
    );
    let chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(1),
            Constraint::Min(0),
            Constraint::Length(1),
            Constraint::Length(1),
        ])
        .split(inner);
    let version_line = app
        .t("update.version_line")
        .replace("{version}", &info.version)
        .replace("{current}", env!("CARGO_PKG_VERSION"));
    frame.render_widget(
        Paragraph::new(Span::styled(version_line, bold_fg(Color::White))),
        chunks[0],
    );
    let body = if info.body.trim().is_empty() {
        info.url.clone()
    } else {
        info.body.clone()
    };
    let lines = markdown_preview(&body);
    let scroll = app.update_scroll.min(u16::MAX as usize) as u16;
    frame.render_widget(
        Paragraph::new(lines)
            .wrap(Wrap { trim: false })
            .scroll((scroll, 0)),
        chunks[1],
    );
    let (update_rect, cancel_rect) = update_button_rects(rect);
    let mut button = |label: String, focused: bool, rect: Rect| {
        let style = if focused {
            bold_fg(Color::Black).bg(Color::Yellow)
        } else {
            Style::default().fg(Color::Gray)
        };
        frame.render_widget(
            Paragraph::new(Line::from(Span::styled(format!("[ {label} ]"), style)))
                .alignment(Alignment::Center),
            rect,
        );
    };
    let update_label = if app.update_downloading {
        app.t("update.downloading").to_string()
    } else {
        app.t("update.button_update").to_string()
    };
    button(update_label, app.update_focus_update, update_rect);
    button(
        app.t("common.cancel").to_string(),
        !app.update_focus_update,
        cancel_rect,
    );
    let hint: Line = if app.update_downloading {
        Span::styled(
            app.t("update.downloading").to_string(),
            bold_fg(Color::Cyan),
        )
        .into()
    } else if let Some(err) = &app.update_error {
        Span::styled(err.clone(), bold_fg(Color::Red)).into()
    } else {
        Span::styled(app.t("update.scroll_hint").to_string(), dim()).into()
    };
    frame.render_widget(Paragraph::new(hint), chunks[3]);
}

/// Render a small subset of Markdown (headings, bold/italic/code, links,
/// lists, quotes, rules, fenced code) as styled terminal lines. Used for
/// the release-notes preview in the update popup.
pub fn markdown_preview(text: &str) -> Vec<Line<'static>> {
    fn inline(s: &str, base: Style) -> Vec<Span<'static>> {
        let mut spans = Vec::new();
        let mut rest = s;
        while !rest.is_empty() {
            let candidates = [
                rest.find("**").map(|p| (p, "**")),
                rest.find('`').map(|p| (p, "`")),
                rest.find('*').map(|p| (p, "*")),
                rest.find('[').map(|p| (p, "[")),
            ];
            let Some((pos, marker)) = candidates.into_iter().flatten().min_by_key(|(p, _)| *p)
            else {
                spans.push(Span::styled(rest.to_string(), base));
                break;
            };
            if pos > 0 {
                spans.push(Span::styled(rest[..pos].to_string(), base));
            }
            let after = &rest[pos + marker.len()..];
            match marker {
                "**" => match after.find("**") {
                    Some(end) => {
                        spans.push(Span::styled(
                            after[..end].to_string(),
                            base.add_modifier(Modifier::BOLD),
                        ));
                        rest = &after[end + 2..];
                    }
                    None => {
                        spans.push(Span::styled(rest[pos..].to_string(), base));
                        break;
                    }
                },
                "*" => match after.find('*') {
                    Some(end) => {
                        spans.push(Span::styled(
                            after[..end].to_string(),
                            base.add_modifier(Modifier::ITALIC),
                        ));
                        rest = &after[end + 1..];
                    }
                    None => {
                        spans.push(Span::styled(rest[pos..].to_string(), base));
                        break;
                    }
                },
                "`" => match after.find('`') {
                    Some(end) => {
                        spans.push(Span::styled(
                            after[..end].to_string(),
                            Style::default().fg(Color::Yellow),
                        ));
                        rest = &after[end + 1..];
                    }
                    None => {
                        spans.push(Span::styled(rest[pos..].to_string(), base));
                        break;
                    }
                },
                "[" => {
                    let link = after.find("](").and_then(|label_end| {
                        let url_start = label_end + 2;
                        after[url_start..]
                            .find(')')
                            .map(|url_len| (label_end, url_start + url_len))
                    });
                    match link {
                        Some((label_end, url_end)) => {
                            spans.push(Span::styled(
                                after[..label_end].to_string(),
                                Style::default()
                                    .fg(Color::Cyan)
                                    .add_modifier(Modifier::UNDERLINED),
                            ));
                            rest = &after[url_end + 1..];
                        }
                        None => {
                            spans.push(Span::styled(rest[pos..].to_string(), base));
                            break;
                        }
                    }
                }
                _ => unreachable!(),
            }
        }
        spans
    }

    let plain = Style::default().fg(Color::White);
    let mut lines = Vec::new();
    let mut in_code = false;
    for raw in text.lines() {
        let trimmed = raw.trim();
        if trimmed.starts_with("```") {
            in_code = !in_code;
            continue;
        }
        if in_code {
            lines.push(Line::from(Span::styled(
                raw.to_string(),
                Style::default().fg(Color::Yellow),
            )));
            continue;
        }
        if trimmed.is_empty() {
            lines.push(Line::from(""));
            continue;
        }
        if trimmed.len() >= 3 && trimmed.chars().all(|c| matches!(c, '-' | '_' | '=')) {
            lines.push(Line::from(Span::styled("─".repeat(40), dim())));
            continue;
        }
        let hashes = raw.trim_start().chars().take_while(|c| *c == '#').count();
        if hashes > 0 && raw.trim_start().starts_with('#') {
            let text = raw.trim_start()[hashes..].trim();
            let style = if hashes <= 2 {
                bold_fg(Color::White)
            } else {
                bold_fg(Color::Cyan)
            };
            lines.push(Line::from(inline(text, style)));
            continue;
        }
        let body = raw.trim_start();
        if let Some(rest) = body.strip_prefix("- [ ] ") {
            let mut spans = vec![Span::styled("☐ ", plain)];
            spans.extend(inline(rest, plain));
            lines.push(Line::from(spans));
        } else if let Some(rest) = body
            .strip_prefix("- [x] ")
            .or_else(|| body.strip_prefix("- [X] "))
        {
            let mut spans = vec![Span::styled("☑ ", bold_fg(Color::Green))];
            spans.extend(inline(rest, plain));
            lines.push(Line::from(spans));
        } else if let Some(rest) = body.strip_prefix("- ").or_else(|| body.strip_prefix("* ")) {
            let mut spans = vec![Span::styled("• ", bold_fg(Color::Cyan))];
            spans.extend(inline(rest, plain));
            lines.push(Line::from(spans));
        } else if let Some(rest) = body.strip_prefix("> ") {
            let mut spans = vec![Span::styled(
                "│ ",
                Style::default()
                    .fg(Color::DarkGray)
                    .add_modifier(Modifier::ITALIC),
            )];
            spans.extend(inline(rest, Style::default().fg(Color::Gray)));
            lines.push(Line::from(spans));
        } else {
            lines.push(Line::from(inline(raw, plain)));
        }
    }
    lines
}

fn render_footer(frame: &mut Frame, app: &App, area: Rect) {
    // While a prompt is active, the single footer line becomes the input.
    if let Some(kind) = app.prompt {
        let line = Line::from(vec![
            Span::styled(
                format!("{} ", footer_icon(app.config.icon_style)),
                Style::default()
                    .fg(Color::Yellow)
                    .add_modifier(Modifier::BOLD),
            ),
            Span::styled(
                format!("{}: ", app.t(kind.label_key())),
                bold_fg(Color::Cyan),
            ),
            Span::styled(
                app.input_buffer.clone(),
                Style::default()
                    .fg(Color::White)
                    .bg(Color::DarkGray)
                    .add_modifier(Modifier::BOLD),
            ),
            Span::styled("▌", bold_fg(Color::Cyan)),
        ]);
        frame.render_widget(Paragraph::new(line), area);
        return;
    }
    // One plain line, no border/background: the hints should not waste rows.
    let line = Line::from(vec![
        Span::styled(
            format!("{} ", footer_icon(app.config.icon_style)),
            Style::default()
                .fg(Color::Yellow)
                .add_modifier(Modifier::BOLD),
        ),
        Span::styled(
            truncate_width(
                app.t("footer.hints"),
                (area.width as usize).saturating_sub(2),
            ),
            Style::default().fg(Color::DarkGray),
        ),
    ]);
    frame.render_widget(Paragraph::new(line), area);
}

/// Header strip (tabs row) within the full frame `area`.
fn header_area(area: Rect) -> Rect {
    Rect::new(area.x, area.y, area.width, 3.min(area.height))
}

/// Body area between header and the one-line footer.
fn body_area(area: Rect) -> Rect {
    Rect::new(
        area.x,
        area.y + 3,
        area.width,
        area.height.saturating_sub(4),
    )
}

/// Clickable rect of each tab title, mirroring the `Tabs` widget layout:
/// titles start after the border + one space and are separated by the
/// divider plus the widget's default spacing.
fn tab_rects(app: &App, header: Rect) -> Vec<(Tab, Rect)> {
    const DIVIDER: &str = " │ ";
    let separator = UnicodeWidthStr::width(DIVIDER) + 2;
    let mut x = header.x + 2;
    let mut rects = Vec::new();
    for tab in Tab::ALL {
        let w = (UnicodeWidthStr::width(tab_icon(tab, app.config.icon_style))
            + 1
            + UnicodeWidthStr::width(app.t(tab.title_key()))) as u16;
        rects.push((tab, Rect::new(x, header.y + 1, w, 1)));
        x += w + separator as u16;
    }
    rects
}

/// Rect of the Settings list pane within `body`.
fn settings_list_rect(body: Rect) -> Rect {
    split_panes(body, 9, 3, 2).0
}

/// Handle a mouse event against the layout of the last rendered frame.
///
/// - Click a tab title to switch tabs.
/// - In Settings, click a row to select it; click the selected row again
///   to advance its value (equivalent to Right/Enter).
/// - On the Cherry-pick tab, click a branch row to open its prompt.
/// - Mouse wheel moves the Settings selection, and scrolls the Log/preview.
pub fn handle_mouse(app: &mut App, ev: MouseEvent, area: Rect) {
    let header = header_area(area);
    let body = body_area(area);
    if app.error_popup.is_some() {
        if ev.kind == MouseEventKind::Down(MouseButton::Left) {
            app.error_popup = None;
        }
        return;
    }
    if app.stage == crate::app::ExecStage::DoneReport
        && ev.kind == MouseEventKind::Down(MouseButton::Left)
    {
        app.dismiss_done_report();
        return;
    }
    if app.update_popup_open {
        match ev.kind {
            MouseEventKind::Down(MouseButton::Left) => {
                let popup = update_popup_rect(body);
                let inside = ev.column >= popup.x
                    && ev.column < popup.x + popup.width
                    && ev.row >= popup.y
                    && ev.row < popup.y + popup.height;
                if !inside {
                    app.close_update_popup();
                    return;
                }
                let (update_rect, cancel_rect) = update_button_rects(popup);
                let in_rect =
                    |r: Rect| ev.column >= r.x && ev.column < r.x + r.width && ev.row == r.y;
                if in_rect(update_rect) {
                    app.activate_update_button(true);
                } else if in_rect(cancel_rect) {
                    app.activate_update_button(false);
                }
            }
            MouseEventKind::ScrollDown => app.scroll_update(3),
            MouseEventKind::ScrollUp => app.scroll_update(-3),
            _ => {}
        }
        return;
    }
    if app.branch_picker.is_some() {
        match ev.kind {
            MouseEventKind::Down(MouseButton::Left) => {
                let rect = picker_popup_rect(app, body);
                let inside = ev.column >= rect.x
                    && ev.column < rect.x + rect.width
                    && ev.row >= rect.y
                    && ev.row < rect.y + rect.height;
                if !inside {
                    app.cancel_branch_picker();
                    return;
                }
                let first_row = rect.y + 2;
                if ev.row >= first_row && ev.row < rect.y + rect.height.saturating_sub(1) {
                    let index = (ev.row - first_row) as usize;
                    let count = app.branch_picker_entries().len();
                    if index < count {
                        // Single click on a suggestion chooses it.
                        if let Some(picker) = &mut app.branch_picker {
                            picker.selected = index;
                        }
                        app.confirm_branch_picker();
                    }
                }
            }
            MouseEventKind::ScrollDown => app.move_branch_picker(true),
            MouseEventKind::ScrollUp => app.move_branch_picker(false),
            _ => {}
        }
        return;
    }
    if app.commit_picker.is_some() {
        match ev.kind {
            MouseEventKind::Down(MouseButton::Left) => {
                let rect = commit_popup_rect(app, body);
                let inside = ev.column >= rect.x
                    && ev.column < rect.x + rect.width
                    && ev.row >= rect.y
                    && ev.row < rect.y + rect.height;
                if !inside {
                    app.cancel_commit_picker();
                    return;
                }
                let has_context = app
                    .commit_picker
                    .as_ref()
                    .is_some_and(|p| p.target == crate::app::CommitTarget::To)
                    && app.pending_from_id().is_some();
                let first_row = rect.y + if has_context { 3 } else { 2 };
                if ev.row >= first_row && ev.row < rect.y + rect.height.saturating_sub(1) {
                    let index = (ev.row - first_row) as usize;
                    let count = app.commit_picker_options().len();
                    if index < count {
                        if let Some(picker) = &mut app.commit_picker {
                            picker.selected = index;
                        }
                        app.confirm_commit_picker();
                    }
                }
            }
            MouseEventKind::ScrollDown => app.move_commit_picker(true),
            MouseEventKind::ScrollUp => app.move_commit_picker(false),
            _ => {}
        }
        return;
    }
    match ev.kind {
        MouseEventKind::Down(MouseButton::Left) => {
            if ev.row >= header.y && ev.row < header.y + header.height {
                for (tab, rect) in tab_rects(app, header) {
                    if ev.column >= rect.x && ev.column < rect.x + rect.width && ev.row == rect.y {
                        app.tab = tab;
                        return;
                    }
                }
            }
            if app.tab == Tab::CherryPick && app.stage == crate::app::ExecStage::Idle {
                // Execute button pinned to the items panel's bottom row.
                let items_rect =
                    split_panes(body, cherry_stacked_branches_height(body.width), 1, 1).1;
                let button_row = items_rect.y + items_rect.height.saturating_sub(2);
                // Empty-list action rows sit directly above the button.
                if app.items.is_empty()
                    && ev.column > items_rect.x
                    && ev.column < items_rect.x + items_rect.width.saturating_sub(1)
                {
                    if ev.row + 2 == button_row {
                        app.start_commit_picker(crate::app::CommitTarget::From);
                        return;
                    }
                    if ev.row + 1 == button_row {
                        app.start_commit_picker(crate::app::CommitTarget::Merge);
                        return;
                    }
                }
                if ev.row == button_row
                    && ev.column > items_rect.x
                    && ev.column < items_rect.x + items_rect.width.saturating_sub(1)
                {
                    app.execute();
                    return;
                }
            }
            if app.tab == Tab::CherryPick {
                let branches =
                    split_panes(body, cherry_stacked_branches_height(body.width), 1, 1).0;
                let inside = ev.column >= branches.x
                    && ev.column < branches.x + branches.width
                    && ev.row > branches.y
                    && ev.row < branches.y + branches.height;
                if inside {
                    match ev.row - branches.y - 1 {
                        0 => {
                            app.start_branch_picker(crate::app::BranchTarget::Source);
                            return;
                        }
                        1 => {
                            app.start_branch_picker(crate::app::BranchTarget::Base);
                            return;
                        }
                        2 => {
                            app.start_branch_picker(crate::app::BranchTarget::NewBranch);
                            return;
                        }
                        _ => {}
                    }
                }
            }
            if app.tab == Tab::Graph {
                // Rows sit below the border, hint line, and blank line.
                let first_row = body.y + 3;
                let inside = ev.column > body.x
                    && ev.column < body.x + body.width.saturating_sub(1)
                    && ev.row >= first_row
                    && ev.row < body.y + body.height.saturating_sub(1);
                if inside {
                    let index = app.graph_scroll + (ev.row - first_row) as usize;
                    if index < app.graph_commits.len() {
                        app.graph_selected = index;
                        app.ensure_graph_visible();
                    }
                    return;
                }
            }
            if app.tab == Tab::About && app.update_info.is_some() {
                // Banner pinned to the panel's bottom inner row.
                let banner_row = body.y + body.height.saturating_sub(2);
                if ev.row == banner_row
                    && ev.column > body.x
                    && ev.column < body.x + body.width.saturating_sub(1)
                {
                    app.open_update_popup();
                    return;
                }
            }
            if app.tab == Tab::Settings {
                let list = settings_list_rect(body);
                let inside = ev.column >= list.x
                    && ev.column < list.x + list.width
                    && ev.row > list.y
                    && ev.row < list.y + list.height;
                if inside {
                    let row = (ev.row - list.y - 1) as usize;
                    if row < SETTINGS_ROWS {
                        if row == app.settings_index {
                            app.activate_selected_setting();
                        } else {
                            app.settings_index = row;
                        }
                    }
                }
            }
        }
        MouseEventKind::ScrollDown => match app.tab {
            Tab::Settings => app.move_setting_selection(true),
            Tab::Log => app.scroll_log(3),
            Tab::CherryPick => {
                let inner_h = body.height.saturating_sub(2) as usize;
                let max = app.preview_line_count().saturating_sub(inner_h);
                app.preview_scroll = (app.preview_scroll + 3).min(max);
            }
            Tab::Graph => app.move_graph_selection(true, 3),
            Tab::About => {}
        },
        MouseEventKind::ScrollUp => match app.tab {
            Tab::Settings => app.move_setting_selection(false),
            Tab::Log => app.scroll_log(-3),
            Tab::CherryPick => {
                app.preview_scroll = app.preview_scroll.saturating_sub(3);
            }
            Tab::Graph => app.move_graph_selection(false, 3),
            Tab::About => {}
        },
        _ => {}
    }
}

/// Split a template on `{token}` placeholders and style each substituted
/// value differently from the surrounding prose (bold white), so key names
/// in the flow explanation stand out by color and weight.
pub fn styled_template<'a>(
    template: &str,
    replacements: &[(&str, String, Style)],
) -> Vec<Span<'a>> {
    let prose = Style::default()
        .fg(Color::White)
        .add_modifier(Modifier::BOLD);
    let mut spans = Vec::new();
    let mut rest = template;
    loop {
        // Find the earliest-occurring placeholder in the remaining text.
        let mut best: Option<(usize, usize, &str, &String, Style)> = None;
        for (token, value, style) in replacements {
            if let Some(pos) = rest.find(token)
                && best.as_ref().is_none_or(|(p, _, _, _, _)| pos < *p)
            {
                best = Some((pos, token.len(), token, value, *style));
            }
        }
        let Some((pos, token_len, _token, value, style)) = best else {
            if !rest.is_empty() {
                spans.push(Span::styled(rest.to_string(), prose));
            }
            break;
        };
        if pos > 0 {
            spans.push(Span::styled(rest[..pos].to_string(), prose));
        }
        spans.push(Span::styled(value.clone(), style));
        rest = &rest[pos + token_len..];
    }
    spans
}

/// Height of the branches pane when panes stack vertically. Only at very
/// narrow widths (<32) do the branch rows (label + tip + suggested marker)
/// wrap enough to need the extra room; taller panes would starve the
/// preview below them on short terminals.
fn cherry_stacked_branches_height(width: u16) -> u16 {
    if width < 32 { 10 } else { 7 }
}

/// Truncate `s` to at most `max` terminal cells, ending with an ellipsis
/// when truncated.
pub fn truncate_width(s: &str, max: usize) -> String {
    if UnicodeWidthStr::width(s) <= max {
        return s.to_string();
    }
    if max == 0 {
        return String::new();
    }
    let mut out = String::new();
    let mut used = 0;
    for c in s.chars() {
        // Control chars have no char width (None) but count as 1 cell in
        // UnicodeWidthStr::width; match that so the result never exceeds
        // `max` (found by the text_style fuzz target).
        let w = UnicodeWidthChar::width(c).unwrap_or(1);
        if used + w + 1 > max {
            break;
        }
        out.push(c);
        used += w;
    }
    out.push('…');
    out
}

/// Split `area` into two flex panes: side-by-side on wide terminals,
/// stacked (with the second pane getting the leftover height) otherwise.
fn split_panes(area: Rect, stacked_first_height: u16, first_w: u16, second_w: u16) -> (Rect, Rect) {
    if area.width >= WIDE {
        let chunks = Layout::default()
            .direction(Direction::Horizontal)
            .constraints([Constraint::Fill(first_w), Constraint::Fill(second_w)])
            .split(area);
        (chunks[0], chunks[1])
    } else {
        let chunks = Layout::default()
            .direction(Direction::Vertical)
            .constraints([
                Constraint::Length(stacked_first_height.min(area.height)),
                Constraint::Min(0),
            ])
            .split(area);
        (chunks[0], chunks[1])
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::ProjectConfig;
    use ratatui::Terminal;
    use ratatui::backend::TestBackend;
    use ratatui::buffer::Buffer;

    fn render_buffer(app: &App, width: u16, height: u16) -> Buffer {
        let backend = TestBackend::new(width, height);
        let mut terminal = Terminal::new(backend).unwrap();
        terminal.draw(|f| render(f, app)).unwrap();
        terminal.backend().buffer().clone()
    }

    fn render_to_string(app: &App) -> String {
        render_buffer(app, 80, 24)
            .content
            .iter()
            .map(|cell| cell.symbol())
            .collect()
    }

    #[test]
    fn renders_cherry_pick_tab_by_default() {
        let mut app = App::new(ProjectConfig::default(), None);
        app.status_message = Some("Cherry-pick completed on branch: wf".to_string());
        let text = render_to_string(&app);
        assert!(
            text.contains("Cherry-pick completed on branch: wf"),
            "status line missing:\n{text}"
        );
        assert!(text.contains("Cherry-pick"), "tab title missing:\n{text}");
        assert!(text.contains("Source branch"), "label missing:\n{text}");
        assert!(text.contains("(not set)"), "unset value missing:\n{text}");
        assert!(
            text.contains("Press f to add a commit range"),
            "add-range instruction missing:\n{text}"
        );
        assert!(
            text.contains("Execute (Enter)"),
            "execute button missing:\n{text}"
        );
        assert!(
            text.contains("will be created"),
            "flow explanation missing:\n{text}"
        );
        assert!(
            text.contains("listed below from source"),
            "flow explanation source missing:\n{text}"
        );
        assert!(text.contains("⎇"), "unicode branch icon missing:\n{text}");
        // Each branch role has its own glyph: source ↓, base ⌂, new ✚.
        assert!(text.contains("↓"), "source role icon missing:\n{text}");
        assert!(text.contains("[s]"), "source key hint missing:\n{text}");
        assert!(text.contains("[b]"), "base key hint missing:\n{text}");
        assert!(text.contains("[n]"), "new branch key hint missing:\n{text}");
        assert!(text.contains("⌂"), "base role icon missing:\n{text}");
        assert!(text.contains("✚"), "new-branch role icon missing:\n{text}");
        assert!(
            !text.contains("🍒"),
            "emoji should not be the default:\n{text}"
        );
    }

    #[test]
    fn emoji_icon_style_shows_emoji_icons() {
        let mut app = App::new(ProjectConfig::default(), None);
        app.config.icon_style = crate::config::IconStyle::Emoji;
        let text = render_to_string(&app);
        assert!(text.contains("🍒"), "emoji cherry icon missing:\n{text}");
        assert!(text.contains("📥"), "emoji source icon missing:\n{text}");
        assert!(text.contains("🏠"), "emoji base icon missing:\n{text}");
        assert!(
            text.contains("✨"),
            "emoji new-branch icon missing:\n{text}"
        );
    }

    #[test]
    fn mouse_click_execute_button_row_triggers_execute() {
        let fx = crate::git::test_fixture::build();
        let mut app = App::new(ProjectConfig::default(), None);
        app.attach_repo(crate::git::Repo::open(&fx.dir).expect("open fixture"));
        app.config.base_branch = Some("staging".to_string());
        app.config.pull_blocked = crate::config::PullBlocked::Skip;
        app.config.last_new_branch = Some("feature/click-exec".to_string());
        app.items = vec![crate::git::ItemSpec::Merge {
            commit: fx.merge.clone(),
            include_marker: true,
        }];
        app.rebuild_preview();
        let area = Rect::new(0, 0, 80, 24);
        let items_rect = split_panes(
            body_area(area),
            cherry_stacked_branches_height(body_area(area).width),
            1,
            1,
        )
        .1;
        let button_row = items_rect.y + items_rect.height - 2;
        handle_mouse(
            &mut app,
            mouse(
                MouseEventKind::Down(MouseButton::Left),
                items_rect.x + 5,
                button_row,
            ),
            area,
        );
        // The click only starts execution (tick-driven); the branch is
        // created once the loop drives the steps.
        assert_eq!(app.stage, crate::app::ExecStage::Pulling);
        app.drive_execution();
        assert_eq!(app.stage, crate::app::ExecStage::PushPrompt);
        assert!(
            app.repo
                .clone()
                .expect("repo")
                .branch_exists("feature/click-exec")
                .expect("branch lookup")
        );
        app.handle_key(crossterm::event::KeyEvent::new(
            crossterm::event::KeyCode::Char('n'),
            crossterm::event::KeyModifiers::NONE,
        ));
        app.repo = None;
        let _ = std::fs::remove_dir_all(&fx.dir);
    }

    #[test]
    fn mouse_click_commit_picker_row_adds_merge_item() {
        let fx = crate::git::test_fixture::build();
        let mut app = App::new(ProjectConfig::default(), None);
        app.attach_repo(crate::git::Repo::open(&fx.dir).expect("open fixture"));
        app.start_commit_picker(crate::app::CommitTarget::Merge);
        let area = Rect::new(0, 0, 80, 24);
        let rect = commit_popup_rect(&app, body_area(area));
        handle_mouse(
            &mut app,
            mouse(
                MouseEventKind::Down(MouseButton::Left),
                rect.x + 2,
                rect.y + 2,
            ),
            area,
        );
        assert_eq!(
            app.items,
            vec![crate::git::ItemSpec::Merge {
                commit: fx.merge.clone(),
                include_marker: true,
            }]
        );
        // Todo chaining reopened the Merge picker for the next entry.
        assert_eq!(
            app.commit_picker.as_ref().expect("chained picker").target,
            crate::app::CommitTarget::Merge
        );
        app.repo = None;
        let _ = std::fs::remove_dir_all(&fx.dir);
    }

    #[test]
    fn mouse_click_action_range_row_opens_from_picker() {
        let mut app = App::new(ProjectConfig::default(), None);
        let area = Rect::new(0, 0, 80, 24);
        let items_rect = split_panes(
            body_area(area),
            cherry_stacked_branches_height(body_area(area).width),
            1,
            1,
        )
        .1;
        let button_row = items_rect.y + items_rect.height - 2;
        handle_mouse(
            &mut app,
            mouse(
                MouseEventKind::Down(MouseButton::Left),
                items_rect.x + 5,
                button_row - 2,
            ),
            area,
        );
        assert_eq!(
            app.commit_picker.as_ref().expect("from picker").target,
            crate::app::CommitTarget::From
        );
    }

    #[test]
    fn renders_settings_tab_with_current_values() {
        let mut app = App::new(ProjectConfig::default(), None);
        app.tab = Tab::Settings;
        let text = render_to_string(&app);
        assert!(text.contains("Settings"), "settings title missing:\n{text}");
        assert!(text.contains("Language"), "language row missing:\n{text}");
        assert!(text.contains("English"), "language value missing:\n{text}");
        assert!(
            text.contains("Ask every time"),
            "pull value missing:\n{text}"
        );
        assert!(text.contains("Details"), "details panel missing:\n{text}");
        assert!(
            text.contains("Icon style"),
            "icon style row missing:\n{text}"
        );
        assert!(
            text.contains("Unicode"),
            "icon style value missing:\n{text}"
        );
    }

    #[test]
    fn renders_vietnamese_after_language_switch() {
        let mut app = App::new(ProjectConfig::default(), None);
        app.config.language = crate::i18n::Lang::Vi;
        app.tab = Tab::Settings;
        let text = render_to_string(&app);
        assert!(text.contains("Cài đặt"), "vi settings missing:\n{text}");
        assert!(
            text.contains("Ngôn ngữ"),
            "vi language row missing:\n{text}"
        );

        app.config.language = crate::i18n::Lang::Ja;
        let text = render_to_string(&app);
        // Wide CJK cells leave a filler cell between glyphs when flattened;
        // compare with whitespace removed.
        let squashed: String = text.split_whitespace().collect();
        assert!(squashed.contains("設定"), "ja settings missing:\n{text}");
        assert!(
            squashed.contains("言語"),
            "ja language row missing:\n{text}"
        );
    }

    #[test]
    fn accent_colors_are_applied() {
        let app = App::new(ProjectConfig::default(), None);
        let buffer = render_buffer(&app, 80, 24);
        assert!(
            buffer.content.iter().any(|cell| cell.fg == Color::Cyan),
            "expected at least one cyan (cherry-pick accent) cell"
        );
        assert!(
            buffer.content.iter().any(|cell| cell.bg == Color::DarkGray),
            "expected dark-gray footer/tab highlight cells"
        );
        assert!(
            buffer.content.iter().any(|cell| cell.fg == Color::Blue),
            "expected blue (items panel) cells"
        );
        assert!(
            buffer.content.iter().any(|cell| cell.fg == Color::Yellow),
            "expected yellow (new branch) cells"
        );
        assert!(
            !buffer.content.iter().any(|cell| cell.fg == Color::Magenta),
            "magenta was retired from the palette"
        );
    }

    #[test]
    fn narrow_terminal_stacks_panes_without_panicking() {
        let app = App::new(ProjectConfig::default(), None);
        let text = render_buffer(&app, 40, 18)
            .content
            .iter()
            .map(|cell| cell.symbol())
            .collect::<String>();
        assert!(
            text.contains("Source branch"),
            "narrow layout broken:\n{text}"
        );
        assert!(text.contains("Items"), "items pane missing:\n{text}");
        assert!(
            text.contains("New branch"),
            "new branch row missing:\n{text}"
        );
        // Compact header: numbered, truncated titles for all four tabs.
        assert!(text.contains("1."), "tab 1 missing:\n{text}");
        assert!(text.contains("4."), "tab 4 missing:\n{text}");
        assert!(text.contains('…'), "truncation marker missing:\n{text}");
        // Stacked branches pane grows only at very narrow widths.
        assert_eq!(cherry_stacked_branches_height(30), 10);
        assert_eq!(cherry_stacked_branches_height(40), 7);
        assert_eq!(cherry_stacked_branches_height(80), 7);
        assert_eq!(truncate_width("Cherry-pick", 3), "Ch…");
        // Control chars count as one cell each (regression from the
        // text_style fuzz target): output must never exceed `max`.
        assert!(UnicodeWidthStr::width(truncate_width("\u{e}\u{e}", 1).as_str()) <= 1);
    }

    fn mouse(kind: MouseEventKind, column: u16, row: u16) -> MouseEvent {
        MouseEvent {
            kind,
            column,
            row,
            modifiers: crossterm::event::KeyModifiers::NONE,
        }
    }

    #[test]
    fn mouse_clicks_switch_tabs_and_select_settings_rows() {
        let mut app = App::new(ProjectConfig::default(), None);
        let area = Rect::new(0, 0, 80, 24);

        let settings_tab = tab_rects(&app, header_area(area))
            .into_iter()
            .find(|(tab, _)| *tab == Tab::Settings)
            .map(|(_, rect)| rect)
            .expect("settings tab rect");
        handle_mouse(
            &mut app,
            mouse(
                MouseEventKind::Down(MouseButton::Left),
                settings_tab.x,
                settings_tab.y,
            ),
            area,
        );
        assert_eq!(app.tab, Tab::Settings);

        // Third settings row (ask_before_push): first click selects it,
        // second click on the same row advances its value.
        let list = settings_list_rect(body_area(area));
        let row_y = list.y + 1 + 2;
        let click = mouse(MouseEventKind::Down(MouseButton::Left), list.x + 2, row_y);
        handle_mouse(&mut app, click, area);
        assert_eq!(app.settings_index, 2);
        assert!(app.config.ask_before_push);
        handle_mouse(&mut app, click, area);
        assert!(!app.config.ask_before_push);
    }

    #[test]
    fn mouse_wheel_scrolls_log_and_moves_settings_selection() {
        let mut app = App::new(ProjectConfig::default(), None);
        let area = Rect::new(0, 0, 80, 24);
        for i in 0..20 {
            app.push_log(format!("line {i}"));
        }
        app.tab = Tab::Log;
        handle_mouse(&mut app, mouse(MouseEventKind::ScrollDown, 10, 10), area);
        assert_eq!(app.log_scroll, 3);
        handle_mouse(&mut app, mouse(MouseEventKind::ScrollUp, 10, 10), area);
        assert_eq!(app.log_scroll, 0);

        app.tab = Tab::Settings;
        handle_mouse(&mut app, mouse(MouseEventKind::ScrollDown, 10, 10), area);
        assert_eq!(app.settings_index, 1);
        handle_mouse(&mut app, mouse(MouseEventKind::ScrollUp, 10, 10), area);
        assert_eq!(app.settings_index, 0);
    }

    #[test]
    fn renders_all_tabs_at_multiple_sizes() {
        for (w, h) in [(120u16, 30u16), (80, 24), (60, 20), (40, 18)] {
            for tab in Tab::ALL {
                let mut app = App::new(ProjectConfig::default(), None);
                app.tab = tab;
                let text = render_buffer(&app, w, h)
                    .content
                    .iter()
                    .map(|cell| cell.symbol())
                    .collect::<String>();
                assert!(
                    text.contains("GPK-TUI"),
                    "{w}x{h} {:?} header missing:\n{text}",
                    tab
                );
                let marker = match tab {
                    Tab::CherryPick => "Execute (Enter)",
                    Tab::Graph => "No commits",
                    Tab::Settings => "Language",
                    Tab::Log => "GPK-TUI started",
                    Tab::About => "Tachibana Shin",
                };
                assert!(
                    text.contains(marker),
                    "{w}x{h} {:?} marker {marker:?} missing:\n{text}",
                    tab
                );
            }
        }
    }

    #[test]
    fn renders_each_icon_style_tab_icon() {
        for (style, icon) in [
            (crate::config::IconStyle::Unicode, "⎇"),
            (crate::config::IconStyle::Emoji, "🍒"),
            (crate::config::IconStyle::Ascii, "[CP]"),
            (crate::config::IconStyle::NerdFont, "\u{f126}"),
        ] {
            let mut app = App::new(ProjectConfig::default(), None);
            app.config.icon_style = style;
            let text = render_to_string(&app);
            assert!(
                text.contains(icon),
                "icon {icon:?} for {style:?} missing:\n{text}"
            );
        }
    }

    #[test]
    fn renders_log_follow_vs_clear_modes() {
        let mut app = App::new(ProjectConfig::default(), None);
        for i in 0..30 {
            app.push_log(format!("line {i}"));
        }
        app.tab = Tab::Log;
        // Follow (default): newest lines visible, oldest scrolled off.
        let text = render_to_string(&app);
        assert!(text.contains("line 29"), "newest line missing:\n{text}");
        assert!(
            !text.contains("GPK-TUI started"),
            "follow mode should scroll past the first line:\n{text}"
        );
        // Clear mode: manual scroll position (top) is used instead.
        app.config.log_mode = crate::config::LogMode::Clear;
        let text = render_to_string(&app);
        assert!(
            text.contains("GPK-TUI started"),
            "clear mode top missing:\n{text}"
        );
        assert!(
            !text.contains("line 29"),
            "clear mode should start at top:\n{text}"
        );
    }

    #[test]
    fn renders_progress_popup_accumulates_lines() {
        let mut app = App::new(ProjectConfig::default(), None);
        app.progress_lines = vec![
            "Executing cherry-pick: test -> feature/x (based on staging)".to_string(),
            "Updating branch 'test' (1 of 2)".to_string(),
            "Updating branch 'staging' (2 of 2)".to_string(),
        ];
        app.stage = crate::app::ExecStage::Pulling;
        let text = render_to_string(&app);
        for expected in [
            "Executing cherry-pick",
            "Updating branch 'test' (1 of 2)",
            "Updating branch 'staging' (2 of 2)",
            "Preparing…",
        ] {
            assert!(
                text.contains(expected),
                "progress line {expected:?} missing:\n{text}"
            );
        }
    }

    #[test]
    fn renders_done_report_dialog() {
        let mut app = App::new(ProjectConfig::default(), None);
        app.stage = crate::app::ExecStage::DoneReport;
        app.last_report = Some(crate::app::ExecutionReport {
            new_branch: "feature/x".to_string(),
            base_branch: "staging".to_string(),
            picked: 3,
            markers: 1,
        });
        let text = render_to_string(&app);
        assert!(
            text.contains("Execution complete"),
            "done report title missing:\n{text}"
        );
        assert!(
            text.contains("Picked 3 commit(s)"),
            "done report summary missing:\n{text}"
        );
    }

    #[test]
    fn truncate_and_template_survive_generated_inputs() {
        let mut state: u64 = 0x9e37_79b9_7f4a_7c15;
        let mut next = move || {
            state = state
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            (state >> 33) as usize
        };
        let pool: Vec<char> = vec!['a', 'é', '日', '🚀', 'e', '\u{301}', ' ', '{', '}', 'x'];
        for _ in 0..200 {
            let len = next() % 20;
            let s: String = (0..len).map(|_| pool[next() % pool.len()]).collect();
            for max in [0usize, 1, 2, 5, 10] {
                let out = truncate_width(&s, max);
                assert!(
                    UnicodeWidthStr::width(out.as_str()) <= max,
                    "truncate_width({s:?}, {max}) = {out:?} too wide"
                );
                let body = out.strip_suffix('…').unwrap_or(&out);
                assert!(
                    s.starts_with(body),
                    "truncated {out:?} is not a prefix of {s:?}"
                );
            }
        }

        let fragments = [
            "{new}",
            "{base}",
            "{base_tip}",
            "{source}",
            "{unknown}",
            "{",
            "}",
            "{}",
            "abc",
            " ",
            "é",
            "日本",
            "{new",
        ];
        for _ in 0..200 {
            let parts = 1 + next() % 6;
            let template: String = (0..parts)
                .map(|_| fragments[next() % fragments.len()])
                .collect::<Vec<_>>()
                .join("");
            let spans = styled_template(
                &template,
                &[
                    ("{new}", "NN".to_string(), bold_fg(Color::Yellow)),
                    ("{base}", "BB".to_string(), bold_fg(Color::Green)),
                    ("{base_tip}", "TT".to_string(), Style::default()),
                    ("{source}", "SS".to_string(), bold_fg(Color::Cyan)),
                ],
            );
            let joined: String = spans.iter().map(|s| s.content.as_ref()).collect();
            for (token, value) in [
                ("{new}", "NN"),
                ("{base}", "BB"),
                ("{base_tip}", "TT"),
                ("{source}", "SS"),
            ] {
                if template.contains(token) {
                    assert!(joined.contains(value), "template {template:?} lost {value}");
                }
                assert!(
                    !joined.contains(token),
                    "template {template:?} left token {token} in {joined:?}"
                );
            }
        }
    }

    #[test]
    fn renders_about_tab() {
        let mut app = App::new(ProjectConfig::default(), None);
        app.tab = Tab::About;
        let text = render_to_string(&app);
        assert!(text.contains("About"), "about title missing:\n{text}");
        assert!(text.contains("Tachibana Shin"), "author missing:\n{text}");
        assert!(
            text.contains("tachibshin@duck.com"),
            "author email missing:\n{text}"
        );
        assert!(text.contains("AGNU GPL v3"), "license missing:\n{text}");
        assert!(
            text.contains("github.com/yuuki-kagura/gpk-tui"),
            "github link missing:\n{text}"
        );
        assert!(
            text.contains("github.com/tachibana-shin/gpk-tui"),
            "github mirror link missing:\n{text}"
        );
        assert!(
            text.contains("Kage no Jitsuryokusha ni"),
            "quote missing:\n{text}"
        );
    }

    fn dummy_update() -> crate::update::UpdateInfo {
        crate::update::UpdateInfo {
            version: "99.0.0".to_string(),
            tag: "v99.0.0".to_string(),
            body: "# Changes\n\n- shiny **new** thing\n- see [docs](https://example.invalid)\n\n```\ncode line\n```"
                .to_string(),
            url: "https://example.invalid/release".to_string(),
            assets: Vec::new(),
        }
    }

    #[test]
    fn renders_update_dot_banner_and_popup() {
        let mut app = App::new(ProjectConfig::default(), None);
        app.update_info = Some(dummy_update());

        // Tab bar carries the notification dot next to About.
        let text = render_to_string(&app);
        assert!(text.contains("●"), "tab dot missing:\n{text}");

        // About tab shows the new-version banner.
        app.tab = Tab::About;
        let text = render_to_string(&app);
        assert!(text.contains("99.0.0"), "banner version missing:\n{text}");
        assert!(
            text.contains("available")
                || text.contains("phiên bản mới")
                || text.contains("利用可能"),
            "banner text missing:\n{text}"
        );

        // Clicking the pinned bottom banner row opens the popup.
        let area = Rect::new(0, 0, 80, 24);
        let body = body_area(area);
        let banner_row = body.y + body.height.saturating_sub(2);
        handle_mouse(
            &mut app,
            mouse(MouseEventKind::Down(MouseButton::Left), 5, banner_row),
            area,
        );
        assert!(app.update_popup_open);

        // Popup renders the markdown changelog (markup stripped).
        let text = render_to_string(&app);
        assert!(text.contains("Changes"), "popup heading missing:\n{text}");
        assert!(text.contains("shiny"), "popup body missing:\n{text}");
        assert!(text.contains("new"), "popup bold missing:\n{text}");
        assert!(text.contains("code line"), "popup code missing:\n{text}");
        assert!(text.contains("Update"), "update button missing:\n{text}");
        assert!(text.contains("Cancel"), "cancel button missing:\n{text}");

        // Clicking Cancel in the popup closes it.
        let popup = update_popup_rect(body);
        let (_u, cancel) = update_button_rects(popup);
        handle_mouse(
            &mut app,
            mouse(
                MouseEventKind::Down(MouseButton::Left),
                cancel.x + 1,
                cancel.y,
            ),
            area,
        );
        assert!(!app.update_popup_open);
    }

    #[test]
    fn markdown_preview_strips_markup() {
        let lines = markdown_preview("# Title\n\n- item **bold** and `code`\n- [x] done\n> quoted");
        let text: Vec<String> = lines
            .iter()
            .map(|l| l.spans.iter().map(|s| s.content.as_ref()).collect())
            .collect();
        assert!(text[0].contains("Title"));
        assert!(text[2].contains("•"));
        assert!(text[2].contains("bold"));
        assert!(text[2].contains("code"));
        assert!(!text[2].contains("**"));
        assert!(text[3].contains("☑"));
        assert!(text[4].contains("│"));
    }

    #[test]
    fn renders_pull_and_push_dialogs() {
        let mut app = App::new(ProjectConfig::default(), None);
        app.stage = crate::app::ExecStage::PullBlocked;
        app.pull_block = Some(crate::app::PullBlock {
            branch: "staging".to_string(),
            reason: crate::app::PullBlockReason::Diverged,
            detail: "abc1234 -> def5678".to_string(),
            remote_spec: Some("origin/staging".to_string()),
        });
        let text = render_to_string(&app);
        assert!(
            text.contains("Update blocked"),
            "pull dialog missing:\n{text}"
        );
        assert!(text.contains("staging"), "branch missing:\n{text}");
        assert!(
            text.contains("Manual (suspend"),
            "manual choice missing:\n{text}"
        );

        app.pull_block = None;
        app.stage = crate::app::ExecStage::PushPrompt;
        app.push_new_branch = Some("feature/x".to_string());
        let text = render_to_string(&app);
        assert!(
            text.contains("Push new branch?"),
            "push dialog missing:\n{text}"
        );
        assert!(text.contains("feature/x"), "push branch missing:\n{text}");
    }

    #[test]
    fn renders_conflict_and_resume_dialogs() {
        let mut app = App::new(ProjectConfig::default(), None);
        let commit = crate::git::CommitInfo {
            id: "0123456789abcdef0123456789abcdef01234567".to_string(),
            short_id: "0123456".to_string(),
            subject: "a".to_string(),
            parents: vec![],
        };
        app.operation = Some(crate::app::OperationState {
            version: 1,
            new_branch: "feature/conflict".to_string(),
            base_branch: "staging".to_string(),
            original_branch: "main".to_string(),
            source_branch: Some("test".to_string()),
            steps: vec![crate::app::ExecStep::Pick {
                commit: commit.clone(),
            }],
            index: 0,
            conflict: Some(crate::app::ConflictState {
                commit,
                files: vec!["a.txt".to_string()],
            }),
            progress_lines: vec![],
        });
        app.stage = crate::app::ExecStage::Conflict;
        let text = render_to_string(&app);
        assert!(
            text.contains("Cherry-pick conflict"),
            "conflict dialog missing:\n{text}"
        );
        assert!(text.contains("a.txt"), "conflict file missing:\n{text}");
        assert!(
            text.contains("Take the picked commit's version"),
            "theirs choice missing:\n{text}"
        );
        assert!(
            text.contains("Let AI fix it"),
            "ai fix choice missing:\n{text}"
        );

        app.stage = crate::app::ExecStage::AiFixWait;
        let text = render_to_string(&app);
        assert!(
            text.contains("Done — check and continue"),
            "ai done choice missing:\n{text}"
        );

        app.stage = crate::app::ExecStage::ResumePrompt;
        let text = render_to_string(&app);
        assert!(
            text.contains("Resume unfinished operation?"),
            "resume dialog missing:\n{text}"
        );
        assert!(
            text.contains("feature/conflict"),
            "resume branch missing:\n{text}"
        );
    }

    #[test]
    fn renders_graph_tab_from_repo_fixture() {
        let fx = crate::git::test_fixture::build();
        let mut app = App::new(ProjectConfig::default(), None);
        app.attach_repo(crate::git::Repo::open(&fx.dir).expect("open fixture"));
        app.tab = Tab::Graph;
        let text = render_to_string(&app);
        assert!(
            text.contains("staging-only"),
            "graph missing commit:\n{text}"
        );
        assert!(
            text.contains("Merge branch 'temp' into 'test' (test)"),
            "merge decoration missing:\n{text}"
        );
        assert!(
            text.contains("(HEAD, staging)"),
            "HEAD marker missing:\n{text}"
        );
        assert!(text.contains("◆"), "merge lane symbol missing:\n{text}");

        // With an anchor picked, the hint line names the first endpoint.
        app.graph_anchor = Some(0);
        let text = render_to_string(&app);
        assert!(
            text.contains("Picked first endpoint:"),
            "anchor line missing:\n{text}"
        );
        app.repo = None;
        let _ = std::fs::remove_dir_all(&fx.dir);
    }

    #[test]
    fn renders_branch_picker_and_mouse_confirms_selection() {
        let fx = crate::git::test_fixture::build();
        let mut app = App::new(ProjectConfig::default(), None);
        app.attach_repo(crate::git::Repo::open(&fx.dir).expect("open fixture"));
        app.start_branch_picker(crate::app::BranchTarget::Source);
        let text = render_to_string(&app);
        assert!(
            text.contains("Select branch"),
            "picker title missing:\n{text}"
        );
        assert!(text.contains("temp"), "picker option missing:\n{text}");
        assert!(text.contains("Alt+Enter"), "picker hint missing:\n{text}");

        // A single click on an option row chooses it immediately.
        let area = Rect::new(0, 0, 80, 24);
        let rect = picker_popup_rect(&app, body_area(area));
        let first_row = rect.y + 2;
        let click = mouse(
            MouseEventKind::Down(MouseButton::Left),
            rect.x + 2,
            first_row,
        );
        handle_mouse(&mut app, click, area);
        assert!(app.branch_picker.is_none());
        assert_eq!(app.config.source_branch.as_deref(), Some("staging"));

        app.repo = None;
        let _ = std::fs::remove_dir_all(&fx.dir);
    }

    #[test]
    fn renders_commit_picker_from_repo_fixture() {
        let fx = crate::git::test_fixture::build();
        let mut app = App::new(ProjectConfig::default(), None);
        app.attach_repo(crate::git::Repo::open(&fx.dir).expect("open fixture"));
        app.start_commit_picker(crate::app::CommitTarget::Merge);
        let text = render_to_string(&app);
        assert!(
            text.contains("Select commit"),
            "commit picker title missing:\n{text}"
        );
        assert!(
            text.contains("Merge branch 'temp' into 'test'"),
            "commit option missing:\n{text}"
        );

        // From -> To transition: title and context line make the chosen
        // From endpoint visible while picking To.
        app.start_commit_picker(crate::app::CommitTarget::From);
        app.handle_key(crossterm::event::KeyEvent::new(
            crossterm::event::KeyCode::Enter,
            crossterm::event::KeyModifiers::NONE,
        ));
        assert_eq!(
            app.commit_picker.as_ref().expect("to picker").target,
            crate::app::CommitTarget::To
        );
        let text = render_to_string(&app);
        assert!(
            text.contains("Select To commit (inclusive)"),
            "to title missing:\n{text}"
        );
        assert!(text.contains("From:"), "from context missing:\n{text}");

        app.repo = None;
        let _ = std::fs::remove_dir_all(&fx.dir);
    }

    #[test]
    fn mouse_click_new_branch_row_opens_prompt() {
        let mut app = App::new(ProjectConfig::default(), None);
        let area = Rect::new(0, 0, 80, 24);
        // Branches pane: border row at body top (y=3), rows at y=4/5/6;
        // the third row is New branch.
        handle_mouse(
            &mut app,
            mouse(MouseEventKind::Down(MouseButton::Left), 5, 6),
            area,
        );
        assert_eq!(
            app.branch_picker.as_ref().expect("picker").target,
            crate::app::BranchTarget::NewBranch
        );
        for c in "feature/clicked".chars() {
            app.handle_key(crossterm::event::KeyEvent::new(
                crossterm::event::KeyCode::Char(c),
                crossterm::event::KeyModifiers::NONE,
            ));
        }
        app.handle_key(crossterm::event::KeyEvent::new(
            crossterm::event::KeyCode::Enter,
            crossterm::event::KeyModifiers::NONE,
        ));
        assert_eq!(
            app.config.last_new_branch.as_deref(),
            Some("feature/clicked")
        );
    }

    #[test]
    fn renders_preview_items_from_repo_fixture() {
        let fx = crate::git::test_fixture::build();
        let mut app = App::new(ProjectConfig::default(), None);
        app.attach_repo(crate::git::Repo::open(&fx.dir).expect("open fixture"));
        app.items.push(crate::git::ItemSpec::Merge {
            commit: fx.merge.clone(),
            include_marker: true,
        });
        app.rebuild_preview();
        let text = render_buffer(&app, 120, 24)
            .content
            .iter()
            .map(|cell| cell.symbol())
            .collect::<String>();
        // Suggested branches are shown with their tips.
        assert!(text.contains("test @"), "suggested source missing:\n{text}");
        assert!(
            text.contains("(suggested)"),
            "suggested marker missing:\n{text}"
        );
        // Preview group, carried commits, and the merge marker line.
        assert!(
            text.contains("Merge branch 'temp' into 'test'"),
            "marker subject missing:\n{text}"
        );
        assert!(
            text.contains("(3 carried commits)"),
            "marker count missing:\n{text}"
        );
        assert!(
            text.contains("will be created from 'staging'"),
            "flow explanation missing:\n{text}"
        );
        assert!(
            text.contains("source branch 'test'"),
            "flow explanation source missing:\n{text}"
        );
        app.repo = None;
        let _ = std::fs::remove_dir_all(&fx.dir);
    }
}
