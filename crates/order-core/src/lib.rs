pub mod assets;
pub mod catalog;
pub mod commands;
pub mod document;
pub mod obsidian;
pub mod providers;
pub mod settings;
mod vault;
mod windows_path;
mod writer;
pub use vault::{DailyNote, DailyNotes, ResolvedTaskStyle, ResolvedVaultKind, TaskRef};
pub use writer::{apply_with_publisher, Edit};
#[cfg(feature = "markdown")]
pub mod markdown;
