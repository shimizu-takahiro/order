pub(crate) mod bridge;
pub(crate) mod download;
mod exchange;
pub(crate) mod page;
pub(crate) mod screen_capture;
pub(crate) mod sources;
pub(crate) mod store;

pub(crate) use exchange::SavedAsset;
pub use store::{Attachments, Batch};

const MAX_BYTES: usize = 20 * 1024 * 1024;
