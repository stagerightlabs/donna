//! Donna's logic. `main.rs` only parses arguments and prints results.

pub mod app;
pub mod backup;
pub mod blockers;
pub mod config;
pub mod dates;
#[cfg(any(test, feature = "fixtures"))]
pub mod fixtures;
pub mod item;
pub mod paths;
pub mod plan;
pub mod print;
pub mod store;
pub mod style;
pub mod terminal;
pub mod triage;
pub mod viewer;
pub mod walk;
