//! Everything the command line and the launcher share, without any user interface.
//!
//! Nothing here is global: every function takes the folders it works with, so tests and several
//! installations can live side by side. All functions block; long ones take a [`task::Task`] that
//! reports progress and can be cancelled from another thread. Whatever can go wrong is reported as
//! a [`diagnostic::Diagnostic`] with a stable code.

pub mod components;
pub mod diagnostic;
pub mod files;
pub mod home;
pub mod install;
pub mod instance;
pub mod internet;
pub mod launch;
pub mod manifest;
pub mod package;
pub mod registry;
pub mod resolver;
pub mod sandbox;
pub mod steam;
pub mod task;
#[cfg(windows)]
pub mod update;
pub mod version;

#[cfg(test)]
mod testing;

pub use diagnostic::Diagnostic;
pub use home::Home;
pub use manifest::{Manifest, ManifestFile, ModId};
pub use task::{Progress, Task};
pub use version::{Requirement, Version};
