use std::collections::HashSet;
use std::fs;
use std::path::PathBuf;
use std::sync::mpsc::{Receiver, TryRecvError};

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use serde::{Deserialize, Serialize};

use crate::config::{IconStyle, LogMode, ProjectConfig, PullBlocked, save as save_config};
use crate::git::{
    BranchInfo, CommitInfo, GraphCommit, GraphRow, ItemSpec, Repo, graph_rows, is_valid_branch_name,
};
use crate::i18n::{Lang, translate};
use crate::update::{self, UpdateInfo};

/// Number of rows in the Settings tab.
pub const SETTINGS_ROWS: usize = 6;

/// Top-level TUI tabs, in display order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tab {
    CherryPick = 0,
    Graph = 1,
    Settings = 2,
    Log = 3,
    About = 4,
}

impl Tab {
    pub const ALL: [Tab; 5] = [
        Tab::CherryPick,
        Tab::Graph,
        Tab::Settings,
        Tab::Log,
        Tab::About,
    ];

    pub fn index(self) -> usize {
        self as usize
    }

    pub fn from_index(index: usize) -> Tab {
        Tab::ALL[index.min(Tab::ALL.len() - 1)]
    }

    pub fn next(self) -> Tab {
        Tab::from_index(self.index().wrapping_add(1) % Tab::ALL.len())
    }

    pub fn prev(self) -> Tab {
        Tab::from_index(self.index().wrapping_add(Tab::ALL.len() - 1) % Tab::ALL.len())
    }

    /// i18n key of this tab's title.
    pub fn title_key(self) -> &'static str {
        match self {
            Tab::CherryPick => "tab.cherry_pick",
            Tab::Graph => "tab.graph",
            Tab::Settings => "tab.settings",
            Tab::Log => "tab.log",
            Tab::About => "tab.about",
        }
    }
}

/// Validate free-typed branch text for the autocomplete raw path: a plain
/// branch name, or a `remote/branch` spec whose branch part is valid.
fn typed_branch_valid(value: &str) -> bool {
    if value.is_empty() {
        return false;
    }
    match value.split_once('/') {
        Some((head, tail)) => {
            !head.is_empty()
                && !head.starts_with('-')
                && !head.contains(' ')
                && is_valid_branch_name(tail)
        }
        None => is_valid_branch_name(value),
    }
}

/// Copy text to the system clipboard via the platform's standard tool
/// (`clip` on Windows, `pbcopy` on macOS, `wl-copy`/`xclip`/`xsel` on Linux).
fn copy_to_clipboard(text: &str) -> Result<(), String> {
    use std::io::Write;
    use std::process::{Command, Stdio};
    let candidates: Vec<(String, Vec<String>)> = {
        #[cfg(windows)]
        {
            vec![("clip".to_string(), Vec::new())]
        }
        #[cfg(target_os = "macos")]
        {
            vec![("pbcopy".to_string(), Vec::new())]
        }
        #[cfg(all(unix, not(target_os = "macos")))]
        {
            let mut v = Vec::new();
            if std::env::var_os("WAYLAND_DISPLAY").is_some() {
                v.push(("wl-copy".to_string(), Vec::new()));
            }
            v.push((
                "xclip".to_string(),
                vec!["-selection".to_string(), "clipboard".to_string()],
            ));
            v.push((
                "xsel".to_string(),
                vec!["--clipboard".to_string(), "--input".to_string()],
            ));
            v
        }
        #[cfg(not(any(windows, unix)))]
        {
            Vec::new()
        }
    };
    let mut last_err = String::from("no clipboard tool available");
    for (cmd, args) in candidates {
        let child = Command::new(&cmd)
            .args(&args)
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn();
        let mut child = match child {
            Ok(child) => child,
            Err(e) => {
                last_err = e.to_string();
                continue;
            }
        };
        if let Some(mut stdin) = child.stdin.take()
            && let Err(e) = stdin.write_all(text.as_bytes())
        {
            last_err = e.to_string();
            continue;
        }
        match child.wait() {
            Ok(status) if status.success() => return Ok(()),
            Ok(status) => last_err = format!("{cmd} exited with {status}"),
            Err(e) => last_err = e.to_string(),
        }
    }
    Err(last_err)
}

/// Split a `remote/branch` spec at the first `/` (branch may contain more).
fn split_remote_spec(spec: &str) -> (&str, &str) {
    match spec.split_once('/') {
        Some((remote, branch)) => (remote, branch),
        None => (spec, spec),
    }
}

/// Build the empty marker commit step for a merge preview marker: the
/// subject is the original merge subject, the body lists every commit the
/// merge carried from its source branch.
fn marker_step(marker: &PreviewMarker) -> ExecStep {
    let subject = if marker.merge.subject.is_empty() {
        format!("Merge {}", marker.merge.short_id)
    } else {
        marker.merge.subject.clone()
    };
    let mut body = format!(
        "Original merge commit: {}\n\nCarried commits:",
        marker.merge.id
    );
    for carried in &marker.carried {
        body.push_str(&format!("\n- {} {}", carried.short_id, carried.subject));
    }
    ExecStep::Marker { subject, body }
}

/// A one-line text prompt shown in the footer while typing. While a prompt
/// is active, printable keys go into the input instead of global shortcuts.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PromptKind {
    PushRemote,
}

impl PromptKind {
    pub fn label_key(self) -> &'static str {
        match self {
            PromptKind::PushRemote => "push.remote",
        }
    }
}

/// Which branch slot the branch selector is choosing for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BranchTarget {
    Source,
    Base,
    NewBranch,
}

/// One row in the branch selector: an existing branch, or the synthetic
/// "create new branch with this typed name" entry (NewBranch target only,
/// shown when the typed query does not exactly match an existing branch).
#[derive(Clone, Debug)]
pub enum PickerEntry {
    CreateNew(String),
    Branch(BranchInfo),
}

/// Open branch-selector popup state: existing local and remote-tracking
/// branches, filtered by the typed query.
#[derive(Clone, Debug)]
pub struct BranchPicker {
    pub target: BranchTarget,
    pub query: String,
    pub selected: usize,
}

/// Which commit slot the commit selector is choosing for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CommitTarget {
    From,
    To,
    Merge,
}

/// Open commit-selector (autocomplete) popup state.
#[derive(Clone, Debug)]
pub struct CommitPicker {
    pub target: CommitTarget,
    pub query: String,
    pub selected: usize,
}

/// Whether a previewed commit will actually be cherry-picked.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PreviewStatus {
    Include,
    Duplicate,
    InBase,
}

#[derive(Clone, Debug)]
pub struct PreviewCommit {
    pub info: CommitInfo,
    pub status: PreviewStatus,
}

/// The empty "Merge ...." commit previewed after a merge item's commits.
#[derive(Clone, Debug)]
pub struct PreviewMarker {
    pub merge: CommitInfo,
    pub carried: Vec<CommitInfo>,
}

/// Stage of the execution state machine driven from `execute()`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ExecStage {
    #[default]
    Idle,
    Pulling,
    PullBlocked,
    ManualPull,
    PushPrompt,
    Conflict,
    ConfirmAbort,
    ManualConflict,
    ResumePrompt,
    AiFixWait,
    DoneReport,
}

/// Why updating a branch from its remote could not proceed normally.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PullBlockReason {
    Dirty,
    Diverged,
    NoUpstream,
    FetchFailed,
    PullFailed,
}

impl PullBlockReason {
    pub fn key(self) -> &'static str {
        match self {
            PullBlockReason::Dirty => "pull.reason.dirty",
            PullBlockReason::Diverged => "pull.reason.diverged",
            PullBlockReason::NoUpstream => "pull.reason.no_upstream",
            PullBlockReason::FetchFailed => "pull.reason.fetch_failed",
            PullBlockReason::PullFailed => "pull.reason.pull_failed",
        }
    }
}

#[derive(Clone, Debug)]
pub struct PullBlock {
    pub branch: String,
    pub reason: PullBlockReason,
    pub detail: String,
    pub remote_spec: Option<String>,
}

/// One executable step of a persisted operation.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum ExecStep {
    Pick { commit: CommitInfo },
    Marker { subject: String, body: String },
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ConflictState {
    pub commit: CommitInfo,
    pub files: Vec<String>,
}

/// Resumable execution state, persisted to `.git/gpk-tui/operation.json`
/// after every step so an interrupted operation (conflict, manual fixing,
/// closed TUI) can be resumed or rolled back later.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct OperationState {
    pub version: u32,
    pub new_branch: String,
    pub base_branch: String,
    pub original_branch: String,
    pub source_branch: Option<String>,
    pub steps: Vec<ExecStep>,
    pub index: usize,
    pub conflict: Option<ConflictState>,
    /// Accumulated progress-popup lines, persisted with the operation so
    /// a resumed run keeps its earlier step history.
    #[serde(default)]
    pub progress_lines: Vec<String>,
}

/// Summary of a finished execution, shown in the completion popup until
/// the user dismisses it.
#[derive(Clone, Debug, PartialEq)]
pub struct ExecutionReport {
    pub new_branch: String,
    pub base_branch: String,
    pub picked: usize,
    pub markers: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ConflictChoice {
    Theirs,
    Ours,
    Skip,
    Abort,
    Manual,
    AiFix,
}

#[derive(Clone, Debug)]
pub struct PreviewGroup {
    pub title: String,
    pub error: Option<String>,
    pub commits: Vec<PreviewCommit>,
    pub marker: Option<PreviewMarker>,
}

/// Application state. Key handling lives here so it can be unit tested
/// without a terminal.
pub struct App {
    pub tab: Tab,
    pub config: ProjectConfig,
    /// Where the per-project config is persisted, if inside a git repo.
    pub config_path: Option<PathBuf>,
    /// Selected row in the Settings tab.
    pub settings_index: usize,
    pub log: Vec<String>,
    /// First visible log line (mouse wheel / arrow keys in the Log tab).
    pub log_scroll: usize,
    /// Follow mode: stick to the newest log line until the user scrolls up.
    pub log_stuck: bool,
    pub should_quit: bool,
    /// Open repository for branch/commit reads, if any.
    pub repo: Option<Repo>,
    /// Branches known at open time (respecting `show_remote_branches`).
    pub branches: Vec<BranchInfo>,
    /// The cherry-pick operation being built, in execution order.
    pub items: Vec<ItemSpec>,
    pub selected_item: usize,
    /// Expanded, classified preview of `items` (rebuilt on every change).
    pub preview: Vec<PreviewGroup>,
    pub preview_note: Option<String>,
    pub preview_scroll: usize,
    /// Active footer text prompt, if any.
    pub prompt: Option<PromptKind>,
    pub input_buffer: String,
    pending_from: Option<String>,
    /// Execution state machine stage (pull -> cherry-pick -> push prompt).
    pub stage: ExecStage,
    pub pull_block: Option<PullBlock>,
    /// Set when the main loop should suspend the TUI for manual fixing.
    pub suspend_requested: bool,
    pull_queue: Vec<String>,
    pull_total: usize,
    pull_fetched: HashSet<String>,
    pull_choice_memory: Option<PullBlocked>,
    pull_auto_suppressed: bool,
    execution_original: Option<String>,
    execution_new_branch: Option<String>,
    pub push_new_branch: Option<String>,
    /// In-flight cherry-pick operation, persisted on every transition.
    pub operation: Option<OperationState>,
    /// Last execution outcome, shown as a status line on the Cherry-pick
    /// tab so feedback is visible without opening the Log tab.
    pub status_message: Option<String>,
    pub status_is_error: bool,
    /// Detailed fatal-error popup text, shown until dismissed.
    pub error_popup: Option<String>,
    /// Summary of the most recently completed execution.
    pub last_report: Option<ExecutionReport>,
    /// Append-only progress lines shown in the execution popup (like a
    /// terminal log: each step adds a line, earlier lines stay).
    pub progress_lines: Vec<String>,
    /// Commits shown in the Graph tab (newest first).
    pub graph_commits: Vec<GraphCommit>,
    pub graph_rows: Vec<GraphRow>,
    pub graph_selected: usize,
    /// First endpoint picked with Enter for a From-To item.
    pub graph_anchor: Option<usize>,
    pub graph_scroll: usize,
    /// Height of the last rendered frame (for scroll visibility math).
    pub last_height: u16,
    /// Open branch selector, if any.
    pub branch_picker: Option<BranchPicker>,
    /// Keyboard-focused branch field on the Cherry-pick tab (Tab cycles
    /// Source -> Base -> New -> back to tab switching).
    pub focused_branch: Option<BranchTarget>,
    /// Open commit selector (autocomplete), if any.
    pub commit_picker: Option<CommitPicker>,
    /// Newer release found by the background update check, if any.
    pub update_info: Option<UpdateInfo>,
    update_receiver: Option<Receiver<Option<UpdateInfo>>>,
    /// Release-notes popup (opened from the About tab) is visible.
    pub update_popup_open: bool,
    /// Which popup button is focused: `true` = Update, `false` = Cancel.
    pub update_focus_update: bool,
    /// Scroll offset of the release-notes preview inside the popup.
    pub update_scroll: usize,
    update_download_receiver: Option<Receiver<Result<PathBuf, String>>>,
    /// An update download is in flight.
    pub update_downloading: bool,
    /// Last update download/install error, shown inside the popup.
    pub update_error: Option<String>,
}

impl App {
    pub fn new(config: ProjectConfig, config_path: Option<PathBuf>) -> App {
        let mut app = App {
            tab: Tab::CherryPick,
            config,
            config_path,
            settings_index: 0,
            log: Vec::new(),
            log_scroll: 0,
            log_stuck: true,
            should_quit: false,
            repo: None,
            branches: Vec::new(),
            items: Vec::new(),
            selected_item: 0,
            preview: Vec::new(),
            preview_note: None,
            preview_scroll: 0,
            prompt: None,
            input_buffer: String::new(),
            pending_from: None,
            stage: ExecStage::Idle,
            pull_block: None,
            suspend_requested: false,
            pull_queue: Vec::new(),
            pull_total: 0,
            pull_fetched: HashSet::new(),
            pull_choice_memory: None,
            pull_auto_suppressed: false,
            execution_original: None,
            execution_new_branch: None,
            push_new_branch: None,
            operation: None,
            status_message: None,
            status_is_error: false,
            error_popup: None,
            last_report: None,
            progress_lines: Vec::new(),
            graph_commits: Vec::new(),
            graph_rows: Vec::new(),
            graph_selected: 0,
            graph_anchor: None,
            graph_scroll: 0,
            last_height: 0,
            branch_picker: None,
            focused_branch: None,
            commit_picker: None,
            update_info: None,
            update_receiver: None,
            update_popup_open: false,
            update_focus_update: true,
            update_scroll: 0,
            update_download_receiver: None,
            update_downloading: false,
            update_error: None,
        };
        let lang = app.config.language;
        // Follow mode restores the persisted log history (last 500 lines)
        // from the previous session, oldest first.
        if app.config.log_mode == LogMode::Follow
            && let Some(path) = app.log_path()
            && let Ok(text) = fs::read_to_string(&path)
        {
            let lines: Vec<String> = text.lines().map(str::to_string).collect();
            let skip = lines.len().saturating_sub(500);
            app.log.extend(lines.into_iter().skip(skip));
        }
        app.push_log(translate(lang, "log.started").to_string());
        if let Some(path) = &app.config_path {
            let path = path.clone();
            app.push_log(format!(
                "{}: {}",
                translate(lang, "log.config_loaded"),
                path.display()
            ));
        }
        app
    }

