//! Safe storage in a folder synced by any file-sync tool (DESIGN.md §5): local working copy, atomic publish,
//! three-way merge with conflict copies and lost versions.

pub mod graph;
pub mod merge;
pub mod retention;
pub mod store;
pub mod undo;
