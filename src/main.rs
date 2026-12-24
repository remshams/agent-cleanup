mod apply;
mod cli;
mod find;
mod git;
mod plan;
mod scan;

use anyhow::Result;
use clap::Parser;
use cli::{Cli, Command};
use plan::Plan;
use std::process::ExitCode;

fn main() -> ExitCode {
    match run(Cli::parse()) {
        Ok(code) => code,
        Err(error) => {
            eprintln!("error: {error:#}");
            ExitCode::from(2)
        }
    }
}

fn run(cli: Cli) -> Result<ExitCode> {
    match cli.command {
        Command::Plan(args) => {
            print(&Plan::build(&args.selection()?)?.without_recent())?;
            Ok(ExitCode::SUCCESS)
        }
        Command::Apply { selection, paths } => {
            let outcomes = apply::apply(&Plan::build(&selection.selection()?)?, &paths);
            print(&outcomes)?;
            Ok(if outcomes.iter().any(apply::Outcome::is_failure) {
                ExitCode::FAILURE
            } else {
                ExitCode::SUCCESS
            })
        }
    }
}

fn print(value: &impl serde::Serialize) -> Result<()> {
    println!("{}", serde_json::to_string_pretty(value)?);
    Ok(())
}
