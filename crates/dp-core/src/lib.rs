//! Dot Publisher core.
//!
//! A *project* (`dot-project.json`, internal format, ECOSYSTEM E-007) is one entry of the
//! launcher's server list. It has *targets* (the server programs: one Paper server, or a
//! Velocity proxy and its backends) and *items* (mods, plugins, packs, local files). Each item
//! has *placements*: where one file goes, on the client or on one target. Publishing turns the
//! project into a publish folder (Core HOSTING H-001): `distribution.json`, one client manifest
//! and one server manifest per target (MANIFEST_V1, C-6 `targets`).

pub mod api;
pub mod check;
pub mod classify;
pub mod error;
pub mod export;
pub mod github;
pub mod hosting;
pub mod l10n;
pub mod loader;
pub mod modrinth;
pub mod project;
pub mod secrets;
pub mod store;
pub mod time;

pub use error::{Error, Result};
