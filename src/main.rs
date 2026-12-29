#![allow(clippy::result_large_err)]

use crate::core::{
    config::AppConfig,
    path, pipeline,
    scan::{ImageScanner, ScanSource},
    store::Store,
};
use clap::Parser as _;
use std::path::PathBuf;

mod assets;
mod cli;
mod core;
mod error;
mod ui;

fn main() -> error::AppResult<()> {
    let args = cli::Args::parse();

    init_tracing(args.log_level)?;

    let config = AppConfig::load(args.config)?;

    let roots = path::get_roots(args.paths);
    let thumb_dir = path::get_thumbnail_dir();

    if args.purge_thumbs {
        pipeline::purge_thumbnails(&thumb_dir);
        return Ok(());
    }

    if args.clear_cache {
        Store::clear_cache(&roots)?;
        return Ok(());
    }

    if args.no_open {
        let scanner = ImageScanner::scan(roots, thumb_dir)?;
        if args.generate_thumbs {
            scanner.generate_thumbnails()?;
        }
        return Ok(());
    }

    let scanner = load_scanner(roots, thumb_dir, args.generate_thumbs, args.no_scan)?;

    let refresh_on_start = scanner.source == ScanSource::Cache && !args.no_scan;
    let state = ui::state::AppState {
        config,
        scanner,
        refresh_on_start,
    };

    ui::window::create_window(state);

    Ok(())
}

/// Load images from the cache or scan from scratch
fn load_scanner(
    roots: Vec<PathBuf>,
    thumb_dir: PathBuf,
    generate_thumbs: bool,
    no_scan: bool,
) -> error::AppResult<ImageScanner> {
    if generate_thumbs {
        let scanner = ImageScanner::scan(roots, thumb_dir)?;
        scanner.generate_thumbnails()?;
        return Ok(scanner);
    }

    if no_scan {
        return ImageScanner::from_cache(roots, thumb_dir).ok_or(error::AppError::NoCache);
    }

    match ImageScanner::from_cache(roots.clone(), thumb_dir.clone()) {
        Some(scanner) => {
            tracing::info!(images = scanner.images.len(), "loaded gallery from cache");
            Ok(scanner)
        }
        None => ImageScanner::scan(roots, thumb_dir),
    }
}

fn init_tracing(log_level: cli::LogLevel) -> error::AppResult<()> {
    let env_filter = tracing_subscriber::EnvFilter::try_from_default_env()
        .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new(log_level.as_str()));

    tracing_subscriber::fmt()
        .with_env_filter(env_filter)
        .with_target(false)
        .try_init()
        .map_err(|err| error::AppError::TracingInitError(err.to_string()))?;

    Ok(())
}
