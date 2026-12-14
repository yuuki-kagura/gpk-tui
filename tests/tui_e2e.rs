//! End-to-end test: run the real `gpk-tui` binary inside a pseudo-terminal,
//! send keystrokes, and verify both the rendered output and the persisted
//! per-project config. This exercises raw mode, alternate screen, and the
//! crossterm event loop exactly as a user would trigger them.

use std::fs;
use std::io::{Read, Write};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use portable_pty::{CommandBuilder, PtySize, native_pty_system};

fn binary_path() -> PathBuf {
    // Cargo sets CARGO_BIN_EXE_<name> for integration tests when the
    // package has a binary target; prefer it (the deps/ layout assumption
    // below does not hold on every CI runner).
    if let Some(path) = option_env!("CARGO_BIN_EXE_gpk-tui") {
        return PathBuf::from(path);
    }
    // Fallback: cargo places the integration test binary in
    // target/debug/deps/, and the application binary next to it in
    // target/debug/.
    let exe = std::env::current_exe().expect("current exe");
    let deps = exe.parent().expect("deps dir");
    let debug = deps.parent().expect("debug dir");
    let name = if cfg!(windows) {
        "gpk-tui.exe"
    } else {
        "gpk-tui"
    };
    debug.join(name)
}

/// Remove ANSI escape sequences so substring checks are not broken by
/// cursor movements the diff renderer inserts between cells.
fn strip_ansi(text: &str) -> String {
    let chars: Vec<char> = text.chars().collect();
    let mut out = String::with_capacity(text.len());
    let mut i = 0;
    while i < chars.len() {
        if chars[i] == '\x1b' {
            i += 1;
            if i < chars.len() && chars[i] == '[' {
                // CSI: parameters/intermediates (0x20-0x3f), then a final
                // byte in 0x40-0x7e. The '[' introducer itself is in that
                // range, so consume it first and only then scan.
                i += 1;
                while i < chars.len() {
                    let c = chars[i];
                    i += 1;
                    if ('\u{40}'..='\u{7e}').contains(&c) {
                        break;
                    }
                }
            } else if i < chars.len() {
                i += 1; // two-character escape
            }
        } else {
            out.push(chars[i]);
            i += 1;
        }
    }
    out
}

fn wait_for<F: Fn(&str, &PathBuf) -> bool>(
    output: &Arc<Mutex<Vec<u8>>>,
    config_path: &PathBuf,
    what: &str,
    pred: F,
) -> String {
    let deadline = Instant::now() + Duration::from_secs(15);
    loop {
        let snapshot = strip_ansi(&String::from_utf8_lossy(&output.lock().unwrap()));
        if pred(&snapshot, config_path) {
            return snapshot;
        }
        assert!(
            Instant::now() < deadline,
            "timed out waiting for {what}; last output:\n{snapshot}"
        );
        thread::sleep(Duration::from_millis(50));
    }
}

