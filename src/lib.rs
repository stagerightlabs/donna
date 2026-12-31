//! Donna's logic. `main.rs` only parses arguments and prints results.

pub mod app;
pub mod backup;
pub mod blockers;
pub mod clipboard;
pub mod dates;
pub mod docs;
#[cfg(any(test, feature = "fixtures"))]
pub mod fixtures;
pub mod input;
pub mod item;
pub mod paths;
pub mod plan;
pub mod print;
pub mod sources;
pub mod steps;
pub mod store;
pub mod style;
pub mod terminal;
pub mod trash;
pub mod triage;
pub mod ui;
pub mod walk;
