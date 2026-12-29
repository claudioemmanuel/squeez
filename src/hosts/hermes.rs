//! Hermes Agent adapter.
//!
//! [Hermes Agent](https://github.com/NousResearch/hermes-agent) by Nous Research
//! is a general-purpose AI agent with a plugin system at `$HERMES_HOME/plugins/`
//! (`~/.hermes/plugins/` when the variable is unset).
//! A directory plugin is a Python package with a `plugin.yaml` manifest plus an
//! `__init__.py` exposing `register(ctx)`; both files are required for Hermes to
//! discover it. Discovered plugins are opt-in and must be enabled once via
//! `hermes plugins enable squeez-fallback`.
//!
//! Hermes fires a `transform_terminal_output` hook after every terminal
//! command. The squeez plugin compresses that output with `squeez filter`,
//! where Claude Code's PreToolUse hook rewrites the command instead.
//! `on_session_start` runs `squeez init --host=hermes`, and each filtered
//! output is logged with `squeez track-filter`, since `squeez filter` itself
//! writes nothing to the session ledger (#292).
//!
//! Capability ceiling: `BASH_WRAP | SESSION_MEM`.
//! Hermes does not expose programmatic Read/Grep budget injection — the
//! `BUDGET_HARD` flag is not set. Budget hints could be injected into the
//! system prompt via `inject_memory`, but Hermes users typically configure
//! their SOUL.md / config.yaml system_prompt manually.
//!
//! Memory injection: Hermes loads its system prompt from config.yaml at
//! session start and does not auto-load a markdown file the way Claude Code
//! loads CLAUDE.md. The adapter writes a squeez persona block into
//! `~/.hermes/profiles/default/SOUL.md` if it exists, which is the canonical
//! "personality" file for the default profile.

use std::path::{Path, PathBuf};

use crate::commands::focus;
use crate::commands::persona;
use crate::config::Config;
use crate::memory::Summary;
use crate::session::home_dir;

use super::{memory_file, memory_size, HostAdapter, HostCaps};

/// The Python plugin dropped into ~/.hermes/plugins/squeez-fallback/__init__.py
const HERMES_PLUGIN: &str = include_str!("../../plugins/hermes/__init__.py");

/// The manifest dropped alongside it. Hermes only discovers a directory plugin
/// when both `plugin.yaml` and `__init__.py` are present.
const HERMES_MANIFEST: &str = include_str!("../../plugins/hermes/plugin.yaml");

/// Split out from [`HermesAdapter::hermes_dir`] so the override is testable
/// without mutating the process environment.
///
/// A leading `~` is expanded. Environment variables are not shell-expanded by
/// the OS, so a `HERMES_HOME` set from a config file or a quoted Windows
/// variable arrives as the literal string `~/hermes` — using it verbatim would
/// create a directory actually named `~` under whatever the agent's current
/// directory happens to be, usually the user's repo.
fn hermes_dir_from(hermes_home: Option<String>, home: &str) -> PathBuf {
    let Some(dir) = hermes_home.map(|v| v.trim().to_string()).filter(|v| !v.is_empty()) else {
        return PathBuf::from(format!("{}/.hermes", home));
    };
    match dir.strip_prefix('~') {
        Some("") => PathBuf::from(home),
        Some(rest) if rest.starts_with('/') || rest.starts_with('\\') => {
            PathBuf::from(format!("{}{}", home, rest))
        }
        _ => PathBuf::from(dir),
    }
}

pub struct HermesAdapter;

impl HermesAdapter {
    /// Where Hermes keeps its plugins and profiles.
    ///
    /// `HERMES_HOME` wins when set — a Windows install at
    /// `%LOCALAPPDATA%\hermes` lives nowhere near `~/.hermes`, so probing only
    /// the default made `is_installed()` false and `squeez setup --host=hermes`
    /// silently skip a perfectly good Hermes (issue #208).
    fn hermes_dir() -> PathBuf {
        hermes_dir_from(std::env::var("HERMES_HOME").ok(), &home_dir())
    }

    /// Exposed for tests: proves the variable this adapter actually reads is
    /// named `HERMES_HOME`, which `hermes_dir_from` alone cannot pin.
    #[cfg(test)]
    fn hermes_dir_for_test() -> PathBuf {
        Self::hermes_dir()
    }

    fn plugins_dir() -> PathBuf {
        Self::hermes_dir().join("plugins")
    }

    fn squeez_plugin_dir() -> PathBuf {
        Self::plugins_dir().join("squeez-fallback")
    }

    fn soul_md_path() -> PathBuf {
        Self::hermes_dir()
            .join("profiles")
            .join("default")
            .join("SOUL.md")
    }
}

