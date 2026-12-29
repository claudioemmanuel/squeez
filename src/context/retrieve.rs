//! Reversible compression store (P1 — headroom CCR-style).
//!
//! When squeez compresses a large output it stashes the verbatim original in a
//! content-addressed blob so the model can recover it on demand via the
//! `squeez_retrieve` MCP tool — instead of the dropped content being lost
//! forever. This is what lets compression be aggressive without information
//! loss: trim hard, but keep a safety net the model can pull back.
//!
//! Layout: `~/.claude/squeez/blobs/<id>` where `<id>` is the 16-hex FNV-1a
//! hash of the content (so identical outputs dedup to one blob). TTL pruning
//! keeps the directory bounded. Zero-dep — stdlib fs + the existing hasher.

use crate::context::hash::fnv1a_64;
use crate::session::squeez_dir;
use std::path::{Path, PathBuf};

/// Directory holding stashed originals.
pub fn blobs_dir() -> PathBuf {
    squeez_dir().join("blobs")
}

// ── Origins: which handler produced a stashed output ─────────────────────
//
// `squeez_retrieve` is the one signal that a compression cut too much: the
// model asked for the original. To learn from it, each stash records the
// handler that compressed it, and the first retrieve of an id is credited
// back to that handler (`HandlerStats::record_retrieve`).

const ORIGINS_FILE: &str = "origins.tsv";
const RETRIEVED_FILE: &str = "retrieved.ids";
const LEDGER_MAX_BYTES: u64 = 256 * 1024;

fn append_bounded(path: &Path, line: &str) {
    use std::io::Write;
    if std::fs::metadata(path).map(|m| m.len()).unwrap_or(0) > LEDGER_MAX_BYTES {
        if let Ok(s) = std::fs::read_to_string(path) {
            let lines: Vec<&str> = s.lines().collect();
            let _ = std::fs::write(path, lines[lines.len() / 2..].join("\n") + "\n");
        }
    }
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(path) {
        let _ = writeln!(f, "{line}");
    }
}

/// Remember that `handler` produced the output stashed as `id`.
pub fn record_origin_in(dir: &Path, id: &str, handler: &str) {
    if is_valid_id(id) && !handler.is_empty() && !handler.contains(['\t', '\n']) {
        append_bounded(&dir.join(ORIGINS_FILE), &format!("{id}\t{handler}"));
    }
}

pub fn record_origin(id: &str, handler: &str) {
    record_origin_in(&blobs_dir(), id, handler);
}

/// The handler behind `id`, the first time `id` is retrieved; `None` on any
/// later retrieve (paging through one output is one regret, not many) or
/// when the origin is unknown.
pub fn take_first_retrieve_in(dir: &Path, id: &str) -> Option<String> {
    if !is_valid_id(id) {
        return None;
    }
    let seen = dir.join(RETRIEVED_FILE);
    if std::fs::read_to_string(&seen).is_ok_and(|s| s.lines().any(|l| l == id)) {
        return None;
    }
    let origins = std::fs::read_to_string(dir.join(ORIGINS_FILE)).ok()?;
    let handler = origins
        .lines()
        .rev()
        .find_map(|l| l.strip_prefix(id)?.strip_prefix('\t').map(str::to_string))?;
    append_bounded(&seen, id);
    Some(handler)
}

pub fn take_first_retrieve(id: &str) -> Option<String> {
    take_first_retrieve_in(&blobs_dir(), id)
}

/// A retrieval id is exactly 16 lowercase hex chars. Validated on the way in
/// (retrieve) so a model-supplied id can never escape `blobs_dir` via `..`
/// or an absolute path.
pub fn is_valid_id(id: &str) -> bool {
    id.len() == 16 && id.bytes().all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
}

/// Store `content` verbatim and return its retrieval id. Content-addressed:
/// identical content maps to the same id and reuses the blob. Returns `None`
/// on any I/O failure, or when the content looks sensitive (Epic E7 guard —
/// see `store_guarded`) — a failed/refused stash just means no marker.
pub fn store(content: &str) -> Option<String> {
    store_guarded(content).ok()
}

/// Like `store`, but distinguishes *why* nothing was persisted. Content is
/// checked against `sensitive::is_sensitive` before it ever reaches disk;
/// if it looks like a credential, the blob is never written and `Err` carries
/// the matched class name (e.g. `"dotenv-bulk-secrets"`). On success `Ok(id)`
/// carries the retrieval id, same as `store`.
///
/// wrap.rs uses this rather than `store()`: a refused stash leaves no
/// recovery path, so it must ship the original uncompressed and name the
/// reason instead of compressing lossily (#226).
pub fn store_guarded(content: &str) -> Result<String, &'static str> {
    store_guarded_in(&blobs_dir(), content)
}

