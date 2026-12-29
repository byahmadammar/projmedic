use std::process::ExitCode;

use clap::Parser;
use projmedic::cli::{Cli, run};
use projmedic::core::sanitize::sanitize_multiline_text;

fn main() -> ExitCode {
    let cli = Cli::parse();
    if let Err(err) = run(cli) {
        eprintln!("Error: {}", sanitize_multiline_text(&format!("{err:#}")));
        return ExitCode::FAILURE;
    }
    ExitCode::SUCCESS
}
