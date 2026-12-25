pub mod display;

use std::fs;
use std::path::PathBuf;

use anyhow::{Context, Result};
use clap::{Args, Parser, Subcommand, ValueEnum};

use crate::core::analyzer::{AnalyzeOptions, analyze_project, build_project_fingerprint};
use crate::core::cache::{CacheScanOptions, analyze_media_cache};
use crate::core::hash::save_fingerprint;
use crate::core::model::{Language, MatchConfidence};
use crate::core::prproj::load_project;
use crate::core::repair::{actions_from_report, build_repair_plan, execute_repair};
use crate::report::html::render_html;
use crate::report::markdown::render_markdown;

use self::display::{format_analysis_terminal, format_cache_terminal, format_repair_terminal};

/// `ProjMedic` — Fast offline Adobe Premiere Pro (`.prproj`) inspector & safe repair tool.
#[derive(Debug, Parser)]
#[command(name = "projmedic", version, about, long_about = None)]
pub struct Cli {
    #[command(subcommand)]
    pub command: Command,
}

#[derive(Debug, Subcommand)]
pub enum Command {
    /// Inspect a .prproj project for offline media, smart relinks, duplicates, unused clips, and cache size
    Inspect(InspectArgs),

    /// Safely relink offline media into a new repaired .prproj copy with a verified backup
    Repair(RepairArgs),

    /// Analyze Adobe Premiere Pro media cache, peak files, render previews, and auto-save sizes
    Cache(CacheArgs),

    /// Export a standalone HTML, Markdown, or JSON diagnostics report
    Report(ReportArgs),

    /// Generate a reusable partial-hash fingerprint (.projmedic.json) from online media
    Fingerprint(FingerprintArgs),

    /// Launch the interactive egui desktop GUI (English LTR + Arabic RTL)
    Gui(GuiArgs),
}

#[derive(Debug, Clone, Copy, ValueEnum)]
pub enum OutputFormat {
    Table,
    Json,
    Markdown,
    Html,
}

#[derive(Debug, Clone, Copy, ValueEnum)]
pub enum ReportFormat {
    Html,
    Markdown,
    Json,
}

#[derive(Debug, Clone, Copy, ValueEnum)]
pub enum ConfidenceArg {
    Exact,
    High,
    Medium,
    Low,
}

impl From<ConfidenceArg> for MatchConfidence {
    fn from(arg: ConfidenceArg) -> Self {
        match arg {
            ConfidenceArg::Exact => Self::Exact,
            ConfidenceArg::High => Self::High,
            ConfidenceArg::Medium => Self::Medium,
            ConfidenceArg::Low => Self::Low,
        }
    }
}

#[derive(Debug, Clone, Copy, ValueEnum)]
pub enum LangArg {
    En,
    Ar,
}

impl From<LangArg> for Language {
    fn from(arg: LangArg) -> Self {
        match arg {
            LangArg::En => Self::En,
            LangArg::Ar => Self::Ar,
        }
    }
}

#[derive(Debug, Args)]
pub struct InspectArgs {
    /// Path to the Adobe Premiere Pro .prproj file
    pub project: PathBuf,

    /// Directories to recursively search for smart relink candidates (repeatable)
    #[arg(short = 's', long = "search-dir")]
    pub search_dirs: Vec<PathBuf>,

    /// Extra media cache directories to inspect (repeatable)
    #[arg(short = 'c', long = "cache-dir")]
    pub cache_dirs: Vec<PathBuf>,

    /// Skip media cache analysis
    #[arg(long)]
    pub no_cache: bool,

    /// Do not scan standard OS Adobe Common cache folders
    #[arg(long)]
    pub no_default_cache: bool,

    /// Optional sidecar .projmedic.json fingerprint for renamed-file partial-hash matching
    #[arg(short = 'f', long)]
    pub fingerprint: Option<PathBuf>,

    /// Maximum relink suggestions per offline media item
    #[arg(long, default_value_t = 5)]
    pub max_suggestions: usize,

    /// Report language (en or ar)
    #[arg(long, value_enum, default_value_t = LangArg::En)]
    pub lang: LangArg,

    /// Output format
    #[arg(long, value_enum, default_value_t = OutputFormat::Table)]
    pub format: OutputFormat,

    /// Write output to file instead of stdout
    #[arg(short = 'o', long)]
    pub output: Option<PathBuf>,
}

#[derive(Debug, Args)]
pub struct RepairArgs {
    /// Path to the Adobe Premiere Pro .prproj file
    pub project: PathBuf,

    /// Directories to search for replacement media files (repeatable)
    #[arg(short = 's', long = "search-dir")]
    pub search_dirs: Vec<PathBuf>,

    /// Optional sidecar .projmedic.json fingerprint for partial-hash relinking
    #[arg(short = 'f', long)]
    pub fingerprint: Option<PathBuf>,

