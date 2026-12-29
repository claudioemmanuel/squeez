//! The update notice end to end: a detached fetch fills the cache, the next
//! session start shows it, and each host's hook puts it where that host looks.
#![cfg(unix)]

use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

const BIN: &str = env!("CARGO_BIN_EXE_squeez");

fn tmp() -> PathBuf {
    static CTR: AtomicU64 = AtomicU64::new(0);
    let n = CTR.fetch_add(1, Ordering::Relaxed);
    let d = std::env::temp_dir().join(format!("squeez_upcheck_{}_{n}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(d.join(".claude/squeez/bin")).unwrap();
    std::os::unix::fs::symlink(BIN, d.join(".claude/squeez/bin/squeez")).unwrap();
    d
}

/// A stand-in for the GitHub API, answering with `tag`.
fn api(home: &Path, tag: &str) -> String {
    let dir = home.join("api/releases");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("latest"), format!("{{\"tag_name\":\"{tag}\"}}")).unwrap();
    format!("file://{}", home.join("api").display())
}

fn run(mut cmd: Command, home: &Path, api: &str) -> Output {
    let mut child = cmd
        .env("HOME", home)
        .env("SQUEEZ_UPDATE_API_OVERRIDE", api)
        .env_remove("SQUEEZ_DIR")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child.stdin.take().unwrap().write_all(b"{\"session_id\":\"s1\"}").unwrap();
    child.wait_with_output().unwrap()
}

fn squeez(args: &[&str], home: &Path, api: &str) -> Output {
    let mut c = Command::new(BIN);
    c.args(args);
    run(c, home, api)
}

fn hook(script: &str, home: &Path) -> String {
    let mut c = Command::new("bash");
    c.arg(Path::new(env!("CARGO_MANIFEST_DIR")).join("hooks").join(script));
    let out = run(c, home, "file:///nonexistent");
    assert!(out.status.success(), "{script}: {out:?}");
    String::from_utf8(out.stdout).unwrap()
}

fn cache(dir: &Path, version: &str) {
    let now = squeez::session::unix_now();
    std::fs::create_dir_all(dir.join("sessions")).unwrap();
    std::fs::write(dir.join("sessions/update_latest"), format!("{version} {now}\n")).unwrap();
}

const NOTICE: &str = "[squeez] Update available: ";

#[test]
fn a_session_start_caches_the_release_for_the_next_one() {
    let home = tmp();
    let api = api(&home, "v99.0.0");
    let first = squeez(&["init"], &home, &api);
    assert!(!String::from_utf8_lossy(&first.stdout).contains(NOTICE), "nothing cached yet");
    let cached = home.join(".claude/squeez/sessions/update_latest");
    let start = Instant::now();
    while !cached.exists() && start.elapsed() < Duration::from_secs(20) {
        std::thread::sleep(Duration::from_millis(50));
    }
    assert!(std::fs::read_to_string(&cached).unwrap().starts_with("99.0.0 "));
    let second = squeez(&["init"], &home, &api);
    assert!(String::from_utf8_lossy(&second.stdout).contains("→ 99.0.0. Run: squeez update"));
    let third = squeez(&["init"], &home, &api);
    assert!(!String::from_utf8_lossy(&third.stdout).contains(NOTICE), "once a day");
    let _ = std::fs::remove_dir_all(&home);
}

/// The fetch must not hold the session: here GitHub accepts and never answers.
#[test]
fn a_hanging_network_does_not_delay_session_start() {
    let home = tmp();
    let server = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let api = format!("http://{}", server.local_addr().unwrap());
    let start = Instant::now();
    assert!(squeez(&["init"], &home, &api).status.success());
    // The fetch itself gives up after 10 s.
    assert!(start.elapsed() < Duration::from_secs(8), "{:?}", start.elapsed());
    let _ = std::fs::remove_dir_all(&home);
}

#[test]
fn a_failed_fetch_leaves_no_stamp() {
    let home = tmp();
    std::fs::create_dir_all(home.join(".claude/squeez/sessions")).unwrap();
    let out = squeez(&["update", "--refresh-cache"], &home, "file:///nonexistent");
    assert!(!out.status.success());
    assert!(!home.join(".claude/squeez/sessions/update_latest").exists());
    let _ = std::fs::remove_dir_all(&home);
}

#[test]
fn an_older_release_is_not_offered_as_an_update() {
    let home = tmp();
    let api = api(&home, "v0.0.1");
    let out = squeez(&["update", "--check"], &home, &api);
    assert!(String::from_utf8_lossy(&out.stdout).contains("already up to date"), "{out:?}");
    let _ = std::fs::remove_dir_all(&home);
}

#[test]
fn claude_code_and_gemini_show_the_notice_to_the_user() {
    for (script, dir) in [
        ("session-start.sh", ".claude/squeez"),
        ("gemini-session-start.sh", ".gemini/squeez"),
        ("codex-session-start.sh", ".codex/squeez"),
    ] {
        let home = tmp();
        cache(&home.join(dir), "99.0.0");
        let out = hook(script, &home);
        let v = squeez::json_util::parse_value(&out).unwrap_or_else(|| panic!("{script}: {out}"));
        assert!(v.get_str("systemMessage").starts_with(NOTICE), "{script}: {out}");
        let ctx = v.get("hookSpecificOutput").unwrap();
        assert_eq!(ctx.get_str("hookEventName"), "SessionStart");
        let ctx = ctx.get_str("additionalContext");
        assert!(ctx.contains("squeez active") && ctx.contains(NOTICE), "{script}: {ctx}");
        let _ = std::fs::remove_dir_all(&home);
    }
}

#[test]
fn copilot_gets_the_notice_in_the_only_field_it_reads() {
    let home = tmp();
    cache(&home.join(".copilot/squeez"), "99.0.0");
    let out = hook("copilot-session-start.sh", &home);
    let v = squeez::json_util::parse_value(&out).unwrap_or_else(|| panic!("{out}"));
    assert!(v.get_str("additionalContext").contains(NOTICE), "{out}");
    let _ = std::fs::remove_dir_all(&home);
}

#[test]
fn without_an_update_the_banner_stays_plain_text() {
    for (off, version) in [(false, "0.0.1"), (true, "99.0.0")] {
        let home = tmp();
        cache(&home.join(".claude/squeez"), version);
        if off {
            std::fs::write(home.join(".claude/squeez/config.ini"), "update_check = false\n").unwrap();
        }
        let out = hook("session-start.sh", &home);
        assert!(out.starts_with("─── squeez active"), "{out}");
        assert!(!out.contains(NOTICE), "{out}");
        let _ = std::fs::remove_dir_all(&home);
    }
}

#[test]
fn update_check_false_makes_no_request() {
    let home = tmp();
    std::fs::write(home.join(".claude/squeez/config.ini"), "update_check = false\n").unwrap();
    let server = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    server.set_nonblocking(true).unwrap();
    squeez(&["init"], &home, &format!("http://{}", server.local_addr().unwrap()));
    std::thread::sleep(Duration::from_millis(700));
    assert!(server.accept().is_err(), "a request was made");
    let _ = std::fs::remove_dir_all(&home);
}

#[test]
fn doctor_reports_an_outdated_version() {
    let home = tmp();
    let dir = home.join(".claude/squeez");
    let cfg = squeez::config::Config::default();
    let line = |v: &str| {
        cache(&dir, v);
        let (lines, _) = squeez::commands::doctor::run_with(&dir, &home.join("settings.json"), &cfg);
        lines.into_iter().find(|l| l.contains("version:")).unwrap()
    };
    assert!(line("99.0.0").starts_with("[WARN] version:") && line("99.0.0").contains("`squeez update`"));
    assert!(line("0.0.1").starts_with("[ok]   version:"));
    let _ = std::fs::remove_dir_all(&home);
}