/// Retrieve a previously stored blob by id. `None` if the id is malformed, the
/// blob is missing, or it was pruned.
pub fn retrieve(id: &str) -> Option<String> {
    match retrieve_checked_in(&blobs_dir(), id) {
        RetrieveOutcome::Found(content) => Some(content),
        RetrieveOutcome::NotFound | RetrieveOutcome::Corrupted => None,
    }
}

/// Result of a verified retrieval — distinguishes "never stored / expired"
/// from "stored, but the bytes on disk no longer match the id" so a caller
/// can tell the model the difference instead of serving corrupted content.
pub enum RetrieveOutcome {
    Found(String),
    NotFound,
    Corrupted,
}

/// Retrieve a previously stored blob by id, verifying it on the way out.
/// Since the id is the FNV-1a hash of the content computed at store time
/// (`store_in`), a truncated or corrupted blob rehashes to a different
/// value — this is caught here instead of being served silently.
pub fn retrieve_checked(id: &str) -> RetrieveOutcome {
    retrieve_checked_in(&blobs_dir(), id)
}

/// Number of stashed blobs and their total size in bytes (`.idx` sidecars
/// excluded). Used by `squeez doctor` to make blob-store growth observable.
pub fn stats() -> (usize, u64) {
    stats_in(&blobs_dir())
}

/// Like `stats()`, but under an explicit `squeez_dir` rather than the global
/// `SQUEEZ_DIR`-derived one — lets `squeez doctor` stay testable with an
/// injected directory the way its other checks already are.
pub fn stats_under(squeez_dir: &Path) -> (usize, u64) {
    stats_in(&squeez_dir.join("blobs"))
}

/// Remove blobs whose last modification is older than `ttl_secs`. Best-effort;
/// a `ttl_secs` of 0 disables pruning (keeps everything). Returns the number
/// of blobs removed and the bytes freed.
pub fn prune(ttl_secs: u64) -> (usize, u64) {
    prune_in(&blobs_dir(), ttl_secs)
}

/// Searches the stash for blobs whose content best matches `query` (E4) --
/// see `stash_index::search_in` for the scoring. A model can use this to
/// find a prior stashed output by meaning instead of needing the exact key.
pub fn search(query: &str, n: usize) -> Vec<crate::context::stash_index::SearchHit> {
    crate::context::stash_index::search_in(&blobs_dir(), query, n)
}

/// Top distinctive terms for a stashed blob's sidecar index, if it has one.
pub fn terms_for(id: &str, n: usize) -> Vec<String> {
    crate::context::stash_index::terms_for_in(&blobs_dir(), id, n)
}

/// The ids of the most recently stored blobs (newest first), up to `n`. Used
/// by the post-compact summary to point the model at outputs it can re-expand.
pub fn recent_ids(n: usize) -> Vec<String> {
    let Ok(entries) = std::fs::read_dir(blobs_dir()) else {
        return Vec::new();
    };
    let mut ids: Vec<(std::time::SystemTime, String)> = entries
        .flatten()
        .filter_map(|e| {
            let name = e.file_name().into_string().ok()?;
            if !is_valid_id(&name) {
                return None;
            }
            let mtime = e.metadata().ok()?.modified().ok()?;
            Some((mtime, name))
        })
        .collect();
    ids.sort_by(|a, b| b.0.cmp(&a.0));
    ids.into_iter().take(n).map(|(_, id)| id).collect()
}

// ── Dir-injected cores (so tests don't race on the global SQUEEZ_DIR env) ────

fn store_guarded_in(dir: &Path, content: &str) -> Result<String, &'static str> {
    if let Some(class) = crate::context::sensitive::is_sensitive(content) {
        return Err(class);
    }
    store_in(dir, content).ok_or("io-error")
}

fn store_in(dir: &Path, content: &str) -> Option<String> {
    let id = format!("{:016x}", fnv1a_64(content.as_bytes()));
    crate::session::create_private_dir(dir).ok()?;
    // Rewriting an existing blob is fine — it refreshes the mtime so an output
    // the model keeps re-encountering stays alive past the TTL.
    crate::session::write_private(&dir.join(&id), content.as_bytes()).ok()?;
    // Sidecar index (E4) — best-effort; a failure here only means this blob
    // is unsearchable, not unretrievable, so it's never let block the store.
    crate::context::stash_index::write_index_in(dir, &id, content);
    Some(id)
}

