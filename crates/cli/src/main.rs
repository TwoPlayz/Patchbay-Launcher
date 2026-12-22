//! `patchbay.exe`, for people who make mods, play without the launcher, or run a registry. What it
//! does is in the other crates; this one reads arguments and prints results.

mod args;
mod author;
mod components;
mod context;
mod dotnet;
mod others;
mod output;
mod player;
mod project;
mod registry;
mod template;

use args::{Cli, Command};
use clap::Parser;
use context::Context;
use output::Outcome;
use std::process::ExitCode;

fn main() -> ExitCode {
    // Wrong usage ends in here with exit code 2.
    let cli = Cli::parse();
    output::exit_code(run(cli))
}

fn run(cli: Cli) -> Outcome {
    // These need nothing from this computer, so nothing about it can keep them from working.
    match &cli.command {
        Command::Explain { code } => return author::explain(code),
        Command::Info { file } => return author::info(file),
        _ => {}
    }
    let context = Context::new(cli.home, cli.game)?;
    let context = &context;
    match cli.command {
        Command::Setup => player::setup(context),
        Command::Bindings => author::bindings(context),
        Command::New { id, folder } => author::new(context, &id, folder),
        Command::Build { folder } => author::build(context, &folder),
        Command::Check(arguments) => author::check(context, &arguments),
        Command::Pack { folder, output } => author::pack(context, &folder, output),
        Command::Run {
            folder,
            instance,
            start,
        } => author::run(context, &folder, &instance, &start),
        Command::Api { text, all } => author::api(context, &text, all),
        Command::Install { mods, change } => player::install(context, &mods, &change),
        Command::Remove { ids, change } => player::remove(context, &ids, &change),
        Command::Update { ids, change } => player::update(context, &ids, &change),
        Command::Enable { ids, change } => player::enable(context, &ids, &change),
        Command::Disable { ids, change } => player::disable(context, &ids, &change),
        Command::List { instance } => player::list(context, instance.instance.as_deref()),
        Command::Instance(command) => player::instance(context, command),
        Command::Launch { instance, start } => {
            player::launch_named(context, instance.instance.as_deref(), start.no_start)
        }
        Command::Doctor => player::doctor(context),
        Command::Uninstall => player::uninstall(context),
        Command::Registry(command) => registry::run(context, command),
        Command::Explain { .. } | Command::Info { .. } => unreachable!("done above"),
    }
}
