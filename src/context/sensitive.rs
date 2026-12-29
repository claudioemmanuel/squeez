//! Sensitive-content guard (Epic E7).
//!
//! `retrieve::store()` persists any sufficiently-compressed output verbatim
//! to `~/.claude/squeez/blobs/` for `retrieve_ttl_days` (default 7), and
//! `cache::note_errors()` persists a 128-char verbatim snippet of every new
//! error line into `context.json`. Neither path previously checked *what* it
//! was about to write — `cat .env`, a leaked private key, or a curl command
//! echoing an `Authorization` header would land on disk unexamined. This
//! module scans text for shapes that look like real credentials so callers
//! can refuse to persist it.
//!
//! Zero-dependency: hand-rolled literal/shape scanners, no regex, in the
//! style of `factsheet.rs`. Detection is deliberately conservative (biased
//! against false positives) over exhaustive — this is a first line of
//! defense against accidental verbatim persistence, not a full DLP scanner.

/// Upper bound on the scan: `wrap` captures at most 10 MiB per stream, so this
/// covers everything it can stash. (A 64 KiB cap let a secret further down a
/// large output be stashed verbatim.)
const SCAN_CAP_BYTES: usize = 20 * 1024 * 1024;

/// Scan `text` for credential-shaped content. Returns the matched class name
/// (stable, for logging/tests) or `None` if nothing tripped. Callers should
/// treat `Some(_)` as "do not persist this verbatim."
pub fn is_sensitive(text: &str) -> Option<&'static str> {
    let mut end = text.len().min(SCAN_CAP_BYTES);
    // Land on a char boundary so slicing never panics on multi-byte UTF-8.
    while end > 0 && !text.is_char_boundary(end) {
        end -= 1;
    }
    let scan = &text[..end];

    if has_private_key_block(scan) {
        return Some("private-key-block");
    }
    if has_aws_access_key(scan) {
        return Some("aws-access-key");
    }
    if has_github_token(scan) {
        return Some("github-token");
    }
    if has_slack_token(scan) {
        return Some("slack-token");
    }
    if has_api_secret_key(scan) {
        return Some("api-secret-key");
    }
    if has_vendor_token(scan) {
        return Some("vendor-token");
    }
    if has_bearer_token(scan) {
        return Some("bearer-token");
    }
    if has_url_password(scan) {
        return Some("url-password");
    }
    if has_aws_secret_line(scan) {
        return Some("aws-secret-line");
    }
    if has_dotenv_bulk_secrets(scan) {
        return Some("dotenv-bulk-secrets");
    }
    None
}

/// `cmd` as it may be written to disk: unchanged, or only its program name when
/// the command line itself carries a credential (`curl -H 'Authorization: …'`).
pub fn redact_command(cmd: &str) -> std::borrow::Cow<'_, str> {
    match is_sensitive(cmd) {
        None => cmd.into(),
        Some(class) => {
            // Skip leading `TOKEN=… ` assignments: they are the secret.
            let program = cmd.split_whitespace().find(|w| !w.contains('=')).unwrap_or("cmd");
            let program = if is_sensitive(program).is_some() { "cmd" } else { program };
            format!("{program} [redacted: {class}]").into()
        }
    }
}

/// Tier 2 (E7): command/path substrings worth a heads-up even when the
/// content sniffers above find no credential-shaped text -- e.g.
/// `ssh-add ~/.ssh/id_rsa` or `cat .netrc` don't necessarily print
/// anything shaped like a private-key block or bearer token, but the
/// TARGET itself is conventionally sensitive.
///
/// Deliberately a WARN-only signal, never a block: `.env.example`,
/// `.env.sample`, `credentials.example.json` etc. legitimately contain
/// these substrings without being secret, and the content-tier scanners
/// above are the authoritative "refuse to persist this" check. Checked
/// against the full text (a command string or a file path), first match
/// wins.
const PATH_DENYLIST: &[&str] = &[".env", ".ssh/", "id_rsa", "credentials", ".netrc"];

pub fn path_denylist_match(text: &str) -> Option<&'static str> {
    PATH_DENYLIST.iter().find(|pat| text.contains(*pat)).copied()
}

// ── Shared byte-level scan helpers ──────────────────────────────────────

