//! Vendored pato-buddy companion (assets/buddy/).
//!
//! The duck's Node sources are embedded in the binary and materialized into
//! `<data_dir>/buddy/` at install, so every install method (curl, npm
//! pre-built binary, cargo) ships the buddy without an extra download.
//! XP grows with squeez net savings via `lib/squeez.js` (25k tokens = 1 XP).
//! Duck state lives in `~/.claude-buddy/` and is never touched here.

use std::path::{Path, PathBuf};

const LIB_STATE: &str = include_str!("../../assets/buddy/lib/state.js");
const LIB_ENGINE: &str = include_str!("../../assets/buddy/lib/engine.js");
const LIB_ART: &str = include_str!("../../assets/buddy/lib/art.js");
const LIB_SQUEEZ: &str = include_str!("../../assets/buddy/lib/squeez.js");
const LIB_USAGE: &str = include_str!("../../assets/buddy/lib/usage.js");
const LIB_HUD: &str = include_str!("../../assets/buddy/lib/hud.js");
const LIB_I18N: &str = include_str!("../../assets/buddy/lib/i18n.js");
const LIB_REACTIONS: &str = include_str!("../../assets/buddy/lib/reactions.js");
const LIB_REACTION_POOLS: &str = include_str!("../../assets/buddy/lib/reaction-pools.js");
const LIB_REACTOR: &str = include_str!("../../assets/buddy/lib/reactor.js");
const LIB_MOOD: &str = include_str!("../../assets/buddy/lib/mood.js");
const LIB_ACHIEVEMENTS: &str = include_str!("../../assets/buddy/lib/achievements.js");
const LIB_COMPANION_VIEW: &str = include_str!("../../assets/buddy/lib/companion-view.js");
const LIB_TERMINAL: &str = include_str!("../../assets/buddy/lib/terminal.js");
const HOOK_SESSION_START: &str = include_str!("../../assets/buddy/hooks/session-start.js");
const HOOK_POST_TOOL_USE: &str = include_str!("../../assets/buddy/hooks/post-tool-use.js");
const HOOK_STOP: &str = include_str!("../../assets/buddy/hooks/stop.js");
const STATUSLINE: &str = include_str!("../../assets/buddy/statusline/statusline.js");
const BUDDY_CLI: &str = include_str!("../../assets/buddy/buddy-cli.js");

/// Shell shim template: exits silently when `buddy = false` in config.ini or
/// `node` is missing, so a broken/disabled buddy can never break the host.
/// `{target}` is the node script path relative to the buddy root.
fn shim(target: &str) -> String {
    format!(
        "#!/bin/sh\n\
         # squeez buddy shim — silencioso quando buddy=false ou node ausente\n\
         root=\"$(cd \"$(dirname \"$0\")/..\" && pwd)\"\n\
         grep -Eq '^[[:space:]]*buddy[[:space:]]*=[[:space:]]*(false|off|0)[[:space:]]*$' \"$root/../config.ini\" 2>/dev/null && exit 0\n\
         command -v node >/dev/null 2>&1 || exit 0\n\
         exec node \"$root/{target}\"\n"
    )
}

/// Embedded buddy sources keyed by path relative to `<data_dir>/buddy/`.
pub fn buddy_manifest() -> [(&'static str, &'static str); 19] {
    [
        ("lib/state.js", LIB_STATE),
        ("lib/engine.js", LIB_ENGINE),
        ("lib/art.js", LIB_ART),
        ("lib/squeez.js", LIB_SQUEEZ),
        ("lib/usage.js", LIB_USAGE),
        ("lib/hud.js", LIB_HUD),
        ("lib/i18n.js", LIB_I18N),
        ("lib/reactions.js", LIB_REACTIONS),
        ("lib/reaction-pools.js", LIB_REACTION_POOLS),
        ("lib/reactor.js", LIB_REACTOR),
        ("lib/mood.js", LIB_MOOD),
        ("lib/achievements.js", LIB_ACHIEVEMENTS),
        ("lib/companion-view.js", LIB_COMPANION_VIEW),
        ("lib/terminal.js", LIB_TERMINAL),
        ("hooks/session-start.js", HOOK_SESSION_START),
        ("hooks/post-tool-use.js", HOOK_POST_TOOL_USE),
        ("hooks/stop.js", HOOK_STOP),
        ("statusline/statusline.js", STATUSLINE),
        ("buddy-cli.js", BUDDY_CLI),
    ]
}

const SHIMS: [(&str, &str); 3] = [
    ("shims/session-start.sh", "hooks/session-start.js"),
    ("shims/post-tool-use.sh", "hooks/post-tool-use.js"),
    ("shims/stop.sh", "hooks/stop.js"),
];

/// Statusline shim: renders the squeez status line (5h/7d/context meters on
/// the left, the duck with its reaction bubble on the right). A previously registered third-party HUD is kept in
/// `<buddy>/hud-command` and used as fallback when `buddy = false` or node is
/// missing — so disabling the buddy never leaves a blank status line.
const STATUSLINE_SHIM: &str = "#!/bin/sh\n\
# squeez buddy statusline — pato + medidores (5h / 7d / contexto)\n\
root=\"$(cd \"$(dirname \"$0\")/..\" && pwd)\"\n\
fallback() {\n\
  [ -f \"$root/hud-command\" ] || exit 0\n\
  exec sh -c \"$(cat \"$root/hud-command\")\"\n\
}\n\
grep -Eq '^[[:space:]]*buddy[[:space:]]*=[[:space:]]*(false|off|0)[[:space:]]*$' \"$root/../config.ini\" 2>/dev/null && fallback\n\
command -v node >/dev/null 2>&1 || fallback\n\
exec node \"$root/statusline/statusline.js\"\n";

/// Writes the buddy tree into `<data_dir>/buddy/`, overwriting stale copies
/// (VERSION stamp records the writing binary). Returns the buddy root.
pub fn materialize(data_dir: &Path) -> std::io::Result<PathBuf> {
    let root = data_dir.join("buddy");
    for (rel, body) in buddy_manifest() {
        let path = root.join(rel);
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        std::fs::write(&path, body)?;
    }
    for (rel, body) in SHIMS
        .iter()
        .map(|(rel, target)| (*rel, shim(target)))
        .chain(std::iter::once(("shims/statusline.sh", STATUSLINE_SHIM.to_string())))
    {
        let path = root.join(rel);
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        std::fs::write(&path, body)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755));
        }
    }
    std::fs::write(root.join("VERSION"), env!("CARGO_PKG_VERSION"))?;
    Ok(root)
}
