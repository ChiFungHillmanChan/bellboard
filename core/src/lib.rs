//! Reads what the coding agents on this computer are doing. Read-only, and it never uses the network.

pub mod antigravity;
pub mod claude;
pub mod cli;
pub mod codex;
pub mod launch;
pub mod monitor;
pub mod others;
pub mod procs;
pub mod project;
pub mod sessions;
pub mod settings;
pub mod subagents;
pub mod tools;
pub mod transcript;
pub mod types;

#[cfg(test)]
pub(crate) mod testkit;
