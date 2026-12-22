//! Running a registry of mods.
//!
//! The registry is a Git repository of small text files, one for each version of each mod. Authors
//! add theirs by pull request, [`review`] checks it, and [`build`] turns the repository into the
//! static files that `patchbay-core` reads. Only [`sign`] needs the secret key, so that everything
//! that looks into mods can run without it. Nothing here runs the code of a mod.

mod build;
mod examine;
mod inspect;
mod keys;
mod repository;
mod review;
mod serve;
#[cfg(test)]
mod tests;
mod verify;

pub use build::{Built, build, sign};
pub use examine::{Examined, Examiner, Find};
pub use inspect::{Inspection, Problem, Shown, Verdict, inspect};
pub use keys::{create_key, parse_key, read_key};
pub use repository::{
    Accounts, GameInfo, Repository, Settings, Submission, SubmittedVersion, read_toml,
};
pub use review::{Review, Submitter, review};
pub use serve::Server;
pub use verify::{Verified, verify};

use patchbay_core::diagnostic::{Diagnostic, codes};

/// Folder of the website that clients read. The number is the format.
pub const VERSION_FOLDER: &str = "v1";

fn refused(problem: impl Into<String>) -> Diagnostic {
    Diagnostic::new(&codes::REGISTRY_REFUSED, problem)
}