impl HostAdapter for HermesAdapter {
    fn name(&self) -> &'static str {
        "hermes"
    }

    fn is_installed(&self) -> bool {
        // Detect Hermes by checking the install root (HERMES_HOME, else
        // ~/.hermes) for a hermes-agent subdir or a config.yaml — either
        // indicates a real installation.
        let dir = Self::hermes_dir();
        if !dir.exists() {
            return false;
        }
        dir.join("hermes-agent").exists() || dir.join("config.yaml").exists()
    }

    fn data_dir(&self) -> PathBuf {
        std::env::var("SQUEEZ_DIR")
            .map(PathBuf::from)
            .unwrap_or_else(|_| Self::hermes_dir().join("squeez"))
    }

    fn native_data_dir(&self) -> PathBuf {
        Self::hermes_dir().join("squeez")
    }

    fn capabilities(&self) -> HostCaps {
        // Hermes has transform_terminal_output (BASH_WRAP) and session start (SESSION_MEM).
        // No programmatic Read/Grep budget injection (BUDGET_HARD) or soft
        // budget hints via markdown (BUDGET_SOFT).
        HostCaps::BASH_WRAP | HostCaps::SESSION_MEM
    }

    fn install(&self, _bin_path: &Path) -> std::io::Result<()> {
        let plugin_dir = Self::squeez_plugin_dir();
        std::fs::create_dir_all(&plugin_dir)?;

        // Write the Python plugin + its manifest. Directory plugins require
        // both files; without plugin.yaml Hermes will not discover the plugin.
        std::fs::write(plugin_dir.join("__init__.py"), HERMES_PLUGIN)?;
        std::fs::write(plugin_dir.join("plugin.yaml"), HERMES_MANIFEST)?;

        // Create data directories
        let data = self.data_dir();
        crate::session::create_private_dir(&data.join("sessions"))?;
        crate::session::create_private_dir(&data.join("memory"))?;

        // Hermes discovers the plugin from ~/.hermes/plugins/ on next session
        // start, but directory plugins are opt-in — the user must enable it once:
        //     hermes plugins enable squeez-fallback
        eprintln!(
            "squeez: Hermes plugin installed. Enable it once with:\n    hermes plugins enable squeez-fallback"
        );
        Ok(())
    }

    fn uninstall(&self) -> std::io::Result<()> {
        let plugin_dir = Self::squeez_plugin_dir();
        if plugin_dir.exists() {
            let _ = std::fs::remove_dir_all(&plugin_dir);
        }

        // Clean persona block from SOUL.md if present
        let soul = Self::soul_md_path();
        if soul.exists() {
            if let Ok(file) = memory_file::open(&soul) {
                let cleaned = strip_squeez_block(file.existing());
                let _ = file.commit(&cleaned);
            }
        }
        Ok(())
    }

    /// Hermes is the one host whose injection is conditional: without SOUL.md
    /// there is no auto-loaded file to write to, so the session banner stays
    /// the only channel that reaches the model.
    fn injects_persona(&self, cfg: &Config) -> bool {
        Self::soul_md_path().exists()
            && (!persona::text_with_lang(cfg.persona, &cfg.lang).is_empty()
                || !focus::text_with_lang(cfg.focus, &cfg.lang).is_empty())
    }

    fn inject_memory(&self, cfg: &Config, summaries: &[Summary]) -> std::io::Result<()> {
        let soul = Self::soul_md_path();
        if !soul.exists() {
            // SOUL.md doesn't exist — skip memory injection. Hermes users
            // configure their system prompt via config.yaml; we don't create
            // SOUL.md to avoid overriding their setup.
            return Ok(());
        }

        let file = memory_file::open(&soul)?;
        let existing = file.existing().to_string();

        let mut block = String::from("<!-- squeez:start -->\n");
        if let Some(banner) =
            memory_size::size_warning(&existing, "SOUL.md", cfg.memory_file_warn_tokens)
        {
            block.push_str(&banner);
        }
        block.push_str("## squeez — always-on compression\n\n");
        block.push_str(&format!(
            "Persona: {}{} | Bash compression: ON | Memory: ON\n\n",
            persona::as_str(cfg.persona),
            focus::banner_suffix(cfg.focus)
        ));
        let persona_text = persona::text_with_lang(cfg.persona, &cfg.lang);
        if !persona_text.is_empty() {
            block.push_str(persona_text);
            if !persona_text.ends_with('\n') {
                block.push('\n');
            }
        }
        let focus_text = focus::text_with_lang(cfg.focus, &cfg.lang);
        if !focus_text.is_empty() {
            block.push('\n');
            block.push_str(focus_text);
            if !focus_text.ends_with('\n') {
                block.push('\n');
            }
        }
        for s in summaries {
            block.push_str(&format!("- {}\n", s.display_line()));
        }
        block.push_str("<!-- squeez:end -->\n");

        let cleaned = strip_squeez_block(&existing);
        let contents = format!("{}\n{}", block, cleaned.trim_start());
        file.commit(&contents)
    }
}

