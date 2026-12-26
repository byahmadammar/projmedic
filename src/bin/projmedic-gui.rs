use std::path::PathBuf;
use std::process::ExitCode;

use clap::Parser;
use projmedic::cli::LangArg;
use projmedic::core::model::Language;
use projmedic::gui::{GuiLaunchConfig, launch};

/// Direct desktop GUI launcher for `ProjMedic`.
#[derive(Debug, Parser)]
#[command(
    name = "projmedic-gui",
    version,
    about = "ProjMedic Desktop GUI (English LTR + Arabic RTL)"
)]
struct GuiCli {
    /// Optional .prproj project file to open immediately
    project: Option<PathBuf>,

    /// Optional search directories for smart media relinking
    #[arg(short = 's', long = "search-dir")]
    search_dirs: Vec<PathBuf>,

    /// Initial UI language (en or ar)
    #[arg(long, value_enum, default_value_t = LangArg::En)]
    lang: LangArg,
}

fn main() -> ExitCode {
    let args = GuiCli::parse();
    let lang: Language = args.lang.into();
    if let Err(err) = launch(GuiLaunchConfig {
        initial_project: args.project,
        initial_search_dirs: args.search_dirs,
        initial_language: lang,
    }) {
        eprintln!("Error: {err:#}");
        return ExitCode::FAILURE;
    }
    ExitCode::SUCCESS
}
