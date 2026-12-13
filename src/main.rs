use std::io::{self, Stdout};
use std::path::PathBuf;
use std::time::Duration;

use crossterm::{
    event::{self, DisableMouseCapture, EnableMouseCapture, Event, KeyEventKind},
    execute,
    terminal::{EnterAlternateScreen, LeaveAlternateScreen, disable_raw_mode, enable_raw_mode},
};
use ratatui::{Terminal, backend::CrosstermBackend, backend::TestBackend, layout::Rect};

use gpk_tui::app::{App, ExecStage, Tab};
use gpk_tui::config::{self, ProjectConfig};
use gpk_tui::git;
use gpk_tui::i18n::translate;
use gpk_tui::ui;
use gpk_tui::update;

fn main() -> io::Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.iter().any(|a| a == "--version" || a == "-V") {
        println!("gpk-tui {}", env!("CARGO_PKG_VERSION"));
        return Ok(());
    }

    let start = args
        .iter()
        .find(|a| !a.starts_with('-'))
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."));
    let start_abs = if start.is_absolute() {
        start.clone()
    } else {
        std::env::current_dir()?.join(&start)
    };

    let git_dir = config::find_git_dir(&start_abs);
    let config_path = git_dir.as_deref().map(config::config_path_for);
    let (config, existed, load_error) = match &config_path {
        Some(path) => match config::load(path) {
            Ok((cfg, existed)) => (cfg, existed, None),
            Err(e) => (ProjectConfig::default(), false, Some(e)),
        },
        None => (ProjectConfig::default(), false, None),
    };

    if args.iter().any(|a| a == "--check") {
        println!("gpk-tui check");
        match &config_path {
            Some(path) => println!("config: {} (exists: {existed})", path.display()),
            None => println!(
                "config: <no git repository found from {}>",
                start_abs.display()
            ),
        }
        println!("language: {}", config.language.code());
        if let Some(e) = &load_error {
            println!("config error: {e}");
        }
        match git::Repo::open(&start_abs) {
            Ok(repo) => match repo.branches(true) {
                Ok(branches) => {
                    let names: Vec<&str> = branches.iter().map(|b| b.name.as_str()).collect();
                    println!("repo: {} branch(es) [{}]", branches.len(), names.join(", "));
                    let remotes = repo.remotes();
                    if !remotes.is_empty() {
                        println!("remotes: [{}]", remotes.join(", "));
                    }
                }
                Err(e) => println!("repo: <branch listing failed: {e}>"),
            },
            Err(e) => println!("repo: <not openable: {e}>"),
        }
        return Ok(());
    }

    let mut app = App::new(config, config_path);
    // Background self-update check (skipped for --check/--snapshot runs
    // below by returning early, and whenever the env opt-out is set).
    if !args
        .iter()
        .any(|a| a == "--check" || a.starts_with("--snapshot"))
    {
        app.set_update_receiver(update::spawn_update_check());
    }
    if let Some(e) = &load_error {
        let lang = app.config.language;
        app.push_log(format!(
            "{}: {e}",
            translate(lang, "log.config_load_failed")
        ));
    }

    match git::Repo::open(&start_abs) {
        Ok(repo) => app.attach_repo(repo),
        Err(e) => {
            let lang = app.config.language;
            app.push_log(format!("{}: {e}", translate(lang, "log.repo_failed")));
        }
    }

    // `--snapshot[=tab[@WxH]]`: render one frame to stdout without a
    // terminal, for eyeballing the layout at any size.
    if let Some(spec) = args
        .iter()
        .find_map(|a| a.strip_prefix("--snapshot"))
        .map(|rest| rest.strip_prefix('=').unwrap_or(rest))
    {
        let (tab, w, h) = parse_snapshot_spec(spec);
        app.tab = tab;
        print_snapshot(&app, w, h)?;
        return Ok(());
    }

    install_panic_hook();
    let mut terminal = setup_terminal()?;
    let result = run(&mut terminal, &mut app);
    restore_terminal(&mut terminal)?;
    result
}

/// Parse a snapshot spec such as `graph@40x18` into (tab, width, height),
/// defaulting to the Cherry-pick tab at 80x24 and clamping sizes.
fn parse_snapshot_spec(spec: &str) -> (Tab, u16, u16) {
    let (tab_name, size) = match spec.split_once('@') {
        Some((tab, size)) => (tab, Some(size)),
        None => (spec, None),
    };
    let tab = match tab_name {
        "graph" => Tab::Graph,
        "settings" => Tab::Settings,
        "log" => Tab::Log,
        "about" => Tab::About,
        _ => Tab::CherryPick,
    };
    let (w, h) = size
        .and_then(|s| s.split_once('x'))
        .and_then(|(w, h)| Some((w.parse().ok()?, h.parse().ok()?)))
        .unwrap_or((80, 24));
    (tab, w.clamp(20, 300), h.clamp(10, 200))
}

/// Render the current frame into a `w`x`h` test buffer and print it as text.
fn print_snapshot(app: &App, w: u16, h: u16) -> io::Result<()> {
    let mut terminal = Terminal::new(TestBackend::new(w, h))?;
    terminal.draw(|f| ui::render(f, app))?;
    let cells: Vec<String> = terminal
        .backend()
        .buffer()
        .content
        .iter()
        .map(|cell| cell.symbol().to_string())
        .collect();
    for row in cells.chunks(w as usize) {
        let line: String = row.concat();
        println!("{}", line.trim_end());
    }
    Ok(())
}