#[test]
fn tui_e2e_settings_language_change_persists() {
    let unique = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let repo = std::env::temp_dir().join(format!("gpk-tui-e2e-{}-{unique}", std::process::id()));
    // A bare `.git` directory is enough: the app only needs to resolve the
    // per-project config location inside it.
    fs::create_dir_all(repo.join(".git")).expect("create temp git dir");
    let config_path = repo.join(".git").join("gpk-tui").join("config.toml");

    let pty_system = native_pty_system();
    let pair = pty_system
        .openpty(PtySize {
            rows: 30,
            cols: 100,
            pixel_width: 0,
            pixel_height: 0,
        })
        .expect("open pty");

    let mut cmd = CommandBuilder::new(binary_path());
    cmd.cwd(&repo);
    let mut child = pair.slave.spawn_command(cmd).expect("spawn gpk-tui");
    drop(pair.slave);

    let mut reader = pair.master.try_clone_reader().expect("pty reader");
    let output = Arc::new(Mutex::new(Vec::<u8>::new()));
    let output_writer = Arc::clone(&output);
    let reader_thread = thread::spawn(move || {
        let mut buf = [0u8; 4096];
        loop {
            match reader.read(&mut buf) {
                Ok(0) | Err(_) => break,
                Ok(n) => output_writer.lock().unwrap().extend_from_slice(&buf[..n]),
            }
        }
    });

    let mut writer = pair.master.take_writer().expect("pty writer");

    // 1. Startup renders the Cherry-pick tab.
    wait_for(&output, &config_path, "startup screen", |text, _| {
        text.contains("Cherry-pick") && text.contains("Source branch")
    });

    // 2. '3' jumps to Settings (interface starts in English).
    writer.write_all(b"3").expect("send '3'");
    writer.flush().expect("flush");
    wait_for(&output, &config_path, "settings tab", |text, _| {
        text.contains("Settings") && text.contains("Language")
    });

    // 3. 'l' cycles the language setting to Vietnamese and saves it.
    writer.write_all(b"l").expect("send 'l'");
    writer.flush().expect("flush");
    wait_for(&output, &config_path, "persisted vi config", |_, path| {
        fs::read_to_string(path)
            .map(|s| s.contains("language = \"vi\""))
            .unwrap_or(false)
    });

    // 4. 'q' quits cleanly.
    writer.write_all(b"q").expect("send 'q'");
    writer.flush().expect("flush");
    // Keep the writer (and with it the PTY master) open until the app has
    // exited on its own; closing it early tears down the pseudo-console and
    // kills the child with an abnormal status instead of a clean quit.

    let deadline = Instant::now() + Duration::from_secs(10);
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) => {
                assert!(Instant::now() < deadline, "gpk-tui did not exit after 'q'");
                thread::sleep(Duration::from_millis(50));
            }
            Err(e) => panic!("waiting for gpk-tui failed: {e}"),
        }
    };
    assert!(status.success(), "gpk-tui exited with failure: {status:?}");
    // The child has exited; now close our ends of the PTY so the reader
    // thread observes EOF instead of blocking forever.
    drop(writer);
    drop(pair.master);
    let _ = reader_thread.join();

    let saved = fs::read_to_string(&config_path).expect("config file saved by TUI");
    assert!(
        saved.contains("language = \"vi\""),
        "saved config:\n{saved}"
    );

    let _ = fs::remove_dir_all(&repo);
}

