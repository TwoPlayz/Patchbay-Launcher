//! What can be typed. The comments are the help text.

use clap::{Args, Parser, Subcommand, ValueEnum};
use patchbay_core::diagnostic::Format;
use patchbay_core::registry::{Danger, PublicKey};
use patchbay_core::version::parse_version;
use patchbay_core::{ModId, Requirement, Version};
use std::path::PathBuf;

/// Mods for STAGE TOUR: make them, play them, publish them.
#[derive(Parser)]
#[command(name = "patchbay", version, arg_required_else_help = true)]
#[command(after_help = "Exit codes: 0 everything is fine, 1 there are problems, 2 wrong usage.")]
pub struct Cli {
    /// Folder for everything Patchbay keeps [default: %LOCALAPPDATA%\Patchbay]
    #[arg(long, global = true, value_name = "FOLDER")]
    pub home: Option<PathBuf>,
    /// Folder of the game, if it is not the one Steam knows
    #[arg(long, global = true, value_name = "FOLDER")]
    pub game: Option<PathBuf>,
    #[command(subcommand)]
    pub command: Command,
}

#[derive(Subcommand)]
pub enum Command {
    /// Find the game, install Patchbay into it and prepare it for mods
    Setup,
    /// Look at the installed game again and create the files mods are compiled against
    Bindings,
    /// Start a new mod
    New {
        /// Your name and the mod's, such as zoe.fancy_glow
        id: ModId,
        /// Where to create it [default: a folder named after the mod]
        #[arg(long)]
        folder: Option<PathBuf>,
    },
    /// Compile a mod and check it
    Build {
        /// Folder of the mod
        #[arg(default_value = ".")]
        folder: PathBuf,
    },
    /// Check a mod without running it
    Check(Check),
    /// Compile and check a mod and make the file for players
    Pack {
        /// Folder of the mod
        #[arg(default_value = ".")]
        folder: PathBuf,
        /// The file to write [default: bin\<id>-<version>.patchbay]
        #[arg(long, short)]
        output: Option<PathBuf>,
    },
    /// Compile a mod and start the game with it, in an instance of its own
    Run {
        /// Folder of the mod
        #[arg(default_value = ".")]
        folder: PathBuf,
        #[arg(long, default_value = "dev")]
        instance: String,
        #[command(flatten)]
        start: Start,
    },
    /// Search the types and methods of the game
    Api {
        /// A part of a name, such as LoadingScreen or UpdateStatus
        text: String,
        /// Show everything that was found
        #[arg(long)]
        all: bool,
    },
    /// Explain a problem, such as PB2002
    Explain { code: String },
    /// Show what is in a .patchbay file
    Info { file: PathBuf },

    /// Install mods
    Install {
        /// Ids such as zoe.glow or zoe.glow@1.2.0, .patchbay files, or folders of mods
        #[arg(required = true)]
        mods: Vec<String>,
        #[command(flatten)]
        change: Change,
    },
    /// Remove mods. Their settings are kept
    Remove {
        #[arg(required = true)]
        ids: Vec<ModId>,
        #[command(flatten)]
        change: Change,
    },
    /// Install newer versions
    Update {
        /// All mods if none is named. A version chosen with @ stays
        ids: Vec<ModId>,
        #[command(flatten)]
        change: Change,
    },
    /// Switch mods on
    Enable {
        #[arg(required = true)]
        ids: Vec<ModId>,
        #[command(flatten)]
        change: Change,
    },
    /// Switch mods off without removing them
    Disable {
        #[arg(required = true)]
        ids: Vec<ModId>,
        #[command(flatten)]
        change: Change,
    },
    /// Show the mods of an instance
    List {
        #[command(flatten)]
        instance: InstanceName,
    },
    /// Sets of mods with their own settings
    #[command(subcommand)]
    Instance(Instance),
    /// Start the game with mods
    Launch {
        #[command(flatten)]
        instance: InstanceName,
        #[command(flatten)]
        start: Start,
    },
    /// Find out why something does not work
    Doctor,
    /// Remove Patchbay from the game folder. Mods and settings are kept
    Uninstall,

    /// Run a registry of mods, or choose the one mods come from
    #[command(subcommand)]
    Registry(Registry),
}

#[derive(Args)]
pub struct Check {
    /// Folder of a mod, or a .patchbay file
    #[arg(default_value = ".")]
    pub path: PathBuf,
    /// Id of another build of the game [default: the installed one]
    #[arg(long, value_name = "ID")]
    pub build: Option<String>,
    /// human, json or msbuild
    #[arg(long, default_value = "human", value_parser = str::parse::<Format>)]
    pub format: Format,
}

#[derive(Args)]
pub struct InstanceName {
    /// Set of mods [default: the one used last]
    #[arg(long, short)]
    pub instance: Option<String>,
}

#[derive(Args)]
pub struct Change {
    #[command(flatten)]
    pub instance: InstanceName,
    /// Do not ask
    #[arg(long, short)]
    pub yes: bool,
}

