//! Finds the coding agents on this computer, reads what they are doing, and opens and ends them
//! with their makers' own programs. It only reads their files, and never uses the network.

pub mod antigravity;
pub mod asks;
pub mod claude;
pub mod cli;
pub mod codex;
pub mod control;
pub mod launch;
pub mod monitor;
pub mod others;
pub mod procs;
pub mod project;
pub mod pty;
pub mod sessions;
pub mod settings;
pub mod subagents;
pub mod talk;
pub mod tools;
pub mod transcript;
pub mod types;

#[cfg(test)]
pub(crate) mod testkit;
