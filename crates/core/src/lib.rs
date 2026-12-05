//! Shared Steam patch domain services: projection, actions, trusted installation,
//! transaction recovery, cache policy and source discovery. Writing entry points
//! validate host identity, source selections and paths before mutating game files.
pub mod actions;
pub mod app_update;
mod appinfo;
pub mod catalog;
pub mod clock;
pub mod detection;
pub mod download;
pub mod install;
pub mod installer;
pub mod keyvalues;
pub mod operation;
pub mod projection;
pub mod sources;
pub mod steam;
pub mod steam_artwork;
mod steam_metadata;

pub mod zip_metadata;

#[cfg(test)]
extern crate self as patchhub_core;
#[cfg(test)]
#[path = "../tests/install/legacy.rs"]
mod install_tests;