fn is_alnum(c: u8) -> bool {
    c.is_ascii_alphanumeric()
}

fn is_upper_alnum(c: u8) -> bool {
    c.is_ascii_uppercase() || c.is_ascii_digit()
}

/// First byte offset of `needle` in `hay` at or after `from`, or `None`.
/// Needles are ASCII, so a match (and the byte after its start) is always a
/// char boundary.
fn find_from(hay: &str, needle: &str, from: usize) -> Option<usize> {
    hay.get(from..)?.find(needle).map(|p| p + from)
}

/// Length of the contiguous run starting at `start` whose bytes satisfy
/// `charset`.
fn run_len(b: &[u8], start: usize, charset: impl Fn(u8) -> bool) -> usize {
    let mut n = 0;
    while start + n < b.len() && charset(b[start + n]) {
        n += 1;
    }
    n
}

/// True if any occurrence of `prefix` is immediately followed by a run of
/// `charset` bytes at least `min_len` long.
fn has_token_after(s: &str, prefix: &str, min_len: usize, charset: impl Fn(u8) -> bool) -> bool {
    let b = s.as_bytes();
    let mut i = 0;
    while let Some(pos) = find_from(s, prefix, i) {
        let start = pos + prefix.len();
        if run_len(b, start, &charset) >= min_len {
            return true;
        }
        i = pos + 1;
    }
    false
}

// ── Detection classes ────────────────────────────────────────────────────

/// PEM key block: `-----BEGIN` ... `PRIVATE KEY-----` (RSA/EC/OPENSSH/plain
/// all end their header the same way). Both markers must be present; they
/// don't need to be adjacent since real PEM headers wrap the key type
/// between them (e.g. `-----BEGIN RSA PRIVATE KEY-----`).
fn has_private_key_block(s: &str) -> bool {
    s.contains("-----BEGIN") && s.contains("PRIVATE KEY-----")
}

/// AWS access key id: literal `AKIA` followed by exactly-or-more 16
/// uppercase-alphanumeric characters. Boundary checks (the byte before
/// `AKIA` and the byte after the run, if present, must not themselves be
/// upper-alnum) stop this from firing on a substring of some longer
/// uppercase-alnum token.
fn has_aws_access_key(s: &str) -> bool {
    has_aws_key_id(s, "AKIA") || has_aws_key_id(s, "ASIA")
}

fn has_aws_key_id(s: &str, prefix: &str) -> bool {
    let b = s.as_bytes();
    let mut i = 0;
    while let Some(pos) = find_from(s, prefix, i) {
        let start = pos + 4;
        let pre_ok = pos == 0 || !is_upper_alnum(b[pos - 1]);
        let len = run_len(b, start, is_upper_alnum);
        let post_ok = start + len >= b.len() || !is_upper_alnum(b[start + len]);
        if pre_ok && post_ok && len >= 16 {
            return true;
        }
        i = pos + 1;
    }
    false
}

/// GitHub tokens: `ghp_` (classic personal access token), `gho_`/`ghu_`/
/// `ghs_`/`ghr_` (OAuth, app, Actions, refresh) and fine-grained
/// `github_pat_`, each followed by a long run of token characters.
fn has_github_token(s: &str) -> bool {
    ["ghp_", "gho_", "ghu_", "ghs_", "ghr_"].iter().any(|p| has_token_after(s, p, 20, is_alnum))
        || has_token_after(s, "github_pat_", 20, |c| is_alnum(c) || c == b'_')
}

/// Slack tokens: bot (`xoxb-`) and user (`xoxp-`) prefixes, followed by the
/// dash-separated alphanumeric segments Slack issues.
fn has_slack_token(s: &str) -> bool {
    ["xoxb-", "xoxp-", "xoxa-", "xoxr-", "xoxs-", "xapp-"]
        .iter()
        .any(|p| has_token_after(s, p, 10, |c| is_alnum(c) || c == b'-'))
}

