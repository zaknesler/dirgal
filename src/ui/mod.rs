pub mod actions;
pub mod cache;
pub mod gallery;
pub mod model;
pub mod preview;
pub mod state;
pub mod viewer;
pub mod window;

pub const CONTEXT_GALLERY: &str = "gallery";
pub const CONTEXT_LIGHTBOX: &str = "lightbox";
pub const CONTEXT_PREVIEW: &str = "preview";
pub const CONTEXT_GRID: &str = "grid";
pub const CONTEXT_GALLERY_UNFOCUSED: &str = "gallery && !Input";