fn git(dir: &std::path::Path, args: &[&str]) -> String {
    let mut command = std::process::Command::new("git");
    command.args([
        "-c",
        "user.name=GPK Test",
        "-c",
        "user.email=test@example.com",
        "-c",
        "commit.gpgsign=false",
    ]);
    // Skip template copying on init: macOS runners intermittently fail
    // copying homebrew git templates ("File exists").
    if args.first() == Some(&"init") {
        command.arg("init").arg("--template=").args(&args[1..]);
    } else {
        command.args(args);
    }
    let output = command.current_dir(dir).output().expect("run git");
    assert!(
        output.status.success(),
        "git {args:?} failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8_lossy(&output.stdout).trim().to_string()
}

fn write_commit_e2e(dir: &std::path::Path, file: &str, content: &str, message: &str) {
    fs::write(dir.join(file), content).expect("write file");
    git(dir, &["add", file]);
    git(dir, &["commit", "-m", message]);
}

/// Build a small but complete workflow repo: `staging`/`test`/`temp` with a
/// merged feature, plus a bare `origin` with upstreams pushed.
fn build_workflow_repo() -> (PathBuf, PathBuf, String) {
    let unique = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let repo = std::env::temp_dir().join(format!(
        "gpk-tui-e2e-workflow-{}-{unique}",
        std::process::id()
    ));
    let remote = PathBuf::from(format!("{}-remote.git", repo.display()));
    fs::create_dir_all(&repo).expect("create workflow repo dir");

    git(&repo, &["init", "-b", "staging"]);
    git(&repo, &["config", "user.name", "GPK Test"]);
    git(&repo, &["config", "user.email", "test@example.com"]);
    git(&repo, &["config", "commit.gpgsign", "false"]);
    write_commit_e2e(&repo, "base.txt", "base\n", "base");
    git(&repo, &["checkout", "-b", "test"]);
    write_commit_e2e(&repo, "test.txt", "test\n", "test-pre");
    git(&repo, &["checkout", "-b", "temp"]);
    write_commit_e2e(&repo, "a.txt", "a\n", "a");
    write_commit_e2e(&repo, "b.txt", "b\n", "b");
    write_commit_e2e(&repo, "c.txt", "c\n", "c");
    git(&repo, &["checkout", "test"]);
    git(
        &repo,
        &[
            "merge",
            "--no-ff",
            "temp",
            "-m",
            "Merge branch 'temp' into 'test'",
        ],
    );
    let merge_hash = git(&repo, &["rev-parse", "test"]);
    git(&repo, &["checkout", "staging"]);

    git(&repo, &["init", "--bare", remote.to_str().unwrap()]);
    git(&remote, &["symbolic-ref", "HEAD", "refs/heads/staging"]);
    git(
        &repo,
        &["remote", "add", "origin", remote.to_str().unwrap()],
    );
    git(&repo, &["push", "-u", "origin", "staging", "test", "temp"]);
    (repo, remote, merge_hash)
}

#[test]
fn tui_e2e_full_cherry_pick_and_push_workflow() {
    let (repo, remote, merge_hash) = build_workflow_repo();
    let config_path = repo.join(".git").join("gpk-tui").join("config.toml");

    let pty_system = native_pty_system();
    let pair = pty_system
        .openpty(PtySize {
            rows: 30,
            cols: 120,
            pixel_width: 0,
            pixel_height: 0,
        })
        .expect("open pty");
    let mut cmd = CommandBuilder::new(binary_path());
    cmd.cwd(&repo);
    let mut child = pair.slave.spawn_command(cmd).expect("spawn gpk-tui");
    drop(pair.slave);
    let mut reader = pair.master.try_clone_reader().expect("pty reader");
    let output = Arc::new(Mutex::new(Vec::<u8>::new()));
    let output_writer = Arc::clone(&output);
    let reader_thread = thread::spawn(move || {
        let mut buf = [0u8; 4096];
        loop {
            match reader.read(&mut buf) {
                Ok(0) | Err(_) => break,
                Ok(n) => output_writer.lock().unwrap().extend_from_slice(&buf[..n]),
            }
        }
    });
    let mut writer = pair.master.take_writer().expect("pty writer");
    let send = |writer: &mut Box<dyn Write + Send>, bytes: &[u8]| {
        writer.write_all(bytes).expect("send keys");
        writer.flush().expect("flush");
    };

    // 1. Startup shows the suggested test/staging branches.
    wait_for(&output, &config_path, "startup screen", |text, _| {
        text.contains("Source branch") && text.contains("test @")
    });

    // 2. 'n' opens the new-branch prompt; typing + Enter persists the name.
    send(&mut writer, b"n");
    send(&mut writer, b"feature/e2e");
    send(&mut writer, b"\r");
    wait_for(&output, &config_path, "new branch persisted", |_, path| {
        fs::read_to_string(path)
            .map(|s| s.contains("feature/e2e"))
            .unwrap_or(false)
    });

    // 3. 'm' opens the commit autocomplete; type the merge commit's short
    //    hash and confirm with Enter.
    send(&mut writer, b"m");
    wait_for(&output, &config_path, "commit picker", |text, _| {
        text.contains("Select commit")
    });
    send(&mut writer, &merge_hash.as_bytes()[..7]);
    send(&mut writer, b"\r");
    // The todo chain reopened a fresh Merge picker; Esc stops adding.
    // Send it alone with a pause: ESC immediately followed by CR can be
    // coalesced by the terminal parser into Alt+Enter (raw-text confirm).
    send(&mut writer, b"\x1b");
    thread::sleep(Duration::from_millis(600));

    // 4. Enter executes: pull is up-to-date, cherry-picks run tick by tick,
    //    a completion report popup appears and must be dismissed, then the
    //    push prompt appears.
    send(&mut writer, b"\r");
    wait_for(
        &output,
        &config_path,
        "execution complete report",
        |text, _| {
            text.split_whitespace()
                .collect::<String>()
                .contains("Executioncomplete")
        },
    );
    send(&mut writer, b"\r");
    thread::sleep(Duration::from_millis(300));
    wait_for(&output, &config_path, "push prompt", |text, _| {
        text.contains("Push new branch?")
    });

    // 5. 'y' pushes via the prefilled remote prompt (Enter confirms it).
    send(&mut writer, b"y");
    wait_for(&output, &config_path, "push remote prompt", |text, _| {
        text.contains("Push to (remote/branch)")
    });
    send(&mut writer, b"\r");
    // The diff renderer may skip already-correct cells, splitting words
    // across cursor movements; match the two fragments separately. The
    // authoritative check is the ls-remote assertion below.
    wait_for(&output, &config_path, "pushed status", |text, _| {
        text.contains("Pushed: origin/fea") && text.contains("ure/e2e")
    });

    // 6. Quit cleanly.
    send(&mut writer, b"q");
    let deadline = Instant::now() + Duration::from_secs(10);
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) => {
                assert!(Instant::now() < deadline, "gpk-tui did not exit after 'q'");
                thread::sleep(Duration::from_millis(50));
            }
            Err(e) => panic!("waiting for gpk-tui failed: {e}"),
        }
    };
    assert!(status.success(), "gpk-tui exited with failure: {status:?}");
    drop(writer);
    drop(pair.master);
    let _ = reader_thread.join();

    // Local history: a, b, c cherry-picked onto staging plus the marker.
    let subjects = git(&repo, &["log", "--format=%s", "staging..feature/e2e"]);
    assert_eq!(
        subjects, "Merge branch 'temp' into 'test'\nc\nb\na",
        "unexpected feature history"
    );
    // The branch reached the bare remote, and the mapping was remembered.
    let remote_refs = git(&repo, &["ls-remote", "origin", "refs/heads/feature/e2e"]);
    assert!(
        remote_refs.contains("refs/heads/feature/e2e"),
        "{remote_refs}"
    );
    let saved_config = fs::read_to_string(&config_path).expect("config saved by TUI");
    assert!(
        saved_config.contains("origin/feature/e2e"),
        "{saved_config}"
    );

    let _ = fs::remove_dir_all(&repo);
    let _ = fs::remove_dir_all(&remote);
}