    pub fn t<'a>(&self, key: &'a str) -> &'a str {
        translate(self.config.language, key)
    }

    /// Attach the background update-check channel (spawned in `main`).
    pub fn set_update_receiver(&mut self, rx: Receiver<Option<UpdateInfo>>) {
        self.update_receiver = Some(rx);
    }

    /// Poll the update-check and download channels without blocking.
    /// Called once per frame by the main loop.
    pub fn poll_background(&mut self) {
        if let Some(rx) = &self.update_receiver {
            match rx.try_recv() {
                Ok(Some(info)) => {
                    let lang = self.config.language;
                    let version = info.version.clone();
                    self.update_info = Some(info);
                    self.update_receiver = None;
                    self.log_status(
                        translate(lang, "log.update_available").replace("{version}", &version),
                        false,
                    );
                }
                Ok(None) | Err(TryRecvError::Disconnected) => {
                    self.update_receiver = None;
                }
                Err(TryRecvError::Empty) => {}
            }
        }
        if let Some(rx) = &self.update_download_receiver {
            match rx.try_recv() {
                Ok(Ok(path)) => {
                    self.update_download_receiver = None;
                    self.update_downloading = false;
                    let lang = self.config.language;
                    match update::install_binary(&path) {
                        Ok(()) => {
                            let version = self
                                .update_info
                                .as_ref()
                                .map(|i| i.version.clone())
                                .unwrap_or_default();
                            self.update_info = None;
                            self.update_popup_open = false;
                            self.update_error = None;
                            self.log_status(
                                translate(lang, "update.installed").replace("{version}", &version),
                                false,
                            );
                        }
                        Err(e) => {
                            let msg =
                                translate(lang, "update.install_failed").replace("{error}", &e);
                            self.update_error = Some(msg.clone());
                            self.log_status(msg, true);
                        }
                    }
                }
                Ok(Err(e)) => {
                    self.update_download_receiver = None;
                    self.update_downloading = false;
                    let lang = self.config.language;
                    let msg = translate(lang, "update.download_failed").replace("{error}", &e);
                    self.update_error = Some(msg.clone());
                    self.log_status(msg, true);
                }
                Err(TryRecvError::Disconnected) => {
                    self.update_download_receiver = None;
                    self.update_downloading = false;
                }
                Err(TryRecvError::Empty) => {}
            }
        }
    }

    /// Open the release-notes popup (no-op without update info).
    pub fn open_update_popup(&mut self) {
        if self.update_info.is_some() {
            self.update_popup_open = true;
            self.update_focus_update = true;
            self.update_scroll = 0;
            self.update_error = None;
        }
    }

    pub fn close_update_popup(&mut self) {
        self.update_popup_open = false;
        self.update_download_receiver = None;
        self.update_downloading = false;
    }

    pub fn scroll_update(&mut self, delta: i32) {
        if delta < 0 {
            self.update_scroll = self
                .update_scroll
                .saturating_sub(delta.unsigned_abs() as usize);
        } else {
            self.update_scroll += delta as usize;
        }
    }

    /// Activate one of the popup buttons (`true` = Update, `false` = Cancel).
    pub fn activate_update_button(&mut self, update: bool) {
        if !update {
            self.close_update_popup();
            return;
        }
        if self.update_downloading {
            return;
        }
        let lang = self.config.language;
        let Some(info) = self.update_info.clone() else {
            self.close_update_popup();
            return;
        };
        let Some(asset) = update::select_asset(&info) else {
            let msg = translate(lang, "update.no_asset").replace("{version}", &info.version);
            self.update_error = Some(msg.clone());
            self.log_status(msg, true);
            return;
        };
        let file_name = PathBuf::from(&asset.name)
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| asset.name.clone());
        let dest = std::env::temp_dir().join(file_name);
        self.update_download_receiver = Some(update::spawn_download(asset.url.clone(), dest));
        self.update_downloading = true;
        self.update_error = None;
    }

    pub fn push_log(&mut self, line: impl Into<String>) {
        use std::io::Write;
        let line: String = line.into();
        self.log.push(line.clone());
        // Persist Follow history across restarts (terminal-style output
        // kept in `.git/gpk-tui/log.txt` next to the config).
        if let Some(path) = self.log_path() {
            if let Some(parent) = path.parent() {
                let _ = fs::create_dir_all(parent);
            }
            if let Ok(mut file) = fs::OpenOptions::new().create(true).append(true).open(&path) {
                let _ = writeln!(file, "{line}");
            }
        }
    }

    fn log_path(&self) -> Option<PathBuf> {
        self.config_path
            .as_ref()
            .and_then(|p| p.parent())
            .map(|dir| dir.join("log.txt"))
    }

    fn log_inner_height(&self) -> usize {
        if self.last_height >= 8 {
            (self.last_height - 6) as usize
        } else {
            18
        }
    }

    fn log_max_scroll(&self) -> usize {
        let total = if self.log.is_empty() {
            1
        } else {
            self.log.len()
        };
        total.saturating_sub(self.log_inner_height())
    }

    /// Scroll the Log tab by `delta` lines, maintaining bottom-stickiness:
    /// reaching the bottom re-sticks, scrolling up unsticks.
    pub fn scroll_log(&mut self, delta: i32) {
        if delta < 0 {
            self.log_scroll = self
                .log_scroll
                .saturating_sub(delta.unsigned_abs() as usize);
            self.log_stuck = false;
        } else {
            let max = self.log_max_scroll();
            self.log_scroll = (self.log_scroll + delta as usize).min(max);
            self.log_stuck = self.log_scroll >= max;
        }
    }

    /// Start-of-action log handling for the configured log mode: Clear
    /// wipes previous lines, Follow keeps everything.
    fn begin_action_log(&mut self) {
        if self.config.log_mode == LogMode::Clear {
            self.log.clear();
            if let Some(path) = self.log_path() {
                let _ = fs::write(&path, "");
            }
        }
        self.log_scroll = 0;
        self.log_stuck = true;
    }

    /// Record an outcome both in the log and as the Cherry-pick status line.
    fn log_status(&mut self, message: String, is_error: bool) {
        self.status_message = Some(message.clone());
        self.status_is_error = is_error;
        self.push_log(message);
    }

    /// Attach an opened repository: cache its branch list (respecting the
    /// `show_remote_branches` setting) and build the first preview.
    pub fn attach_repo(&mut self, repo: Repo) {
        let include_remote = self.config.show_remote_branches;
        self.branches = repo.branches(include_remote).unwrap_or_default();
        self.repo = Some(repo);
        let lang = self.config.language;
        let count = self.branches.len();
        self.log
            .push(format!("{}: {count}", translate(lang, "log.repo_opened")));
        self.reload_graph();
        self.load_operation();
        self.rebuild_preview();
    }

    fn operation_path(&self) -> Option<PathBuf> {
        self.config_path
            .as_ref()
            .and_then(|p| p.parent())
            .map(|dir| dir.join("operation.json"))
    }

    fn persist_operation(&mut self) {
        let lang = self.config.language;
        let Some(path) = self.operation_path() else {
            return;
        };
        if let Some(op) = &self.operation {
            let mut op = op.clone();
            op.progress_lines = self.progress_lines.clone();
            let write = (|| -> Result<(), String> {
                if let Some(parent) = path.parent() {
                    fs::create_dir_all(parent).map_err(|e| e.to_string())?;
                }
                let text = serde_json::to_string_pretty(&op).map_err(|e| e.to_string())?;
                fs::write(&path, text).map_err(|e| e.to_string())
            })();
            if let Err(e) = write {
                self.log
                    .push(format!("{}: {e}", translate(lang, "log.invalid_item")));
            }
        } else {
            let _ = fs::remove_file(&path);
        }
    }

    fn clear_operation(&mut self) {
        self.operation = None;
        if let Some(path) = self.operation_path() {
            let _ = fs::remove_file(path);
        }
    }

    /// Load a persisted operation from a previous session, if any. A
    /// conflicted operation reopens its dialog; a cleanly interrupted one
    /// asks whether to resume.
    fn load_operation(&mut self) {
        let lang = self.config.language;
        let Some(path) = self.operation_path() else {
            return;
        };
        let Ok(text) = fs::read_to_string(&path) else {
            return;
        };
        match serde_json::from_str::<OperationState>(&text) {
            Ok(op) => {
                self.execution_new_branch = Some(op.new_branch.clone());
                self.execution_original = Some(op.original_branch.clone());
                self.progress_lines = op.progress_lines.clone();
                self.stage = if op.conflict.is_some() {
                    ExecStage::Conflict
                } else {
                    ExecStage::ResumePrompt
                };
                self.operation = Some(op);
            }
            Err(e) => {
                self.log
                    .push(format!("{}: {e}", translate(lang, "log.invalid_item")));
            }
        }
    }

    /// (Re)load graph commits from the attached repository.
    pub fn reload_graph(&mut self) {
        let Some(repo) = self.repo.clone() else {
            return;
        };
        self.graph_commits = repo.graph_commits(300).unwrap_or_default();
        self.graph_rows = graph_rows(&self.graph_commits);
        if self.graph_selected >= self.graph_commits.len() {
            self.graph_selected = self.graph_commits.len().saturating_sub(1);
        }
        if self
            .graph_anchor
            .is_some_and(|a| a >= self.graph_commits.len())
        {
            self.graph_anchor = None;
        }
        self.ensure_graph_visible();
    }

    /// Visible commit rows in the graph panel given the last frame height:
    /// total minus header(3)/footer(1), panel borders(2), hint lines(2).
    fn graph_inner_height(&self) -> usize {
        if self.last_height >= 8 {
            (self.last_height - 8) as usize
        } else {
            16
        }
        .max(1)
    }

    pub fn ensure_graph_visible(&mut self) {
        let inner = self.graph_inner_height();
        if self.graph_selected < self.graph_scroll {
            self.graph_scroll = self.graph_selected;
        } else if self.graph_selected >= self.graph_scroll + inner {
            self.graph_scroll = self.graph_selected + 1 - inner;
        }
    }

    pub fn move_graph_selection(&mut self, down: bool, step: usize) {
        if self.graph_commits.is_empty() {
            return;
        }
        let last = self.graph_commits.len() - 1;
        self.graph_selected = if down {
            (self.graph_selected + step).min(last)
        } else {
            self.graph_selected.saturating_sub(step)
        };
        self.ensure_graph_visible();
    }

    /// Enter in the Graph tab: first press anchors a From-To pick, second
    /// press adds the item between the two endpoints (order-independent:
    /// the older endpoint becomes the exclusive `from`).
    fn graph_pick_enter(&mut self) {
        let Some(selected) = self.graph_commits.get(self.graph_selected) else {
            return;
        };
        let selected_id = selected.info.id.clone();
        match self.graph_anchor.take() {
            None => {
                let (short, subject) = (
                    selected.info.short_id.clone(),
                    selected.info.subject.clone(),
                );
                self.graph_anchor = Some(self.graph_selected);
                let lang = self.config.language;
                let msg = translate(lang, "graph.anchor_line")
                    .replace("{short}", &short)
                    .replace("{subject}", &subject);
                self.log_status(msg, false);
            }
            Some(anchor) => {
                if anchor == self.graph_selected {
                    return;
                }
                let Some(anchor_commit) = self.graph_commits.get(anchor) else {
                    return;
                };
                let (from, to) = if anchor > self.graph_selected {
                    (anchor_commit.info.id.clone(), selected_id)
                } else {
                    (selected_id, anchor_commit.info.id.clone())
                };
                self.add_from_to_item(&from, &to, false);
            }
        }
    }

    fn graph_add_merge_selected(&mut self) {
        let Some(selected) = self.graph_commits.get(self.graph_selected) else {
            return;
        };
        let id = selected.info.id.clone();
        self.add_merge_item(&id, false);
    }

    fn suggested_branch(&self, name: &str) -> Option<String> {
        self.branches
            .iter()
            .find(|b| !b.remote && b.name == name)
            .map(|b| b.name.clone())
    }

    /// Remembered source branch, or the conventional `test` branch when
    /// present but not yet saved (displayed as a suggestion only).
    pub fn effective_source_branch(&self) -> Option<String> {
        self.config
            .source_branch
            .clone()
            .or_else(|| self.suggested_branch("test"))
    }

    pub fn effective_base_branch(&self) -> Option<String> {
        self.config
            .base_branch
            .clone()
            .or_else(|| self.suggested_branch("staging"))
    }

    pub fn branch_tip_short(&self, name: &str) -> Option<String> {
        self.branches
            .iter()
            .find(|b| b.name == name)
            .map(|b| b.tip_short.clone())
    }

    /// Open the branch selector for `target`, listing every local and
    /// remote-tracking branch (regardless of the show-remote setting,
    /// which only affects other branch lists) with the current value
    /// pre-selected.
    pub fn start_branch_picker(&mut self, target: BranchTarget) {
        self.focused_branch = Some(target);
        if let Some(repo) = self.repo.clone()
            && let Ok(branches) = repo.branches(true)
        {
            self.branches = branches;
        }
        let (current, query) = match target {
            BranchTarget::Source => (self.effective_source_branch(), String::new()),
            BranchTarget::Base => (self.effective_base_branch(), String::new()),
            BranchTarget::NewBranch => (
                self.config.last_new_branch.clone(),
                self.config.last_new_branch.clone().unwrap_or_default(),
            ),
        };
        self.branch_picker = Some(BranchPicker {
            target,
            query,
            selected: 0,
        });
        if let Some(current) = current {
            let entries = self.branch_picker_entries();
            if let Some(pos) = entries
                .iter()
                .position(|e| matches!(e, PickerEntry::Branch(b) if b.name == current))
                && let Some(picker) = &mut self.branch_picker
            {
                picker.selected = pos;
            }
        }
    }

    fn picker_options_for(&self, picker: &BranchPicker) -> Vec<BranchInfo> {
        let query = picker.query.to_lowercase();
        self.branches
            .iter()
            .filter(|b| {
                query.is_empty()
                    || b.name.to_lowercase().contains(&query)
                    || b.full_name.to_lowercase().contains(&query)
            })
            .cloned()
            .collect()
    }

    pub fn branch_picker_options(&self) -> Vec<BranchInfo> {
        match &self.branch_picker {
            Some(picker) => self.picker_options_for(picker),
            None => Vec::new(),
        }
    }

    fn picker_entries_for(&self, picker: &BranchPicker) -> Vec<PickerEntry> {
        let options = self.picker_options_for(picker);
        let query = picker.query.trim();
        let mut entries = Vec::new();
        // New-branch autocomplete: when the typed name matches no existing
        // branch, offer creating it as the first entry.
        if picker.target == BranchTarget::NewBranch
            && !query.is_empty()
            && !options.iter().any(|b| b.name == query)
        {
            entries.push(PickerEntry::CreateNew(query.to_string()));
        }
        entries.extend(options.into_iter().map(PickerEntry::Branch));
        entries
    }

    pub fn branch_picker_entries(&self) -> Vec<PickerEntry> {
        match &self.branch_picker {
            Some(picker) => self.picker_entries_for(picker),
            None => Vec::new(),
        }
    }

    /// Apply a chosen branch name to its slot, persist, and clear the
    /// selected items when the value actually changed (stale selections
    /// were made against the old parameters).
    fn apply_branch_choice(&mut self, target: BranchTarget, name: String) {
        let lang = self.config.language;
        let old = match target {
            BranchTarget::Source => self.config.source_branch.clone(),
            BranchTarget::Base => self.config.base_branch.clone(),
            BranchTarget::NewBranch => self.config.last_new_branch.clone(),
        };
        let changed = old.as_deref() != Some(name.as_str());
        match target {
            BranchTarget::Source => self.config.source_branch = Some(name),
            BranchTarget::Base => self.config.base_branch = Some(name),
            BranchTarget::NewBranch => self.config.last_new_branch = Some(name),
        }
        self.persist_config();
        if target == BranchTarget::NewBranch && changed {
            let name = self.config.last_new_branch.clone().unwrap_or_default();
            self.push_log(format!("{}: {name}", translate(lang, "log.new_branch_set")));
        }
        if changed && !self.items.is_empty() {
            self.items.clear();
            self.selected_item = 0;
            self.preview_scroll = 0;
            self.log_status(translate(lang, "log.items_cleared").to_string(), false);
        }
        self.rebuild_preview();
    }

    pub fn move_branch_picker(&mut self, down: bool) {
        let count = self.branch_picker_entries().len();
        if count == 0 {
            return;
        }
        if let Some(picker) = &mut self.branch_picker {
            picker.selected = if down {
                (picker.selected + 1).min(count - 1)
            } else {
                picker.selected.saturating_sub(1)
            };
        }
    }

    pub fn confirm_branch_picker(&mut self) {
        let Some(picker) = self.branch_picker.clone() else {
            return;
        };
        let entries = self.picker_entries_for(&picker);
        let Some(entry) = entries.get(picker.selected.min(entries.len().saturating_sub(1))) else {
            // No suggestion to pick: fall back to the typed text.
            self.confirm_branch_picker_raw();
            return;
        };
        let lang = self.config.language;
        let name = match entry {
            PickerEntry::CreateNew(name) => {
                if !is_valid_branch_name(name) {
                    self.log_status(
                        format!("{}: {name}", translate(lang, "log.invalid_item")),
                        true,
                    );
                    return; // picker stays open
                }
                name.clone()
            }
            PickerEntry::Branch(branch) => branch.name.clone(),
        };
        self.branch_picker = None;
        self.focused_branch = None;
        self.apply_branch_choice(picker.target, name);
    }

    /// Accept the typed query verbatim (autocomplete free-text path), for
    /// branch names that are not in the local suggestion list yet — e.g. a
    /// branch that exists on a remote but has not been fetched. Validated
    /// as a branch name or `remote/branch` spec; invalid input keeps the
    /// picker open.
    pub fn confirm_branch_picker_raw(&mut self) {
        let lang = self.config.language;
        let Some(picker) = self.branch_picker.clone() else {
            return;
        };
        let value = picker.query.trim().to_string();
        if !typed_branch_valid(&value) {
            self.log_status(
                format!("{}: {value}", translate(lang, "log.invalid_item")),
                true,
            );
            return;
        }
        self.branch_picker = None;
        self.focused_branch = None;
        self.apply_branch_choice(picker.target, value);
    }

    /// After the filter query changes, highlight an exact match if any.
    fn picker_select_exact_match(&mut self) {
        let Some(picker) = &self.branch_picker else {
            return;
        };
        let query = picker.query.clone();
        let entries = self.branch_picker_entries();
        if let Some(pos) = entries
            .iter()
            .position(|e| matches!(e, PickerEntry::Branch(b) if b.name == query))
            && let Some(picker) = &mut self.branch_picker
        {
            picker.selected = pos;
        }
    }

    pub fn cancel_branch_picker(&mut self) {
        self.branch_picker = None;
        self.focused_branch = None;
    }

    /// Open the commit autocomplete for `target`. Starting a fresh
    /// From/Merge entry clears any previous pending From; moving from
    /// From to To keeps it.
    pub fn start_commit_picker(&mut self, target: CommitTarget) {
        self.branch_picker = None;
        self.focused_branch = None;
        self.prompt = None;
        if target != CommitTarget::To {
            self.pending_from = None;
        }
        if self.graph_commits.is_empty() {
            self.reload_graph();
        }
        self.commit_picker = Some(CommitPicker {
            target,
            query: String::new(),
            // For Merge the option list is filtered to merge commits, so
            // index 0 (newest merge) is the only sane pre-selection.
            selected: if target == CommitTarget::Merge {
                0
            } else {
                self.graph_selected
                    .min(self.graph_commits.len().saturating_sub(1))
            },
        });
        if self.commit_picker.is_some() && self.graph_commits.is_empty() {
            // Nothing navigable; the typed-text path can still work.
            if let Some(picker) = &mut self.commit_picker {
                picker.selected = 0;
            }
        }
    }

    fn commit_options_for(&self, picker: &CommitPicker) -> Vec<GraphCommit> {
        let query = picker.query.trim().to_lowercase();
        self.graph_commits
            .iter()
            .filter(|c| {
                // The Merge slot only ever accepts merge commits.
                picker.target != CommitTarget::Merge || c.info.parents.len() >= 2
            })
            .filter(|c| {
                query.is_empty()
                    || c.info.id.to_lowercase().contains(&query)
                    || c.info.short_id.to_lowercase().contains(&query)
                    || c.info.subject.to_lowercase().contains(&query)
                    || c.decorations
                        .iter()
                        .any(|d| d.to_lowercase().contains(&query))
            })
            .cloned()
            .collect()
    }

    pub fn commit_picker_options(&self) -> Vec<GraphCommit> {
        match &self.commit_picker {
            Some(picker) => self.commit_options_for(picker),
            None => Vec::new(),
        }
    }

    pub fn move_commit_picker(&mut self, down: bool) {
        let count = self.commit_picker_options().len();
        if count == 0 {
            return;
        }
        if let Some(picker) = &mut self.commit_picker {
            picker.selected = if down {
                (picker.selected + 1).min(count - 1)
            } else {
                picker.selected.saturating_sub(1)
            };
        }
    }

    fn commit_picker_select_exact(&mut self) {
        let Some(picker) = &self.commit_picker else {
            return;
        };
        let query = picker.query.trim().to_string();
        if query.is_empty() {
            return;
        }
        let options = self.commit_picker_options();
        if let Some(pos) = options
            .iter()
            .position(|c| c.info.id == query || c.info.short_id == query)
            && let Some(picker) = &mut self.commit_picker
        {
            picker.selected = pos;
        }
    }

    pub fn cancel_commit_picker(&mut self) {
        self.commit_picker = None;
        self.pending_from = None;
    }

    /// Accept the highlighted suggestion (or, with no suggestions, fall
    /// back to the typed text).
    pub fn confirm_commit_picker(&mut self) {
        let Some(picker) = self.commit_picker.clone() else {
            return;
        };
        let options = self.commit_options_for(&picker);
        let Some(commit) = options.get(picker.selected.min(options.len().saturating_sub(1))) else {
            self.confirm_commit_picker_raw();
            return;
        };
        let commit_id = commit.info.id.clone();
        self.commit_picker = None;
        self.commit_picker_apply(picker.target, commit_id);
    }

    /// Accept the typed query verbatim if it resolves to a commit
    /// (hash prefix, branch name, revspec, ...).
    pub fn confirm_commit_picker_raw(&mut self) {
        let lang = self.config.language;
        let Some(picker) = self.commit_picker.clone() else {
            return;
        };
        let query = picker.query.trim().to_string();
        let resolved = (|| -> Result<CommitInfo, String> {
            let repo = self
                .repo
                .as_ref()
                .ok_or_else(|| translate(lang, "log.repo_not_open").to_string())?;
            repo.resolve_commit(&query)
        })();
        match resolved {
            Ok(info) => {
                if picker.target == CommitTarget::Merge && info.parents.len() < 2 {
                    self.log_status(
                        format!(
                            "{}: '{}' is not a merge commit",
                            translate(lang, "log.invalid_item"),
                            query
                        ),
                        true,
                    );
                    return; // picker stays open
                }
                let commit_id = info.id.clone();
                self.commit_picker = None;
                self.commit_picker_apply(picker.target, commit_id);
            }
            Err(e) => {
                self.log_status(
                    format!("{}: {query}: {e}", translate(lang, "log.invalid_item")),
                    true,
                );
            }
        }
    }

    fn commit_picker_apply(&mut self, target: CommitTarget, commit_id: String) {
        match target {
            CommitTarget::From => {
                self.pending_from = Some(commit_id);
                // Todo-list flow: confirming From automatically opens the
                // next line (the To slot) without returning to idle.
                self.start_commit_picker(CommitTarget::To);
            }
            CommitTarget::To => {
                let Some(from) = self.pending_from.take() else {
                    return;
                };
                self.add_from_to_item(&from, &commit_id, true);
            }
            CommitTarget::Merge => {
                self.add_merge_item(&commit_id, true);
            }
        }
    }

    pub fn start_prompt(&mut self, kind: PromptKind) {
        self.focused_branch = None;
        self.prompt = Some(kind);
        self.pending_from = None;
        self.input_buffer = String::new();
    }

    fn cancel_prompt(&mut self) {
        self.prompt = None;
        self.input_buffer.clear();
        self.pending_from = None;
    }

    fn submit_prompt(&mut self) {
        let Some(kind) = self.prompt else { return };
        let value = self.input_buffer.trim().to_string();
        match kind {
            PromptKind::PushRemote => {
                let lang = self.config.language;
                let Some(new_name) = self.push_new_branch.clone() else {
                    self.cancel_prompt();
                    return;
                };
                let Some(repo) = self.repo.clone() else {
                    self.cancel_prompt();
                    self.log
                        .push(translate(lang, "log.repo_not_open").to_string());
                    return;
                };
                let remotes = repo.remotes();
                let valid = value
                    .split_once('/')
                    .map(|(remote, branch)| {
                        remotes.iter().any(|r| r == remote) && is_valid_branch_name(branch)
                    })
                    .unwrap_or(false);
                if !valid {
                    self.log
                        .push(format!("{}: {value}", translate(lang, "log.invalid_item")));
                    return; // keep the prompt open so it can be corrected
                }
                self.cancel_prompt();
                self.do_push(&new_name, &value);
            }
        }
    }

    fn add_from_to_item(&mut self, from: &str, to: &str, chain_next: bool) {
        let lang = self.config.language;
        let resolved = (|| -> Result<(String, String), String> {
            let repo = self
                .repo
                .as_ref()
                .ok_or_else(|| translate(lang, "log.repo_not_open").to_string())?;
            let from_info = repo.resolve_commit(from)?;
            let to_info = repo.resolve_commit(to)?;
            repo.expand_range(&from_info.id, &to_info.id)?;
            Ok((from_info.id, to_info.id))
        })();
        match resolved {
            Ok((from_id, to_id)) => {
                self.items.push(ItemSpec::FromTo {
                    from: from_id,
                    to: to_id,
                });
                self.selected_item = self.items.len() - 1;
                self.rebuild_preview();
                self.push_log(translate(lang, "log.item_added").to_string());
                // Todo-list flow: immediately open the next entry line.
                if chain_next {
                    self.start_commit_picker(CommitTarget::From);
                } else {
                    self.cancel_prompt();
                }
            }
            Err(e) => {
                self.cancel_prompt();
                self.log_status(
                    format!("{}: {e}", translate(lang, "log.invalid_item")),
                    true,
                );
            }
        }
    }

    fn add_merge_item(&mut self, spec: &str, chain_next: bool) {
        let lang = self.config.language;
        let resolved = (|| -> Result<String, String> {
            let repo = self
                .repo
                .as_ref()
                .ok_or_else(|| translate(lang, "log.repo_not_open").to_string())?;
            let (merge, _carried) = repo.expand_merge(spec)?;
            Ok(merge.id)
        })();
        match resolved {
            Ok(commit_id) => {
                self.items.push(ItemSpec::Merge {
                    commit: commit_id,
                    include_marker: true,
                });
                self.selected_item = self.items.len() - 1;
                self.rebuild_preview();
                self.push_log(translate(lang, "log.item_added").to_string());
                if chain_next {
                    self.start_commit_picker(CommitTarget::Merge);
                } else {
                    self.cancel_prompt();
                }
            }
            Err(e) => {
                self.cancel_prompt();
                self.log_status(
                    format!("{}: {e}", translate(lang, "log.invalid_item")),
                    true,
                );
            }
        }
    }

    pub fn remove_selected_item(&mut self) {
        if self.items.is_empty() {
            return;
        }
        let index = self.selected_item.min(self.items.len() - 1);
        self.items.remove(index);
        self.selected_item = index.min(self.items.len().saturating_sub(1));
        self.rebuild_preview();
        let lang = self.config.language;
        self.log
            .push(translate(lang, "log.item_removed").to_string());
    }

    /// Clear the selected item list (the `c` shortcut on the Cherry tab).
    pub fn clear_items(&mut self) {
        if self.items.is_empty() {
            return;
        }
        self.items.clear();
        self.selected_item = 0;
        self.preview_scroll = 0;
        self.rebuild_preview();
        let lang = self.config.language;
        self.log_status(translate(lang, "log.items_cleared").to_string(), false);
    }

    pub fn pending_from_id(&self) -> Option<&str> {
        self.pending_from.as_deref()
    }

    pub fn toggle_selected_marker(&mut self) {
        if let Some(ItemSpec::Merge { include_marker, .. }) = self.items.get_mut(self.selected_item)
        {
            *include_marker = !*include_marker;
            self.rebuild_preview();
        }
    }

    /// Swap the selected item with its neighbour (`delta` = -1/+1).
    pub fn move_selected_item(&mut self, delta: i32) {
        let len = self.items.len();
        if len < 2 {
            return;
        }
        let from = self.selected_item.min(len - 1) as i32;
        let to = from + delta;
        if to < 0 || to as usize >= len {
            return;
        }
        self.items.swap(from as usize, to as usize);
        self.selected_item = to as usize;
        self.rebuild_preview();
    }

    /// Number of rendered lines in the preview (for scroll clamping).
    pub fn preview_line_count(&self) -> usize {
        let groups: usize = self
            .preview
            .iter()
            .map(|g| {
                1 + g.commits.len()
                    + usize::from(g.marker.is_some())
                    + usize::from(g.error.is_some())
                    + 1
            })
            .sum();
        // Optional preview note/status lines plus the hint line after items.
        groups
            + usize::from(self.preview_note.is_some())
            + usize::from(self.status_message.is_some())
            + usize::from(!self.items.is_empty())
    }

    /// Re-expand every item and classify each commit as included,
    /// duplicate (already seen in an earlier item), or already reachable
    /// from the effective base branch.
    pub fn rebuild_preview(&mut self) {
        self.preview.clear();
        self.preview_note = None;
        self.preview_scroll = 0;
        if self.items.is_empty() {
            return;
        }
        let lang = self.config.language;
        let Some(repo) = self.repo.clone() else {
            self.preview_note = Some(translate(lang, "log.repo_not_open").to_string());
            return;
        };
        let base_ancestors: HashSet<String> = match self.effective_base_branch() {
            Some(base) => match repo.ancestors_of(&base) {
                Ok(set) => set,
                Err(e) => {
                    self.preview_note =
                        Some(format!("{}: {e}", translate(lang, "cherry.base_branch")));
                    HashSet::new()
                }
            },
            None => HashSet::new(),
        };
        let mut seen: HashSet<String> = HashSet::new();
        let mut groups = Vec::new();
        for spec in &self.items {
            let mut group = PreviewGroup {
                title: spec.describe(),
                error: None,
                commits: Vec::new(),
                marker: None,
            };
            let expanded: Result<(Vec<CommitInfo>, Option<PreviewMarker>), String> = match spec {
                ItemSpec::FromTo { from, to } => {
                    repo.expand_range(from, to).map(|infos| (infos, None))
                }
                ItemSpec::Merge {
                    commit,
                    include_marker,
                } => repo.expand_merge(commit).map(|(merge, carried)| {
                    let marker = if *include_marker {
                        Some(PreviewMarker {
                            merge: merge.clone(),
                            carried: carried.clone(),
                        })
                    } else {
                        None
                    };
                    group.title = format!("Merge {} {}", merge.short_id, merge.subject);
                    (carried, marker)
                }),
            };
            match expanded {
                Ok((infos, marker)) => {
                    group.marker = marker;
                    for info in infos {
                        let status = if base_ancestors.contains(&info.id) {
                            PreviewStatus::InBase
                        } else if seen.contains(&info.id) {
                            PreviewStatus::Duplicate
                        } else {
                            seen.insert(info.id.clone());
                            PreviewStatus::Include
                        };
                        group.commits.push(PreviewCommit { info, status });
                    }
                }
                Err(e) => group.error = Some(e),
            }
            groups.push(group);
        }
        self.preview = groups;
    }

    /// Execute the previewed operation: create the new branch from the
    /// effective base branch, cherry-pick every included commit in order,
    /// and insert each merge item's empty marker commit. On any failure
    /// the partially applied operation is rolled back (abort in-progress
    /// cherry-pick, return to the original branch, delete the new branch).
    /// Conflict choices (ours/theirs/manual) arrive in a later milestone;
    /// for now a conflict simply fails and rolls back.
    pub fn execute(&mut self) {
        let lang = self.config.language;
        self.status_message = None;
        self.progress_lines.clear();
        self.begin_action_log();
        let Some(repo) = self.repo.clone() else {
            self.log_status(translate(lang, "log.repo_not_open").to_string(), true);
            return;
        };
        if self.items.is_empty() {
            self.log_status(translate(lang, "log.no_items").to_string(), true);
            return;
        }
        if let Some(group) = self.preview.iter().find(|g| g.error.is_some()) {
            self.log_status(
                format!(
                    "{}: {}",
                    translate(lang, "log.invalid_item"),
                    group.error.clone().unwrap_or_default()
                ),
                true,
            );
            return;
        }
        let Some(base) = self.effective_base_branch() else {
            self.log_status(translate(lang, "log.invalid_item").to_string(), true);
            return;
        };
        let Some(new_name) = self.config.last_new_branch.clone() else {
            self.log_status(translate(lang, "log.new_branch_required").to_string(), true);
            return;
        };
        if !is_valid_branch_name(&new_name) {
            self.log_status(
                format!("{}: {new_name}", translate(lang, "log.invalid_item")),
                true,
            );
            return;
        }
        match repo.branch_exists(&new_name) {
            Ok(true) => {
                self.log_status(
                    format!("{}: {new_name}", translate(lang, "log.branch_exists")),
                    true,
                );
                return;
            }
            Ok(false) => {}
            Err(e) => {
                self.log_status(
                    format!("{}: {e}", translate(lang, "log.invalid_item")),
                    true,
                );
                return;
            }
        }
        let original = match repo.current_branch() {
            Ok(Some(branch)) => branch,
            Ok(None) => {
                self.log_status(translate(lang, "log.detached_head").to_string(), true);
                return;
            }
            Err(e) => {
                self.log_status(
                    format!("{}: {e}", translate(lang, "log.invalid_item")),
                    true,
                );
                return;
            }
        };
        let source = self
            .effective_source_branch()
            .unwrap_or_else(|| "-".to_string());
        let started = format!(
            "{}: {source} -> {new_name} ({} {base})",
            translate(lang, "log.execute_started"),
            translate(lang, "cherry.based_on")
        );
        self.push_log(started.clone());
        self.progress_push(started);

        self.execution_original = Some(original);
        self.execution_new_branch = Some(new_name);
        self.pull_queue.clear();
        for branch in [self.effective_source_branch(), self.effective_base_branch()] {
            if let Some(branch) = branch
                && !self.pull_queue.contains(&branch)
            {
                self.pull_queue.push(branch);
            }
        }
        self.pull_total = self.pull_queue.len();
        self.pull_fetched.clear();
        self.pull_choice_memory = None;
        self.pull_auto_suppressed = false;
        self.pull_block = None;
        self.stage = ExecStage::Pulling;
    }

    /// Cherry-pick phase, entered once every queued branch is updated (or
    /// its update was skipped). Requires a tracked-clean tree.
    fn proceed_cherry_pick(&mut self) {
        let lang = self.config.language;
        let Some(repo) = self.repo.clone() else {
            return;
        };
        let Some(new_name) = self.execution_new_branch.clone() else {
            return;
        };
        let Some(base) = self.effective_base_branch() else {
            return;
        };
        let original = self.execution_original.clone().unwrap_or_default();
        match repo.tracked_dirty_files() {
            Ok(files) if !files.is_empty() => {
                self.log_status(
                    format!(
                        "{}: {}",
                        translate(lang, "log.dirty_tree"),
                        files.join(", ")
                    ),
                    true,
                );
                self.stage = ExecStage::Idle;
                self.execution_new_branch = None;
                return;
            }
            Ok(_) => {}
            Err(e) => {
                self.log
                    .push(format!("{}: {e}", translate(lang, "log.invalid_item")));
                self.stage = ExecStage::Idle;
                self.execution_new_branch = None;
                return;
            }
        }
        // Flatten the preview into executable steps and persist them, so
        // the operation can pause on conflicts and resume later.
        let mut steps = Vec::new();
        for group in &self.preview {
            for commit in &group.commits {
                if commit.status == PreviewStatus::Include {
                    steps.push(ExecStep::Pick {
                        commit: commit.info.clone(),
                    });
                }
            }
            if let Some(marker) = &group.marker {
                steps.push(marker_step(marker));
            }
        }
        self.operation = Some(OperationState {
            version: 1,
            new_branch: new_name.clone(),
            base_branch: base.clone(),
            original_branch: original.clone(),
            source_branch: self.effective_source_branch(),
            steps,
            index: 0,
            conflict: None,
            progress_lines: Vec::new(),
        });
        self.persist_operation();
        match repo.create_branch(&new_name, &base) {
            Ok(()) => {
                self.stage = ExecStage::Pulling; // generic "running" stage
                let line = translate(lang, "progress.created")
                    .replace("{new}", &new_name)
                    .replace("{base}", &base);
                self.progress_push(line);
                self.persist_operation();
            }
            Err(e) => {
                let failed_msg = format!("{}: {e}", translate(lang, "log.execute_failed"));
                self.push_log(failed_msg.clone());
                let _ = repo.checkout_branch(&original);
                let rolled_msg =
                    format!("{}: {original}", translate(lang, "log.execute_rolled_back"));
                self.push_log(rolled_msg.clone());
                self.status_message = Some(format!("{failed_msg} — {rolled_msg}"));
                self.status_is_error = true;
                self.progress_push(failed_msg.clone());
                self.progress_push(rolled_msg.clone());
                self.error_popup = Some(format!(
                    "{}\n\n{}",
                    self.progress_lines.join("\n"),
                    translate(lang, "error.guidance")
                ));
                self.clear_operation();
                self.stage = ExecStage::Idle;
                self.execution_new_branch = None;
                self.branches = repo
                    .branches(self.config.show_remote_branches)
                    .unwrap_or_default();
                self.rebuild_preview();
            }
        }
    }

    fn advance_operation(&mut self) {
        if let Some(op) = &mut self.operation {
            op.index += 1;
            op.conflict = None;
        }
        self.persist_operation();
    }

    /// Run a single operation step (one pick or marker commit), so the
    /// main loop can redraw the progress popup between steps. Completes
    /// the operation at the end and pauses on conflicts.
    fn run_one_step(&mut self) {
        let lang = self.config.language;
        let Some(repo) = self.repo.clone() else {
            self.stage = ExecStage::Idle;
            return;
        };
        let Some(op) = self.operation.clone() else {
            self.stage = ExecStage::Idle;
            return;
        };
        if op.index >= op.steps.len() {
            self.complete_operation(&repo);
            return;
        }
        match &op.steps[op.index] {
            ExecStep::Marker { subject, body } => {
                let (subject, body) = (subject.clone(), body.clone());
                let line =
                    self.progress_step_text(op.index + 1, op.steps.len(), &format!("◆ {subject}"));
                self.progress_push(line);
                self.persist_operation();
                match repo.commit_empty(&subject, &body) {
                    Ok(()) => self.advance_operation(),
                    Err(e) => {
                        self.fail_operation(&repo, &e);
                    }
                }
            }
            ExecStep::Pick { commit } => {
                let commit = commit.clone();
                let line = self.progress_step_text(
                    op.index + 1,
                    op.steps.len(),
                    &format!("{} {}", commit.short_id, commit.subject),
                );
                self.progress_push(line);
                self.persist_operation();
                match repo.cherry_pick(&commit.id) {
                    Ok(()) => self.advance_operation(),
                    Err(e) => {
                        let files = repo.conflict_files().unwrap_or_default();
                        if files.is_empty() {
                            self.fail_operation(&repo, &e);
                            return;
                        }
                        if let Some(op) = &mut self.operation {
                            op.conflict = Some(ConflictState {
                                commit: commit.clone(),
                                files,
                            });
                        }
                        self.persist_operation();
                        self.push_log(format!(
                            "{}: {} {}",
                            translate(lang, "log.conflict_detected"),
                            commit.short_id,
                            commit.subject
                        ));
                        self.stage = ExecStage::Conflict;
                    }
                }
            }
        }
    }

    /// Advance execution by one unit of work (one pull branch or one
    /// cherry-pick step), called by the main loop between frames so the
    /// progress popup stays responsive. No-op unless stage is Pulling.
    pub fn tick_execution(&mut self) {
        if self.stage != ExecStage::Pulling {
            return;
        }
        if !self.pull_queue.is_empty() {
            self.process_next_pull_branch();
        } else if self.operation.is_some() {
            self.run_one_step();
        } else {
            self.proceed_cherry_pick();
        }
    }

    /// Append a line to the accumulating progress log (duplicates of the
    /// last line are suppressed).
    fn progress_push(&mut self, line: String) {
        if self.progress_lines.last() != Some(&line) {
            self.progress_lines.push(line);
        }
    }

    fn progress_step_text(&self, current: usize, total: usize, desc: &str) -> String {
        translate(self.config.language, "progress.cherry_step")
            .replace("{current}", &current.to_string())
            .replace("{total}", &total.to_string())
            .replace("{desc}", desc)
    }

    /// Human-readable current execution step for the progress popup.
    pub fn progress_text(&self) -> String {
        let lang = self.config.language;
        if let Some(op) = &self.operation
            && op.index < op.steps.len()
        {
            let desc = match &op.steps[op.index] {
                ExecStep::Pick { commit } => {
                    format!("{} {}", commit.short_id, commit.subject)
                }
                ExecStep::Marker { subject, .. } => format!("◆ {subject}"),
            };
            return translate(lang, "progress.cherry_step")
                .replace("{current}", &(op.index + 1).to_string())
                .replace("{total}", &op.steps.len().to_string())
                .replace("{desc}", &desc);
        }
        if let Some(branch) = self.pull_queue.first() {
            let total = self.pull_total.max(1);
            let current = total - self.pull_queue.len() + 1;
            return translate(lang, "progress.pull_step")
                .replace("{branch}", branch)
                .replace("{current}", &current.to_string())
                .replace("{total}", &total.to_string());
        }
        translate(lang, "progress.preparing").to_string()
    }

    /// Drive tick-by-tick execution to completion/pausing synchronously
    /// (used by tests; the real event loop ticks once per frame).
    #[allow(dead_code)]
    pub fn drive_execution(&mut self) {
        let mut guard = 0;
        while self.stage == ExecStage::Pulling && guard < 10000 {
            self.tick_execution();
            guard += 1;
        }
        // Tests drive straight through the completion report to the push
        // phase, mirroring the user pressing Enter to dismiss it.
        self.dismiss_done_report();
    }

    fn complete_operation(&mut self, repo: &Repo) {
        let lang = self.config.language;
        let Some(op) = self.operation.clone() else {
            self.stage = ExecStage::Idle;
            return;
        };
        let done_msg = format!("{}: {}", translate(lang, "log.execute_done"), op.new_branch);
        self.log_status(done_msg.clone(), false);
        self.progress_push(done_msg);
        self.last_report = Some(ExecutionReport {
            new_branch: op.new_branch.clone(),
            base_branch: op.base_branch.clone(),
            picked: op
                .steps
                .iter()
                .filter(|s| matches!(s, ExecStep::Pick { .. }))
                .count(),
            markers: op
                .steps
                .iter()
                .filter(|s| matches!(s, ExecStep::Marker { .. }))
                .count(),
        });
        self.clear_operation();
        self.branches = repo
            .branches(self.config.show_remote_branches)
            .unwrap_or_default();
        self.reload_graph();
        self.rebuild_preview();
        self.execution_new_branch = None;
        self.push_new_branch = Some(op.new_branch);
        // Keep the completion popup on screen until dismissed, instead of
        // flashing past the progress popup straight into the push prompt.
        self.stage = ExecStage::DoneReport;
    }

    /// Dismiss the completion report and continue to the push phase.
    pub fn dismiss_done_report(&mut self) {
        if self.stage != ExecStage::DoneReport {
            return;
        }
        if self.config.ask_before_push {
            self.stage = ExecStage::PushPrompt;
        } else {
            self.stage = ExecStage::Idle;
            self.begin_push();
        }
    }

    fn fail_operation(&mut self, repo: &Repo, error: &str) {
        let lang = self.config.language;
        let failed_msg = format!("{}: {error}", translate(lang, "log.execute_failed"));
        self.push_log(failed_msg.clone());
        let op = self.operation.clone();
        self.rollback_operation(repo);
        if let Some(op) = op {
            let rolled_msg = format!(
                "{}: {}",
                translate(lang, "log.execute_rolled_back"),
                op.original_branch
            );
            // Keep cause and outcome together in the status line instead
            // of letting the rollback message overwrite the failure.
            self.status_message = Some(format!("{failed_msg} — {rolled_msg}"));
            self.status_is_error = true;
            self.progress_push(failed_msg.clone());
            self.progress_push(rolled_msg.clone());
            self.error_popup = Some(format!(
                "{}\n\n{}",
                self.progress_lines.join("\n"),
                translate(lang, "error.guidance")
            ));
        }
    }

    /// Abort any in-progress cherry-pick, return to the original branch,
    /// delete the new branch, and forget the persisted operation.
    fn rollback_operation(&mut self, repo: &Repo) {
        let lang = self.config.language;
        let Some(op) = self.operation.clone() else {
            self.stage = ExecStage::Idle;
            return;
        };
        let _ = repo.cherry_pick_abort();
        let _ = repo.checkout_branch(&op.original_branch);
        let _ = repo.delete_branch(&op.new_branch);
        self.log_status(
            format!(
                "{}: {}",
                translate(lang, "log.execute_rolled_back"),
                op.original_branch
            ),
            true,
        );
        self.clear_operation();
        self.stage = ExecStage::Idle;
        self.execution_new_branch = None;
        self.branches = repo
            .branches(self.config.show_remote_branches)
            .unwrap_or_default();
        self.reload_graph();
        self.rebuild_preview();
    }

    fn refresh_conflict_files(&mut self, repo: &Repo) {
        let files = repo.conflict_files().unwrap_or_default();
        if !files.is_empty()
            && let Some(op) = &mut self.operation
            && let Some(conflict) = &mut op.conflict
        {
            conflict.files = files;
        }
        self.persist_operation();
        self.stage = ExecStage::Conflict;
    }

    /// Finish the current pick after conflicts were resolved (ours/theirs
    /// checkout + add, or a manual fix). Returns true when the step was
    /// consumed and execution should continue with the next step.
    fn finish_current_pick(&mut self, repo: &Repo) -> bool {
        let lang = self.config.language;
        match repo.cherry_pick_continue() {
            Ok(()) => {
                self.advance_operation();
                true
            }
            Err(e) => {
                if e.to_lowercase().contains("empty") {
                    // Resolution made the commit empty: skip it instead.
                    match repo.cherry_pick_skip() {
                        Ok(()) => {
                            self.advance_operation();
                            true
                        }
                        Err(skip_err) => {
                            self.push_log(format!(
                                "{}: {skip_err}",
                                translate(lang, "log.execute_failed")
                            ));
                            self.refresh_conflict_files(repo);
                            false
                        }
                    }
                } else {
                    self.log
                        .push(format!("{}: {e}", translate(lang, "log.execute_failed")));
                    self.refresh_conflict_files(repo);
                    false
                }
            }
        }
    }

    /// Build the copy-paste prompt handed to an external AI tool: the
    /// conflicting commit, files, `git status`, and the conflict diff.
    fn build_ai_prompt(&self, repo: &Repo, conflict: &ConflictState) -> String {
        let lang = self.config.language;
        let files = conflict
            .files
            .iter()
            .map(|f| format!("- {f}"))
            .collect::<Vec<_>>()
            .join("\n");
        let status = repo.status_porcelain().unwrap_or_default();
        let mut diff = repo.conflict_diff().unwrap_or_default();
        const MAX_DIFF_CHARS: usize = 8000;
        if diff.chars().count() > MAX_DIFF_CHARS {
            diff = diff.chars().take(MAX_DIFF_CHARS).collect::<String>() + "\n... (truncated)";
        }
        let new_branch = self
            .operation
            .as_ref()
            .map(|op| op.new_branch.clone())
            .unwrap_or_default();
        translate(lang, "ai.prompt_template")
            .replace("{new_branch}", &new_branch)
            .replace("{commit}", &conflict.commit.id)
            .replace("{subject}", &conflict.commit.subject)
            .replace("{files}", &files)
            .replace("{status}", &status)
            .replace("{diff}", &diff)
    }

    /// "Done" from the AI-fix wait: verify no unmerged paths remain; if
    /// resolved, continue the pick, otherwise reopen the conflict dialog
    /// with the refreshed file list.
    pub fn ai_fix_done(&mut self) {
        if self.stage != ExecStage::AiFixWait {
            return;
        }
        let lang = self.config.language;
        let Some(repo) = self.repo.clone() else {
            self.stage = ExecStage::Idle;
            return;
        };
        let files = repo.conflict_files().unwrap_or_default();
        if !files.is_empty() {
            if let Some(op) = &mut self.operation
                && let Some(conflict) = &mut op.conflict
            {
                conflict.files = files.clone();
            }
            self.persist_operation();
            self.log_status(
                format!(
                    "{}: {}",
                    translate(lang, "log.ai_still_conflicting"),
                    files.join(", ")
                ),
                true,
            );
            self.stage = ExecStage::Conflict;
            return;
        }
        if self.finish_current_pick(&repo) {
            self.stage = ExecStage::Pulling;
        }
    }

    pub fn resolve_conflict(&mut self, choice: ConflictChoice) {
        let lang = self.config.language;
        let Some(repo) = self.repo.clone() else {
            return;
        };
        match choice {
            ConflictChoice::AiFix => {
                let Some(conflict) = self.operation.as_ref().and_then(|op| op.conflict.clone())
                else {
                    return;
                };
                let prompt = self.build_ai_prompt(&repo, &conflict);
                match copy_to_clipboard(&prompt) {
                    Ok(()) => {
                        self.log_status(translate(lang, "log.ai_prompt_copied").to_string(), false);
                        self.stage = ExecStage::AiFixWait;
                    }
                    Err(e) => {
                        self.log_status(
                            format!("{}: {e}", translate(lang, "log.clipboard_failed")),
                            true,
                        );
                    }
                }
            }
            ConflictChoice::Manual => {
                self.stage = ExecStage::ManualConflict;
                self.suspend_requested = true;
            }
            ConflictChoice::Abort => {
                self.stage = ExecStage::ConfirmAbort;
            }
            ConflictChoice::Skip => match repo.cherry_pick_skip() {
                Ok(()) => {
                    self.advance_operation();
                    self.stage = ExecStage::Pulling;
                }
                Err(e) => {
                    self.log
                        .push(format!("{}: {e}", translate(lang, "log.execute_failed")));
                    self.refresh_conflict_files(&repo);
                }
            },
            ConflictChoice::Theirs | ConflictChoice::Ours => {
                let Some(conflict) = self.operation.as_ref().and_then(|op| op.conflict.clone())
                else {
                    return;
                };
                let files = conflict.files.clone();
                let resolved = (|| -> Result<(), String> {
                    if choice == ConflictChoice::Theirs {
                        repo.checkout_theirs(&files)?;
                    } else {
                        repo.checkout_ours(&files)?;
                    }
                    repo.add_files(&files)
                })();
                match resolved {
                    Ok(()) => {
                        if self.finish_current_pick(&repo) {
                            self.stage = ExecStage::Pulling;
                        }
                    }
                    Err(e) => {
                        self.log
                            .push(format!("{}: {e}", translate(lang, "log.execute_failed")));
                        self.refresh_conflict_files(&repo);
                    }
                }
            }
        }
    }

    /// Called by the main loop after the user fixes conflicts in a shell:
    /// if no unmerged paths remain, continue the pick; otherwise reopen
    /// the conflict dialog with the refreshed file list.
    pub fn resume_manual_conflict(&mut self) {
        if self.stage != ExecStage::ManualConflict {
            return;
        }
        self.suspend_requested = false;
        let lang = self.config.language;
        let Some(repo) = self.repo.clone() else {
            self.stage = ExecStage::Idle;
            return;
        };
        if let Some(op) = &self.operation
            && let Some(conflict) = &op.conflict
        {
            self.push_log(format!(
                "{}: {} {}",
                translate(lang, "log.manual_conflict_done"),
                conflict.commit.short_id,
                conflict.commit.subject
            ));
        }
        let files = repo.conflict_files().unwrap_or_default();
        if !files.is_empty() {
            if let Some(op) = &mut self.operation
                && let Some(conflict) = &mut op.conflict
            {
                conflict.files = files;
            }
            self.persist_operation();
            self.stage = ExecStage::Conflict;
            return;
        }
        if self.finish_current_pick(&repo) {
            self.stage = ExecStage::Pulling;
        }
    }

    /// Resolve how a branch tracks its remote: remembered mapping first,
    /// then the branch's configured upstream, then the only remote if
    /// there is exactly one.
    fn resolve_upstream_spec(&self, branch: &str, repo: &Repo) -> Option<String> {
        if let Some(spec) = self.config.upstream_mappings.get(branch) {
            return Some(spec.clone());
        }
        if let Some(spec) = repo.upstream_spec_for(branch) {
            return Some(spec);
        }
        let remotes = repo.remotes();
        if remotes.len() == 1 {
            return Some(format!("{}/{branch}", remotes[0]));
        }
        None
    }

    fn handle_pull_block(&mut self, block: PullBlock) {
        let auto = self.pull_choice_memory.or({
            if self.pull_auto_suppressed {
                None
            } else {
                match self.config.pull_blocked {
                    PullBlocked::Ask => None,
                    other => Some(other),
                }
            }
        });
        match auto {
            Some(choice) => self.apply_pull_choice(choice, &block),
            None => {
                self.stage = ExecStage::PullBlocked;
                self.pull_block = Some(block);
            }
        }
    }

    fn apply_pull_choice(&mut self, choice: PullBlocked, block: &PullBlock) {
        let lang = self.config.language;
        match choice {
            PullBlocked::Ask => {
                self.stage = ExecStage::PullBlocked;
                self.pull_block = Some(block.clone());
            }
            PullBlocked::Skip => {
                self.pull_choice_memory = Some(PullBlocked::Skip);
                self.push_log(format!(
                    "{}: {} ({})",
                    translate(lang, "log.pull_skipped"),
                    block.branch,
                    translate(lang, block.reason.key())
                ));
                self.stage = ExecStage::Pulling;
            }
            PullBlocked::Rebase => {
                let Some(repo) = self.repo.clone() else {
                    self.stage = ExecStage::Idle;
                    return;
                };
                let Some(spec) = block.remote_spec.clone() else {
                    self.pull_choice_memory = None;
                    self.pull_auto_suppressed = true;
                    self.push_log(format!(
                        "{}: {}",
                        translate(lang, "log.pull_rebase_failed"),
                        block.branch
                    ));
                    self.stage = ExecStage::PullBlocked;
                    self.pull_block = Some(block.clone());
                    return;
                };
                match self.update_branch(&repo, &block.branch, &spec, true) {
                    Ok(()) => {
                        self.pull_choice_memory = Some(PullBlocked::Rebase);
                        self.pull_auto_suppressed = false;
                        self.push_log(format!(
                            "{}: {} -> {spec}",
                            translate(lang, "log.pull_updated"),
                            block.branch
                        ));
                        self.stage = ExecStage::Pulling;
                    }
                    Err(e) => {
                        self.pull_choice_memory = None;
                        self.pull_auto_suppressed = true;
                        self.push_log(format!(
                            "{}: {e}",
                            translate(lang, "log.pull_rebase_failed")
                        ));
                        self.handle_pull_block(PullBlock {
                            branch: block.branch.clone(),
                            reason: PullBlockReason::PullFailed,
                            detail: e,
                            remote_spec: Some(spec),
                        });
                    }
                }
            }
        }
    }

    /// Advance the pull queue by one branch: fetch its remote once, then
    /// decide whether an update is needed and possible. Blocks (dialog or
    /// configured default) when it is not; otherwise fast-forwards.
    fn process_next_pull_branch(&mut self) {
        if self.stage == ExecStage::ManualPull {
            return;
        }
        let lang = self.config.language;
        let Some(repo) = self.repo.clone() else {
            self.stage = ExecStage::Idle;
            return;
        };
        let Some(branch) = self.pull_queue.first().cloned() else {
            self.stage = ExecStage::Idle;
            self.proceed_cherry_pick();
            return;
        };
        self.pull_queue.remove(0);
        {
            let total = self.pull_total.max(1);
            let current = total.saturating_sub(self.pull_queue.len()).max(1);
            let line = translate(lang, "progress.pull_step")
                .replace("{branch}", &branch)
                .replace("{current}", &current.to_string())
                .replace("{total}", &total.to_string());
            self.progress_push(line);
        }

        // A remote-tracking branch (`origin/test`) selected as source/base
        // needs no local update: fetch its remote so the ref is fresh.
        let is_remote_tracking = repo
            .branches(true)
            .map(|bs| bs.iter().any(|b| b.remote && b.name == branch))
            .unwrap_or(false);
        if is_remote_tracking {
            let (remote, _) = split_remote_spec(&branch);
            if !self.pull_fetched.contains(remote) {
                match repo.fetch(remote) {
                    Ok(()) => {
                        self.pull_fetched.insert(remote.to_string());
                    }
                    Err(e) => {
                        self.handle_pull_block(PullBlock {
                            branch: branch.clone(),
                            reason: PullBlockReason::FetchFailed,
                            detail: e,
                            remote_spec: Some(branch.clone()),
                        });
                        return;
                    }
                }
            }

            return;
        }

        let local = match repo.resolve_commit(&branch) {
            Ok(info) => info,
            Err(e) => {
                self.push_log(format!(
                    "{}: {branch}: {e}",
                    translate(lang, "log.invalid_item")
                ));

                return;
            }
        };
        let Some(spec) = self.resolve_upstream_spec(&branch, &repo) else {
            self.handle_pull_block(PullBlock {
                branch: branch.clone(),
                reason: PullBlockReason::NoUpstream,
                detail: branch.clone(),
                remote_spec: None,
            });
            return;
        };
        let (remote, _remote_branch) = split_remote_spec(&spec);
        if !self.pull_fetched.contains(remote) {
            match repo.fetch(remote) {
                Ok(()) => {
                    self.pull_fetched.insert(remote.to_string());
                }
                Err(e) => {
                    self.handle_pull_block(PullBlock {
                        branch: branch.clone(),
                        reason: PullBlockReason::FetchFailed,
                        detail: e,
                        remote_spec: Some(spec),
                    });
                    return;
                }
            }
        }
        let remote_info = match repo.resolve_commit(&spec) {
            Ok(info) => info,
            Err(e) => {
                self.handle_pull_block(PullBlock {
                    branch: branch.clone(),
                    reason: PullBlockReason::NoUpstream,
                    detail: format!("{spec}: {e}"),
                    remote_spec: Some(spec),
                });
                return;
            }
        };
        if local.id == remote_info.id {
            return;
        }
        match repo.is_ancestor(&local.id, &remote_info.id) {
            Ok(true) => {}
            Ok(false) => {
                self.handle_pull_block(PullBlock {
                    branch: branch.clone(),
                    reason: PullBlockReason::Diverged,
                    detail: format!("{} -> {}", local.short_id, remote_info.short_id),
                    remote_spec: Some(spec),
                });
                return;
            }
            Err(e) => {
                self.push_log(format!(
                    "{}: {branch}: {e}",
                    translate(lang, "log.invalid_item")
                ));

                return;
            }
        }
        match repo.tracked_dirty_files() {
            Ok(files) if !files.is_empty() => {
                self.handle_pull_block(PullBlock {
                    branch: branch.clone(),
                    reason: PullBlockReason::Dirty,
                    detail: files.join(", "),
                    remote_spec: Some(spec),
                });
                return;
            }
            Ok(_) => {}
            Err(e) => {
                self.push_log(format!(
                    "{}: {branch}: {e}",
                    translate(lang, "log.invalid_item")
                ));

                return;
            }
        }
        match self.update_branch(&repo, &branch, &spec, false) {
            Ok(()) => {
                self.pull_auto_suppressed = false;
                self.push_log(format!(
                    "{}: {branch} -> {spec}",
                    translate(lang, "log.pull_updated")
                ));
            }
            Err(e) => {
                self.handle_pull_block(PullBlock {
                    branch: branch.clone(),
                    reason: PullBlockReason::PullFailed,
                    detail: e,
                    remote_spec: Some(spec),
                });
            }
        }
    }

    /// Check out `branch`, fast-forward or rebase it onto its remote
    /// tracking spec, then return to the branch execution started from.
    fn update_branch(
        &self,
        repo: &Repo,
        branch: &str,
        spec: &str,
        rebase: bool,
    ) -> Result<(), String> {
        let (remote, remote_branch) = split_remote_spec(spec);
        repo.checkout_branch(branch)?;
        let result = if rebase {
            repo.pull_rebase_autostash(remote, remote_branch)
        } else {
            repo.pull_ff_only(remote, remote_branch)
        };
        if result.is_err() && rebase {
            let _ = repo.rebase_abort();
        }
        let original = self
            .execution_original
            .clone()
            .unwrap_or_else(|| branch.to_string());
        let back = repo.checkout_branch(&original);
        match (result, back) {
            (Ok(()), Ok(())) => Ok(()),
            (Err(e), _) => Err(e),
            (Ok(()), Err(e)) => Err(e),
        }
    }

    /// Called by the main loop after the user finishes fixing things in a
    /// shell: requeue the blocked branch and re-run its update.
    pub fn resume_manual_pull(&mut self) {
        let lang = self.config.language;
        if self.stage != ExecStage::ManualPull {
            return;
        }
        self.suspend_requested = false;
        self.pull_auto_suppressed = false;
        if let Some(block) = self.pull_block.take() {
            self.push_log(format!(
                "{}: {}",
                translate(lang, "log.manual_pull_done"),
                block.branch
            ));
            if !self.pull_queue.contains(&block.branch) {
                self.pull_queue.insert(0, block.branch);
            }
        }
        self.stage = ExecStage::Pulling;
    }

    fn cancel_execution(&mut self) {
        let lang = self.config.language;
        self.stage = ExecStage::Idle;
        self.pull_block = None;
        self.pull_queue.clear();
        self.push_new_branch = None;
        self.execution_new_branch = None;
        self.execution_original = None;
        self.log
            .push(translate(lang, "log.operation_cancelled").to_string());
    }

    /// Start pushing the new branch: directly when a destination is
    /// remembered, otherwise by prompting for `remote/branch`.
    pub fn begin_push(&mut self) {
        let lang = self.config.language;
        let Some(new_name) = self.push_new_branch.clone() else {
            return;
        };
        if let Some(spec) = self
            .config
            .push_mappings
            .get(&new_name)
            .or_else(|| self.config.upstream_mappings.get(&new_name))
            .cloned()
        {
            self.do_push(&new_name, &spec);
            return;
        }
        let Some(repo) = self.repo.clone() else {
            self.stage = ExecStage::Idle;
            self.push_new_branch = None;
            self.log
                .push(translate(lang, "log.repo_not_open").to_string());
            return;
        };
        let remotes = repo.remotes();
        if remotes.is_empty() {
            self.stage = ExecStage::Idle;
            self.push_new_branch = None;
            self.log_status(translate(lang, "log.no_remote").to_string(), true);
            return;
        }
        let default_remote = if remotes.len() == 1 {
            remotes[0].clone()
        } else if remotes.iter().any(|r| r == "origin") {
            "origin".to_string()
        } else {
            remotes[0].clone()
        };
        self.stage = ExecStage::Idle;
        self.start_prompt(PromptKind::PushRemote);
        self.input_buffer = format!("{default_remote}/{new_name}");
    }

    fn do_push(&mut self, new_name: &str, spec: &str) {
        let lang = self.config.language;
        self.stage = ExecStage::Idle;
        self.push_new_branch = None;
        let (remote, remote_branch) = split_remote_spec(spec);
        self.push_log(format!(
            "{}: {new_name} -> {spec}",
            translate(lang, "log.push_started")
        ));
        let Some(repo) = self.repo.clone() else {
            self.log
                .push(translate(lang, "log.repo_not_open").to_string());
            return;
        };
        match repo.push(remote, new_name, remote_branch) {
            Ok(()) => {
                self.config
                    .push_mappings
                    .insert(new_name.to_string(), spec.to_string());
                self.config
                    .upstream_mappings
                    .insert(new_name.to_string(), spec.to_string());
                self.persist_config();
                self.log_status(
                    format!("{}: {spec}", translate(lang, "log.push_done")),
                    false,
                );
            }
            Err(e) => {
                self.log_status(format!("{}: {e}", translate(lang, "log.push_failed")), true);
            }
        }
    }

    pub fn handle_key(&mut self, key: KeyEvent) {
        // While a footer prompt is active, keys edit the prompt text
        // instead of triggering global shortcuts.
        if self.prompt.is_some() {
            match key.code {
                KeyCode::Esc => self.cancel_prompt(),
                KeyCode::Enter => self.submit_prompt(),
                KeyCode::Backspace => {
                    self.input_buffer.pop();
                }
                KeyCode::Char(c) if !c.is_control() => self.input_buffer.push(c),
                _ => {}
            }
            return;
        }
        // Fatal-error popup: dismiss with Enter/Esc, copy with 'c'.
        if self.error_popup.is_some() {
            match key.code {
                KeyCode::Enter | KeyCode::Esc => self.error_popup = None,
                KeyCode::Char('c') => {
                    let lang = self.config.language;
                    let text = self.error_popup.clone().unwrap_or_default();
                    match copy_to_clipboard(&text) {
                        Ok(()) => self.log_status(
                            translate(lang, "log.copied_to_clipboard").to_string(),
                            false,
                        ),
                        Err(e) => self.log_status(
                            format!("{}: {e}", translate(lang, "log.clipboard_failed")),
                            true,
                        ),
                    }
                }
                _ => {}
            }
            return;
        }
        // Update popup: scroll release notes, choose Update/Cancel.
        if self.update_popup_open {
            match key.code {
                KeyCode::Esc => self.close_update_popup(),
                KeyCode::Left | KeyCode::Right | KeyCode::Tab => {
                    self.update_focus_update = !self.update_focus_update;
                }
                KeyCode::BackTab => {
                    self.update_focus_update = !self.update_focus_update;
                }
                KeyCode::Enter => {
                    let update = self.update_focus_update;
                    self.activate_update_button(update);
                }
                KeyCode::Down | KeyCode::Char('j') => self.scroll_update(1),
                KeyCode::Up | KeyCode::Char('k') => self.scroll_update(-1),
                KeyCode::PageDown => self.scroll_update(10),
                KeyCode::PageUp => self.scroll_update(-10),
                KeyCode::Home => self.update_scroll = 0,
                _ => {}
            }
            return;
        }
        // Branch selector: arrows/keys navigate and filter the list.
        if self.branch_picker.is_some() {
            match key.code {
                KeyCode::Esc => self.cancel_branch_picker(),
                KeyCode::Enter if key.modifiers.contains(KeyModifiers::ALT) => {
                    self.confirm_branch_picker_raw()
                }
                KeyCode::Enter => self.confirm_branch_picker(),
                KeyCode::Backspace => {
                    if let Some(picker) = &mut self.branch_picker {
                        picker.query.pop();
                        picker.selected = 0;
                    }
                    self.picker_select_exact_match();
                }
                KeyCode::Up => self.move_branch_picker(false),
                KeyCode::Down => self.move_branch_picker(true),
                KeyCode::Char(c) if !c.is_control() => {
                    if let Some(picker) = &mut self.branch_picker {
                        picker.query.push(c);
                        picker.selected = 0;
                    }
                    self.picker_select_exact_match();
                }
                _ => {}
            }
            return;
        }
        // Commit selector (autocomplete): type to filter, Enter picks the
        // highlighted suggestion, Alt+Enter uses the typed text verbatim.
        if self.commit_picker.is_some() {
            match key.code {
                KeyCode::Esc => self.cancel_commit_picker(),
                KeyCode::Enter if key.modifiers.contains(KeyModifiers::ALT) => {
                    self.confirm_commit_picker_raw()
                }
                KeyCode::Enter => self.confirm_commit_picker(),
                KeyCode::Backspace => {
                    if let Some(picker) = &mut self.commit_picker {
                        picker.query.pop();
                        picker.selected = 0;
                    }
                    self.commit_picker_select_exact();
                }
                KeyCode::Up => self.move_commit_picker(false),
                KeyCode::Down => self.move_commit_picker(true),
                KeyCode::Char(c) if !c.is_control() => {
                    if let Some(picker) = &mut self.commit_picker {
                        picker.query.push(c);
                        picker.selected = 0;
                    }
                    self.commit_picker_select_exact();
                }
                _ => {}
            }
            return;
        }
        // Modal dialogs for the pull/push phases take over the keyboard.
        if self.stage == ExecStage::PullBlocked {
            if let Some(block) = self.pull_block.clone() {
                match key.code {
                    KeyCode::Char('1') => {
                        self.pull_block = None;
                        self.stage = ExecStage::Pulling;
                        self.apply_pull_choice(PullBlocked::Skip, &block);
                    }
                    KeyCode::Char('2') => {
                        self.pull_block = None;
                        self.stage = ExecStage::Pulling;
                        self.apply_pull_choice(PullBlocked::Rebase, &block);
                    }
                    KeyCode::Char('3') => {
                        self.stage = ExecStage::ManualPull;
                        self.suspend_requested = true;
                    }
                    KeyCode::Esc => self.cancel_execution(),
                    _ => {}
                }
            }
            return;
        }
        if self.stage == ExecStage::ManualPull {
            return; // terminal is suspended; the main loop resumes us
        }
        if self.stage == ExecStage::PushPrompt {
            // Enter deliberately does not confirm here: it is the key that
            // started execution, and an accidental second press must not
            // push before the dialog has been read.
            match key.code {
                KeyCode::Char('y') => self.begin_push(),
                KeyCode::Char('n') | KeyCode::Esc => {
                    let lang = self.config.language;
                    self.stage = ExecStage::Idle;
                    let declined = self.push_new_branch.take();
                    self.log_status(
                        match declined {
                            Some(name) => {
                                format!("{}: {name}", translate(lang, "log.push_skipped"))
                            }
                            None => translate(lang, "log.push_skipped").to_string(),
                        },
                        false,
                    );
                }
                _ => {}
            }
            return;
        }
        if self.stage == ExecStage::Conflict {
            match key.code {
                KeyCode::Char('1') => self.resolve_conflict(ConflictChoice::Theirs),
                KeyCode::Char('2') => self.resolve_conflict(ConflictChoice::Ours),
                KeyCode::Char('3') => self.resolve_conflict(ConflictChoice::Skip),
                KeyCode::Char('4') => self.resolve_conflict(ConflictChoice::Abort),
                KeyCode::Char('5') => self.resolve_conflict(ConflictChoice::Manual),
                KeyCode::Char('6') => self.resolve_conflict(ConflictChoice::AiFix),
                _ => {}
            }
            return;
        }
        if self.stage == ExecStage::ConfirmAbort {
            match key.code {
                KeyCode::Char('y') => {
                    if let Some(repo) = self.repo.clone() {
                        self.rollback_operation(&repo);
                    }
                }
                KeyCode::Char('n') | KeyCode::Esc => {
                    self.stage = ExecStage::Conflict;
                }
                _ => {}
            }
            return;
        }
        if self.stage == ExecStage::ManualConflict {
            return; // terminal is suspended; the main loop resumes us
        }
        if self.stage == ExecStage::AiFixWait {
            match key.code {
                KeyCode::Enter => self.ai_fix_done(),
                KeyCode::Esc => self.stage = ExecStage::Conflict,
                _ => {}
            }
            return;
        }
        if self.stage == ExecStage::DoneReport {
            match key.code {
                KeyCode::Enter | KeyCode::Esc => self.dismiss_done_report(),
                _ => {}
            }
            return;
        }
        if self.stage == ExecStage::ResumePrompt {
            match key.code {
                KeyCode::Char('y') | KeyCode::Enter => {
                    let lang = self.config.language;
                    if let Some(op) = &self.operation {
                        self.push_log(format!(
                            "{}: {}",
                            translate(lang, "log.operation_resumed"),
                            op.new_branch
                        ));
                    }
                    self.stage = ExecStage::Pulling;
                }
                KeyCode::Char('n') | KeyCode::Esc => {
                    if let Some(repo) = self.repo.clone() {
                        self.rollback_operation(&repo);
                    } else {
                        self.clear_operation();
                        self.stage = ExecStage::Idle;
                    }
                }
                _ => {}
            }
            return;
        }
        // Keyboard focus for the three branch fields on the Cherry-pick
        // tab: Tab cycles Source -> Base -> New, and leaving the last one
        // resumes normal tab switching. Enter opens the focused field's
        // picker; Esc drops focus (instead of quitting).
        if self.tab == Tab::CherryPick && self.stage == ExecStage::Idle {
            match key.code {
                KeyCode::Tab => {
                    match self.focused_branch {
                        None => self.focused_branch = Some(BranchTarget::Source),
                        Some(BranchTarget::Source) => {
                            self.focused_branch = Some(BranchTarget::Base)
                        }
                        Some(BranchTarget::Base) => {
                            self.focused_branch = Some(BranchTarget::NewBranch)
                        }
                        Some(BranchTarget::NewBranch) => {
                            self.focused_branch = None;
                            self.tab = self.tab.next();
                        }
                    }
                    return;
                }
                KeyCode::BackTab => {
                    match self.focused_branch {
                        Some(BranchTarget::NewBranch) => {
                            self.focused_branch = Some(BranchTarget::Base)
                        }
                        Some(BranchTarget::Base) => {
                            self.focused_branch = Some(BranchTarget::Source)
                        }
                        Some(BranchTarget::Source) => {
                            self.focused_branch = None;
                            self.tab = self.tab.prev();
                        }
                        None => self.tab = self.tab.prev(),
                    }
                    return;
                }
                KeyCode::Enter if self.focused_branch.is_some() => {
                    let target = self.focused_branch.expect("focused branch");
                    self.start_branch_picker(target);
                    return;
                }
                KeyCode::Esc if self.focused_branch.is_some() => {
                    self.focused_branch = None;
                    return;
                }
                _ => {}
            }
        }
        // Alt+Up/Down reorders items on the Cherry-pick tab.
        if self.tab == Tab::CherryPick && key.modifiers.contains(KeyModifiers::ALT) {
            match key.code {
                KeyCode::Up => {
                    self.move_selected_item(-1);
                    return;
                }
                KeyCode::Down => {
                    self.move_selected_item(1);
                    return;
                }
                _ => {}
            }
        }
        match key.code {
            KeyCode::Char('q') | KeyCode::Esc => self.should_quit = true,
            KeyCode::Tab => self.tab = self.tab.next(),
            KeyCode::BackTab => self.tab = self.tab.prev(),
            KeyCode::Char(c @ '1'..='5') => {
                self.tab = Tab::from_index((c as usize) - ('1' as usize));
            }
            KeyCode::Up if self.tab == Tab::Settings => {
                self.settings_index = (self.settings_index + SETTINGS_ROWS - 1) % SETTINGS_ROWS;
            }
            KeyCode::Down if self.tab == Tab::Settings => {
                self.settings_index = (self.settings_index + 1) % SETTINGS_ROWS;
            }
            KeyCode::Left | KeyCode::Char('h') if self.tab == Tab::Settings => {
                self.change_setting(false);
            }
            KeyCode::Right | KeyCode::Char('l') | KeyCode::Enter if self.tab == Tab::Settings => {
                self.change_setting(true);
            }
            KeyCode::Up if self.tab == Tab::Log => self.scroll_log(-1),
            KeyCode::Down if self.tab == Tab::Log => self.scroll_log(1),
            // Graph tab: select commits and turn them into items.
            KeyCode::Up | KeyCode::Char('k') if self.tab == Tab::Graph => {
                self.move_graph_selection(false, 1);
            }
            KeyCode::Down | KeyCode::Char('j') if self.tab == Tab::Graph => {
                self.move_graph_selection(true, 1);
            }
            KeyCode::PageDown if self.tab == Tab::Graph => {
                self.move_graph_selection(true, 10);
            }
            KeyCode::PageUp if self.tab == Tab::Graph => {
                self.move_graph_selection(false, 10);
            }
            KeyCode::Enter if self.tab == Tab::About => self.open_update_popup(),
            KeyCode::Enter if self.tab == Tab::Graph => self.graph_pick_enter(),
            KeyCode::Char('m') if self.tab == Tab::Graph => {
                self.graph_add_merge_selected();
            }
            // Cherry-pick tab shortcuts (outside a prompt).
            KeyCode::Char('s') if matches!(self.tab, Tab::CherryPick | Tab::Graph) => {
                self.start_branch_picker(BranchTarget::Source);
            }
            KeyCode::Char('b') if matches!(self.tab, Tab::CherryPick | Tab::Graph) => {
                self.start_branch_picker(BranchTarget::Base);
            }
            KeyCode::Char('n') if matches!(self.tab, Tab::CherryPick | Tab::Graph) => {
                self.start_branch_picker(BranchTarget::NewBranch);
            }
            KeyCode::Char('c') if self.tab == Tab::CherryPick => {
                self.clear_items();
            }
            KeyCode::Char('f') if matches!(self.tab, Tab::CherryPick | Tab::Graph) => {
                self.start_commit_picker(CommitTarget::From);
            }
            KeyCode::Char('m') if self.tab == Tab::CherryPick => {
                self.start_commit_picker(CommitTarget::Merge);
            }
            KeyCode::Up if self.tab == Tab::CherryPick => {
                self.selected_item = self.selected_item.saturating_sub(1);
            }
            KeyCode::Down if self.tab == Tab::CherryPick && !self.items.is_empty() => {
                self.selected_item = (self.selected_item + 1).min(self.items.len() - 1);
            }
            KeyCode::Char('x') | KeyCode::Delete if self.tab == Tab::CherryPick => {
                self.remove_selected_item();
            }
            KeyCode::Char('t') if self.tab == Tab::CherryPick => {
                self.toggle_selected_marker();
            }
            KeyCode::PageDown if self.tab == Tab::CherryPick => {
                self.preview_scroll = self.preview_scroll.saturating_add(5);
            }
            KeyCode::PageUp if self.tab == Tab::CherryPick => {
                self.preview_scroll = self.preview_scroll.saturating_sub(5);
            }
            KeyCode::Enter if self.tab == Tab::CherryPick => self.execute(),
            _ => {}
        }
    }

    /// Apply the next (`forward`) or previous setting value to the
    /// selected Settings row and persist the config immediately.
    fn change_setting(&mut self, forward: bool) {
        match self.settings_index {
            0 => {
                self.config.language = if forward {
                    self.config.language.next()
                } else {
                    self.config.language.prev()
                };
            }
            1 => self.config.show_remote_branches = !self.config.show_remote_branches,
            2 => self.config.ask_before_push = !self.config.ask_before_push,
            3 => {
                self.config.pull_blocked = if forward {
                    self.config.pull_blocked.next()
                } else {
                    self.config.pull_blocked.prev()
                };
            }
            4 => {
                self.config.icon_style = if forward {
                    self.config.icon_style.next()
                } else {
                    self.config.icon_style.prev()
                };
            }
            _ => {
                self.config.log_mode = if forward {
                    self.config.log_mode.next()
                } else {
                    self.config.log_mode.prev()
                };
            }
        }
        self.persist_config();
    }

    /// Move the Settings selection by one row (used by mouse wheel).
    pub fn move_setting_selection(&mut self, down: bool) {
        self.settings_index = if down {
            (self.settings_index + 1) % SETTINGS_ROWS
        } else {
            (self.settings_index + SETTINGS_ROWS - 1) % SETTINGS_ROWS
        };
    }

    /// Advance the selected setting to its next value (mouse click on the
    /// already-selected row; equivalent to Right/Enter).
    pub fn activate_selected_setting(&mut self) {
        self.change_setting(true);
    }

    fn persist_config(&mut self) {
        let lang = self.config.language;
        if let Some(path) = self.config_path.clone() {
            match save_config(&path, &self.config) {
                Ok(()) => self
                    .log
                    .push(translate(lang, "log.settings_saved").to_string()),
                Err(e) => self.push_log(format!(
                    "{}: {e}",
                    translate(lang, "log.config_save_failed")
                )),
            }
        }
    }

    /// Human-readable current value of a Settings row, localized.
    pub fn setting_value(&self, row: usize) -> String {
        match row {
            0 => match self.config.language {
                Lang::En => "English".to_string(),
                Lang::Vi => "Tiếng Việt".to_string(),
                Lang::Ja => "日本語".to_string(),
            },
            1 => self.bool_str(self.config.show_remote_branches),
            2 => self.bool_str(self.config.ask_before_push),
            3 => match self.config.pull_blocked {
                PullBlocked::Ask => self.t("settings.pull.ask").to_string(),
                PullBlocked::Skip => self.t("settings.pull.skip").to_string(),
                PullBlocked::Rebase => self.t("settings.pull.rebase").to_string(),
            },
            4 => match self.config.icon_style {
                IconStyle::Unicode => self.t("settings.icon_style.unicode").to_string(),
                IconStyle::Emoji => self.t("settings.icon_style.emoji").to_string(),
                IconStyle::Ascii => self.t("settings.icon_style.ascii").to_string(),
                IconStyle::NerdFont => self.t("settings.icon_style.nerd_font").to_string(),
            },
            _ => match self.config.log_mode {
                LogMode::Follow => self.t("settings.log_mode.follow").to_string(),
                LogMode::Clear => self.t("settings.log_mode.clear").to_string(),
            },
        }
    }

    fn bool_str(&self, value: bool) -> String {
        self.t(if value { "common.on" } else { "common.off" })
            .to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crossterm::event::{KeyEventKind, KeyModifiers};

    fn key(code: KeyCode) -> KeyEvent {
        KeyEvent {
            code,
            modifiers: KeyModifiers::NONE,
            kind: KeyEventKind::Press,
            state: crossterm::event::KeyEventState::NONE,
        }
    }

    fn test_app() -> App {
        use std::sync::atomic::{AtomicUsize, Ordering};
        static COUNTER: AtomicUsize = AtomicUsize::new(0);
        let unique = COUNTER.fetch_add(1, Ordering::Relaxed);
        let dir =
            std::env::temp_dir().join(format!("gpk-tui-app-test-{}-{unique}", std::process::id()));
        App::new(
            ProjectConfig::default(),
            Some(dir.join("gpk-tui").join("config.toml")),
        )
    }

    #[test]
    fn tab_cycles_and_direct_select() {
        let mut app = test_app();
        assert_eq!(app.tab, Tab::CherryPick);
        // Tab cycles branch-field focus on Cherry-pick before switching tabs.
        app.handle_key(key(KeyCode::Tab));
        assert_eq!(app.tab, Tab::CherryPick);
        assert_eq!(app.focused_branch, Some(BranchTarget::Source));
        app.handle_key(key(KeyCode::Tab));
        assert_eq!(app.focused_branch, Some(BranchTarget::Base));
        app.handle_key(key(KeyCode::Tab));
        assert_eq!(app.focused_branch, Some(BranchTarget::NewBranch));
        app.handle_key(key(KeyCode::Tab));
        assert_eq!(app.tab, Tab::Graph);
        assert_eq!(app.focused_branch, None);
        app.handle_key(key(KeyCode::BackTab));
        assert_eq!(app.tab, Tab::CherryPick);
        // Enter opens the focused field's picker; Esc closes picker, then focus.
        app.handle_key(key(KeyCode::Tab));
        assert_eq!(app.focused_branch, Some(BranchTarget::Source));
        app.handle_key(key(KeyCode::Enter));
        assert!(app.branch_picker.is_some());
        app.handle_key(key(KeyCode::Esc));
        assert!(app.branch_picker.is_none());
        // Closing the picker also drops field focus, so Enter executes again.
        assert_eq!(app.focused_branch, None);
        app.handle_key(key(KeyCode::Char('3')));
        assert_eq!(app.tab, Tab::Settings);
        app.handle_key(key(KeyCode::Char('4')));
        assert_eq!(app.tab, Tab::Log);
        app.handle_key(key(KeyCode::Char('q')));
        assert!(app.should_quit);
    }

    #[test]
    fn settings_change_cycles_language_and_persists() {
        let mut app = test_app();
        app.handle_key(key(KeyCode::Char('3')));
        assert_eq!(app.tab, Tab::Settings);
        app.handle_key(key(KeyCode::Right));
        assert_eq!(app.config.language, Lang::Vi);
        app.handle_key(key(KeyCode::Right));
        assert_eq!(app.config.language, Lang::Ja);
        app.handle_key(key(KeyCode::Left));
        assert_eq!(app.config.language, Lang::Vi);
        let path = app.config_path.clone().unwrap();
        let (loaded, _) = crate::config::load(&path).expect("persisted config");
        assert_eq!(loaded.language, Lang::Vi);
        let _ = std::fs::remove_dir_all(path.parent().unwrap().parent().unwrap());
    }

    #[test]
    fn settings_toggle_and_row_navigation() {
        let mut app = test_app();
        app.handle_key(key(KeyCode::Char('3')));
        app.handle_key(key(KeyCode::Down));
        assert_eq!(app.settings_index, 1);
        app.handle_key(key(KeyCode::Enter));
        assert!(!app.config.show_remote_branches);
        app.handle_key(key(KeyCode::Down));
        app.handle_key(key(KeyCode::Down));
        assert_eq!(app.settings_index, 3);
        app.handle_key(key(KeyCode::Right));
        assert_eq!(app.config.pull_blocked, PullBlocked::Skip);
        app.handle_key(key(KeyCode::Up));
        assert_eq!(app.settings_index, 2);
        app.handle_key(key(KeyCode::Down));
        app.handle_key(key(KeyCode::Down));
        assert_eq!(app.settings_index, 4);
        assert_eq!(app.config.icon_style, IconStyle::Unicode);
        app.handle_key(key(KeyCode::Right));
        assert_eq!(app.config.icon_style, IconStyle::Emoji);
        app.handle_key(key(KeyCode::Left));
        assert_eq!(app.config.icon_style, IconStyle::Unicode);
        app.handle_key(key(KeyCode::Down));
        assert_eq!(app.settings_index, 5);
        assert_eq!(app.config.log_mode, LogMode::Follow);
        app.handle_key(key(KeyCode::Right));
        assert_eq!(app.config.log_mode, LogMode::Clear);
        app.handle_key(key(KeyCode::Left));
        assert_eq!(app.config.log_mode, LogMode::Follow);
        // The choice is persisted to the project config file.
        let path = app.config_path.clone().unwrap();
        let (loaded, _) = crate::config::load(&path).expect("persisted config");
        assert_eq!(loaded.log_mode, LogMode::Follow);
    }

    #[test]
    fn prompt_flow_adds_items_and_remembers_branches() {
        let fx = crate::git::test_fixture::build();
        let mut app = test_app();
        app.attach_repo(crate::git::Repo::open(&fx.dir).expect("open fixture"));

        // 'm' opens the commit autocomplete; confirming adds a validated
        // Merge item (stored by full id) and immediately opens the next
        // entry line (todo-list chaining).
        app.handle_key(key(KeyCode::Char('m')));
        assert_eq!(
            app.commit_picker.as_ref().expect("commit picker").target,
            CommitTarget::Merge
        );
        app.commit_picker.as_mut().expect("picker").query = fx.merge.clone();
        app.handle_key(key(KeyCode::Enter));
        assert_eq!(
            app.items,
            vec![ItemSpec::Merge {
                commit: fx.merge.clone(),
                include_marker: true,
            }]
        );
        assert_eq!(
            app.commit_picker.as_ref().expect("chained picker").target,
            CommitTarget::Merge
        );
        app.handle_key(key(KeyCode::Esc));
        assert!(app.commit_picker.is_none());

        // 'f' opens the autocomplete for From, then To.
        app.handle_key(key(KeyCode::Char('f')));
        assert_eq!(
            app.commit_picker.as_ref().expect("from picker").target,
            CommitTarget::From
        );
        app.commit_picker.as_mut().expect("picker").query = fx.test_pre.clone();
        app.handle_key(key(KeyCode::Enter));
        assert_eq!(
            app.commit_picker.as_ref().expect("to picker").target,
            CommitTarget::To
        );
        app.commit_picker.as_mut().expect("picker").query = fx.temp_tip.clone();
        app.handle_key(key(KeyCode::Enter));
        // Chained: a fresh From entry is already open.
        assert_eq!(
            app.commit_picker.as_ref().expect("chained picker").target,
            CommitTarget::From
        );
        app.handle_key(key(KeyCode::Esc));
        assert_eq!(
            app.items[1],
            ItemSpec::FromTo {
                from: fx.test_pre.clone(),
                to: fx.temp_tip.clone(),
            }
        );

        // 's' opens the branch selector, pre-selecting the suggested
        // source branch ("test" exists); Enter confirms it.
        app.handle_key(key(KeyCode::Char('s')));
        let picker = app.branch_picker.clone().expect("branch picker");
        assert_eq!(picker.target, BranchTarget::Source);
        let options = app.branch_picker_options();
        assert_eq!(options[picker.selected].name, "test");
        app.handle_key(key(KeyCode::Enter));
        assert!(app.branch_picker.is_none());
        assert_eq!(app.config.source_branch.as_deref(), Some("test"));
        // Changing a branch parameter clears the previously selected items.
        assert!(app.items.is_empty());

        app.repo = None;
        app.handle_key(key(KeyCode::Char('x')));
        assert_eq!(app.items.len(), 0);

        let _ = std::fs::remove_dir_all(&fx.dir);
    }

    #[test]
    fn new_branch_prompt_sets_name_on_enter() {
        let mut app = test_app();
        app.handle_key(key(KeyCode::Char('n')));
        assert_eq!(
            app.branch_picker.as_ref().expect("picker").target,
            BranchTarget::NewBranch
        );
        for c in "feature/typed".chars() {
            app.handle_key(key(KeyCode::Char(c)));
        }
        assert_eq!(
            app.branch_picker.as_ref().expect("picker").query,
            "feature/typed"
        );
        app.handle_key(key(KeyCode::Enter));
        assert!(app.branch_picker.is_none());
        assert_eq!(app.config.last_new_branch.as_deref(), Some("feature/typed"));
        assert!(app.log.iter().any(|l| l.contains("New branch set to")));

        // 'n' also works from the Graph tab (where items are picked).
        app.tab = Tab::Graph;
        app.handle_key(key(KeyCode::Char('n')));
        assert_eq!(
            app.branch_picker.as_ref().expect("picker").target,
            BranchTarget::NewBranch
        );
        app.branch_picker.as_mut().expect("picker").query.clear();
        for c in "feature/from-graph".chars() {
            app.handle_key(key(KeyCode::Char(c)));
        }
        app.handle_key(key(KeyCode::Enter));
        assert_eq!(
            app.config.last_new_branch.as_deref(),
            Some("feature/from-graph")
        );
    }

    #[test]
    fn preview_dedups_items_and_excludes_base_commits() {
        let fx = crate::git::test_fixture::build();
        let mut app = test_app();
        app.attach_repo(crate::git::Repo::open(&fx.dir).expect("open fixture"));
        app.config.base_branch = Some("staging".to_string());
        app.items = vec![
            ItemSpec::Merge {
                commit: fx.merge.clone(),
                include_marker: true,
            },
            ItemSpec::FromTo {
                from: fx.test_pre.clone(),
                to: fx.temp_tip.clone(),
            },
        ];
        app.rebuild_preview();

        assert_eq!(app.preview.len(), 2);
        let first_subjects: Vec<&str> = app.preview[0]
            .commits
            .iter()
            .map(|c| c.info.subject.as_str())
            .collect();
        assert_eq!(first_subjects, ["a", "b", "c"]);
        assert!(
            app.preview[0]
                .commits
                .iter()
                .all(|c| c.status == PreviewStatus::Include)
        );
        let marker = app.preview[0].marker.clone().expect("merge marker");
        assert_eq!(marker.merge.id, fx.merge);
        assert_eq!(marker.carried.len(), 3);
        assert!(
            app.preview[1]
                .commits
                .iter()
                .all(|c| c.status == PreviewStatus::Duplicate)
        );

        // With `test` as base, every carried commit is already reachable.
        app.config.base_branch = Some("test".to_string());
        app.rebuild_preview();
        assert!(
            app.preview[0]
                .commits
                .iter()
                .all(|c| c.status == PreviewStatus::InBase)
        );

        app.repo = None;
        let _ = std::fs::remove_dir_all(&fx.dir);
    }

    #[test]
    fn execute_creates_branch_with_cherry_picks_and_marker() {
        let fx = crate::git::test_fixture::build();
        let mut app = test_app();
        app.attach_repo(crate::git::Repo::open(&fx.dir).expect("open fixture"));
        app.config.base_branch = Some("staging".to_string());
        app.config.pull_blocked = PullBlocked::Skip; // fixture has no remote
        app.config.last_new_branch = Some("feature/executed".to_string());
        app.items = vec![ItemSpec::Merge {
            commit: fx.merge.clone(),
            include_marker: true,
        }];
        app.rebuild_preview();

        let staging_before = app
            .repo
            .as_ref()
            .unwrap()
            .resolve_commit("staging")
            .unwrap();
        app.execute();
        app.drive_execution();

        let repo = app.repo.clone().expect("repo still attached");
        assert_eq!(
            repo.current_branch().expect("current branch").as_deref(),
            Some("feature/executed")
        );
        // Tip is the marker: subject of the original merge, body listing
        // every carried commit.
        let marker = repo.resolve_commit("feature/executed").expect("new tip");
        assert_eq!(marker.subject, "Merge branch 'temp' into 'test'");
        let message = repo
            .commit_message("feature/executed")
            .expect("marker message");
        assert!(message.contains(&format!("Original merge commit: {}", fx.merge)));
        for (hash, subject) in [(&fx.a, "a"), (&fx.b, "b"), (&fx.c, "c")] {
            assert!(
                message.contains(&format!("- {} {subject}", &hash[..7])),
                "marker body missing {subject}:\n{message}"
            );
        }
        // Marker parent is the last cherry-picked commit (subject "c";
        // its hash differs from the original because the parent changed),
        // and the base branch did not move.
        assert_eq!(marker.parents.len(), 1);
        assert_eq!(
            repo.resolve_commit(&marker.parents[0])
                .expect("marker parent")
                .subject,
            "c"
        );
        assert_eq!(
            repo.resolve_commit("staging").expect("staging").id,
            staging_before.id
        );
        assert!(app.log.iter().any(|l| l.contains("completed")));
        // The outcome is also surfaced as a status line on the Cherry tab.
        assert!(!app.status_is_error);
        assert!(
            app.status_message
                .as_deref()
                .unwrap_or_default()
                .contains("completed")
        );

        // Declining the push updates the status line; running again then
        // reports the existing branch right there (not just in the Log).
        app.handle_key(key(KeyCode::Char('n')));
        assert!(
            app.status_message
                .as_deref()
                .unwrap_or_default()
                .contains("Push skipped")
        );
        app.execute();
        assert!(
            app.status_is_error,
            "status={:?} stage={:?} log={:?}",
            app.status_message, app.stage, app.log
        );
        assert!(
            app.status_message
                .as_deref()
                .unwrap_or_default()
                .contains("already exists")
        );

        app.repo = None;
        let _ = std::fs::remove_dir_all(&fx.dir);
    }

    #[test]
    fn execute_without_marker_omits_marker_commit() {
        let fx = crate::git::test_fixture::build();
        let mut app = test_app();
        app.attach_repo(crate::git::Repo::open(&fx.dir).expect("open fixture"));
        app.config.base_branch = Some("staging".to_string());
        app.config.pull_blocked = PullBlocked::Skip;
        app.config.last_new_branch = Some("feature/no-marker".to_string());
        app.items = vec![ItemSpec::Merge {
            commit: fx.merge.clone(),
            include_marker: false,
        }];
        app.rebuild_preview();
        assert!(app.preview[0].marker.is_none());

        app.execute();
        app.drive_execution();
        assert_eq!(app.stage, ExecStage::PushPrompt);
        let repo = app.repo.clone().expect("repo");
        assert_eq!(
            repo.resolve_commit("feature/no-marker")
                .expect("tip")
                .subject,
            "c"
        );
        app.handle_key(key(KeyCode::Char('n')));
        app.repo = None;
        let _ = std::fs::remove_dir_all(&fx.dir);
    }

    #[test]
    fn completion_report_waits_for_dismiss_before_push_prompt() {
        let fx = crate::git::test_fixture::build();
        let mut app = merge_app(&fx, "feature/report");
        app.config.pull_blocked = PullBlocked::Skip;
        app.execute();
        // Tick manually (not drive_execution, which auto-dismisses) so the
        // report stage itself is observable.
        let mut guard = 0;
        while app.stage == ExecStage::Pulling && guard < 100 {
            app.tick_execution();
            guard += 1;
        }
        assert_eq!(app.stage, ExecStage::DoneReport);
        let report = app.last_report.clone().expect("execution report");
        assert_eq!(report.new_branch, "feature/report");
        assert_eq!(report.base_branch, "staging");
        assert_eq!(report.picked, 3);
        assert_eq!(report.markers, 1);

        app.handle_key(key(KeyCode::Enter));
        assert_eq!(app.stage, ExecStage::PushPrompt);
        app.handle_key(key(KeyCode::Char('n')));
        app.repo = None;
        let _ = std::fs::remove_dir_all(&fx.dir);
    }

    #[test]
    fn progress_lines_accumulate_each_step_in_order() {
        let fx = crate::git::test_fixture::build();
        let mut app = merge_app(&fx, "feature/progress-lines");
        app.config.pull_blocked = PullBlocked::Skip;
        app.execute();
        app.drive_execution();

        let find = |needle: &str| {
            app.progress_lines
                .iter()
                .position(|l| l.contains(needle))
                .unwrap_or_else(|| {
                    panic!("progress line {needle:?} missing: {:?}", app.progress_lines)
                })
        };
        let started = find("Executing cherry-pick");
        let pulled = find("Updating branch 'staging' (1 of 1)");
        let created = find("Created branch 'feature/progress-lines' from 'staging'");
        let step1 = find("Cherry-pick step 1 of 4");
        let step4 = find("Cherry-pick step 4 of 4");
        let done = find("completed");
        assert!(started < pulled, "order: {started} !< {pulled}");
        assert!(pulled < created, "order: {pulled} !< {created}");
        assert!(created < step1, "order: {created} !< {step1}");
        assert!(step1 < step4, "order: {step1} !< {step4}");
        assert!(step4 < done, "order: {step4} !< {done}");
        // Every earlier line is retained, not replaced by the next step.
        assert_eq!(app.progress_lines.len(), done + 1);

        app.repo = None;
        let _ = std::fs::remove_dir_all(&fx.dir);
    }

    #[test]
    fn execute_abort_on_conflict_rolls_back() {
        let fx = crate::git::test_fixture::build();
        // staging independently creates a.txt -> cherry-picking the temp
        // commit that adds a.txt becomes an add/add conflict.
        crate::git::test_fixture::write_commit(
            &fx.dir,
            "a.txt",
            "staging version\n",
            "staging creates a",
        );
        let mut app = test_app();
        app.attach_repo(crate::git::Repo::open(&fx.dir).expect("open fixture"));
        app.config.base_branch = Some("staging".to_string());
        app.config.pull_blocked = PullBlocked::Skip; // fixture has no remote
        app.config.last_new_branch = Some("feature/rollback".to_string());
        app.items = vec![ItemSpec::FromTo {
            from: fx.test_pre.clone(),
            to: fx.temp_tip.clone(),
        }];
        app.rebuild_preview();
        app.execute();
        app.drive_execution();
        assert_eq!(app.stage, ExecStage::Conflict);
        app.handle_key(key(KeyCode::Char('4')));
        assert_eq!(app.stage, ExecStage::ConfirmAbort);
        app.handle_key(key(KeyCode::Char('y')));

        let repo = app.repo.clone().expect("repo still attached");
        assert!(
            app.log.iter().any(|l| l.contains("Rolled back")),
            "log: {:?}",
            app.log
        );
        assert_eq!(
            repo.current_branch().expect("current branch").as_deref(),
            Some("staging")
        );
        assert!(
            !repo
                .branch_exists("feature/rollback")
                .expect("branch lookup"),
            "partially created branch should be deleted on rollback"
        );
        assert!(repo.is_clean().expect("clean after rollback"));

        app.repo = None;
        let _ = std::fs::remove_dir_all(&fx.dir);
    }

    fn merge_app(fx: &crate::git::test_fixture::Fixture, new_branch: &str) -> App {
        let mut app = test_app();
        app.attach_repo(crate::git::Repo::open(&fx.dir).expect("open fixture"));
        app.config.source_branch = Some("staging".to_string());
        app.config.base_branch = Some("staging".to_string());
        app.config.last_new_branch = Some(new_branch.to_string());
        app.items = vec![ItemSpec::Merge {
            commit: fx.merge.clone(),
            include_marker: true,
        }];
        app.rebuild_preview();
        app
    }

    #[test]
    fn execute_preflight_failures_set_error_status() {
        // No repository attached at all.
        let mut bare = test_app();
        bare.execute();
        assert!(bare.status_is_error);
        assert!(
            bare.status_message
                .as_deref()
                .unwrap_or_default()
                .contains("No Git repository")
        );

        let fx = crate::git::test_fixture::build();

        let mut app = merge_app(&fx, "feature/preflight");
        app.items.clear();
        app.execute();
        assert!(app.status_is_error);
        assert!(
            app.status_message
                .as_deref()
                .unwrap_or_default()
                .contains("No items")
        );

        let mut app = merge_app(&fx, "feature/preflight");
        app.config.last_new_branch = None;
        app.execute();
        assert!(app.status_is_error);
        assert!(
            app.status_message
                .as_deref()
                .unwrap_or_default()
                .contains("new branch")
        );

        let mut app = merge_app(&fx, "feature/preflight");
        app.config.last_new_branch = Some("bad..name".to_string());
        app.execute();
        assert!(app.status_is_error);
        assert!(
            app.status_message
                .as_deref()
                .unwrap_or_default()
                .contains("Invalid item")
        );

        crate::git::test_fixture::run_git(&fx.dir, &["checkout", "--detach", "HEAD"]);
        let mut app = merge_app(&fx, "feature/preflight");
        app.execute();
        assert!(app.status_is_error);
        assert!(
            app.status_message
                .as_deref()
                .unwrap_or_default()
                .contains("Detached HEAD")
        );
        crate::git::test_fixture::run_git(&fx.dir, &["checkout", "staging"]);

        app.repo = None;
        let _ = std::fs::remove_dir_all(&fx.dir);
    }

    #[test]
    fn pull_dialog_skip_proceeds_and_remembers_choice() {
        let fx = crate::git::test_fixture::build();
        let mut app = merge_app(&fx, "feature/pull-skip");
        // Default config asks; with no remote the update blocks.
        app.execute();
        app.drive_execution();
        assert_eq!(app.stage, ExecStage::PullBlocked);
        let block = app.pull_block.clone().expect("pull block");
        assert_eq!(block.branch, "staging");
        assert_eq!(block.reason, PullBlockReason::NoUpstream);

        app.handle_key(key(KeyCode::Char('1')));
        app.drive_execution();
        // Skipped pull -> cherry-pick ran -> push prompt is showing.
        assert_eq!(app.stage, ExecStage::PushPrompt);
        // Enter alone no longer confirms the push (it also started execution).
        app.handle_key(key(KeyCode::Enter));
        assert_eq!(app.stage, ExecStage::PushPrompt);
        assert!(
            app.repo
                .as_ref()
                .unwrap()
                .branch_exists("feature/pull-skip")
                .unwrap()
        );

        app.handle_key(key(KeyCode::Char('n')));
        assert_eq!(app.stage, ExecStage::Idle);
        assert!(app.log.iter().any(|l| l.contains("Push skipped")));
        assert!(
            app.status_message
                .as_deref()
                .unwrap_or_default()
                .contains("Push skipped")
        );

        app.repo = None;
        let _ = std::fs::remove_dir_all(&fx.dir);
    }

    #[test]
    fn dirty_tree_aborts_after_pull_is_skipped() {
        let fx = crate::git::test_fixture::build();
        std::fs::write(fx.dir.join("base.txt"), "dirty\n").unwrap();
        let mut app = merge_app(&fx, "feature/dirty");
        app.config.pull_blocked = PullBlocked::Skip;
        app.execute();
        app.drive_execution();
        assert_eq!(app.stage, ExecStage::Idle);
        assert!(
            app.log.iter().any(|l| l.contains("not clean")),
            "log: {:?}",
            app.log
        );
        assert!(
            !app.repo
                .as_ref()
                .unwrap()
                .branch_exists("feature/dirty")
                .unwrap()
        );

        app.repo = None;
        let _ = std::fs::remove_dir_all(&fx.dir);
    }

    /// Fixture whose `staging` diverged locally from an advanced
    /// `origin/staging`, with an app configured to execute onto it.
    fn diverged_app() -> (
        crate::git::test_fixture::Fixture,
        std::path::PathBuf,
        std::path::PathBuf,
        App,
    ) {
        let fx = crate::git::test_fixture::build();
        let (remote, clone) = crate::git::test_fixture::make_origin(&fx);
        let repo = crate::git::Repo::open(&fx.dir).expect("open fixture");
        repo.fetch("origin").expect("fetch advanced origin");
        drop(repo);
        crate::git::test_fixture::write_commit(&fx.dir, "local.txt", "local\n", "local-diverge");
        let app = merge_app(&fx, "feature/diverged");
        (fx, remote, clone, app)
    }

    #[test]
    fn pull_rebase_choice_updates_branch_then_push_flow() {
        let (fx, remote, clone, mut app) = diverged_app();
        app.execute();
        app.drive_execution();
        assert_eq!(app.stage, ExecStage::PullBlocked);
        assert_eq!(
            app.pull_block.as_ref().expect("block").reason,
            PullBlockReason::Diverged
        );

        app.handle_key(key(KeyCode::Char('2')));
        app.drive_execution();
        assert_eq!(app.stage, ExecStage::PushPrompt);
        let repo = app.repo.clone().expect("repo");
        let subjects: Vec<String> = repo
            .expand_range("origin/staging", "feature/diverged")
            .expect("range over rebased base")
            .into_iter()
            .map(|c| c.subject)
            .collect();
        assert_eq!(
            subjects,
            [
                "local-diverge",
                "a",
                "b",
                "c",
                "Merge branch 'temp' into 'test'"
            ]
        );

        // Push: no remembered destination -> remote prompt prefilled.
        app.handle_key(key(KeyCode::Char('y')));
        assert_eq!(app.prompt, Some(PromptKind::PushRemote));
        assert_eq!(app.input_buffer, "origin/feature/diverged");
        app.handle_key(key(KeyCode::Enter));
        assert_eq!(app.stage, ExecStage::Idle);
        assert!(
            app.log.iter().any(|l| l.contains("Pushed")),
            "log: {:?}",
            app.log
        );
        assert_eq!(
            repo.resolve_commit("origin/feature/diverged")
                .expect("remote branch")
                .subject,
            "Merge branch 'temp' into 'test'"
        );
        let path = app.config_path.clone().unwrap();
        let (loaded, _) = crate::config::load(&path).expect("persisted config");
        assert_eq!(
            loaded
                .push_mappings
                .get("feature/diverged")
                .map(String::as_str),
            Some("origin/feature/diverged")
        );

        app.repo = None;
        let _ = std::fs::remove_dir_all(&clone);
        let _ = std::fs::remove_dir_all(&remote);
        let _ = std::fs::remove_dir_all(&fx.dir);
    }

    #[test]
    fn pull_manual_choice_suspends_then_resumes_after_fix() {
        let (fx, remote, clone, mut app) = diverged_app();
        app.execute();
        app.drive_execution();
        assert_eq!(app.stage, ExecStage::PullBlocked);
        app.handle_key(key(KeyCode::Char('3')));
        assert_eq!(app.stage, ExecStage::ManualPull);
        assert!(app.suspend_requested);

        // Simulate the user fixing it in a shell: drop the local commit.
        crate::git::test_fixture::run_git(&fx.dir, &["reset", "--hard", "origin/staging"]);
        app.resume_manual_pull();
        app.drive_execution();
        assert!(!app.suspend_requested);
        assert_eq!(app.stage, ExecStage::PushPrompt);
        assert!(
            app.repo
                .as_ref()
                .unwrap()
                .branch_exists("feature/diverged")
                .unwrap()
        );

        app.handle_key(key(KeyCode::Char('n')));
        app.repo = None;
        let _ = std::fs::remove_dir_all(&clone);
        let _ = std::fs::remove_dir_all(&remote);
        let _ = std::fs::remove_dir_all(&fx.dir);
    }

    /// Fixture where cherry-picking `a` onto `staging` conflicts (add/add
    /// on a.txt), configured to execute a From-To item over a..c.
    fn conflict_app() -> (crate::git::test_fixture::Fixture, App) {
        let fx = crate::git::test_fixture::build();
        crate::git::test_fixture::write_commit(
            &fx.dir,
            "a.txt",
            "staging version\n",
            "staging creates a",
        );
        let mut app = merge_app(&fx, "feature/conflict");
        app.config.pull_blocked = PullBlocked::Skip;
        app.items = vec![ItemSpec::FromTo {
            from: fx.test_pre.clone(),
            to: fx.temp_tip.clone(),
        }];
        app.rebuild_preview();
        (fx, app)
    }

    fn execute_to_conflict(app: &mut App) {
        app.execute();
        app.drive_execution();
        assert_eq!(app.stage, ExecStage::Conflict);
        let conflict = app
            .operation
            .as_ref()
            .and_then(|op| op.conflict.clone())
            .expect("conflict state");
        assert_eq!(conflict.files, ["a.txt"]);
    }

    #[test]
    fn conflict_theirs_resolves_and_continues() {
        let (fx, mut app) = conflict_app();
        execute_to_conflict(&mut app);
        app.handle_key(key(KeyCode::Char('1')));
        app.drive_execution();
        assert_eq!(app.stage, ExecStage::PushPrompt);
        assert_eq!(
            std::fs::read_to_string(fx.dir.join("a.txt"))
                .unwrap()
                .trim_end(),
            "a"
        );
        app.handle_key(key(KeyCode::Char('n')));
        app.repo = None;
        let _ = std::fs::remove_dir_all(&fx.dir);
    }

    #[test]
    fn conflict_ours_keeps_staging_version_and_continues() {
        let (fx, mut app) = conflict_app();
        execute_to_conflict(&mut app);
        app.handle_key(key(KeyCode::Char('2')));
        app.drive_execution();
        assert_eq!(app.stage, ExecStage::PushPrompt);
        assert_eq!(
            std::fs::read_to_string(fx.dir.join("a.txt"))
                .unwrap()
                .trim_end(),
            "staging version"
        );
        assert!(fx.dir.join("b.txt").exists());
        app.handle_key(key(KeyCode::Char('n')));
        app.repo = None;
        let _ = std::fs::remove_dir_all(&fx.dir);
    }

    #[test]
    fn conflict_skip_drops_the_commit_and_continues() {
        let (fx, mut app) = conflict_app();
        execute_to_conflict(&mut app);
        app.handle_key(key(KeyCode::Char('3')));
        app.drive_execution();
        assert_eq!(app.stage, ExecStage::PushPrompt);
        // Skipping `a` leaves staging's own a.txt in place.
        assert_eq!(
            std::fs::read_to_string(fx.dir.join("a.txt"))
                .unwrap()
                .trim_end(),
            "staging version"
        );
        assert!(fx.dir.join("b.txt").exists());
        app.handle_key(key(KeyCode::Char('n')));
        app.repo = None;
        let _ = std::fs::remove_dir_all(&fx.dir);
    }

    #[test]
    fn conflict_abort_needs_confirmation_then_rolls_back() {
        let (fx, mut app) = conflict_app();
        execute_to_conflict(&mut app);
        app.handle_key(key(KeyCode::Char('4')));
        assert_eq!(app.stage, ExecStage::ConfirmAbort);
        app.handle_key(key(KeyCode::Char('n')));
        assert_eq!(app.stage, ExecStage::Conflict);
        app.handle_key(key(KeyCode::Char('4')));
        app.handle_key(key(KeyCode::Char('y')));
        assert_eq!(app.stage, ExecStage::Idle);
        assert!(app.operation.is_none());
        let repo = app.repo.clone().expect("repo");
        assert_eq!(
            repo.current_branch().expect("current branch").as_deref(),
            Some("staging")
        );
        assert!(
            !repo
                .branch_exists("feature/conflict")
                .expect("branch lookup")
        );
        assert!(repo.is_clean().expect("clean after abort"));
        app.repo = None;
        let _ = std::fs::remove_dir_all(&fx.dir);
    }

    #[test]
    fn conflict_manual_resume_finishes_pick_after_user_fix() {
        let (fx, mut app) = conflict_app();
        execute_to_conflict(&mut app);
        app.handle_key(key(KeyCode::Char('5')));
        assert_eq!(app.stage, ExecStage::ManualConflict);
        assert!(app.suspend_requested);

        // Resuming while still unmerged reopens the conflict dialog.
        std::fs::write(fx.dir.join("a.txt"), "manual version\n").unwrap();
        app.resume_manual_conflict();
        assert_eq!(app.stage, ExecStage::Conflict);
        app.handle_key(key(KeyCode::Char('5')));
        assert_eq!(app.stage, ExecStage::ManualConflict);

        crate::git::test_fixture::run_git(&fx.dir, &["add", "a.txt"]);
        app.resume_manual_conflict();
        app.drive_execution();
        assert_eq!(app.stage, ExecStage::PushPrompt);
        assert_eq!(
            std::fs::read_to_string(fx.dir.join("a.txt")).unwrap(),
            "manual version\n"
        );
        app.handle_key(key(KeyCode::Char('n')));
        app.repo = None;
        let _ = std::fs::remove_dir_all(&fx.dir);
    }

    #[test]
    fn conflict_state_survives_restart_via_operation_file() {
        let (fx, mut app) = conflict_app();
        execute_to_conflict(&mut app);
        let config_path = app.config_path.clone().expect("config path");
        let operation_path = config_path
            .parent()
            .expect("config dir")
            .join("operation.json");
        assert!(operation_path.exists(), "operation persisted to disk");

        let mut resumed = App::new(ProjectConfig::default(), Some(config_path));
        resumed.attach_repo(crate::git::Repo::open(&fx.dir).expect("open fixture"));
        assert_eq!(resumed.stage, ExecStage::Conflict);
        assert_eq!(
            resumed.operation.as_ref().expect("operation").new_branch,
            "feature/conflict"
        );
        resumed.handle_key(key(KeyCode::Char('1')));
        resumed.drive_execution();
        assert_eq!(resumed.stage, ExecStage::PushPrompt);

        app.repo = None;
        resumed.repo = None;
        let _ = std::fs::remove_dir_all(&fx.dir);
    }

    #[test]
    fn resume_prompt_abandon_rolls_back() {
        let (fx, mut app) = conflict_app();
        execute_to_conflict(&mut app);
        // Simulate a crash between steps: operation saved with no conflict.
        app.operation.as_mut().expect("operation").conflict = None;
        app.persist_operation();
        let config_path = app.config_path.clone().expect("config path");

        let mut resumed = App::new(ProjectConfig::default(), Some(config_path));
        resumed.attach_repo(crate::git::Repo::open(&fx.dir).expect("open fixture"));
        assert_eq!(resumed.stage, ExecStage::ResumePrompt);
        resumed.handle_key(key(KeyCode::Char('n')));
        assert_eq!(resumed.stage, ExecStage::Idle);
        assert!(resumed.operation.is_none());
        let repo = resumed.repo.clone().expect("repo");
        assert_eq!(
            repo.current_branch().expect("current branch").as_deref(),
            Some("staging")
        );
        assert!(
            !repo
                .branch_exists("feature/conflict")
                .expect("branch lookup")
        );

        app.repo = None;
        resumed.repo = None;
        let _ = std::fs::remove_dir_all(&fx.dir);
    }

    #[test]
    fn resume_prompt_continue_finishes_operation_after_restart() {
        let fx = crate::git::test_fixture::build();
        let mut app = test_app();
        app.attach_repo(crate::git::Repo::open(&fx.dir).expect("open fixture"));
        app.config.base_branch = Some("staging".to_string());
        app.config.pull_blocked = PullBlocked::Skip;
        app.config.last_new_branch = Some("feature/resumed".to_string());
        app.items = vec![ItemSpec::FromTo {
            from: fx.test_pre.clone(),
            to: fx.temp_tip.clone(),
        }];
        app.rebuild_preview();
        app.execute();
        // Tick until exactly the first pick (a) has been applied, then
        // "restart" with a fresh App over the same operation file.
        let mut guard = 0;
        while app.stage == ExecStage::Pulling
            && app.operation.as_ref().map(|o| o.index).unwrap_or(0) < 1
            && guard < 100
        {
            app.tick_execution();
            guard += 1;
        }
        assert_eq!(app.operation.as_ref().expect("operation").index, 1);
        let config_path = app.config_path.clone().expect("config path");
        let operation_text = std::fs::read_to_string(
            config_path
                .parent()
                .expect("config dir")
                .join("operation.json"),
        )
        .expect("operation file persisted after step 1");
        assert!(
            operation_text.contains("\"index\": 1"),
            "operation file not advanced: {operation_text}"
        );

        let mut resumed = App::new(ProjectConfig::default(), Some(config_path));
        resumed.attach_repo(crate::git::Repo::open(&fx.dir).expect("open fixture"));
        assert_eq!(resumed.stage, ExecStage::ResumePrompt);
        resumed.handle_key(key(KeyCode::Enter));
        resumed.drive_execution();
        assert_eq!(resumed.stage, ExecStage::PushPrompt);
        let repo = resumed.repo.clone().expect("repo");
        let subjects: Vec<String> = repo
            .expand_range("staging", "feature/resumed")
            .expect("resumed range")
            .into_iter()
            .map(|c| c.subject)
            .collect();
        assert_eq!(subjects, ["a", "b", "c"]);
        resumed.handle_key(key(KeyCode::Char('n')));

        app.repo = None;
        resumed.repo = None;
        let _ = std::fs::remove_dir_all(&fx.dir);
    }

    fn graph_index(app: &App, subject: &str) -> usize {
        app.graph_commits
            .iter()
            .position(|c| c.info.subject == subject)
            .expect("commit in graph")
    }

    #[test]
    fn graph_enter_picks_from_to_endpoints_and_m_adds_merge() {
        let fx = crate::git::test_fixture::build();
        let mut app = merge_app(&fx, "feature/graph-pick");
        app.last_height = 24;
        app.tab = Tab::Graph;

        app.graph_selected = graph_index(&app, "c");
        app.handle_key(key(KeyCode::Enter));
        assert_eq!(app.graph_anchor, Some(graph_index(&app, "c")));
        app.graph_selected = graph_index(&app, "test-pre");
        app.handle_key(key(KeyCode::Enter));
        assert_eq!(app.graph_anchor, None);
        assert_eq!(
            app.items.last(),
            Some(&ItemSpec::FromTo {
                from: fx.test_pre.clone(),
                to: fx.c.clone(),
            })
        );
        let subjects: Vec<&str> = app.preview[1]
            .commits
            .iter()
            .map(|c| c.info.subject.as_str())
            .collect();
        assert_eq!(subjects, ["a", "b", "c"]);

        app.graph_selected = graph_index(&app, "Merge branch 'temp' into 'test'");
        app.handle_key(key(KeyCode::Char('m')));
        assert_eq!(
            app.items.last(),
            Some(&ItemSpec::Merge {
                commit: fx.merge.clone(),
                include_marker: true,
            })
        );

        // 'm' on a non-merge commit adds nothing but surfaces the reason
        // as a visible status line instead of failing silently.
        let len = app.items.len();
        app.graph_selected = graph_index(&app, "a");
        app.handle_key(key(KeyCode::Char('m')));
        assert_eq!(app.items.len(), len);
        assert!(app.status_is_error);
        assert!(
            app.status_message
                .as_deref()
                .unwrap_or_default()
                .contains("is not a merge commit")
        );

        app.repo = None;
        let _ = std::fs::remove_dir_all(&fx.dir);
    }

    #[test]
    fn graph_selection_scrolls_and_mouse_click_selects() {
        use crossterm::event::{MouseButton, MouseEvent, MouseEventKind};
        let fx = crate::git::test_fixture::build();
        let mut app = merge_app(&fx, "feature/graph-scroll");
        // Small terminal height so the ~8-commit fixture actually scrolls.
        app.last_height = 12;
        app.tab = Tab::Graph;
        for _ in 0..20 {
            app.handle_key(key(KeyCode::Down));
        }
        assert_eq!(app.graph_selected, app.graph_commits.len() - 1);
        assert!(app.graph_scroll > 0);
        let inner = app.graph_inner_height();
        assert!(app.graph_selected >= app.graph_scroll);
        assert!(app.graph_selected < app.graph_scroll + inner);

        app.graph_scroll = 0;
        app.graph_selected = 0;
        let area = ratatui::layout::Rect::new(0, 0, 80, 24);
        // First commit row is at body.y(3) + border(1) + hint(1) + blank(1) = 6;
        // clicking one row below it selects index 1.
        crate::ui::handle_mouse(
            &mut app,
            MouseEvent {
                kind: MouseEventKind::Down(MouseButton::Left),
                column: 5,
                row: 7,
                modifiers: KeyModifiers::NONE,
            },
            area,
        );
        assert_eq!(app.graph_selected, 1);

        app.repo = None;
        let _ = std::fs::remove_dir_all(&fx.dir);
    }

    #[test]
    fn branch_picker_filters_and_can_select_remote_branch() {
        let fx = crate::git::test_fixture::build();
        let (remote, clone) = crate::git::test_fixture::make_origin(&fx);
        let mut app = merge_app(&fx, "feature/picker");

        // Typing filters the list; Enter confirms the filtered choice.
        app.start_branch_picker(BranchTarget::Base);
        for c in "test".chars() {
            app.handle_key(key(KeyCode::Char(c)));
        }
        let options = app.branch_picker_options();
        assert_eq!(options.len(), 1);
        assert_eq!(options[0].name, "test");
        app.handle_key(key(KeyCode::Enter));
        assert_eq!(app.config.base_branch.as_deref(), Some("test"));

        // Remote-tracking branches are selectable too.
        app.start_branch_picker(BranchTarget::Source);
        let options = app.branch_picker_options();
        assert!(
            options
                .iter()
                .any(|b| b.remote && b.name == "origin/staging")
        );
        let pos = options
            .iter()
            .position(|b| b.remote && b.name == "origin/staging")
            .unwrap();
        app.branch_picker.as_mut().expect("picker").selected = pos;
        app.handle_key(key(KeyCode::Enter));
        assert_eq!(app.config.source_branch.as_deref(), Some("origin/staging"));

        // Esc cancels without changing anything.
        app.start_branch_picker(BranchTarget::Base);
        app.handle_key(key(KeyCode::Esc));
        assert!(app.branch_picker.is_none());
        assert_eq!(app.config.base_branch.as_deref(), Some("test"));

        app.repo = None;
        let _ = std::fs::remove_dir_all(&clone);
        let _ = std::fs::remove_dir_all(&remote);
        let _ = std::fs::remove_dir_all(&fx.dir);
    }

    #[test]
    fn branch_picker_autocomplete_accepts_typed_unfetched_remote_branch() {
        let fx = crate::git::test_fixture::build();
        let (remote, clone) = crate::git::test_fixture::make_origin(&fx);
        let mut app = merge_app(&fx, "feature/autocomplete");

        let alt_enter = KeyEvent {
            code: KeyCode::Enter,
            modifiers: KeyModifiers::ALT,
            kind: KeyEventKind::Press,
            state: crossterm::event::KeyEventState::NONE,
        };

        // Type a remote branch that only exists on the server: it is not
        // in the suggestion list, but Alt+Enter accepts it verbatim.
        app.start_branch_picker(BranchTarget::Source);
        for c in "origin/brand-new".chars() {
            app.handle_key(key(KeyCode::Char(c)));
        }
        assert_eq!(
            app.branch_picker.as_ref().expect("picker").query,
            "origin/brand-new"
        );
        app.handle_key(alt_enter);
        assert!(app.branch_picker.is_none());
        assert_eq!(
            app.config.source_branch.as_deref(),
            Some("origin/brand-new")
        );

        // Invalid typed text is rejected and the picker stays open.
        app.start_branch_picker(BranchTarget::Base);
        for c in "bad..name".chars() {
            app.handle_key(key(KeyCode::Char(c)));
        }
        app.handle_key(alt_enter);
        assert!(app.branch_picker.is_some());
        assert_eq!(app.config.base_branch.as_deref(), Some("staging"));
        app.handle_key(key(KeyCode::Esc));

        app.repo = None;
        let _ = std::fs::remove_dir_all(&clone);
        let _ = std::fs::remove_dir_all(&remote);
        let _ = std::fs::remove_dir_all(&fx.dir);
    }

    #[test]
    fn branch_picker_enter_with_no_suggestions_uses_typed_text() {
        let fx = crate::git::test_fixture::build();
        let mut app = merge_app(&fx, "feature/autocomplete-local");
        app.start_branch_picker(BranchTarget::Base);
        for c in "feature/typed-local".chars() {
            app.handle_key(key(KeyCode::Char(c)));
        }
        assert!(app.branch_picker_options().is_empty());
        app.handle_key(key(KeyCode::Enter));
        assert!(app.branch_picker.is_none());
        assert_eq!(
            app.config.base_branch.as_deref(),
            Some("feature/typed-local")
        );

        app.repo = None;
        let _ = std::fs::remove_dir_all(&fx.dir);
    }

    #[test]
    fn commit_picker_alt_enter_resolves_typed_short_hash() {
        let fx = crate::git::test_fixture::build();
        let mut app = test_app();
        app.attach_repo(crate::git::Repo::open(&fx.dir).expect("open fixture"));
        let alt_enter = KeyEvent {
            code: KeyCode::Enter,
            modifiers: KeyModifiers::ALT,
            kind: KeyEventKind::Press,
            state: crossterm::event::KeyEventState::NONE,
        };

        app.start_commit_picker(CommitTarget::From);
        for c in fx.c[..7].chars() {
            app.handle_key(key(KeyCode::Char(c)));
        }
        app.handle_key(alt_enter);
        assert_eq!(
            app.commit_picker.as_ref().expect("to picker").target,
            CommitTarget::To
        );
        assert_eq!(app.pending_from.as_deref(), Some(fx.c.as_str()));

        // The Merge picker only offers merge commits.
        app.start_commit_picker(CommitTarget::Merge);
        let merge_options = app.commit_picker_options();
        assert_eq!(merge_options.len(), 1);
        assert!(merge_options.iter().all(|c| c.info.parents.len() >= 2));

        // Unresolvable typed text is rejected and the picker stays open.
        for c in "zzzznotrev".chars() {
            app.handle_key(key(KeyCode::Char(c)));
        }
        app.handle_key(alt_enter);
        assert!(app.commit_picker.is_some());
        assert!(app.items.is_empty());

        // A resolvable but non-merge commit typed verbatim is also
        // rejected with the picker still open.
        app.commit_picker.as_mut().expect("picker").query = fx.a[..7].to_string();
        app.handle_key(alt_enter);
        assert!(app.commit_picker.is_some());
        assert!(
            app.status_message
                .as_deref()
                .unwrap_or_default()
                .contains("is not a merge commit")
        );
        app.handle_key(key(KeyCode::Esc));

        app.repo = None;
        let _ = std::fs::remove_dir_all(&fx.dir);
    }

    #[test]
    fn config_rebase_default_applies_without_dialog() {
        let (fx, remote, clone, mut app) = diverged_app();
        app.config.pull_blocked = PullBlocked::Rebase;
        app.execute();
        app.drive_execution();
        // No dialog: straight through rebase to the push prompt.
        assert_eq!(app.stage, ExecStage::PushPrompt);
        let repo = app.repo.clone().expect("repo");
        let subjects: Vec<String> = repo
            .expand_range("origin/staging", "feature/diverged")
            .expect("range")
            .into_iter()
            .map(|c| c.subject)
            .collect();
        assert_eq!(subjects[0], "local-diverge");
        app.handle_key(key(KeyCode::Char('n')));
        app.repo = None;
        let _ = std::fs::remove_dir_all(&clone);
        let _ = std::fs::remove_dir_all(&remote);
        let _ = std::fs::remove_dir_all(&fx.dir);
    }

    #[test]
    fn execute_fast_forwards_base_before_cherry_picking() {
        let fx = crate::git::test_fixture::build();
        let (remote, clone) = crate::git::test_fixture::make_origin(&fx);
        let mut app = merge_app(&fx, "feature/ff");
        let remote_tip_before = app
            .repo
            .clone()
            .expect("repo")
            .resolve_commit("origin/staging")
            .expect("remote tip")
            .id;
        app.execute();
        app.drive_execution();
        assert_eq!(app.stage, ExecStage::PushPrompt);
        let repo = app.repo.clone().expect("repo");
        // The clone advanced origin/staging before the fixture was opened;
        // after fetch+ff, staging itself moved (not just the tracking ref).
        assert_eq!(
            repo.resolve_commit("staging").expect("staging").subject,
            "remote-advance"
        );
        let subjects: Vec<String> = repo
            .expand_range(&remote_tip_before, "feature/ff")
            .expect("range over ff-updated base")
            .into_iter()
            .map(|c| c.subject)
            .collect();
        assert_eq!(
            subjects,
            [
                "remote-advance",
                "a",
                "b",
                "c",
                "Merge branch 'temp' into 'test'"
            ]
        );
        app.handle_key(key(KeyCode::Char('n')));
        app.repo = None;
        let _ = std::fs::remove_dir_all(&clone);
        let _ = std::fs::remove_dir_all(&remote);
        let _ = std::fs::remove_dir_all(&fx.dir);
    }

    #[test]
    fn remembered_upstream_mapping_takes_precedence_and_can_fail_fetch() {
        let fx = crate::git::test_fixture::build();
        let mut app = merge_app(&fx, "feature/mapping");
        app.config
            .upstream_mappings
            .insert("staging".to_string(), "origin/staging".to_string());
        app.execute();
        app.drive_execution();
        assert_eq!(app.stage, ExecStage::PullBlocked);
        let block = app.pull_block.clone().expect("pull block");
        assert_eq!(block.reason, PullBlockReason::FetchFailed);
        assert_eq!(block.remote_spec.as_deref(), Some("origin/staging"));
        app.handle_key(key(KeyCode::Char('1')));
        app.drive_execution();
        assert_eq!(app.stage, ExecStage::PushPrompt);
        app.handle_key(key(KeyCode::Char('n')));
        app.repo = None;
        let _ = std::fs::remove_dir_all(&fx.dir);
    }

    #[test]
    fn multiple_remotes_without_upstream_blocks_then_esc_cancels() {
        let fx = crate::git::test_fixture::build();
        let remote1 = std::path::PathBuf::from(format!("{}-r1.git", fx.dir.display()));
        let remote2 = std::path::PathBuf::from(format!("{}-r2.git", fx.dir.display()));
        crate::git::test_fixture::run_git(&fx.dir, &["init", "--bare", remote1.to_str().unwrap()]);
        crate::git::test_fixture::run_git(&fx.dir, &["init", "--bare", remote2.to_str().unwrap()]);
        crate::git::test_fixture::run_git(
            &fx.dir,
            &["remote", "add", "origin", remote1.to_str().unwrap()],
        );
        crate::git::test_fixture::run_git(
            &fx.dir,
            &["remote", "add", "upstream", remote2.to_str().unwrap()],
        );

        let mut app = merge_app(&fx, "feature/multi-remote");
        app.execute();
        app.drive_execution();
        assert_eq!(app.stage, ExecStage::PullBlocked);
        assert_eq!(
            app.pull_block.as_ref().expect("block").reason,
            PullBlockReason::NoUpstream
        );
        app.handle_key(key(KeyCode::Esc));
        assert_eq!(app.stage, ExecStage::Idle);
        assert!(app.log.iter().any(|l| l.contains("cancelled")));
        assert!(
            !app.repo
                .clone()
                .expect("repo")
                .branch_exists("feature/multi-remote")
                .expect("branch lookup")
        );

        app.repo = None;
        let _ = std::fs::remove_dir_all(&fx.dir);
        let _ = std::fs::remove_dir_all(&remote1);
        let _ = std::fs::remove_dir_all(&remote2);
    }

    #[test]
    fn push_failure_is_reported_and_not_remembered() {
        let (fx, remote, clone, mut app) = diverged_app();
        app.execute();
        app.drive_execution();
        app.handle_key(key(KeyCode::Char('2'))); // rebase diverged staging
        app.drive_execution();
        assert_eq!(app.stage, ExecStage::PushPrompt);

        // Advance origin/staging from the clone so pushing the locally
        // created branch onto it is a genuine non-fast-forward.
        crate::git::test_fixture::write_commit(
            &clone,
            "advance3.txt",
            "advance3\n",
            "remote-advance-3",
        );
        crate::git::test_fixture::run_git(&clone, &["push", "origin", "staging"]);

        app.handle_key(key(KeyCode::Char('y')));
        assert_eq!(app.prompt, Some(PromptKind::PushRemote));
        app.input_buffer = "origin/staging".to_string();
        app.handle_key(key(KeyCode::Enter));
        assert_eq!(app.stage, ExecStage::Idle);
        assert!(app.status_is_error);
        assert!(
            app.status_message
                .as_deref()
                .unwrap_or_default()
                .contains("Push failed")
        );
        let path = app.config_path.clone().unwrap();
        let (loaded, _) = crate::config::load(&path).expect("persisted config");
        assert!(!loaded.push_mappings.contains_key("feature/diverged"));

        app.repo = None;
        let _ = std::fs::remove_dir_all(&clone);
        let _ = std::fs::remove_dir_all(&remote);
        let _ = std::fs::remove_dir_all(&fx.dir);
    }

    #[test]
    fn fatal_failure_status_keeps_cause_popup_and_dismisses() {
        let (fx, mut app) = conflict_app();
        execute_to_conflict(&mut app);
        let repo = app.repo.clone().expect("repo");
        app.fail_operation(&repo, "simulated git error: boom");
        assert_eq!(app.stage, ExecStage::Idle);
        assert!(app.status_is_error);
        let status = app.status_message.clone().expect("status line");
        assert!(status.contains("boom"), "status lost the cause: {status}");
        assert!(
            status.contains("Rolled back to"),
            "status lost the rollback outcome: {status}"
        );
        let popup = app.error_popup.clone().expect("error popup");
        assert!(popup.contains("boom"), "popup missing cause:\n{popup}");
        assert!(
            popup.contains("Check the Log tab"),
            "popup missing guidance:\n{popup}"
        );
        assert_eq!(
            repo.current_branch().expect("current branch").as_deref(),
            Some("staging")
        );
        assert!(
            !repo
                .branch_exists("feature/conflict")
                .expect("branch lookup")
        );

        // Enter dismisses the popup.
        app.handle_key(key(KeyCode::Enter));
        assert!(app.error_popup.is_none());

        app.repo = None;
        let _ = std::fs::remove_dir_all(&fx.dir);
    }

    #[test]
    fn conflict_ai_fix_copies_prompt_and_done_continues_after_fix() {
        let (fx, mut app) = conflict_app();
        execute_to_conflict(&mut app);
        app.handle_key(key(KeyCode::Char('6')));
        if app.stage != ExecStage::AiFixWait {
            // No clipboard tool available in this environment; nothing to
            // verify beyond that the failure was reported, not fatal.
            assert!(app.status_is_error);
            app.repo = None;
            let _ = std::fs::remove_dir_all(&fx.dir);
            return;
        }
        assert!(
            app.status_message
                .as_deref()
                .unwrap_or_default()
                .contains("copied to clipboard")
        );

        // Simulate the user applying an AI-suggested fix and staging it.
        std::fs::write(fx.dir.join("a.txt"), "ai fixed version\n").unwrap();
        crate::git::test_fixture::run_git(&fx.dir, &["add", "a.txt"]);
        app.handle_key(key(KeyCode::Enter)); // Done
        app.drive_execution();
        assert_eq!(app.stage, ExecStage::PushPrompt);
        assert_eq!(
            std::fs::read_to_string(fx.dir.join("a.txt"))
                .unwrap()
                .trim_end(),
            "ai fixed version"
        );
        app.handle_key(key(KeyCode::Char('n')));
        app.repo = None;
        let _ = std::fs::remove_dir_all(&fx.dir);
    }

    #[test]
    fn ai_fix_done_while_still_conflicting_reopens_dialog() {
        let (fx, mut app) = conflict_app();
        execute_to_conflict(&mut app);
        app.handle_key(key(KeyCode::Char('6')));
        if app.stage != ExecStage::AiFixWait {
            app.repo = None;
            let _ = std::fs::remove_dir_all(&fx.dir);
            return;
        }
        // Press Done without fixing anything: dialog must reopen with a
        // visible still-conflicting status instead of continuing blindly.
        app.handle_key(key(KeyCode::Enter));
        assert_eq!(app.stage, ExecStage::Conflict);
        assert!(app.status_is_error);
        assert!(
            app.status_message
                .as_deref()
                .unwrap_or_default()
                .contains("Still conflicting")
        );

        app.handle_key(key(KeyCode::Char('4')));
        app.handle_key(key(KeyCode::Char('y')));
        assert_eq!(app.stage, ExecStage::Idle);
        app.repo = None;
        let _ = std::fs::remove_dir_all(&fx.dir);
    }

    #[test]
    fn rebase_failure_reopens_pull_dialog_instead_of_looping() {
        // Both sides change shared.txt differently: the rebase itself will
        // conflict, so choosing "rebase" must resurface the dialog (with
        // the failure as its reason) rather than retrying forever.
        let fx = crate::git::test_fixture::build();
        let (remote, clone) = crate::git::test_fixture::make_origin(&fx);
        let repo = crate::git::Repo::open(&fx.dir).expect("open fixture");
        repo.fetch("origin").expect("fetch");
        drop(repo);
        crate::git::test_fixture::write_commit(
            &clone,
            "shared.txt",
            "remote version\n",
            "remote changes shared",
        );
        crate::git::test_fixture::run_git(&clone, &["push", "origin", "staging"]);
        crate::git::test_fixture::write_commit(
            &fx.dir,
            "shared.txt",
            "local version\n",
            "local changes shared",
        );
        let mut app = merge_app(&fx, "feature/rebase-fails");
        app.execute();
        app.drive_execution();
        assert_eq!(app.stage, ExecStage::PullBlocked);
        assert_eq!(
            app.pull_block.as_ref().expect("block").reason,
            PullBlockReason::Diverged
        );

        app.handle_key(key(KeyCode::Char('2'))); // rebase -> conflicts
        app.drive_execution();
        assert_eq!(app.stage, ExecStage::PullBlocked);
        assert_eq!(
            app.pull_block.as_ref().expect("block").reason,
            PullBlockReason::PullFailed
        );

        // Skipping now proceeds with the local tip.
        app.handle_key(key(KeyCode::Char('1')));
        app.drive_execution();
        assert_eq!(app.stage, ExecStage::PushPrompt);
        app.handle_key(key(KeyCode::Char('n')));

        app.repo = None;
        let _ = std::fs::remove_dir_all(&clone);
        let _ = std::fs::remove_dir_all(&remote);
        let _ = std::fs::remove_dir_all(&fx.dir);
    }

    #[test]
    fn push_with_remembered_mapping_skips_prompt() {
        let fx = crate::git::test_fixture::build();
        let (remote, clone) = crate::git::test_fixture::make_origin(&fx);
        let mut app = merge_app(&fx, "feature/remapped");
        app.config.pull_blocked = PullBlocked::Skip;
        app.config.ask_before_push = false;
        app.config.push_mappings.insert(
            "feature/remapped".to_string(),
            "origin/custom-dest".to_string(),
        );
        app.execute();
        app.drive_execution();
        // Executed and pushed straight to the remembered destination.
        assert_eq!(app.stage, ExecStage::Idle);
        assert!(app.prompt.is_none());
        let repo = app.repo.clone().expect("repo");
        assert_eq!(
            repo.resolve_commit("origin/custom-dest")
                .expect("dest")
                .subject,
            "Merge branch 'temp' into 'test'"
        );
        assert!(
            app.status_message
                .as_deref()
                .unwrap_or_default()
                .contains("Pushed: origin/custom-dest")
        );
        app.repo = None;
        let _ = std::fs::remove_dir_all(&clone);
        let _ = std::fs::remove_dir_all(&remote);
        let _ = std::fs::remove_dir_all(&fx.dir);
    }

    #[test]
    fn clear_log_mode_wipes_log_at_execution_start() {
        let fx = crate::git::test_fixture::build();
        let mut app = merge_app(&fx, "feature/clear-log");
        app.config.log_mode = LogMode::Clear;
        app.config.pull_blocked = PullBlocked::Skip;
        app.push_log("old line from a previous run");
        app.execute();
        app.drive_execution();
        assert_eq!(app.stage, ExecStage::PushPrompt);
        assert!(
            !app.log.iter().any(|l| l.contains("old line")),
            "clear mode should wipe prior log lines: {:?}",
            app.log
        );
        assert!(app.log.iter().any(|l| l.contains("completed")));
        app.handle_key(key(KeyCode::Char('n')));
        app.repo = None;
        let _ = std::fs::remove_dir_all(&fx.dir);
    }

    #[test]
    fn follow_log_history_survives_restart_clear_does_not() {
        let mut first = test_app();
        let path = first.config_path.clone().expect("config path");
        first.push_log("persistent line one");
        first.push_log("persistent line two");
        drop(first);

        // Reopening in Follow mode restores the previous session's lines.
        let second = App::new(ProjectConfig::default(), Some(path.clone()));
        assert!(second.log.iter().any(|l| l == "persistent line one"));
        assert!(second.log.iter().any(|l| l == "persistent line two"));
        drop(second);

        // Clear mode starts with a fresh log instead.
        let clear_config = ProjectConfig {
            log_mode: LogMode::Clear,
            ..Default::default()
        };
        let third = App::new(clear_config, Some(path.clone()));
        assert!(!third.log.iter().any(|l| l == "persistent line one"));

        let _ = std::fs::remove_dir_all(path.parent().unwrap().parent().unwrap());
    }

    #[test]
    fn key_storm_never_panics_across_states() {
        // Deterministic pseudo-random key stream against the state machine:
        // pickers, prompts, dialogs and plain tabs must all absorb it.
        let mut app = test_app();
        app.start_branch_picker(BranchTarget::Source);
        let mut state: u64 = 0x243f_6a88_85a3_08d3;
        let mut next = move || {
            state = state
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            (state >> 33) as usize
        };
        for i in 0..500 {
            let code = match next() % 12 {
                0 => KeyCode::Char('a'),
                1 => KeyCode::Char('1'),
                2 => KeyCode::Enter,
                3 => KeyCode::Esc,
                4 => KeyCode::Tab,
                5 => KeyCode::Up,
                6 => KeyCode::Down,
                7 => KeyCode::Backspace,
                8 => KeyCode::Char('x'),
                9 => KeyCode::PageDown,
                10 => KeyCode::Char('n'),
                _ => KeyCode::Left,
            };
            app.handle_key(key(code));
            if i == 250 {
                // Reopen a picker mid-storm to fuzz that path too.
                app.cancel_branch_picker();
                app.start_commit_picker(CommitTarget::Merge);
            }
        }
        // Reaching here without a panic is the assertion; the app must also
        // still be in a coherent state (no dangling picker confusion).
        let _ = (
            app.tab,
            app.stage,
            app.prompt.is_some(),
            app.branch_picker.is_some(),
        );
    }

    #[test]
    fn clear_key_and_param_change_clear_selected_items() {
        let fx = crate::git::test_fixture::build();
        let mut app = merge_app(&fx, "feature/clear-test");
        assert_eq!(app.items.len(), 1);

        // 'c' clears the selection list.
        app.handle_key(key(KeyCode::Char('c')));
        assert!(app.items.is_empty());
        assert!(app.preview.is_empty());
        assert!(
            app.status_message
                .as_deref()
                .unwrap_or_default()
                .contains("Cleared")
        );

        // Re-stage an item, then renaming the new branch also clears it.
        app.items = vec![ItemSpec::Merge {
            commit: fx.merge.clone(),
            include_marker: true,
        }];
        app.rebuild_preview();
        app.handle_key(key(KeyCode::Char('n')));
        app.branch_picker.as_mut().expect("new branch picker").query =
            "feature/renamed".to_string();
        app.handle_key(key(KeyCode::Enter));
        assert_eq!(
            app.config.last_new_branch.as_deref(),
            Some("feature/renamed")
        );
        assert!(app.items.is_empty());

        app.repo = None;
        let _ = std::fs::remove_dir_all(&fx.dir);
    }

    fn dummy_update() -> UpdateInfo {
        UpdateInfo {
            version: "99.0.0".to_string(),
            tag: "v99.0.0".to_string(),
            body: "# Changes\n\n- something **new**".to_string(),
            url: "https://example.invalid/release".to_string(),
            assets: Vec::new(),
        }
    }

    #[test]
    fn update_check_result_opens_popup_and_cancel_closes() {
        let mut app = test_app();
        let (tx, rx) = std::sync::mpsc::channel();
        app.set_update_receiver(rx);
        app.poll_background();
        assert!(app.update_info.is_none());
        tx.send(Some(dummy_update())).expect("send update");
        app.poll_background();
        assert_eq!(
            app.update_info.as_ref().map(|i| i.version.as_str()),
            Some("99.0.0")
        );
        assert!(
            app.status_message
                .as_deref()
                .unwrap_or_default()
                .contains("99.0.0")
        );

        // Enter on About opens the popup; Left/Right toggles the button.
        app.tab = Tab::About;
        app.handle_key(key(KeyCode::Enter));
        assert!(app.update_popup_open);
        assert!(app.update_focus_update);
        app.handle_key(key(KeyCode::Right));
        assert!(!app.update_focus_update);
        // Confirming Cancel closes without starting a download.
        app.handle_key(key(KeyCode::Enter));
        assert!(!app.update_popup_open);
        assert!(!app.update_downloading);

        // Reopen, choose Update: no assets -> error shown, popup stays.
        app.open_update_popup();
        app.handle_key(key(KeyCode::Enter));
        assert!(app.update_popup_open);
        assert!(!app.update_downloading);
        assert!(app.update_error.is_some());
        // Esc cancels.
        app.handle_key(key(KeyCode::Esc));
        assert!(!app.update_popup_open);
    }
}
