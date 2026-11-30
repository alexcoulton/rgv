//! `rgv-serve`: serves the alignments and references on this machine to RGV over `ssh`.
//!
//! RGV starts it itself, as `ssh host rgv-serve --stdio`, and talks to it over that process's
//! stdin and stdout (ADR 0010). It opens no network port and only reads files. People run it
//! by hand only to check an installation: `rgv-serve --check /path/to/sample.bam`.

use std::{
    io,
    num::NonZeroUsize,
    path::{Path, PathBuf},
};

use anyhow::Context as _;
use clap::Parser;
use rgv_hts::{
    AlignmentOpenOptions, AlignmentSource as _, FastaReference, ProductionAlignmentSource,
    ReadSearch, ReadSearchArea, ReadSearchEvent, ReadSearchSource, search_reads,
};
use rgv_remote_server::{ServerConfig, serve};

#[derive(Parser)]
#[command(version, about = "Serves files on this machine to RGV over ssh")]
struct Arguments {
    /// Talk to RGV over stdin and stdout. RGV passes this itself when it connects.
    #[arg(long, conflicts_with = "check")]
    stdio: bool,
    /// Open FILE (BAM, CRAM, FASTA or 2bit) and print what RGV would see, then exit.
    #[arg(long, value_name = "FILE")]
    check: Option<PathBuf>,
    /// Worker threads (default: the machine's cores, at most 4).
    #[arg(long)]
    threads: Option<NonZeroUsize>,
    /// With --check: search FILE for reads with this name, as RGV's Find read does, and print
    /// the hits and how long the search took.
    #[arg(long, value_name = "NAME", requires = "check")]
    find_read: Option<String>,
    /// With --find-read: search only this region (`contig:start-end`, 1-based) instead of the
    /// whole file.
    #[arg(long, value_name = "REGION", requires = "find_read")]
    region: Option<String>,
    /// With --find-read: the FASTA reference of a CRAM.
    #[arg(long, value_name = "FASTA", requires = "find_read")]
    reference: Option<PathBuf>,
}

fn main() -> anyhow::Result<()> {
    let arguments = Arguments::parse();
    let threads = arguments
        .threads
        .map_or_else(ServerConfig::default_threads, NonZeroUsize::get);
    if let (Some(path), Some(name)) = (&arguments.check, &arguments.find_read) {
        return find_read(
            path,
            name,
            arguments.region.as_deref(),
            arguments.reference.clone(),
            threads,
        );
    }
    if let Some(path) = arguments.check {
        return check(&path);
    }
    if !arguments.stdio {
        anyhow::bail!(
            "rgv-serve {} is started by RGV over ssh. To check that it can read a file, run \
             `rgv-serve --check FILE`.",
            env!("CARGO_PKG_VERSION")
        );
    }
    let config = ServerConfig {
        rgv_version: env!("CARGO_PKG_VERSION").to_owned(),
        build: option_env!("RGV_BUILD_COMMIT")
            .unwrap_or("unknown")
            .to_owned(),
        threads,
    };
    serve(io::stdin().lock(), io::stdout(), config).context("connection to RGV failed")
}

fn find_read(
    path: &Path,
    name: &str,
    region: Option<&str>,
    reference_path: Option<PathBuf>,
    threads: usize,
) -> anyhow::Result<()> {
    let area = match region {
        None => ReadSearchArea::WholeFile,
        Some(region) => {
            let (contig, range) = region
                .rsplit_once(':')
                .context("a region is written contig:start-end")?;
            let (start, end) = range
                .replace(',', "")
                .split_once('-')
                .map(|(start, end)| (start.parse::<u64>(), end.parse::<u64>()))
                .context("a region is written contig:start-end")?;
            ReadSearchArea::Region {
                contig: contig.to_owned(),
                start: start?.saturating_sub(1),
                end: end?,
            }
        }
    };
    let started = std::time::Instant::now();
    let end = search_reads(
        &ReadSearchSource {
            path: path.to_owned(),
            index_path: None,
            reference_path,
        },
        &ReadSearch {
            names: vec![name.to_owned()],
            area,
            first_hit_only: false,
        },
        threads,
        &|| true,
        &|event| match event {
            ReadSearchEvent::Hit(hit) => println!(
                "{}\t{}:{}-{}\t{}\t{}\tMAPQ {}{}",
                hit.read_name,
                hit.contig.as_deref().unwrap_or("*"),
                hit.start + 1,
                hit.end,
                if hit.is_reverse() { "-" } else { "+" },
                hit.kind(),
                hit.mapping_quality,
                hit.supplementary
                    .map_or_else(String::new, |tag| format!("\tSA:{tag}")),
            ),
            ReadSearchEvent::Progress(progress) => eprint!(
                "\r{:.1}% searched, {} reads read",
                100.0 * progress.done as f64 / progress.total.max(1) as f64,
                progress.records_read
            ),
        },
    )
    .with_context(|| format!("searching {}", path.display()))?;
    eprintln!();
    println!(
        "{end:?} in {:.1} s on {threads} threads",
        started.elapsed().as_secs_f64()
    );
    Ok(())
}

fn check(path: &Path) -> anyhow::Result<()> {
    let extension = path
        .extension()
        .and_then(|extension| extension.to_str())
        .map(str::to_ascii_lowercase)
        .unwrap_or_default();
    let is_reference = matches!(
        extension.as_str(),
        "fa" | "fasta" | "fna" | "fas" | "gz" | "bgz" | "2bit"
    );
    if is_reference {
        let reference = FastaReference::open(path)
            .with_context(|| format!("cannot open {} as a reference", path.display()))?;
        let dictionary = reference.reference_dictionary();
        println!(
            "{}: reference, {} contigs",
            path.display(),
            dictionary.len()
        );
        for contig in dictionary.iter().take(5) {
            println!("  {} ({} bp)", contig.name(), contig.length());
        }
        return Ok(());
    }
    let source = ProductionAlignmentSource::open(path, &AlignmentOpenOptions::default())
        .with_context(|| format!("cannot open {} as an indexed BAM or CRAM", path.display()))?;
    let dictionary = source.reference_dictionary();
    println!(
        "{}: {}, {} contigs, {} read groups{}",
        path.display(),
        if source.is_cram() { "CRAM" } else { "BAM" },
        dictionary.len(),
        source.header_metadata().read_groups.len(),
        source
            .normalization_mapped_records()
            .map_or_else(String::new, |records| format!(", {records} mapped reads")),
    );
    for contig in dictionary.iter().take(5) {
        println!("  {} ({} bp)", contig.name(), contig.length());
    }
    println!(
        "rgv-serve {} can serve this file.",
        env!("CARGO_PKG_VERSION")
    );
    Ok(())
}
