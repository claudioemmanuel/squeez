use std::path::Path;

use crate::{
    commands::{compress_md, focus, persona, update, update_check},
    config::Config,
    json_util, memory,
    session::{self, CurrentSession},
};

/// What the host told us about the session it is starting (#286). Both
/// fields are optional: a host that sends nothing leaves them empty.
#[derive(Debug, Default, Clone, PartialEq)]
pub struct HostSession {
    pub id: String,
    pub cwd: String,
}

impl HostSession {
    /// From a host's session-start payload: Claude Code (and Gemini CLI)
    /// send `{"session_id": "...", "cwd": "...", ...}` on the hook's stdin.
    pub fn from_payload(payload: &str) -> Self {
        Self {
            id: json_util::extract_str(payload, "session_id").unwrap_or_default(),
            cwd: json_util::extract_str(payload, "cwd").unwrap_or_default(),
        }
    }
}

/// Flags accepted by `squeez init`, in any order:
/// `--copilot` / `--host=<name>` pick the host; `--session-id=<id>` and
/// `--cwd=<dir>` carry the host session (#286); `--stdin` reads them from the
/// host's session-start payload instead. Reading stdin is opt-in so a host
/// whose hook leaves stdin open cannot hang session start.
pub struct InitArgs {
    pub host: Option<String>,
    pub session: HostSession,
}

pub fn parse_args(args: &[String]) -> InitArgs {
    let mut out = InitArgs {
        host: None,
        session: HostSession::default(),
    };
    for a in args {
        if a == "--copilot" {
            out.host = Some("copilot".to_string());
        } else if let Some(h) = a.strip_prefix("--host=") {
            out.host = Some(h.to_string());
        } else if let Some(id) = a.strip_prefix("--session-id=") {
            out.session.id = id.to_string();
        } else if let Some(cwd) = a.strip_prefix("--cwd=") {
            out.session.cwd = cwd.to_string();
        } else if a == "--stdin" {
            let from_stdin = HostSession::from_payload(&read_stdin_payload());
            if out.session.id.is_empty() {
                out.session.id = from_stdin.id;
            }
            if out.session.cwd.is_empty() {
                out.session.cwd = from_stdin.cwd;
            }
        }
    }
    out
}

fn read_stdin_payload() -> String {
    use std::io::{IsTerminal, Read};
    let mut stdin = std::io::stdin();
    if stdin.is_terminal() {
        return String::new();
    }
    let mut payload = String::new();
    let _ = stdin.read_to_string(&mut payload);
    payload
}

/// Entry point called from main.rs: `squeez init`
pub fn run(host: &HostSession) -> i32 {
    // Claude Code: this session's state lives in its own context file.
    crate::context::cache::set_session_key(&host.id);
    let cfg = Config::load();
    let sessions = session::sessions_dir();
    crate::context::cache::prune_session_contexts(&sessions, 7 * 86400);
    let mem = session::memory_dir();
    let _ = session::create_private_dir(&sessions);
    let _ = session::create_private_dir(&mem);
    let adapter = crate::hosts::find("claude-code");
    let in_memory_file = adapter
        .as_ref()
        .map(|a| a.injects_persona(&cfg))
        .unwrap_or(false);
    let code = run_with_dirs_for_host(&sessions, &mem, &cfg, in_memory_file, host);
    // Delegate host-specific memory injection (CLAUDE.md) to the adapter.
    if let Some(adapter) = adapter {
        let _ = adapter.inject_memory(&cfg, &[]);
    }
    // Auto-compress known memory files + skill bodies (idempotent — backups are
    // never clobbered). Runs only on the real binary entry, after memory
    // injection has rewritten CLAUDE.md.
    if cfg.auto_compress_md {
        let _ = compress_md::run_all_quietly();
    }
    update_check::refresh_in_background(&session::squeez_dir(), &cfg, session::unix_now());
    // Warn if CLAUDE.md is larger than ~1K tokens (research recommendation).
    check_claude_md_size();
    code
}

