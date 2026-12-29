# Security Policy

## Reporting a vulnerability

Please report security issues privately via **GitHub Security Advisories**
(the "Report a vulnerability" button under the repository's *Security* tab),
not in public issues. We aim to acknowledge reports within a few days.

## Bash command wrapping & host permission rules

squeez compresses Bash output by rewriting a proposed command to
`squeez wrap '<original command>'` in the host's PreToolUse hook. Two properties
of that mechanism are security-relevant, so they're documented here explicitly.

### What squeez does

For an ordinary command, the PreToolUse hook rewrites it to `squeez wrap '…'`
and returns `permissionDecision: "allow"`, so the wrapped command runs and its
output is compressed.

### The risk

Because the host matches permission rules (`allow`/`ask`/`deny`) against the
string that actually executes, a rule written against the original command
(e.g. `Bash(git push *)`) does not match the rewritten `squeez wrap '…'`
string, and the hardcoded `allow` skips the host's default confirmation prompt.
(Reported in #150.)

### Mitigations (shipped)

squeez does **not** wrap a command when any of these hold — instead it leaves
the command untouched (no rewrite, no `permissionDecision`), so the host
evaluates your native `deny`/`ask` rules and default prompt against the
**original** command:

- **Risky commands.** Commands matching `bash_risk_patterns` (default: `rm -rf`,
  `git push --force`, `git reset --hard`, `npm/yarn/pnpm publish`, `dd if=`,
  `mkfs`, `> /dev/sd`, `curl | sh`, …) run unwrapped. The built-in `rm -rf`,
  `git push --force`, `git reset --hard` and `curl | sh` entries match by
  meaning, not only by text: `rm -r --force`, `git -C dir push -f` and
  `wget -qO- … | bash` are caught too. This is a safety net, not a sandbox: an
  obfuscated command can still get past it. Extend the list to match the rules
  you rely on (setting it replaces the defaults, so repeat the ones you want):
  ```
  squeez config set bash_risk_patterns "rm -rf,git push --force,terraform apply,…"
  ```
- **Bypassed commands.** Anything in `bypass` (default: `ssh`, `psql`, `mysql`,
  `docker exec`) runs unwrapped.
- **Wrapping disabled.** Set `squeez config set wrap_bash false` to disable Bash
  wrapping entirely — no command is ever rewritten and your host's permission
  flow is fully intact (you lose Bash output compression in exchange).

On Claude Code and Copilot, `squeez wrap` is the only rewrite that carries an
approval. Dropping the `--no-squeez` prefix, adding Read/Grep/Glob limits and
compressing a sub-agent prompt all leave the permission decision to the host.
On Codex and Gemini a rewrite needs an approval, so dropping `--no-squeez` from
an ordinary command approves it, exactly as wrapping it would have; in front of
a risky or bypassed command the prefix is left as is, and that command fails
instead of running.

The check is **fail-safe**: if it can't run, the command is left unwrapped.

### Residual

For commands that are *not* risky/bypassed and with `wrap_bash` on, squeez still
rewrites + allows, so a `deny`/`ask` rule on such a command won't fire while
squeez is active. If you depend on host permission rules for the full command
surface, set `wrap_bash false`. A deeper fix (compressing Bash output in
PostToolUse so the original command runs under native permission evaluation)
is tracked as a follow-up; it has a capture-before-host-truncation trade-off
still being evaluated.

## Sensitive-content guard (blobs & session state)

`retrieve::store()` (the `squeez_retrieve` blob cache), the error snippets in
`context.json` and the command lines in the session log persist text to disk.
Before each write (session log, context files and session summaries included),
`context::sensitive::is_sensitive()` scans it for credential
shapes: PEM private keys, AWS keys, GitHub/Slack/Anthropic/OpenAI/GitLab/npm/
Stripe/Google/Hugging Face tokens, `Authorization` headers, JSON Web Tokens,
passwords in URLs, and bulk dotenv-style secrets. On a hit the output is not stashed, the
field is replaced by `(redacted: <class>)`, and the command is logged as its
program name only. This
guard is default-on and not currently configurable. It matches known shapes, so
a secret with no recognizable shape (`mytool --password hunter2`) is not caught.

The directories holding this data (`blobs/`, `sessions/`, `memory/`, `images/`)
are created with mode `0700`, and existing ones are tightened, on Unix.
