//! taulerbox: a native window that shows a tauler layout's Panels as pixel
//! buffers, alongside a microVM compartment. See the crate README and issue
//! #582.
//!
//! This is the library half — `main.rs` is the CLI over it, and owns the window.
//! [`compose`] is the pure geometry that places each Panel's frame in that window.
//! [`workspaces`] merges several machines' Sway workspaces into one list, and
//! decides which machine a workspace command belongs to.

pub mod compose;
pub mod workspaces;