/// Entry point called from main.rs: `squeez init --copilot`
/// Same as run() but also injects the memory banner into
/// ~/.copilot/copilot-instructions.md so Copilot CLI picks it up
/// at every session start (no hook system required).
pub fn run_copilot(host: &HostSession) -> i32 {
    let home = crate::session::home_dir();
    // Honour SQUEEZ_DIR override, default to ~/.copilot/squeez
    let base = std::env::var("SQUEEZ_DIR")
        .unwrap_or_else(|_| format!("{}/.copilot/squeez", home));
    let sessions = std::path::PathBuf::from(&base).join("sessions");
    let mem = std::path::PathBuf::from(&base).join("memory");
    let _ = session::create_private_dir(&sessions);
    let _ = session::create_private_dir(&mem);

    // Load config from the copilot squeez dir
    let cfg = load_config_from(&base);

    let adapter = crate::hosts::find("copilot");
    let in_memory_file = adapter
        .as_ref()
        .map(|a| a.injects_persona(&cfg))
        .unwrap_or(false);
    let code = run_with_dirs_for_host(&sessions, &mem, &cfg, in_memory_file, host);

    // Delegate memory injection to the Copilot CLI adapter.
    let summaries = memory::read_last_n(&mem, 3);
    if let Some(adapter) = adapter {
        let _ = adapter.inject_memory(&cfg, &summaries);
    }
    update_check::refresh_in_background(Path::new(&base), &cfg, session::unix_now());
    // Suppress unused-variable warning when copilot adapter is absent at compile time.
    let _ = home;

    // Auto-compress copilot-instructions.md after we just rewrote it.
    if cfg.auto_compress_md {
        let _ = compress_md::run_all_quietly();
    }

    code
}

fn load_config_from(base: &str) -> Config {
    let path = format!("{}/config.ini", base);
    std::fs::read_to_string(&path)
        .map(|s| Config::from_str(&s))
        .unwrap_or_default()
}

/// Generic entry point for any `HostAdapter`. Resolves the adapter by slug,
/// prepares its data directory (sessions/memory), runs the shared session
/// finalize + banner flow, then delegates host-specific memory injection to
/// the adapter.
///
/// Backs `squeez init --host=<name>` in `main.rs`.
pub fn run_for_host(host_name: &str, host: &HostSession) -> i32 {
    let adapter = match crate::hosts::find(host_name) {
        Some(a) => a,
        None => {
            eprintln!("squeez init: unknown host '{}'", host_name);
            return 1;
        }
    };
    adapter.migrate_data_dir();
    let data_dir = adapter.data_dir();
    let sessions = data_dir.join("sessions");
    let mem = data_dir.join("memory");
    let _ = session::create_private_dir(&sessions);
    let _ = session::create_private_dir(&mem);
    let cfg = load_config_from(&data_dir.to_string_lossy());

    let code =
        run_with_dirs_for_host(&sessions, &mem, &cfg, adapter.injects_persona(&cfg), host);

    let summaries = memory::read_last_n(&mem, 3);
    let _ = adapter.inject_memory(&cfg, &summaries);
    update_check::refresh_in_background(&data_dir, &cfg, session::unix_now());

    if cfg.auto_compress_md {
        let _ = compress_md::run_all_quietly();
    }

    code
}

/// Body of the session banner, between the top rule and the persona block.
///
/// `focus = adhd` reorders it action-first: the pending next step leads, the
/// stats line (state, not an action) sinks to the bottom, and only the most
/// recent prior session is shown — working memory is small. With focus off the
/// original order is reproduced byte-for-byte.
pub fn banner_body(
    config: &Config,
    summaries: &[memory::Summary],
    stats_line: String,
    degraded: Option<String>,
) -> Vec<String> {
    let mut out = Vec::new();
    if config.focus == focus::Focus::Adhd {
        let steps: Vec<&str> = summaries
            .first()
            .map(|s| s.next_steps.iter().take(3).map(|s| s.as_str()).collect())
            .unwrap_or_default();
        out.push(match steps.first() {
            Some(first) => format!("Next: {}", first),
            None => "Next: no pending step — name what to work on.".to_string(),
        });
        if let Some(w) = degraded {
            out.push(w);
        }
        for (i, s) in steps.iter().enumerate().skip(1) {
            out.push(format!("  {}. {}", i + 1, s));
        }
        out.extend(summaries.iter().map(|s| s.display_line()));
        out.push(stats_line);
    } else {
        out.push(stats_line);
        if let Some(w) = degraded {
            out.push(w);
        }
        for (i, s) in summaries.iter().enumerate() {
            out.push(s.display_line());
            // Show next_steps only for the most recent session (index 0 = most recent).
            if i == 0 && !s.next_steps.is_empty() {
                let items: Vec<&str> = s.next_steps.iter().take(3).map(|s| s.as_str()).collect();
                out.push(format!("  Next steps: {}", items.join(" | ")));
            }
        }
    }
    out
}

