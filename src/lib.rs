//! Library surface of gpk-tui: the modules shared by the binary and by
//! fuzz targets (which exercise the pure helpers without a terminal).

pub mod app;
pub mod config;
pub mod git;
pub mod i18n;
pub mod ui;
pub mod update;
