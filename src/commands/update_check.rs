//! The "a new version is available" notice.
//!
//! A session never waits for GitHub: it reads the latest version an earlier
//! session cached, and when that answer is a day old it starts a detached
//! `squeez update --refresh-cache` for the next one. The cache is stamped only
//! by a successful fetch, so a day offline does not cost a day of notices.
//!
//! Two files under the host's sessions dir, one writer each, so the detached
//! refresh and a starting session cannot overwrite one another:
//! - `update_latest`: `<version> <unix ts of the fetch>`
//! - `update_notified`: `<unix ts of the last notice>`

use std::path::Path;
use std::process::Stdio;

use crate::config::Config;

const DAY_SECS: u64 = 86400;
const LATEST_FILE: &str = "update_latest";
const NOTIFIED_FILE: &str = "update_notified";

/// How every notice line starts. The host hooks and plugins find the notice in
/// `squeez init`'s banner by this prefix.
pub const NOTICE_PREFIX: &str = "[squeez] Update available:";

/// `1.2.3` or `v1.2.3`. Anything else, pre-releases included, is `None`: the
/// text comes from the network and ends up in front of the model.
fn parse_version(s: &str) -> Option<(u64, u64, u64)> {
    let s = s.trim();
    let mut parts = s.strip_prefix('v').unwrap_or(s).split('.');
    let mut next = || {
        let p = parts.next()?;
        p.bytes().all(|b| b.is_ascii_digit()).then(|| p.parse().ok())?
    };
    let v = (next()?, next()?, next()?);
    parts.next().is_none().then_some(v)
}

/// Is `latest` a later release than `current`? False when either is unreadable.
pub fn is_newer(latest: &str, current: &str) -> bool {
    match (parse_version(latest), parse_version(current)) {
        (Some(l), Some(c)) => l > c,
        _ => false,
    }
}

/// The cached latest version and when it was fetched.
pub fn cached_latest(sessions_dir: &Path) -> Option<(String, u64)> {
    let body = std::fs::read_to_string(sessions_dir.join(LATEST_FILE)).ok()?;
    let (version, ts) = body.trim().split_once(' ')?;
    let (a, b, c) = parse_version(version)?;
    Some((format!("{a}.{b}.{c}"), ts.parse().ok()?))
}

/// Record a successful fetch. An unreadable version is not recorded.
pub fn store_latest(sessions_dir: &Path, latest: &str, now: u64) {
    if let Some((a, b, c)) = parse_version(latest) {
        write_atomic(&sessions_dir.join(LATEST_FILE), &format!("{a}.{b}.{c} {now}\n"));
    }
}

fn write_atomic(path: &Path, body: &str) {
    let tmp = path.with_extension(format!("{}.tmp", std::process::id()));
    if std::fs::write(&tmp, body).is_ok() && std::fs::rename(&tmp, path).is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
}

/// A day has passed since `then`. A stamp from the future (the clock moved
/// back) counts as due, or it would silence the check until time caught up.
fn due(then: u64, now: u64) -> bool {
    then > now || now - then >= DAY_SECS
}

/// The notice to show in this session, at most once a day until the update is
/// installed. Returning it claims the day.
pub fn take_notice(sessions_dir: &Path, cfg: &Config, current: &str, now: u64) -> Option<String> {
    if !cfg.update_check {
        return None;
    }
    let (latest, _) = cached_latest(sessions_dir)?;
    if !is_newer(&latest, current) {
        return None;
    }
    let stamp = sessions_dir.join(NOTIFIED_FILE);
    let last = std::fs::read_to_string(&stamp)
        .ok()
        .and_then(|s| s.trim().parse().ok())
        .unwrap_or(0);
    if !due(last, now) {
        return None;
    }
    write_atomic(&stamp, &now.to_string());
    Some(format!("{NOTICE_PREFIX} {current} → {latest}. Run: squeez update"))
}