fn strip_squeez_block(s: &str) -> String {
    if !s.contains("<!-- squeez:start -->") {
        return s.to_string();
    }
    let start = s.find("<!-- squeez:start -->").unwrap_or(0);
    let end = s
        .find("<!-- squeez:end -->")
        .map(|i| i + "<!-- squeez:end -->".len() + 1)
        .unwrap_or(start);
    format!("{}{}", &s[..start], &s[end.min(s.len())..])
}

#[cfg(test)]
mod tests {
    use super::*;

    /// #208: a Windows Hermes at %LOCALAPPDATA%\hermes was never detected,
    /// because only ~/.hermes was probed — so `squeez setup --host=hermes`
    /// silently skipped a perfectly good install.
    #[test]
    fn hermes_home_overrides_the_default_location() {
        assert_eq!(
            hermes_dir_from(Some("C:/Users/J/AppData/Local/hermes".into()), "/home/j"),
            PathBuf::from("C:/Users/J/AppData/Local/hermes")
        );
    }

    #[test]
    fn default_location_is_used_when_hermes_home_is_unset_or_blank() {
        assert_eq!(hermes_dir_from(None, "/home/j"), PathBuf::from("/home/j/.hermes"));
        assert_eq!(hermes_dir_from(Some("  ".into()), "/home/j"), PathBuf::from("/home/j/.hermes"));
    }

    /// The OS does not shell-expand environment variables, so a HERMES_HOME set
    /// from a config file or a quoted Windows variable arrives as the literal
    /// string `~/hermes`. Used verbatim it would create a directory actually
    /// NAMED `~` under the agent's current directory — usually the user's repo.
    #[test]
    fn a_literal_tilde_is_expanded_not_taken_as_a_directory_name() {
        assert_eq!(hermes_dir_from(Some("~/hermes".into()), "/home/j"), PathBuf::from("/home/j/hermes"));
        assert_eq!(hermes_dir_from(Some("~".into()), "/home/j"), PathBuf::from("/home/j"));
        // `~foo` is a username reference, not this user's home — left alone.
        assert_eq!(hermes_dir_from(Some("~other/h".into()), "/home/j"), PathBuf::from("~other/h"));
    }

    /// `hermes_dir_from` cannot pin the NAME of the variable the adapter reads;
    /// renaming it would leave every other test green while re-breaking #208.
    #[test]
    fn the_adapter_reads_the_variable_called_hermes_home() {
        static ENV_GUARD: std::sync::Mutex<()> = std::sync::Mutex::new(());
        let _g = ENV_GUARD.lock().unwrap_or_else(|e| e.into_inner());
        let prev = std::env::var("HERMES_HOME").ok();
        std::env::set_var("HERMES_HOME", "/tmp/squeez-hermes-probe");
        let dir = HermesAdapter::hermes_dir_for_test();
        match prev {
            Some(v) => std::env::set_var("HERMES_HOME", v),
            None => std::env::remove_var("HERMES_HOME"),
        }
        assert_eq!(dir, PathBuf::from("/tmp/squeez-hermes-probe"));
    }

    #[test]
    fn strip_squeez_block_inside_existing_soul_md() {
        let s = "# SOUL\n<!-- squeez:start -->\nfoo\n<!-- squeez:end -->\n## after\n";
        let out = strip_squeez_block(s);
        assert!(!out.contains("<!-- squeez:start -->"));
        assert!(out.contains("# SOUL"));
        assert!(out.contains("## after"));
    }

    #[test]
    fn strip_squeez_block_passthrough_when_absent() {
        let s = "# SOUL\nnothing to strip\n";
        assert_eq!(strip_squeez_block(s), s);
    }

    #[test]
    fn name_is_hermes() {
        let a = HermesAdapter;
        assert_eq!(a.name(), "hermes");
    }

    #[test]
    fn manifest_declares_required_fields() {
        // Hermes won't discover a directory plugin without these.
        assert!(HERMES_MANIFEST.contains("name: squeez-fallback"));
        assert!(HERMES_MANIFEST.contains("version:"));
        assert!(HERMES_MANIFEST.contains("description:"));
        assert!(HERMES_MANIFEST.contains("transform_terminal_output"));
    }

    #[test]
    fn plugin_registers_the_output_hook_not_a_command_rewrite() {
        assert!(HERMES_PLUGIN.contains("register_hook(\"transform_terminal_output\""));
        assert!(!HERMES_PLUGIN.contains("squeez wrap {"));
    }
}
