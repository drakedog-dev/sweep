//! What Sweep does to a PC, without any interface.
//!
//! The rules every module keeps:
//! - nothing runs by itself: a function acts only when the interface calls it after the user's click;
//! - scanning never changes anything;
//! - files go to quarantine and registry keys are exported before anything is removed, and when that
//!   first step fails the second one does not happen;
//! - links and junctions are never followed, so cleaning a folder cannot reach outside it.
//!
//! Everything takes a [`Ctx`], which holds the folders to work in. Tests give it a sandbox and run anywhere;
//! the program gives it the real Windows folders.

pub mod actions;
pub mod apps;
pub mod automatic;
pub mod before;
pub mod boot;
pub mod catalog;
pub mod ctx;
pub mod drives;
pub mod firefox;
pub mod fsx;
pub mod games;
pub mod guard;
pub mod health;
pub mod history;
pub mod host;
pub mod job;
pub mod junk;
pub mod keep;
pub mod mft;
pub mod pc;
pub mod privacy;
pub mod programs;
pub mod quarantine;
pub mod regclean;
pub mod registry;
pub mod release;
pub mod restore_point;
pub mod services;
pub mod settings;
pub mod shortcut;
pub mod space;
pub mod startup;
pub mod sys;
pub mod text;
pub mod tuning;
pub mod uninstall;
pub mod wild;
pub mod winget;
pub mod work;

#[cfg(test)]
mod promise;

#[cfg(any(windows, feature = "wincheck"))]
mod win;

pub use ctx::{Ctx, Dirs, Env};
pub use job::Job;
pub use text::{Lang, Text};

pub const VERSION: &str = env!("CARGO_PKG_VERSION");
