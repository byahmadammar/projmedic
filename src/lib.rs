//! **`ProjMedic`** — Offline Adobe Premiere Pro (`.prproj`) inspector, smart relinker,
//! media cache analyzer, and safe non-destructive repair toolkit.

pub mod cli;
pub mod core;
#[cfg(feature = "gui")]
pub mod gui;
pub mod report;