// ---------------------------------------------------------------------------
// Helpers and tests for error flows (conflict dialog, restart, manual shell,
// AI fix). These drive the real binary in a PTY against a real repository
// whose `test` branch merges a commit that conflicts with `staging`.
// ---------------------------------------------------------------------------

struct SpawnedApp {
    child: Box<dyn portable_pty::Child + Send + Sync>,
    writer: Box<dyn Write + Send>,
    master: Box<dyn portable_pty::MasterPty + Send>,
    output: Arc<Mutex<Vec<u8>>>,
    config_path: PathBuf,
    reader_thread: Option<thread::JoinHandle<()>>,
}

impl SpawnedApp {
    fn send(&mut self, bytes: &[u8]) {
        self.writer.write_all(bytes).expect("send keys");
        self.writer.flush().expect("flush");
    }

    fn wait<F: Fn(&str, &PathBuf) -> bool>(&self, what: &str, pred: F) {
        wait_for(&self.output, &self.config_path, what, pred);
    }

    fn quit(mut self) {
        self.send(b"q");
        let deadline = Instant::now() + Duration::from_secs(10);
        let status = loop {
            match self.child.try_wait() {
                Ok(Some(status)) => break status,
                Ok(None) => {
                    assert!(Instant::now() < deadline, "app did not exit after 'q'");
                    thread::sleep(Duration::from_millis(50));
                }
                Err(e) => panic!("waiting for app failed: {e}"),
            }
        };
        assert!(status.success(), "app exited with failure: {status:?}");
        drop(self.writer);
        drop(self.master);
        if let Some(handle) = self.reader_thread.take() {
            let _ = handle.join();
        }
    }

    fn kill(mut self) {
        let _ = self.child.kill();
        drop(self.writer);
        drop(self.master);
        if let Some(handle) = self.reader_thread.take() {
            let _ = handle.join();
        }
    }
}

