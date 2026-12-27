use crate::{
    error::{AppError, Result},
    widget_layout::Geometry,
};
use tauri::WebviewWindow;
#[cfg(windows)]
#[path = "windows.rs"]
mod native;
#[cfg(not(windows))]
#[path = "unix.rs"]
mod native;
pub use native::*;
