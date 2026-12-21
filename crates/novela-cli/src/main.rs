mod health;

use novela_source::BookSource;
use std::collections::BTreeMap;
use std::env;
use std::fs;
use std::process::ExitCode;

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(message) => {
            eprintln!("error: {message}");
            ExitCode::FAILURE
        }
    }
}

fn run() -> Result<(), String> {
    let args: Vec<String> = env::args().collect();
    match args.get(1).map(String::as_str) {
        Some("inspect") => inspect(args.get(2).map(String::as_str)),
        Some("health") => health::health_command(&args[2..]),
        Some("health-one") => health::health_one_command(&args[2..]),
        Some("probe") => health::probe_command(&args[2..]),
        Some("--help" | "-h" | "help") | None => {
            print_help();
            Ok(())
        }
        Some(other) => Err(format!("unknown command: {other}")),
    }
}

fn print_help() {
    println!("Novela-MD source tools\n");
    println!("USAGE:");
    println!("  novela inspect <source.json>");
    println!("  novela health <sources.json> [--only NAME] [--out results.jsonl] [--md REPORT.md] [--timeout SECS] [--jobs N]");
    println!(
        "  novela probe <sources.json> --only NAME   (debug one source milestone by milestone)"
    );
    println!("\nNVS1 sources need NVS1_KEY_HEX in the local environment (never commit the key).");
    println!("\nThe file may contain one Legado/Novela book source or an array of sources.");
}

fn inspect(path: Option<&str>) -> Result<(), String> {
    let path = path.ok_or("inspect requires a JSON file path")?;
    let text = fs::read_to_string(path).map_err(|e| format!("cannot read {path}: {e}"))?;
    let sources = BookSource::list_from_json(&text).map_err(|e| e.to_string())?;

    let mut by_kind: BTreeMap<String, usize> = BTreeMap::new();
    let mut warnings = 0usize;
    let mut js = 0usize;
    let mut java_api = 0usize;
    let mut packages = 0usize;
    let mut login = 0usize;

    for source in &sources {
        let report = source.inspect();
        *by_kind.entry(report.kind.clone()).or_default() += 1;
        warnings += report.warnings.len();
        js += usize::from(report.compatibility.uses_at_js || report.compatibility.uses_js_block);
        java_api += usize::from(report.compatibility.uses_java_api);
        packages += usize::from(report.compatibility.uses_packages);
        login += usize::from(report.compatibility.needs_login);
        println!(
            "- {} [{}] tabs={} warnings={}",
            report.name,
            report.kind,
            report.explore_tabs,
            report.warnings.len()
        );
        for warning in report.warnings {
            println!("    warning: {warning}");
        }
    }

    println!("\nTotal: {} source(s)", sources.len());
    for (kind, count) in by_kind {
        println!("  {kind}: {count}");
    }
    println!("Compatibility: JS={js}, java.*={java_api}, Packages.*={packages}, login={login}");
    println!("Warnings: {warnings}");
    Ok(())
}