/// Testable version with explicit directories. Prints the persona/focus text
/// in the banner — the no-host path, where nothing else carries it.
pub fn run_with_dirs(sessions_dir: &Path, memory_dir: &Path, config: &Config) -> i32 {
    run_with_dirs_for(sessions_dir, memory_dir, config, false)
}

/// As [`run_with_dirs`], but told whether the host adapter will write the
/// persona/focus text into a file it auto-loads. When it will, the banner
/// leaves that text out instead of teaching it a second time (#218).
pub fn run_with_dirs_for(
    sessions_dir: &Path,
    memory_dir: &Path,
    config: &Config,
    persona_in_memory_file: bool,
) -> i32 {
    run_with_dirs_for_host(
        sessions_dir,
        memory_dir,
        config,
        persona_in_memory_file,
        &HostSession::default(),
    )
}

/// As [`run_with_dirs_for`], recording which host session started this one
/// (#286) in `current.json`, the session log and, on finalize, the summary.
pub fn run_with_dirs_for_host(
    sessions_dir: &Path,
    memory_dir: &Path,
    config: &Config,
    persona_in_memory_file: bool,
    host: &HostSession,
) -> i32 {
    // 1. Finalise previous session → memory (best-effort)
    if let Some(prev) = CurrentSession::load(sessions_dir) {
        finalize(&prev, sessions_dir, memory_dir, config);
    }

    // 2. Start new session
    let now = session::unix_now();
    let new = CurrentSession {
        session_file: session::new_session_filename(),
        total_tokens: 0,
        tokens_saved: 0,
        total_calls: 0,
        compact_warned: false,
        state_warned: false,
        start_ts: now,
        overhead_tokens: 0,
        host_session_id: host.id.clone(),
        cwd: host.cwd.clone(),
    };
    new.save(sessions_dir);

    // 2b. Raise the dedup floor on a session change. `context.json` outlives a
    // session (seen_files / file history / MCP tools depend on that), but none
    // of the previous session's output is in the new context — so nothing
    // recorded before now may be cited as "identical to #N".
    //
    // Locked, like every other read-modify-write of this file: an unlocked
    // save here could be overwritten by a hook that loaded just before it.
    //
    // Every start counts, not only the first of an hour: this used to compare
    // `session_file`, an hourly name, so a session started in the same hour as
    // another kept the other's floor and totals.
    crate::context::cache::SessionContext::update(sessions_dir, |ctx| {
        ctx.begin_session(&new.session_file);
    });
    // One-shot advisories are claimed on disk, not in context.json — release
    // them so each is available again to the new session.
    session::reset_nudge_claims(sessions_dir);

    // 3. Git snapshot into session log (best-effort, may fail if not in a git repo)
    let git_log = git(&["log", "--oneline", "-5"]);
    let git_status = git(&["status", "--porcelain"]);
    if !git_log.is_empty() || !git_status.is_empty() {
        // The host session id marks where this session begins inside the
        // hourly log that every session of the hour shares (#286).
        let host_field = if new.host_session_id.is_empty() {
            String::new()
        } else {
            format!(",\"host_session_id\":\"{}\"", json_util::escape_str(&new.host_session_id))
        };
        let event = format!(
            "{{\"type\":\"git_snapshot\",\"log\":\"{}\",\"status\":\"{}\",\"ts\":{}{}}}",
            json_util::escape_str(&git_log),
            json_util::escape_str(&git_status),
            now,
            host_field,
        );
        session::append_event(sessions_dir, &new.session_file, &event);
    }

    // 4. Print banner to stdout (SessionStart hook captures this as context)
    // Window-aware budget (transcript audit CF-2): the audited session showed
    // "~112K tokens" while running on a 1M-window model that reached 286K —
    // when the real window is known, report it instead of the legacy
    // compact-threshold formula.
    //
    // `budget()` is `budget_for(cfg, 0)`: it sees only a pinned
    // `context_window_tokens` and throws away the window detected from the
    // transcript. Every other consumer (burn rate, intensity, the pressure
    // warnings) passes `real_ctx_window`, so the banner alone announced
    // "~200K" on a session whose own warnings were already measuring against
    // 1M. Read the same detected window they do.
    let real_window = crate::context::cache::SessionContext::load(sessions_dir).real_ctx_window;
    let budget_k = crate::context::intensity::budget_for(config, real_window) / 1000;
    // "window" is a claim of fact, so make it only when the window is one:
    // pinned, or detected above the 200K standard. An unproven fallback stays
    // "budget" rather than asserting a number squeez is guessing at.
    let budget_label = if crate::context::intensity::window_is_assumed(config, real_window) {
        "Context budget"
    } else {
        "Context window"
    };
    // focus=adhd reorders the banner action-first and shows one prior session
    // instead of three (working memory is small; stats are not an action).
    let adhd = config.focus == focus::Focus::Adhd;
    // Only sessions in this repository, from every installed host.
    let summaries = memory::read_for_repo(
        memory_dir,
        &memory::other_host_memory_dirs(),
        &host.cwd,
        if adhd { 1 } else { 3 },
    );
    println!("─── squeez active ─────────────────────────────────────────");
    let stats_line = format!(
        "{}: ~{}K tokens | Compression: {} | Memory: ON | Persona: {}{}",
        budget_label,
        budget_k,
        config.compression_status_label(),
        persona::as_str(config.persona),
        focus::banner_suffix(config.focus),
    );
    // Cheap doctor subset: surface a dead/degraded pipeline at session start
    // instead of letting it run silently (hooks drift, unregistered, disabled).
    let settings = std::path::Path::new(&crate::session::home_dir())
        .join(".claude")
        .join("settings.json");
    let degraded =
        crate::commands::doctor::quick_check(&crate::session::squeez_dir(), &settings, config);

    for l in banner_body(config, &summaries, stats_line, degraded) {
        println!("{}", l);
    }
    // Read from the cache only; the entry points refresh it for next time.
    if let Some(l) = update_check::take_notice(sessions_dir, config, update::current_version(), now) {
        println!("{}", l);
    }
    // The persona/focus text is normally injected into the host's auto-loaded
    // instructions file (CLAUDE.md and friends). Repeating it here would teach
    // it twice per session (#218), so the banner carries it only for a host
    // that has no such file to write to.
    if !persona_in_memory_file {
        let persona_text = persona::text_with_lang(config.persona, &config.lang);
        if !persona_text.is_empty() {
            println!();
            print!("{}", persona_text);
        }
        let focus_text = focus::text_with_lang(config.focus, &config.lang);
        if !focus_text.is_empty() {
            println!();
            print!("{}", focus_text);
        }
    }
    // Enterprise-mode hint: when running through Bedrock/Vertex/OTEL,
    // every saved token converts directly to USD on the workspace bill.
    let mode = crate::economy::enterprise::detect();
    if mode.is_enterprise() {
        let prior_saved_usd = summaries
            .first()
            .map(|s| {
                crate::economy::enterprise::estimate_usd(
                    s.tokens_saved,
                    crate::economy::enterprise::PricingModel::Sonnet46,
                )
            })
            .unwrap_or(0.0);
        let line = crate::economy::enterprise::init_banner_line(mode, prior_saved_usd);
        if !line.is_empty() {
            println!("{}", line);
        }
    }
    println!("────────────────────────────────────────────────────────────");

    // Note: auto-compression of memory files / skill bodies is a global
    // filesystem side-effect and lives in the binary entry points (run /
    // run_copilot / run_for_host), NOT here — this keeps run_with_dirs a pure
    // session-init function so tests don't rewrite the developer's real
    // ~/.claude/CLAUDE.md or ~/.claude/skills/.

    0
}