/// Restore the terminal even if the app panics. Installed once in `main`
/// so suspending/resuming the TUI for a manual-fix shell can call
/// `setup_terminal` again without stacking hooks.
fn install_panic_hook() {
    let original_hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let _ = disable_raw_mode();
        let _ = execute!(io::stdout(), LeaveAlternateScreen, DisableMouseCapture);
        original_hook(info);
    }));
}

fn setup_terminal() -> io::Result<Terminal<CrosstermBackend<Stdout>>> {
    enable_raw_mode()?;
    let mut stdout = io::stdout();
    execute!(stdout, EnterAlternateScreen, EnableMouseCapture)?;
    Terminal::new(CrosstermBackend::new(stdout))
}

/// Interactive shell for manual pull fixing: `$SHELL` if set, else
/// PowerShell on Windows / `sh` elsewhere. PowerShell gets `-NoLogo`,
/// other shells get `-i` so their rc files load.
fn shell_command() -> (String, Vec<String>) {
    let shell = std::env::var("SHELL")
        .ok()
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| {
            if cfg!(windows) {
                "powershell.exe".to_string()
            } else {
                "sh".to_string()
            }
        });
    let stem = std::path::Path::new(&shell)
        .file_stem()
        .map(|s| s.to_string_lossy().to_lowercase())
        .unwrap_or_default();
    let args = if stem.contains("powershell") || stem.contains("pwsh") {
        vec!["-NoLogo".to_string()]
    } else {
        vec!["-i".to_string()]
    };
    (shell, args)
}

fn restore_terminal(terminal: &mut Terminal<CrosstermBackend<Stdout>>) -> io::Result<()> {
    disable_raw_mode()?;
    execute!(
        terminal.backend_mut(),
        LeaveAlternateScreen,
        DisableMouseCapture
    )?;
    terminal.show_cursor()
}

fn run(terminal: &mut Terminal<CrosstermBackend<Stdout>>, app: &mut App) -> io::Result<()> {
    let mut last_area = Rect::default();
    loop {
        // Manual pull fixing: leave the TUI, run an interactive shell in
        // the repository, then re-enter and re-check the blocked branch.
        if app.suspend_requested {
            app.suspend_requested = false;
            restore_terminal(terminal)?;
            let (shell, shell_args) = shell_command();
            let workdir = app
                .repo
                .as_ref()
                .map(|repo| repo.workdir().to_path_buf())
                .unwrap_or_else(|| PathBuf::from("."));
            if let Err(e) = std::process::Command::new(&shell)
                .args(&shell_args)
                .current_dir(&workdir)
                .status()
            {
                let lang = app.config.language;
                app.push_log(format!(
                    "{}: {e}",
                    translate(lang, "log.manual_shell_failed")
                ));
            }
            *terminal = setup_terminal()?;
            match app.stage {
                ExecStage::ManualPull => app.resume_manual_pull(),
                ExecStage::ManualConflict => app.resume_manual_conflict(),
                _ => {}
            }
            continue;
        }
        app.poll_background();
        terminal.draw(|f| {
            last_area = f.area();
            app.last_height = f.area().height;
            ui::render(f, app);
        })?;
        if app.should_quit {
            return Ok(());
        }
        // Advance execution by one step per frame so the progress popup
        // redraws between git operations instead of freezing the UI. Each
        // step appends its line to the popup's accumulated log.
        if app.stage == ExecStage::Pulling {
            app.tick_execution();
            continue;
        }
        if event::poll(Duration::from_millis(250))? {
            match event::read()? {
                Event::Key(key) => {
                    // Windows reports both Press and Release; act on Press only.
                    if key.kind == KeyEventKind::Press {
                        app.handle_key(key);
                    }
                }
                Event::Mouse(mouse) => ui::handle_mouse(app, mouse, last_area),
                _ => {}
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn snapshot_spec_parsing() {
        assert_eq!(parse_snapshot_spec(""), (Tab::CherryPick, 80, 24));
        assert_eq!(parse_snapshot_spec("graph"), (Tab::Graph, 80, 24));
        assert_eq!(
            parse_snapshot_spec("settings@40x18"),
            (Tab::Settings, 40, 18)
        );
        assert_eq!(parse_snapshot_spec("log@120x30"), (Tab::Log, 120, 30));
        assert_eq!(parse_snapshot_spec("about"), (Tab::About, 80, 24));
        assert_eq!(parse_snapshot_spec("bogus"), (Tab::CherryPick, 80, 24));
        assert_eq!(parse_snapshot_spec("graph@bad"), (Tab::Graph, 80, 24));
        assert_eq!(parse_snapshot_spec("@9999x1"), (Tab::CherryPick, 300, 10));
        assert_eq!(parse_snapshot_spec("@1x9999"), (Tab::CherryPick, 20, 200));
    }

    #[test]
    fn resolve_finds_this_repo() {
        let manifest_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
        assert!(config::find_git_dir(&manifest_dir).is_some());
    }
}
