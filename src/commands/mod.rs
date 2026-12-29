use crate::config::Config;

pub trait Handler {
    fn compress(&self, cmd: &str, lines: Vec<String>, config: &Config) -> Vec<String>;
}

pub mod compress_output;
pub mod receipt;
pub mod gateway_sim;
pub mod export;
pub mod filter_packs;
pub mod discover_suggest;
pub mod image_diet;
pub mod build;
pub mod cloud;
pub mod compact;
pub mod compress_md;
pub mod compress_prompt;
pub mod config_cmd;
pub mod data_tool;
pub mod database;
pub mod discover;
pub mod doctor;
pub mod docker;
pub mod filter_stdin;
pub mod flag_force;
pub mod focus;
pub mod fs;
pub mod generic;
pub mod hook;
pub mod git;
pub mod init;
pub mod mcp_server;
pub mod network;
pub mod next_build;
pub mod persona;
pub mod package_mgr;
pub mod playwright;
pub mod protocol;
pub mod prune;
pub mod reporters;
pub mod runtime;
pub mod test_runner;
pub mod wrangler;
pub mod text_proc;
pub mod track;
pub mod track_result;
pub mod typescript;
pub mod uninstall;
pub mod benchmark;
pub mod setup;
pub mod update;
pub mod update_check;
pub mod wrap;
#[cfg(windows)]
mod wrap_win32;