/// Tokens whose vendor prefix is distinctive enough to match on its own.
fn has_vendor_token(s: &str) -> bool {
    let word = |c: u8| is_alnum(c) || c == b'-' || c == b'_';
    // Current Anthropic/OpenAI/OpenRouter keys carry dashes, which the plain
    // `sk-` + alphanumeric rule stops at.
    ["sk-ant-", "sk-proj-", "sk-svcacct-", "sk-admin-", "sk-or-", "glpat-"]
        .iter()
        .any(|p| has_token_after(s, p, 20, word))
        || ["sk_live_", "rk_live_"].iter().any(|p| has_token_after(s, p, 16, is_alnum))
        || ["npm_", "hf_"].iter().any(|p| has_token_after(s, p, 30, is_alnum))
        || has_token_after(s, "AIza", 35, word)
}

/// `scheme://user:password@host`, as in a git remote or a database URL.
/// Placeholders (`$PASS`, `<password>`, `***`) and short values are ignored.
fn has_url_password(s: &str) -> bool {
    let mut i = 0;
    while let Some(pos) = find_from(s, "://", i) {
        i = pos + 3;
        let authority = s[i..]
            .split(|c: char| c.is_whitespace() || matches!(c, '/' | '"' | '\'' | '`' | '?' | '#'))
            .next()
            .unwrap_or("");
        let Some((userinfo, _host)) = authority.rsplit_once('@') else { continue };
        let Some((_user, password)) = userinfo.split_once(':') else { continue };
        if password.len() >= 8 && !password.contains(['$', '{', '<', '*', '[']) {
            return true;
        }
    }
    false
}

/// OpenAI/Anthropic-style secret keys: `sk-` followed by >=20 alnum
/// characters. Ordinary prose that merely ends a word in "sk" before a
/// hyphen ("desk-top", "risk-averse", "task-1234") is excluded by requiring
/// the byte before `sk-` to not be an ASCII letter — real keys are always
/// preceded by a delimiter (quote, `=`, whitespace, start of string).
fn has_api_secret_key(s: &str) -> bool {
    let b = s.as_bytes();
    let mut i = 0;
    while let Some(pos) = find_from(s, "sk-", i) {
        let pre_ok = pos == 0 || !b[pos - 1].is_ascii_alphabetic();
        let start = pos + 3;
        if pre_ok && run_len(b, start, is_alnum) >= 20 {
            return true;
        }
        i = pos + 1;
    }
    false
}

/// `Authorization: Bearer <token>` header with a long token — the shape
/// curl -v / HAR dumps / proxy logs echo back verbatim.
fn has_bearer_token(s: &str) -> bool {
    // HTTP/2 traces (`curl -v`) print header names in lower case.
    ["Authorization:", "authorization:"].iter().any(|h| has_bearer_after(s, h))
}

fn has_bearer_after(s: &str, header: &str) -> bool {
    let b = s.as_bytes();
    let mut i = 0;
    while let Some(pos) = find_from(s, header, i) {
        let mut j = pos + header.len();
        while j < b.len() && (b[j] == b' ' || b[j] == b'\t') {
            j += 1;
        }
        if b[j..].len() >= 6 && b[j..j + 6].eq_ignore_ascii_case(b"bearer") {
            let mut k = j + "Bearer".len();
            while k < b.len() && b[k] == b' ' {
                k += 1;
            }
            let charset = |c: u8| is_alnum(c) || matches!(c, b'.' | b'-' | b'_');
            if run_len(b, k, charset) >= 20 {
                return true;
            }
        }
        i = pos + 1;
    }
    false
}

/// AWS secret access key assignment line, either `~/.aws/credentials` style
/// (`aws_secret_access_key = <value>`) or env-var style
/// (`AWS_SECRET_ACCESS_KEY=<value>`), where `<value>` is a long
/// base64-ish run (AWS secret keys are 40 base64 characters).
fn has_aws_secret_line(s: &str) -> bool {
    has_assignment_after(s, "aws_secret_access_key") || has_assignment_after(s, "AWS_SECRET_ACCESS_KEY")
}

fn has_assignment_after(s: &str, key: &str) -> bool {
    let b = s.as_bytes();
    let mut i = 0;
    while let Some(pos) = find_from(s, key, i) {
        let mut j = pos + key.len();
        while j < b.len() && (b[j] == b' ' || b[j] == b'\t') {
            j += 1;
        }
        if j < b.len() && b[j] == b'=' {
            j += 1;
            while j < b.len() && b[j] == b' ' {
                j += 1;
            }
            let charset = |c: u8| is_alnum(c) || matches!(c, b'/' | b'+' | b'=');
            if run_len(b, j, charset) >= 30 {
                return true;
            }
        }
        i = pos + 1;
    }
    false
}

