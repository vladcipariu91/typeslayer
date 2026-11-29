//! Terminal frontend for Typeslayer.
//!
//! The game rules live in `typeslayer-core`. This crate adds everything that
//! touches the outside world: the terminal, the clock, the command line, and
//! the high-score file.

pub mod app;
pub mod cli;
pub mod online;
pub mod scores;
pub mod simulate;
pub mod ui;
