// Library interface for Pure editor
// This exposes internal modules for testing and benchmarking

pub mod app;
pub mod config;
pub mod downloads;
pub mod dropped_files;
pub mod file_dialog;
pub mod find;
pub mod footnotes;
pub mod images;
pub mod link_dialog;
pub mod links;
pub mod markup;
pub mod markup_dialog;
pub mod menu_bar;
pub mod picker;
pub mod prompt;
pub mod properties;
pub mod ratatui_draw_context;
pub mod recovery;
pub mod spell;
pub mod spell_dialog;
pub mod table_dialog;
pub mod theme;
mod theme_files;

#[cfg(any(test, feature = "recorder"))]
pub mod test_harness;