/// Dotenv-style bulk secrets: three or more lines matching `KEY=value` where
/// `KEY` is an uppercase/digit/underscore identifier containing SECRET,
/// TOKEN, PASSWORD, APIKEY, or API_KEY. A single such line is common enough
/// in ordinary output (a log line mentioning `API_TOKEN=set`) to not be
/// alarming on its own; three or more is the shape of an actual `.env` dump.
fn has_dotenv_bulk_secrets(s: &str) -> bool {
    const MARKERS: [&str; 5] = ["SECRET", "TOKEN", "PASSWORD", "APIKEY", "API_KEY"];
    let mut count = 0;
    for line in s.lines() {
        let line = line.trim();
        let line = line.strip_prefix("export ").unwrap_or(line);
        let Some(eq) = line.find('=') else { continue };
        let key = &line[..eq];
        let val = line[eq + 1..].trim();
        if key.is_empty() || val.is_empty() {
            continue;
        }
        if !key.bytes().all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || c == b'_') {
            continue;
        }
        if MARKERS.iter().any(|m| key.contains(m)) {
            count += 1;
            if count >= 3 {
                return true;
            }
        }
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_private_key_block() {
        let s = "-----BEGIN RSA PRIVATE KEY-----\nMIIEow...\n-----END RSA PRIVATE KEY-----";
        assert_eq!(is_sensitive(s), Some("private-key-block"));
    }

    #[test]
    fn detects_aws_access_key() {
        assert_eq!(is_sensitive("key=AKIAIOSFODNN7EXAMPLE"), Some("aws-access-key"));
    }

    #[test]
    fn ignores_akia_prefix_too_short() {
        assert_eq!(is_sensitive("AKIASHORT"), None);
    }

    #[test]
    fn detects_github_pat_classic() {
        assert_eq!(
            is_sensitive("token: ghp_abcdefghijklmnopqrstuvwxyzABCDEF"),
            Some("github-token")
        );
    }

    #[test]
    fn detects_github_pat_fine_grained() {
        assert_eq!(
            is_sensitive("github_pat_11ABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789"),
            Some("github-token")
        );
    }

    #[test]
    fn detects_slack_bot_token() {
        // Deliberately not shaped like Slack's real numeric-group token
        // format (xoxb-<10-13 digits>-<10-13 digits>-<24 alnum>) -- this is
        // a fixture for our own loose prefix check, not a real credential,
        // but GitHub's push-protection secret scanner still flags anything
        // that looks close enough to the real shape.
        assert_eq!(
            is_sensitive("SLACK_TOKEN=xoxb-fixturenotarealtoken-testdataonly-nnnn"),
            Some("slack-token")
        );
    }

    #[test]
    fn detects_openai_style_key() {
        assert_eq!(
            is_sensitive("OPENAI_API_KEY=sk-abcdefghijklmnopqrstuvwxyz123456"),
            Some("api-secret-key")
        );
    }

    #[test]
    fn ignores_prose_ending_in_sk_dash() {
        assert_eq!(is_sensitive("this is a desk-based risk-averse task-oriented plan"), None);
    }

    #[test]
    fn detects_bearer_token() {
        assert_eq!(
            is_sensitive("Authorization: Bearer eyJhbGciOiJIUzI1NiIsInR5cCI6IkpXVCJ9.payload"),
            Some("bearer-token")
        );
    }

    #[test]
    fn detects_aws_secret_line() {
        assert_eq!(
            is_sensitive("aws_secret_access_key = wJalrXUtnFEMI/K7MDENG/bPxRfiCYEXAMPLEKEY"),
            Some("aws-secret-line")
        );
    }

    #[test]
    fn detects_dotenv_bulk_secrets() {
        let s = "DB_PASSWORD=hunter2\nSTRIPE_SECRET=sk_live_xxx\nAPI_TOKEN=abc123\nDEBUG=true";
        assert_eq!(is_sensitive(s), Some("dotenv-bulk-secrets"));
    }

    #[test]
    fn ignores_single_dotenv_secret_line() {
        // Only one SECRET/TOKEN/PASSWORD/APIKEY line — below the bulk threshold,
        // and none of the other shapes match either.
        assert_eq!(is_sensitive("DB_PASSWORD=hunter2\nDEBUG=true\nPORT=8080"), None);
    }

    #[test]
    fn ignores_clean_env_dump() {
        let s = "PATH=/usr/bin:/bin\nHOME=/Users/dev\nSHELL=/bin/zsh\nLANG=C.UTF-8\nTERM=xterm-256color";
        assert_eq!(is_sensitive(s), None);
    }

    #[test]
    fn ignores_ordinary_prose() {
        let s = "This function returns a Result and logs an error if the token is invalid.";
        assert_eq!(is_sensitive(s), None);
    }

    #[test]
    fn finds_a_secret_deep_in_a_large_output() {
        // The key is one char short of a real one (15 after AKIA) in the old
        // test, which therefore proved nothing about the cap.
        let s = format!("{}\nAKIAIOSFODNN7EXAMPLE", "é log line\n".repeat(40_000));
        assert_eq!(is_sensitive(&s), Some("aws-access-key"));
    }

    // Prefix and body are joined at run time so push-protection scanners do
    // not flag these fixtures.
    #[test]
    fn detects_current_vendor_token_shapes() {
        let body = "a1B2c3D4e5F6g7H8i9J0k1L2m3N4o5P6q7R8";
        for prefix in [
            "gho_", "ghs_", "ghu_", "ghr_", "sk-ant-api03-", "sk-proj-", "sk-or-v1-", "glpat-",
            "npm_", "hf_", "AIza", "xoxa-", "xapp-", "sk_live_",
        ] {
            let s = format!("key {prefix}{body}");
            assert!(is_sensitive(&s).is_some(), "{prefix}");
        }
        assert!(is_sensitive(&format!("< authorization: bearer {body}")).is_some());
        assert_eq!(is_sensitive("class=\"sk-folding-cube-grid-wrapper-element\""), None);
    }

    #[test]
    fn detects_passwords_in_urls_but_not_placeholders() {
        assert_eq!(is_sensitive("origin https://u:a1B2c3D4e5@github.com/a/b"), Some("url-password"));
        assert_eq!(is_sensitive("postgres://app:s3cr3tpass@db:5432/x"), Some("url-password"));
        for ok in [
            "http://localhost:3000/@scope/pkg",
            "postgres://app:$DB_PASSWORD@db/x",
            "https://user:<password>@host",
            "git clone ssh://git@github.com:22/a/b",
        ] {
            assert_eq!(is_sensitive(ok), None, "{ok}");
        }
    }

    #[test]
    fn redact_command_keeps_the_program_only() {
        assert_eq!(redact_command("git status"), "git status");
        let tok = format!("ghp_{}", "a1B2c3D4e5F6g7H8i9J0k1L2");
        let r = redact_command(&format!("curl -H 'X: {tok}' https://e")).into_owned();
        assert_eq!(r, "curl [redacted: github-token]");
        assert_eq!(redact_command(&format!("GH_TOKEN={tok} gh pr list")), "gh [redacted: github-token]");
    }

    // ── Path denylist (E7 tier 2) ────────────────────────────────────────

    #[test]
    fn path_denylist_flags_dotenv_cat() {
        assert_eq!(path_denylist_match("cat .env"), Some(".env"));
    }

    #[test]
    fn path_denylist_flags_ssh_key_paths() {
        assert_eq!(path_denylist_match("ssh-add ~/.ssh/id_rsa"), Some(".ssh/"));
        assert_eq!(path_denylist_match("cat ~/.aws/credentials"), Some("credentials"));
        assert_eq!(path_denylist_match("cat ~/.netrc"), Some(".netrc"));
    }

    #[test]
    fn path_denylist_still_matches_dotenv_example() {
        // Deliberate: this tier is warn-only, so matching ".env.example" is
        // correct -- the caller must not treat a path-tier match as a block.
        assert_eq!(path_denylist_match("cat .env.example"), Some(".env"));
    }

    #[test]
    fn path_denylist_ignores_unrelated_commands() {
        assert_eq!(path_denylist_match("git status"), None);
        assert_eq!(path_denylist_match("cargo test"), None);
    }
}
