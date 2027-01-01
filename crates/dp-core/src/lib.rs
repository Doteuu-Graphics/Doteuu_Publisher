//! Dot Publisher core.
//!
//! A *distribution* ([`dist`], shown as "프로젝트") is one `distribution.json` for one launcher:
//! an ordered list of servers, one publish folder and one GitHub repository (D-P13).
//!
//! A *project* (`dot-project.json`, internal format, ECOSYSTEM E-007, shown as "서버") is one
//! entry of the launcher's server list. It has *targets* (the server programs: one Paper server, or a
//! Velocity proxy and its backends) and *items* (mods, plugins, packs, local files). Each item
//! has *placements*: where one file goes, on the client or on one target. Publishing turns the
//! project into a publish folder (Core HOSTING H-001): `distribution.json`, one client manifest
//! and one server manifest per target (MANIFEST_V1, C-6 `targets`).

pub mod jar;
pub mod app_update;
pub mod api;
pub mod check;
pub mod classfile;
pub mod classify;
pub mod compat;
pub mod configs;
pub mod diff;
pub mod dist;
pub mod dotmods;
pub mod error;
pub mod essentials;
pub mod export;
pub mod github;
pub mod hosting;
pub mod l10n;
pub mod loader;
pub mod media;
pub mod modpack;
pub mod modrinth;
pub mod notices;
pub mod preload;
pub mod project;
pub mod secrets;
pub mod store;
pub mod time;
pub mod work;

pub use error::{Error, Result};