#[derive(Args)]
pub struct Start {
    /// Prepare everything, but do not start the game
    #[arg(long)]
    pub no_start: bool,
}

#[derive(Subcommand)]
pub enum Instance {
    /// Show all instances
    List,
    /// Start a new, empty one
    Create { name: String },
    /// Delete one, with the settings of its mods
    Remove {
        name: String,
        /// Do not ask
        #[arg(long, short)]
        yes: bool,
    },
}

/// The folder with `registry.toml`, for all commands that work in it.
#[derive(Args)]
pub struct RegistryFolder {
    /// Folder of the registry
    #[arg(long, default_value = ".")]
    pub folder: PathBuf,
}

#[derive(Subcommand)]
pub enum Registry {
    /// Choose the registry mods are installed from
    Use {
        /// An https address, or the full path of a folder
        location: String,
        /// Public key of the registry. Repeat it while a registry changes its key
        #[arg(long, required = true)]
        key: Vec<PublicKey>,
    },
    /// Start a registry in a new folder, ready for GitHub
    Init {
        folder: PathBuf,
        /// Name shown to players
        #[arg(long, default_value = "My mods")]
        name: String,
        /// Name of the maintainer on GitHub
        #[arg(long, default_value = "maintainer")]
        owner: String,
    },
    /// Create a key pair for signing
    Keygen {
        /// File for the secret key. It is never overwritten
        file: PathBuf,
    },
    /// Check a mod and add it
    Add {
        /// A .patchbay file, or a .toml file with url, sha256 and published
        file: PathBuf,
        /// Link to this address instead of keeping a copy
        #[arg(long)]
        url: Option<String>,
        #[command(flatten)]
        registry: RegistryFolder,
    },
    /// Withdraw a version. Whoever has it keeps it
    Yank {
        id: ModId,
        #[arg(value_parser = parse_version)]
        version: Version,
        /// Offer it again
        #[arg(long)]
        undo: bool,
        #[command(flatten)]
        registry: RegistryFolder,
    },
    /// Forbid versions that do harm. They are not started any more
    Advisory {
        id: ModId,
        /// Such as "<1.2.0" or "=1.1.0"
        versions: Requirement,
        #[arg(long)]
        severity: Severity,
        /// Shown to players
        #[arg(long)]
        reason: String,
        #[command(flatten)]
        registry: RegistryFolder,
    },
    /// Add the installed build of the game, so that mods are checked against it
    Game {
        #[command(flatten)]
        registry: RegistryFolder,
    },
    /// Check everything and write the website
    Build {
        /// Folder for the website
        #[arg(long, short, default_value = "site")]
        output: PathBuf,
        /// File with the secret key [default: the variable PATCHBAY_REGISTRY_SECRET_KEY]
        #[arg(long)]
        key: Option<PathBuf>,
        #[command(flatten)]
        registry: RegistryFolder,
    },
    /// Sign a website that was built without the key
    Sign {
        /// Folder of the website
        #[arg(default_value = "site")]
        site: PathBuf,
        /// File with the secret key [default: the variable PATCHBAY_REGISTRY_SECRET_KEY]
        #[arg(long)]
        key: Option<PathBuf>,
        #[command(flatten)]
        registry: RegistryFolder,
    },
    /// Read a whole registry and compare everything with its signature
    Verify {
        /// Its address, or the folder of the website
        location: String,
        /// Public key of the registry
        #[arg(long)]
        key: PublicKey,
    },
    /// Show a website on this computer only
    Serve {
        #[arg(default_value = "site")]
        site: PathBuf,
        #[arg(long, default_value_t = 8787)]
        port: u16,
    },
    /// Check a pull request: what it changes, and whether its author may do that
    Check {
        /// The registry as it is
        base: PathBuf,
        /// The registry as it would be
        proposed: PathBuf,
        /// Name of the author on GitHub
        #[arg(long)]
        submitter: String,
        /// Number of that account. It decides, because names can change hands
        #[arg(long, value_name = "NUMBER")]
        submitter_id: u64,
    },
    /// Say whether a file could be published, for the website where people upload mods
    Inspect {
        /// A .patchbay file, or what somebody says is one
        file: PathBuf,
        /// Name of who sends it on GitHub
        #[arg(long)]
        submitter: String,
        /// Number of that account
        #[arg(long, value_name = "NUMBER")]
        submitter_id: u64,
        /// Gets the answer as JSON
        #[arg(long)]
        output: PathBuf,
        #[command(flatten)]
        registry: RegistryFolder,
    },
}

#[derive(Clone, Copy, ValueEnum)]
pub enum Severity {
    /// Loses data, crashes, or is unfair
    Moderate,
    /// Can be abused by others
    High,
    /// Harmful on purpose
    Critical,
}

impl From<Severity> for Danger {
    fn from(severity: Severity) -> Self {
        match severity {
            Severity::Moderate => Self::Moderate,
            Severity::High => Self::High,
            Severity::Critical => Self::Critical,
        }
    }
}
