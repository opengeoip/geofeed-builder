mod definition;
mod extract;
mod feed;
mod generate;
mod source;

use std::path::PathBuf;
use std::process::ExitCode;
use std::time::Duration;

use anyhow::Result;
use clap::{Parser, Subcommand};

const RETRIES: [Duration; 3] = [
    Duration::from_secs(5),
    Duration::from_secs(30),
    Duration::from_secs(120),
];

#[derive(Parser)]
#[command(name = "geofeed-builder", version, about)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    #[command(about = "Write the geofeed of every operator definition")]
    Generate {
        #[arg(default_value = "operators")]
        operators: PathBuf,
        #[arg(long, default_value = "feeds")]
        output_dir: PathBuf,
        #[arg(long, default_value = "data")]
        data_dir: PathBuf,
        #[arg(long)]
        base_url: Option<String>,
        #[arg(long, default_value_t = 50, value_parser = clap::value_parser!(u8).range(0..=100))]
        max_shrink: u8,
        #[arg(long)]
        report: Option<PathBuf>,
    },
    #[command(about = "Check the operator definitions without downloading anything")]
    Check {
        #[arg(default_value = "operators")]
        operators: PathBuf,
    },
}

fn run(command: Command) -> Result<bool> {
    match command {
        Command::Generate {
            operators,
            output_dir,
            data_dir,
            base_url,
            max_shrink,
            report,
        } => generate::run(&generate::Options {
            operators,
            output_dir,
            data_dir,
            base_url,
            max_shrink,
            report,
            retries: RETRIES.to_vec(),
        }),
        Command::Check { operators } => generate::check(&operators),
    }
}

fn main() -> ExitCode {
    match run(Cli::parse().command) {
        Ok(true) => ExitCode::SUCCESS,
        Ok(false) => ExitCode::FAILURE,
        Err(error) => {
            eprintln!("{error:#}");
            ExitCode::FAILURE
        }
    }
}
