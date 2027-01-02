//! Finds the coding agents on this computer, reads what they are doing, and opens and ends them
//! with their makers' own programs. It only reads their files, and never uses the network itself.

pub mod accounts;
pub mod activity;
pub mod antigravity;
pub mod asks;
pub mod attach;
pub mod attention;
pub mod claude;
pub mod cli;
pub mod clock;
pub mod codex;
pub mod control;
mod file;
pub mod history;
pub mod launch;
pub mod load;
pub mod monitor;
pub mod others;
pub mod own;
pub mod procs;
pub mod project;
pub mod pty;
pub mod queries;
pub mod queue;
pub mod schedule;
pub mod screen;
pub mod scroll;
pub mod sessions;
pub mod settings;
pub mod setup;
pub mod signals;
pub mod single;
pub mod status;
pub mod status_line;
pub mod subagents;
pub mod talk;
pub mod tools;
pub mod transcript;
pub mod types;
pub mod usage;

#[cfg(test)]
pub(crate) mod testkit;
