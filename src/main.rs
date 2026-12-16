use std::path::PathBuf;
use std::process::ExitCode;

use clap::{Parser, Subcommand};
use questport::budget::{Level, Limits, check, estimate_size};
use questport::manifest::Manifest;

/// Measure and budget PC-to-Quest ports of VRChat worlds.
#[derive(Parser)]
#[command(name = "questport", version)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Check an Android manifest against VRChat's budgets.
    Check {
        /// Path to the Android scene manifest (JSON).
        manifest: PathBuf,
    },
}

fn run(cli: Cli) -> Result<ExitCode, String> {
    match cli.command {
        Command::Check { manifest } => {
            let m = Manifest::load(&manifest).map_err(|e| e.to_string())?;
            let findings = check(&m, &Limits::default())?;
            println!("upload estimate: {}", estimate_size(&m));
            println!("triangles: {}  textures: {}", m.triangles(), m.textures.len());
            for f in &findings {
                let subject =
                    if f.subject.is_empty() { String::new() } else { format!(" [{}]", f.subject) };
                println!("{:5} {}{subject}: {}", f.level.to_string(), f.code, f.message);
            }
            let failed = findings.iter().any(|f| f.level == Level::Error);
            Ok(if failed { ExitCode::FAILURE } else { ExitCode::SUCCESS })
        }
    }
}

fn main() -> ExitCode {
    match run(Cli::parse()) {
        Ok(code) => code,
        Err(e) => {
            eprintln!("questport: {e}");
            ExitCode::from(2)
        }
    }
}
