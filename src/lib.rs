pub mod config;
pub mod events;
pub mod gesture;
pub mod icon;
pub mod logging;
pub mod updater;

#[cfg(windows)]
pub mod actions;
#[cfg(windows)]
pub mod app;
#[cfg(windows)]
pub mod diagnostics;
#[cfg(windows)]
pub mod input;
#[cfg(windows)]
pub mod tray;