    /// Minimum confidence required for automatic relinking
    #[arg(long, value_enum, default_value_t = ConfidenceArg::High)]
    pub min_confidence: ConfidenceArg,

    /// Destination path for the repaired .prproj copy (defaults to <stem>_repaired.prproj)
    #[arg(short = 'o', long)]
    pub output: Option<PathBuf>,

    /// Directory where the verified timestamped backup is stored
    #[arg(long)]
    pub backup_dir: Option<PathBuf>,

    /// Preview planned relinks without creating backups or writing files
    #[arg(long)]
    pub dry_run: bool,

    /// Optional path to write an HTML audit report alongside the repair
    #[arg(long)]
    pub report_html: Option<PathBuf>,

    /// Optional path to write a Markdown audit report alongside the repair
    #[arg(long)]
    pub report_md: Option<PathBuf>,

    /// Language for terminal summary and generated reports
    #[arg(long, value_enum, default_value_t = LangArg::En)]
    pub lang: LangArg,

    /// Print structured JSON outcome
    #[arg(long)]
    pub json: bool,
}

#[derive(Debug, Args)]
pub struct CacheArgs {
    /// Optional .prproj file (adds project-local previews/auto-save and project stem matching)
    #[arg(short = 'p', long)]
    pub project: Option<PathBuf>,

    /// Additional cache folders to scan (repeatable)
    #[arg(short = 'c', long = "cache-dir")]
    pub cache_dirs: Vec<PathBuf>,

    /// Do not scan standard OS Adobe Common cache folders
    #[arg(long)]
    pub no_default_cache: bool,

    /// Report language (en or ar)
    #[arg(long, value_enum, default_value_t = LangArg::En)]
    pub lang: LangArg,

    /// Print structured JSON output
    #[arg(long)]
    pub json: bool,
}

#[derive(Debug, Args)]
pub struct ReportArgs {
    /// Path to the Adobe Premiere Pro .prproj file
    pub project: PathBuf,

    /// Report format (html, markdown, or json)
    #[arg(long, value_enum, default_value_t = ReportFormat::Html)]
    pub format: ReportFormat,

    /// Output file path
    #[arg(short = 'o', long)]
    pub output: PathBuf,

    /// Directories to search for smart relink suggestions (repeatable)
    #[arg(short = 's', long = "search-dir")]
    pub search_dirs: Vec<PathBuf>,

    /// Extra media cache folders to scan (repeatable)
    #[arg(short = 'c', long = "cache-dir")]
    pub cache_dirs: Vec<PathBuf>,

    /// Skip media cache analysis
    #[arg(long)]
    pub no_cache: bool,

    /// Do not scan standard OS Adobe Common cache folders
    #[arg(long)]
    pub no_default_cache: bool,

    /// Optional sidecar .projmedic.json fingerprint
    #[arg(short = 'f', long)]
    pub fingerprint: Option<PathBuf>,

    /// Report language (en or ar)
    #[arg(long, value_enum, default_value_t = LangArg::En)]
    pub lang: LangArg,
}

#[derive(Debug, Args)]
pub struct FingerprintArgs {
    /// Path to a healthy .prproj file whose online media will be fingerprinted
    pub project: PathBuf,

    /// Output JSON manifest path (defaults to `<project_stem>.projmedic.json`)
    #[arg(short = 'o', long)]
    pub output: Option<PathBuf>,
}

#[derive(Debug, Args)]
pub struct GuiArgs {
    /// Optional .prproj file to open immediately on launch
    pub project: Option<PathBuf>,

    /// Optional initial media search directories
    #[arg(short = 's', long = "search-dir")]
    pub search_dirs: Vec<PathBuf>,

    /// Initial UI language (en or ar)
    #[arg(long, value_enum, default_value_t = LangArg::En)]
    pub lang: LangArg,
}

/// Runs the parsed CLI command and returns a clean `anyhow::Result`.
pub fn run(cli: Cli) -> Result<()> {
    match cli.command {
        Command::Inspect(args) => cmd_inspect(args),
        Command::Repair(args) => cmd_repair(args),
        Command::Cache(args) => cmd_cache(args),
        Command::Report(args) => cmd_report(args),
        Command::Fingerprint(args) => cmd_fingerprint(args),
        Command::Gui(args) => cmd_gui(args),
    }
}

fn cmd_inspect(args: InspectArgs) -> Result<()> {
    let lang: Language = args.lang.into();
    let project = load_project(&args.project)?;
    let report = analyze_project(
        &project,
        &AnalyzeOptions {
            search_dirs: args.search_dirs,
            cache_dirs: args.cache_dirs,
            include_cache: !args.no_cache,
            include_default_cache_paths: !args.no_default_cache,
            fingerprint_path: args.fingerprint,
            max_suggestions: args.max_suggestions,
            compute_online_hashes: true,
        },
    )?;

    let rendered = match args.format {
        OutputFormat::Table => format_analysis_terminal(&report, lang),
        OutputFormat::Json => serde_json::to_string_pretty(&report)?,
        OutputFormat::Markdown => render_markdown(&report, None, lang),
        OutputFormat::Html => render_html(&report, None, lang),
    };

    if let Some(out_path) = args.output {
        write_text_file(&out_path, &rendered)?;
        println!("Report written to {}", out_path.display());
    } else {
        print!("{rendered}");
        if !rendered.ends_with('\n') {
            println!();
        }
    }

    Ok(())
}