fn retrieve_checked_in(dir: &Path, id: &str) -> RetrieveOutcome {
    if !is_valid_id(id) {
        return RetrieveOutcome::NotFound;
    }
    let Ok(content) = std::fs::read_to_string(dir.join(id)) else {
        return RetrieveOutcome::NotFound;
    };
    let recomputed = format!("{:016x}", fnv1a_64(content.as_bytes()));
    if recomputed != id {
        return RetrieveOutcome::Corrupted;
    }
    RetrieveOutcome::Found(content)
}

fn stats_in(dir: &Path) -> (usize, u64) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return (0, 0);
    };
    entries.flatten().fold((0, 0), |(count, bytes), entry| {
        let Some(name) = entry.file_name().to_str().map(str::to_string) else {
            return (count, bytes);
        };
        if !is_valid_id(&name) {
            return (count, bytes);
        }
        let size = entry.metadata().map(|m| m.len()).unwrap_or(0);
        (count + 1, bytes + size)
    })
}

fn prune_in(dir: &Path, ttl_secs: u64) -> (usize, u64) {
    if ttl_secs == 0 {
        return (0, 0);
    }
    let Ok(entries) = std::fs::read_dir(dir) else {
        return (0, 0);
    };
    let mut removed = 0usize;
    let mut freed = 0u64;
    for entry in entries.flatten() {
        let Ok(meta) = entry.metadata() else { continue };
        let Ok(modified) = meta.modified() else { continue };
        // `elapsed()` errors only if mtime is in the future — treat as fresh.
        let age = modified.elapsed().map(|d| d.as_secs()).unwrap_or(0);
        if age > ttl_secs {
            let size = meta.len();
            if std::fs::remove_file(entry.path()).is_ok() {
                removed += 1;
                freed += size;
            }
            if let Some(name) = entry.file_name().to_str() {
                if is_valid_id(name) {
                    crate::context::stash_index::remove_index_in(dir, name);
                }
            }
        }
    }
    (removed, freed)
}

#[cfg(test)]
mod tests {