fn spawn_app(repo: &std::path::Path, envs: &[(&str, &str)]) -> SpawnedApp {
    let pty_system = native_pty_system();
    let pair = pty_system
        .openpty(PtySize {
            rows: 30,
            cols: 120,
            pixel_width: 0,
            pixel_height: 0,
        })
        .expect("open pty");
    let mut cmd = CommandBuilder::new(binary_path());
    cmd.cwd(repo);
    for (key, value) in envs {
        cmd.env(key, value);
    }
    let child = pair.slave.spawn_command(cmd).expect("spawn gpk-tui");
    drop(pair.slave);
    let mut reader = pair.master.try_clone_reader().expect("pty reader");
    let output = Arc::new(Mutex::new(Vec::<u8>::new()));
    let output_writer = Arc::clone(&output);
    let reader_thread = thread::spawn(move || {
        let mut buf = [0u8; 4096];
        loop {
            match reader.read(&mut buf) {
                Ok(0) | Err(_) => break,
                Ok(n) => output_writer.lock().unwrap().extend_from_slice(&buf[..n]),
            }
        }
    });
    SpawnedApp {
        child,
        writer: pair.master.take_writer().expect("pty writer"),
        master: pair.master,
        output,
        config_path: repo.join(".git").join("gpk-tui").join("config.toml"),
        reader_thread: Some(reader_thread),
    }
}

/// Repo where cherry-picking the `temp-conflict` merge commit onto
/// `staging` conflicts on `shared.txt`. Returns (repo, remote, merge2 hash).
fn build_conflict_repo() -> (PathBuf, PathBuf, String) {
    let unique = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let repo = std::env::temp_dir().join(format!(
        "gpk-tui-e2e-conflict-{}-{unique}",
        std::process::id()
    ));
    let remote = PathBuf::from(format!("{}-remote.git", repo.display()));
    fs::create_dir_all(&repo).expect("create conflict repo dir");

    git(&repo, &["init", "-b", "staging"]);
    git(&repo, &["config", "user.name", "GPK Test"]);
    git(&repo, &["config", "user.email", "test@example.com"]);
    git(&repo, &["config", "commit.gpgsign", "false"]);
    write_commit_e2e(&repo, "shared.txt", "base\n", "base");
    git(&repo, &["checkout", "-b", "test"]);
    write_commit_e2e(&repo, "test.txt", "test\n", "test-pre");
    let test_pre = git(&repo, &["rev-parse", "HEAD"]);
    git(&repo, &["checkout", "-b", "temp-conflict", &test_pre]);
    write_commit_e2e(
        &repo,
        "shared.txt",
        "temp conflict version\n",
        "feat: change shared (conflict)",
    );
    git(&repo, &["checkout", "test"]);
    git(
        &repo,
        &[
            "merge",
            "--no-ff",
            "temp-conflict",
            "-m",
            "Merge branch 'temp-conflict' into 'test'",
        ],
    );
    let merge2 = git(&repo, &["rev-parse", "test"]);
    git(&repo, &["checkout", "staging"]);
    write_commit_e2e(
        &repo,
        "shared.txt",
        "staging version\n",
        "staging: change shared",
    );

    git(&repo, &["init", "--bare", remote.to_str().unwrap()]);
    git(&remote, &["symbolic-ref", "HEAD", "refs/heads/staging"]);
    git(
        &repo,
        &["remote", "add", "origin", remote.to_str().unwrap()],
    );
    git(&repo, &["push", "-u", "origin", "staging", "test"]);
    (repo, remote, merge2)
}

/// Drive the UI from startup to a staged Merge item for `merge_hash`.
fn stage_merge_item(app: &mut SpawnedApp, merge_hash: &str, new_branch: &str) {
    app.wait("startup screen", |text, _| text.contains("Source branch"));
    app.send(b"n");
    app.send(new_branch.as_bytes());
    app.send(b"\r");
    let expected = new_branch.to_string();
    app.wait("new branch persisted", |_, path| {
        fs::read_to_string(path)
            .map(|s| s.contains(&expected))
            .unwrap_or(false)
    });
    app.send(b"m");
    app.wait("commit picker", |text, _| text.contains("Select commit"));
    app.send(&merge_hash.as_bytes()[..7]);
    app.send(b"\r");
    app.send(b"\x1b"); // cancel the chained next-entry picker
    thread::sleep(Duration::from_millis(600));
}