fn cmd_repair(args: RepairArgs) -> Result<()> {
    let lang: Language = args.lang.into();
    let min_conf: MatchConfidence = args.min_confidence.into();
    let project = load_project(&args.project)?;
    let report = analyze_project(
        &project,
        &AnalyzeOptions {
            search_dirs: args.search_dirs,
            cache_dirs: Vec::new(),
            include_cache: false,
            include_default_cache_paths: false,
            fingerprint_path: args.fingerprint,
            max_suggestions: 5,
            compute_online_hashes: false,
        },
    )?;

    let actions = actions_from_report(&report, min_conf);
    let plan = build_repair_plan(
        &project,
        actions,
        args.output,
        args.backup_dir.as_deref(),
        args.dry_run,
    )?;
    let outcome = execute_repair(&project, &plan)?;

    if let Some(html_path) = args.report_html {
        let html = render_html(&report, Some(&outcome), lang);
        write_text_file(&html_path, &html)?;
    }
    if let Some(md_path) = args.report_md {
        let md = render_markdown(&report, Some(&outcome), lang);
        write_text_file(&md_path, &md)?;
    }

    if args.json {
        println!("{}", serde_json::to_string_pretty(&outcome)?);
    } else {
        print!("{}", format_repair_terminal(&outcome, lang));
    }

    Ok(())
}

fn cmd_cache(args: CacheArgs) -> Result<()> {
    let lang: Language = args.lang.into();
    let project = match args.project {
        Some(ref path) => Some(load_project(path)?),
        None => None,
    };
    let cache = analyze_media_cache(
        project.as_ref(),
        &CacheScanOptions {
            include_default_os_paths: !args.no_default_cache,
            custom_dirs: args.cache_dirs,
        },
    );

    if args.json {
        println!("{}", serde_json::to_string_pretty(&cache)?);
    } else {
        print!("{}", format_cache_terminal(&cache, lang));
    }
    Ok(())
}

fn cmd_report(args: ReportArgs) -> Result<()> {
    let lang: Language = args.lang.into();
    let project = load_project(&args.project)?;
    let report = analyze_project(
        &project,
        &AnalyzeOptions {
            search_dirs: args.search_dirs,
            cache_dirs: args.cache_dirs,
            include_cache: !args.no_cache,
            include_default_cache_paths: !args.no_default_cache,
            fingerprint_path: args.fingerprint,
            max_suggestions: 5,
            compute_online_hashes: true,
        },
    )?;

    let content = match args.format {
        ReportFormat::Html => render_html(&report, None, lang),
        ReportFormat::Markdown => render_markdown(&report, None, lang),
        ReportFormat::Json => serde_json::to_string_pretty(&report)?,
    };

    write_text_file(&args.output, &content)?;
    println!("Report saved to {}", args.output.display());
    Ok(())
}

fn cmd_fingerprint(args: FingerprintArgs) -> Result<()> {
    let project = load_project(&args.project)?;
    let fp = build_project_fingerprint(&project);
    let out_path = args.output.unwrap_or_else(|| {
        let parent = args
            .project
            .parent()
            .unwrap_or_else(|| std::path::Path::new("."));
        let stem = args
            .project
            .file_stem()
            .map_or_else(|| "project".to_owned(), |s| s.to_string_lossy().into_owned());
        parent.join(format!("{stem}.projmedic.json"))
    });

    save_fingerprint(&out_path, &fp)?;
    println!(
        "Saved fingerprint with {} online media entries to {}",
        fp.entries.len(),
        out_path.display()
    );
    Ok(())
}

#[cfg(feature = "gui")]
fn cmd_gui(args: GuiArgs) -> Result<()> {
    let lang: Language = args.lang.into();
    crate::gui::launch(crate::gui::GuiLaunchConfig {
        initial_project: args.project,
        initial_search_dirs: args.search_dirs,
        initial_language: lang,
    })
}

#[cfg(not(feature = "gui"))]
fn cmd_gui(_args: GuiArgs) -> Result<()> {
    anyhow::bail!("ProjMedic was compiled without the 'gui' feature. Rebuild with --features gui.")
}

fn write_text_file(path: &std::path::Path, content: &str) -> Result<()> {
    if let Some(parent) = path.parent()
        && !parent.as_os_str().is_empty()
    {
        fs::create_dir_all(parent)
            .with_context(|| format!("Failed to create directory {}", parent.display()))?;
    }
    fs::write(path, content)
        .with_context(|| format!("Failed to write file {}", path.display()))?;
    Ok(())
}