    #[cfg(unix)]
    #[test]
    fn stash_is_readable_by_the_owner_only() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tmp("perms");
        // A directory left behind by an older version, with the default mode.
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o755)).unwrap();
        let id = store_in(&dir, "some output").unwrap();
        let mode = |p: &Path| std::fs::metadata(p).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode(&dir), 0o700);
        assert_eq!(mode(&dir.join(&id)), 0o600);
        assert_eq!(mode(&dir.join(format!("{id}.idx"))), 0o600);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn first_retrieve_credits_origin_once() {
        let dir = std::env::temp_dir().join(format!("squeez-origins-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let id = "0123456789abcdef";
        assert_eq!(take_first_retrieve_in(&dir, id), None, "unknown origin");
        record_origin_in(&dir, id, "pytest");
        record_origin_in(&dir, "bad-id", "x"); // invalid ids are not recorded
        assert_eq!(take_first_retrieve_in(&dir, id).as_deref(), Some("pytest"));
        assert_eq!(take_first_retrieve_in(&dir, id), None, "paging is one regret");
        assert_eq!(take_first_retrieve_in(&dir, "bad-id"), None);
        let _ = std::fs::remove_dir_all(&dir);
    }

    use super::*;

    // Unique temp dir per test → fully parallel-safe, no global SQUEEZ_DIR.
    fn tmp(tag: &str) -> PathBuf {
        let p = std::env::temp_dir().join(format!(
            "sqret-{tag}-{}-{}",
            std::process::id(),
            tag.len()
        ));
        let _ = std::fs::remove_dir_all(&p);
        p
    }

    /// Unverified retrieve, matching `retrieve()`'s pre-#200 semantics — used
    /// by tests that only care about presence/absence, not integrity.
    fn retrieve_in(dir: &Path, id: &str) -> Option<String> {
        match retrieve_checked_in(dir, id) {
            RetrieveOutcome::Found(content) => Some(content),
            RetrieveOutcome::NotFound | RetrieveOutcome::Corrupted => None,
        }
    }

    #[test]
    fn store_then_retrieve_round_trips() {
        let dir = tmp("rt");
        let original = "line one\nline two\nline three\n".repeat(50);
        let id = store_in(&dir, &original).expect("store should succeed");
        assert!(is_valid_id(&id), "id must be 16 hex chars: {id}");
        assert_eq!(retrieve_in(&dir, &id).as_deref(), Some(original.as_str()));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn identical_content_is_content_addressed() {
        let dir = tmp("ca");
        let a = store_in(&dir, "same content").unwrap();
        let b = store_in(&dir, "same content").unwrap();
        assert_eq!(a, b, "identical content must map to the same blob id");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn sensitive_dotenv_body_is_not_stashed() {
        // Epic E7: a `cat .env`-shaped body must never hit disk, even though
        // it's long enough to otherwise qualify for the blob store.
        let dir = tmp("sensitive-dotenv");
        let body = "DB_PASSWORD=hunter2\nSTRIPE_SECRET=sk_live_abcdef\n\
                     API_TOKEN=abcdefghijklmnop\nDEBUG=true\n"
            .repeat(10);
        let result = store_guarded_in(&dir, &body);
        assert_eq!(result, Err("dotenv-bulk-secrets"));
        // No blob file should exist in the (possibly not even created) dir.
        let entries = std::fs::read_dir(&dir).map(|e| e.count()).unwrap_or(0);
        assert_eq!(entries, 0, "sensitive content must not be written to disk");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn sensitive_private_key_is_not_stashed() {
        let dir = tmp("sensitive-pem");
        let body = format!(
            "-----BEGIN RSA PRIVATE KEY-----\n{}\n-----END RSA PRIVATE KEY-----\n",
            "MIIEowIBAAKCAQEA".repeat(20)
        );
        assert_eq!(store_guarded_in(&dir, &body), Err("private-key-block"));
        assert_eq!(store(&body), None, "public store() must also refuse sensitive content");
        let entries = std::fs::read_dir(&dir).map(|e| e.count()).unwrap_or(0);
        assert_eq!(entries, 0);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn clean_content_still_round_trips_through_store_guarded() {
        let dir = tmp("clean-guarded");
        let original = "ordinary build log line\n".repeat(50);
        let id = store_guarded_in(&dir, &original).expect("clean content should store");
        assert_eq!(retrieve_in(&dir, &id).as_deref(), Some(original.as_str()));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn rejects_path_traversal_and_bad_ids() {
        let dir = tmp("sec");
        assert!(retrieve_in(&dir, "../../etc/passwd").is_none());
        assert!(retrieve_in(&dir, "not-hex-at-all!!").is_none());
        assert!(retrieve_in(&dir, "ABCDEF0123456789").is_none(), "uppercase rejected");
        assert!(retrieve_in(&dir, "deadbeef").is_none(), "wrong length rejected");
    }

    #[test]
    fn prune_keeps_fresh_blobs() {
        let dir = tmp("prune");
        let id = store_in(&dir, "prune me please, this is long enough").unwrap();
        assert_eq!(prune_in(&dir, 0), (0, 0)); // ttl 0 disables pruning entirely
        assert!(retrieve_in(&dir, &id).is_some());
        prune_in(&dir, 86_400); // just-written blob is younger than 1 day → survives
        assert!(retrieve_in(&dir, &id).is_some());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn prune_removes_expired_blobs_and_reports_stats() {
        let dir = tmp("prune-expired");
        let content = "this blob is old enough to be pruned away";
        let id = store_in(&dir, content).unwrap();
        // Back-date the blob's mtime past the TTL instead of sleeping in a test.
        let past = std::time::SystemTime::now() - std::time::Duration::from_secs(3_600);
        let file = std::fs::File::open(dir.join(&id)).unwrap();
        file.set_modified(past).unwrap();

        let (removed, freed) = prune_in(&dir, 60);
        assert_eq!(removed, 1);
        assert_eq!(freed, content.len() as u64);
        assert!(retrieve_in(&dir, &id).is_none(), "expired blob should be gone");
        assert!(!dir.join(format!("{id}.idx")).exists(), "sidecar should be removed too");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn retrieve_checked_detects_corruption() {
        let dir = tmp("corrupt");
        let id = store_in(&dir, "the original, untouched content goes here").unwrap();
        // Flip the bytes on disk without updating the filename/id.
        std::fs::write(dir.join(&id), "a completely different payload now").unwrap();

        match retrieve_checked_in(&dir, &id) {
            RetrieveOutcome::Corrupted => {}
            _ => panic!("expected Corrupted for a blob whose content no longer matches its id"),
        }
        // The unverified `retrieve_in` test helper folds `Corrupted` into
        // "not found" too — there is no longer an unchecked read path (#200).
        assert!(retrieve_in(&dir, &id).is_none(), "corrupted content must never be handed back");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn retrieve_checked_returns_found_for_intact_blob() {
        let dir = tmp("intact");
        let original = "clean content, never touched after store";
        let id = store_in(&dir, original).unwrap();
        match retrieve_checked_in(&dir, &id) {
            RetrieveOutcome::Found(content) => assert_eq!(content, original),
            _ => panic!("expected Found for an intact blob"),
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn retrieve_checked_returns_not_found_for_missing_id() {
        let dir = tmp("missing");
        match retrieve_checked_in(&dir, "0000000000000000") {
            RetrieveOutcome::NotFound => {}
            _ => panic!("expected NotFound for a never-stored id"),
        }
    }
}
