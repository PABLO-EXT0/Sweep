//! Sweep: the storage cleaner engine. No UI and no platform code beyond Unix file calls.
//!
//! The one rule: nothing is ever removed except through [`bin::Bin`], and only
//! the bin's `empty` and `purge_expired` delete bytes for good.

pub mod analyze;
pub mod bin;
pub mod dupes;
pub mod leftovers;
pub mod photos;
pub mod scan;
pub mod session;
pub mod types;

pub use types::*;