fn execute_to_conflict_dialog(app: &mut SpawnedApp) {
    app.send(b"\r");
    app.wait("conflict dialog", |text, _| {
        text.contains("Cherry-pick conflict")
    });
}

/// Wait for the completion report popup, then dismiss it with Enter so
/// execution proceeds to the push prompt.
fn dismiss_done_report(app: &mut SpawnedApp) {
    app.wait("execution complete report", |text, _| {
        text.split_whitespace()
            .collect::<String>()
            .contains("Executioncomplete")
    });
    app.send(b"\r");
    thread::sleep(Duration::from_millis(300));
}

#[test]
fn tui_e2e_conflict_theirs_flow() {
    let (repo, remote, merge2) = build_conflict_repo();
    let mut app = spawn_app(&repo, &[]);
    stage_merge_item(&mut app, &merge2, "feature/e2e-conflict");
    execute_to_conflict_dialog(&mut app);

    app.send(b"1"); // theirs
    dismiss_done_report(&mut app);
    app.wait("push prompt", |text, _| text.contains("Push new branch?"));
    app.send(b"n");
    app.quit();

    let content = fs::read_to_string(repo.join("shared.txt")).expect("shared.txt");
    assert_eq!(content.trim_end(), "temp conflict version");
    let subjects = git(
        &repo,
        &["log", "--format=%s", "staging..feature/e2e-conflict"],
    );
    assert_eq!(
        subjects,
        "Merge branch 'temp-conflict' into 'test'\nfeat: change shared (conflict)"
    );

    let _ = fs::remove_dir_all(&repo);
    let _ = fs::remove_dir_all(&remote);
}

#[test]
fn tui_e2e_restart_resumes_conflict_dialog() {
    let (repo, remote, merge2) = build_conflict_repo();
    let mut app = spawn_app(&repo, &[]);
    stage_merge_item(&mut app, &merge2, "feature/e2e-restart");
    execute_to_conflict_dialog(&mut app);

    // Simulate closing the app mid-conflict, then reopening the same repo.
    app.kill();
    let mut app = spawn_app(&repo, &[]);
    app.wait("resumed conflict dialog", |text, _| {
        text.contains("Cherry-pick conflict")
    });
    app.send(b"2"); // ours
    dismiss_done_report(&mut app);
    app.wait("push prompt after resume", |text, _| {
        text.contains("Push new branch?")
    });
    app.send(b"n");
    app.quit();

    let content = fs::read_to_string(repo.join("shared.txt")).expect("shared.txt");
    assert_eq!(content.trim_end(), "staging version");

    let _ = fs::remove_dir_all(&repo);
    let _ = fs::remove_dir_all(&remote);
}

#[test]
#[cfg(windows)] // drives a real PowerShell interactive shell
fn tui_e2e_manual_shell_fix_and_resume() {
    let (repo, remote, merge2) = build_conflict_repo();
    // Empty SHELL makes the app fall back to PowerShell on Windows.
    let mut app = spawn_app(&repo, &[("SHELL", "")]);
    stage_merge_item(&mut app, &merge2, "feature/e2e-manual");
    execute_to_conflict_dialog(&mut app);

    app.send(b"5"); // manual: TUI suspends into an interactive shell
    thread::sleep(Duration::from_millis(800));
    app.send(b"Write-Host MANUAL_SHELL_READY\r");
    app.wait("shell ready", |text, _| text.contains("MANUAL_SHELL_READY"));
    app.send(b"Set-Content shared.txt 'manual e2e version'\r");
    app.send(b"git add shared.txt\r");
    app.send(b"exit\r");

    dismiss_done_report(&mut app);
    app.wait("push prompt after manual fix", |text, _| {
        text.contains("Push new branch?")
    });
    app.send(b"n");
    app.quit();

    let content = fs::read_to_string(repo.join("shared.txt")).expect("shared.txt");
    assert_eq!(content.trim_end(), "manual e2e version");

    let _ = fs::remove_dir_all(&repo);
    let _ = fs::remove_dir_all(&remote);
}