fn finalize(prev: &CurrentSession, sessions_dir: &Path, memory_dir: &Path, config: &Config) {
    // Reject empty or path-traversing session_file values (same guard as append_event).
    if prev.session_file.is_empty()
        || prev.session_file.contains('/')
        || prev.session_file.contains("..")
    {
        return;
    }
    let file = match std::fs::File::open(sessions_dir.join(&prev.session_file)) {
        Ok(f) => f,
        Err(_) => return,
    };
    let reader = std::io::BufReader::new(file);

    let mut files_touched: Vec<String> = Vec::new();
    let mut files_seen: std::collections::HashSet<String> = std::collections::HashSet::new();
    let mut git_events: Vec<String> = Vec::new();
    let mut git_seen: std::collections::HashSet<String> = std::collections::HashSet::new();
    let mut errors_resolved: Vec<String> = Vec::new();
    let mut errors_seen: std::collections::HashSet<String> = std::collections::HashSet::new();
    let mut test_summary = String::new();
    let mut total_in: u64 = 0;
    let mut total_out: u64 = 0;
    // Phase 1: structured fields collected in the same pass.
    let mut completed: Vec<String> = Vec::new();
    let mut next_steps: Vec<String> = Vec::new();

    use std::io::BufRead;
    for line_result in reader.lines() {
        let line = match line_result {
            Ok(l) => l,
            Err(_) => continue,
        };
        if line.trim().is_empty() {
            continue;
        }
        // The log file is named by the hour and shared by every session that
        // started in it, so events written before this session began belong
        // to an earlier one (#284). An event without `ts` is kept as before.
        if json_util::extract_u64(&line, "ts").map_or(false, |ts| ts < prev.start_ts) {
            continue;
        }
        match json_util::extract_str(&line, "type").as_deref() {
            Some("bash") => {
                total_in += json_util::extract_u64(&line, "in_tk").unwrap_or(0);
                total_out += json_util::extract_u64(&line, "out_tk").unwrap_or(0);
                dedup_extend(
                    &mut files_touched,
                    &mut files_seen,
                    json_util::extract_str_array(&line, "files"),
                );
                dedup_extend(
                    &mut errors_resolved,
                    &mut errors_seen,
                    json_util::extract_str_array(&line, "errors"),
                );
                dedup_extend(&mut git_events, &mut git_seen, json_util::extract_str_array(&line, "git"));
                if let Some(ts) = json_util::extract_str(&line, "test_summary") {
                    if !ts.is_empty() {
                        test_summary = ts.clone();
                        let ts_lc = ts.to_lowercase();
                        // "test result: ok" means all tests passed (even if "0 failed" appears).
                        // "test result: failed" means the run failed.
                        let is_ok = ts_lc.contains("test result: ok")
                            || (ts_lc.contains("ok") && !ts_lc.contains("test result: failed") && !ts_lc.contains(": failed"));
                        let is_fail = ts_lc.contains("test result: failed")
                            || ts_lc.contains("error");
                        if is_ok && !is_fail {
                            let entry: String = ts.chars().take(80).collect();
                            if !completed.contains(&entry) {
                                completed.push(entry);
                            }
                        } else if is_fail {
                            let entry: String = ts.chars().take(80).collect();
                            if !next_steps.contains(&entry) {
                                next_steps.push(entry);
                            }
                        }
                    }
                }
                if let Some(cmd) = json_util::extract_str(&line, "cmd") {
                    let has_errors =
                        !json_util::extract_str_array(&line, "errors").is_empty();
                    if !has_errors {
                        if cmd.contains("cargo build") || cmd.contains("cargo check") {
                            let entry =
                                format!("build OK: {}", cmd.chars().take(30).collect::<String>());
                            if !completed.contains(&entry) {
                                completed.push(entry);
                            }
                        }
                        if cmd.contains("git push") || cmd.contains("git commit") {
                            let entry: String = cmd.chars().take(60).collect();
                            if !completed.contains(&entry) {
                                completed.push(entry);
                            }
                        }
                    }
                }
            }
            _ => {}
        }
    }

    let investigated: Vec<String> = files_touched.iter().take(20).cloned().collect();

    let mut learned: Vec<String> = Vec::new();
    for e in errors_resolved.iter().take(3) {
        learned.push(e.chars().take(80).collect());
    }
    for g in &git_events {
        if learned.len() >= 5 {
            break;
        }
        let sha: String = g
            .trim()
            .chars()
            .take(7)
            .filter(|c| c.is_ascii_hexdigit())
            .collect();
        if sha.len() == 7 {
            learned.push(format!("git:{}", sha));
        }
    }

    for e in &errors_resolved {
        if next_steps.len() >= 5 {
            break;
        }
        let entry: String = e.chars().take(80).collect();
        if !next_steps.contains(&entry) {
            next_steps.push(entry);
        }
    }
    completed.truncate(5);
    next_steps.truncate(5);

    // Which files were committed (not in `git status --porcelain`)
    let dirty = git(&["status", "--porcelain"]);
    let files_committed: Vec<String> = files_touched
        .iter()
        // git status --porcelain lines end with the path, so use ends_with
        // to avoid false positives from substring matches (e.g. "foo.rs" in "foo.rs.bak")
        .filter(|f| !dirty.lines().any(|l| l.ends_with(f.as_str())))
        .cloned()
        .collect();

    let now = session::unix_now();
    let duration_min = if prev.start_ts > 0 {
        now.saturating_sub(prev.start_ts) / 60
    } else {
        0
    };

    // ── Token economy: compute efficiency score ────────────────────────
    let ctx = crate::context::cache::SessionContext::load(sessions_dir);
    let budget = config.compact_threshold_tokens * 5 / 4;
    let total_tokens = ctx.tokens_bash + ctx.tokens_read + ctx.tokens_other;
    let dedup_hits = ctx.exact_dedup_hits + ctx.fuzzy_dedup_hits;
    let eff = crate::economy::efficiency::compute(
        total_in,
        total_out,
        ctx.agent_estimated_tokens,
        total_tokens,
        dedup_hits,
        ctx.call_counter,
        budget,
    );

    memory::write_summary(
        memory_dir,
        &memory::Summary {
            date: session::unix_to_date(prev.start_ts),
            duration_min,
            tokens_saved: total_in.saturating_sub(total_out),
            files_touched,
            files_committed,
            test_summary,
            errors_resolved,
            git_events,
            ts: prev.start_ts,
            valid_from: prev.start_ts,
            valid_to: 0,
            investigated,
            learned,
            completed,
            next_steps,
            compression_ratio_bp: eff.compression_ratio_bp,
            tool_choice_efficiency_bp: eff.tool_choice_efficiency_bp,
            context_reuse_rate_bp: eff.context_reuse_rate_bp,
            budget_utilization_bp: eff.budget_utilization_bp,
            efficiency_overall_bp: eff.overall_bp,
            host_session_id: prev.host_session_id.clone(),
            cwd: prev.cwd.clone(),
        },
    );
    memory::prune_old(memory_dir, config.memory_retention_days);
}

/// Check ~/.claude/CLAUDE.md size and warn if > 4096 bytes (~1K tokens).
/// Research recommendation: keep CLAUDE.md < 1K tokens — it is re-read every turn.
fn check_claude_md_size() {
    let home = crate::session::home_dir();
    let path = format!("{}/.claude/CLAUDE.md", home);
    if let Ok(meta) = std::fs::metadata(&path) {
        let bytes = meta.len();
        if bytes > 4096 {
            println!(
                "[squeez: CLAUDE.md is {}k bytes — consider trimming to <1K tokens to reduce per-turn cost]",
                bytes / 1024
            );
        }
    }
}

fn git(args: &[&str]) -> String {
    crate::spawn::helper("git")
        .args(args)
        .output()
        .map(|o| String::from_utf8_lossy(&o.stdout).into_owned())
        .unwrap_or_default()
}

fn dedup_extend(dest: &mut Vec<String>, seen: &mut std::collections::HashSet<String>, src: Vec<String>) {
    for item in src {
        if seen.insert(item.clone()) {
            dest.push(item);
        }
    }
}