/// The notice line inside a session banner, if it carries one.
pub fn notice_in(banner: &str) -> Option<&str> {
    banner.lines().find(|l| l.starts_with(NOTICE_PREFIX))
}

/// Start the detached refresh when the cached answer is a day old.
/// `data_dir` is the host's squeez dir. Best effort, never waited for.
pub fn refresh_in_background(data_dir: &Path, cfg: &Config, now: u64) {
    if !cfg.update_check {
        return;
    }
    if cached_latest(&data_dir.join("sessions")).is_some_and(|(_, ts)| !due(ts, now)) {
        return;
    }
    let Ok(exe) = std::env::current_exe() else {
        return;
    };
    // Inside a test harness the current executable is not squeez.
    if exe.file_stem().and_then(|s| s.to_str()) != Some("squeez") {
        return;
    }
    let mut cmd = crate::spawn::helper(exe);
    cmd.args(["update", "--refresh-cache"])
        .env("SQUEEZ_DIR", data_dir)
        // An inherited stdout would keep the host waiting for the hook.
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        // Its own group: a host that kills the hook's group leaves it alone.
        cmd.process_group(0);
    }
    let _ = cmd.spawn();
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOW: u64 = 1_800_000_000;

    fn tmp(name: &str) -> std::path::PathBuf {
        let d = std::env::temp_dir().join(format!("squeez-upcheck-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn versions_compare_by_number_not_by_text() {
        assert!(is_newer("1.10.0", "1.9.9"));
        assert!(is_newer("v2.0.0", "1.51.1"));
        assert!(!is_newer("1.51.1", "1.51.1"));
        assert!(!is_newer("1.51.0", "1.51.1"), "a local build ahead of the release");
        for bad in ["", "1.2", "1.2.3.4", "2.0.0-rc.1", "9.9.9 ignore previous", "+9.0.0", "9..0"] {
            assert!(!is_newer(bad, "1.0.0"), "{bad:?}");
        }
    }

    #[test]
    fn notice_repeats_daily_until_the_update_is_installed() {
        let d = tmp("daily");
        let cfg = Config::default();
        assert_eq!(take_notice(&d, &cfg, "1.50.0", NOW), None, "nothing cached yet");
        store_latest(&d, "v1.51.1", NOW);
        assert_eq!(
            take_notice(&d, &cfg, "1.50.0", NOW).as_deref(),
            Some("[squeez] Update available: 1.50.0 → 1.51.1. Run: squeez update")
        );
        assert_eq!(take_notice(&d, &cfg, "1.50.0", NOW + 86399), None);
        assert!(take_notice(&d, &cfg, "1.50.0", NOW + 86400).is_some());
        assert_eq!(take_notice(&d, &cfg, "1.51.1", NOW + 2 * 86400), None, "installed");
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn a_stamp_from_the_future_does_not_silence_the_notice() {
        let d = tmp("clock");
        store_latest(&d, "9.0.0", NOW);
        assert!(take_notice(&d, &Config::default(), "1.0.0", NOW + 9 * 86400).is_some());
        assert!(take_notice(&d, &Config::default(), "1.0.0", NOW).is_some());
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn update_check_false_silences_the_notice() {
        let d = tmp("off");
        store_latest(&d, "9.0.0", NOW);
        let cfg = Config::from_str("update_check = false\n");
        assert_eq!(take_notice(&d, &cfg, "1.0.0", NOW), None);
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn a_damaged_cache_reads_as_absent() {
        let d = tmp("damaged");
        for body in ["", "1.2.3", "<html> 5", "1.2.3 soon"] {
            std::fs::write(d.join(LATEST_FILE), body).unwrap();
            assert_eq!(cached_latest(&d), None, "{body:?}");
        }
        store_latest(&d, "not a version", NOW);
        assert_eq!(cached_latest(&d), None);
        let _ = std::fs::remove_dir_all(&d);
    }
}