#[test]
fn tui_e2e_ai_fix_flow_copies_prompt_and_continues() {
    let (repo, remote, merge2) = build_conflict_repo();
    // On Unix CI runners there is no display/clipboard tool (xclip/xsel
    // need $DISPLAY), so stub the clipboard commands with scripts that
    // capture stdin to a file; the app picks them up via PATH.
    #[cfg(unix)]
    let mut app = {
        use std::os::unix::fs::PermissionsExt;
        let bin_dir = repo.join("fake-bin");
        fs::create_dir_all(&bin_dir).expect("create fake-bin dir");
        for tool in ["xclip", "xsel", "wl-copy", "pbcopy"] {
            let script = bin_dir.join(tool);
            fs::write(&script, "#!/bin/sh\ncat > \"$GPK_TUI_TEST_CLIPBOARD\"\n")
                .expect("write clipboard stub");
            fs::set_permissions(&script, fs::Permissions::from_mode(0o755))
                .expect("chmod clipboard stub");
        }
        let path_env = format!(
            "{}:{}",
            bin_dir.display(),
            std::env::var("PATH").unwrap_or_default()
        );
        let clip_file = repo.join("clipboard.txt");
        let env_owned = [
            ("PATH".to_string(), path_env),
            (
                "GPK_TUI_TEST_CLIPBOARD".to_string(),
                clip_file.display().to_string(),
            ),
        ];
        let env_refs: Vec<(&str, &str)> = env_owned
            .iter()
            .map(|(k, v)| (k.as_str(), v.as_str()))
            .collect();
        spawn_app(&repo, &env_refs)
    };
    #[cfg(not(unix))]
    let mut app = spawn_app(&repo, &[]);
    stage_merge_item(&mut app, &merge2, "feature/e2e-ai");
    execute_to_conflict_dialog(&mut app);

    app.send(b"6"); // let AI fix it: prompt goes to the clipboard
    // Wait for the Done row, which only exists in the AI-wait dialog (the
    // conflict dialog already contains the words "Let AI fix it"). Match
    // on whitespace-stripped text: the diff renderer replaces unchanged
    // space cells with cursor movements, which our ANSI strip removes.
    app.wait("ai fix dialog", |text, _| {
        text.split_whitespace()
            .collect::<String>()
            .contains("Done—checkandcontinu")
    });

    #[cfg(windows)]
    {
        let output = std::process::Command::new("powershell")
            .args(["-NoProfile", "-Command", "Get-Clipboard"])
            .output()
            .expect("run Get-Clipboard");
        if output.status.success() {
            let clip = String::from_utf8_lossy(&output.stdout).to_string();
            assert!(
                clip.contains("shared.txt"),
                "clipboard prompt missing file:\n{clip}"
            );
            // The prompt names the carried commit being picked (the
            // merge's second parent), not the merge commit itself.
            let carried = git(&repo, &["rev-parse", &format!("{merge2}^2")]);
            assert!(
                clip.contains(&carried[..7]),
                "clipboard prompt missing commit:\n{clip}"
            );
            assert!(
                clip.contains("feat: change shared"),
                "clipboard prompt missing subject:\n{clip}"
            );
        }
    }

    #[cfg(unix)]
    {
        let clip =
            fs::read_to_string(repo.join("clipboard.txt")).expect("read stub clipboard file");
        assert!(
            clip.contains("shared.txt"),
            "clipboard prompt missing file:\n{clip}"
        );
    }

    // Simulate applying the AI-suggested fix from outside the app.
    fs::write(repo.join("shared.txt"), "ai e2e version\n").expect("write fix");
    git(&repo, &["add", "shared.txt"]);

    app.send(b"\r"); // Done
    dismiss_done_report(&mut app);
    app.wait("push prompt after ai fix", |text, _| {
        text.contains("Push new branch?")
    });
    app.send(b"n");
    app.quit();

    let content = fs::read_to_string(repo.join("shared.txt")).expect("shared.txt");
    assert_eq!(content.trim_end(), "ai e2e version");

    let _ = fs::remove_dir_all(&repo);
    let _ = fs::remove_dir_all(&remote);
}
