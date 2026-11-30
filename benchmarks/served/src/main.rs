//! Compares reading one BAM three ways at the same simulated round-trip time (ADR 0010,
//! "Measurement plan"): from local disk, by HTTP byte ranges (ADR 0004), and served by
//! `rgv-serve`.
//!
//! The HTTP server answers each request one round trip late; the served connection delays every
//! byte by half a round trip in each direction. Bandwidth is not throttled: each row reports the
//! bytes that crossed the network, and the `+50 Mbit/s` column adds the time those bytes would
//! take on a 50 Mbit/s link.

mod anatomy;

use std::{
    io::{self, Read, Write},
    num::NonZeroUsize,
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    thread,
    time::{Duration, Instant},
};

use anyhow::{Context as _, Result};
use clap::Parser;
use rgv_core::{ContigId, GenomicInterval};
use rgv_hts::{
    AlignmentOpenOptions, CoverageEligibility, CoveragePyramidParameters, CoverageTileRequest,
    PositionedAlignmentStreamCheckpoint, ProductionAlignmentSource, QueryDetail, QueryOptions,
};
use rgv_remote_client::{Client, Connector, Link, ServedAlignmentSource, ServedLocation, Target};
use rgv_remote_server::{ServerConfig, serve};
use tiny_http::{Header, Response, Server, StatusCode};

#[derive(Parser)]
#[command(about = "Served vs HTTP range vs local reading of one BAM")]
struct Arguments {
    #[arg(long, default_value = "benchmarks/data/mixed.bam")]
    bam: PathBuf,
    /// Round-trip times to simulate, in milliseconds.
    #[arg(long, value_delimiter = ',', default_value = "2,30,100")]
    rtt_ms: Vec<u64>,
    /// Contig (by position in the header) the scenarios read.
    #[arg(long, default_value_t = 0)]
    contig: u32,
    /// Instead of the simulated modes, read this file on a real server over the system's ssh
    /// (`rgv+ssh://user@host/path`); `RGV_SERVE_COMMAND` names rgv-serve there.
    #[arg(long, value_name = "LOCATION")]
    served: Option<String>,
    /// The reference for a served CRAM (`rgv+ssh://` on the same server).
    #[arg(long, value_name = "LOCATION")]
    served_reference: Option<String>,
    /// With --served and --served-reference: re-encode the reads of this locus
    /// (`contig:start-end`, 1-based) to show where the wire bytes go.
    #[arg(long, value_name = "LOCUS")]
    anatomy: Option<String>,
    /// With --served: time exact coverage of this whole contig, one 4 Mb tile per request.
    #[arg(long, value_name = "CONTIG")]
    coverage_contig: Option<String>,
    /// The rgv-serve version to expect on the server.
    #[arg(long, default_value = "0.1.5")]
    served_version: String,
}

const BANDWIDTH_BITS_PER_SECOND: f64 = 50e6;

struct Measurement {
    scenario: &'static str,
    mode: &'static str,
    rtt_ms: u64,
    elapsed: Duration,
    requests: u64,
    bytes: u64,
    records: usize,
}

fn main() -> Result<()> {
    let arguments = Arguments::parse();
    if let Some(location) = &arguments.served {
        let client = Client::new(
            Arc::new(rgv_remote_client::SshConnector::from_environment()),
            arguments.served_version.clone(),
        );
        if let Some(contig) = &arguments.coverage_contig {
            return anatomy::coverage(
                &client,
                location,
                arguments.served_reference.as_deref(),
                contig,
            );
        }
        if let (Some(locus), Some(reference)) = (&arguments.anatomy, &arguments.served_reference) {
            let (contig, range) = locus.rsplit_once(':').context("contig:start-end")?;
            let (start, end) = range.split_once('-').context("contig:start-end")?;
            return anatomy::run(
                &client,
                location,
                reference,
                contig,
                start.replace(',', "").parse::<u64>()?.saturating_sub(1),
                end.replace(',', "").parse()?,
            );
        }
        let location = ServedLocation::parse(location)?;
        let options = AlignmentOpenOptions {
            reference_path: arguments.served_reference.as_ref().map(PathBuf::from),
            ..AlignmentOpenOptions::default()
        };
        let open = || -> Result<ProductionAlignmentSource> {
            Ok(ProductionAlignmentSource::Served(Box::new(
                ServedAlignmentSource::open(Arc::clone(&client), &location, &options)?,
            )))
        };
        let rows = run_scenarios("ssh", 0, &open, arguments.contig)?;
        print_table(&rows);
        let connection = client.connection(&location.target)?;
        if let Ok(rgv_remote_protocol::message::Response::ServerStats(stats)) = connection
            .call(&rgv_remote_protocol::message::Request::ServerStats, &|| {
                true
            })
        {
            println!(
                "\nserver sent {} payload bytes before compression; client received {} on the wire",
                stats.payload_bytes,
                connection.stats().received_bytes
            );
        }
        return Ok(());
    }
    let bam = std::fs::read(&arguments.bam).with_context(|| arguments.bam.display().to_string())?;
    let index_path = PathBuf::from(format!("{}.bai", arguments.bam.display()));
    let index = std::fs::read(&index_path).with_context(|| index_path.display().to_string())?;
    let absolute = std::fs::canonicalize(&arguments.bam)?;
    let mut rows = Vec::new();
    for mode in ["local", "http", "served"] {
        for &rtt_ms in &arguments.rtt_ms {
            if mode == "local" && rtt_ms != arguments.rtt_ms[0] {
                continue;
            }
            let rtt = Duration::from_millis(rtt_ms);
            let http = (mode == "http")
                .then(|| HttpFixture::start(bam.clone(), index.clone(), rtt))
                .transpose()?;
            let open = || -> Result<ProductionAlignmentSource> {
                let options = AlignmentOpenOptions::default();
                Ok(match mode {
                    "local" => ProductionAlignmentSource::open(&absolute, &options)?,
                    "http" => ProductionAlignmentSource::open(
                        &http.as_ref().expect("started").url,
                        &options,
                    )?,
                    _ => {
                        let client = Client::new(Arc::new(DelayedServer { rtt }), "bench");
                        let location = ServedLocation::parse(&format!(
                            "rgv+ssh://bench{}",
                            absolute.display()
                        ))?;
                        ProductionAlignmentSource::Served(Box::new(ServedAlignmentSource::open(
                            client, &location, &options,
                        )?))
                    }
                })
            };
            let mode_rtt = if mode == "local" { 0 } else { rtt_ms };
            rows.extend(run_scenarios(mode, mode_rtt, &open, arguments.contig)?);
        }
    }
    print_table(&rows);
    Ok(())
}

fn stats(source: &ProductionAlignmentSource) -> (u64, u64) {
    source
        .remote_io_stats()
        .map_or((0, 0), |stats| (stats.requests, stats.response_bytes))
}

#[allow(clippy::too_many_lines)] // One scenario after another, in reading order.
fn run_scenarios(
    mode: &'static str,
    rtt_ms: u64,
    open: &dyn Fn() -> Result<ProductionAlignmentSource>,
    contig: u32,
) -> Result<Vec<Measurement>> {
    let mut rows = Vec::new();
    let never: Arc<dyn Fn() -> bool + Send + Sync> = Arc::new(|| true);
    let measure = |scenario: &'static str,
                   source: &ProductionAlignmentSource,
                   started: Instant,
                   before: (u64, u64),
                   records: usize| {
        let after = stats(source);
        Measurement {
            scenario,
            mode,
            rtt_ms,
            elapsed: started.elapsed(),
            requests: after.0 - before.0,
            bytes: after.1 - before.1,
            records,
        }
    };

    let started = Instant::now();
    let mut source = open()?;
    rows.push(measure("open", &source, started, (0, 0), 0));
    let length = rgv_hts::AlignmentSource::reference_dictionary(&source)
        .get(ContigId::new(contig))
        .context("no such contig")?
        .length();
    let interval =
        |start: u64, end: u64| GenomicInterval::new(ContigId::new(contig), start, end.min(length));

    for (scenario, start, end, detail) in [
        (
            "10 kb reads (layout)",
            length / 3,
            length / 3 + 10_000,
            QueryDetail::Layout,
        ),
        (
            "10 kb reads (full)",
            length / 2,
            length / 2 + 10_000,
            QueryDetail::Full,
        ),
        (
            "10 kb reads (sequence, no tags)",
            length / 2,
            length / 2 + 10_000,
            QueryDetail::Sequence,
        ),
        (
            "100 kb reads (layout)",
            length / 5,
            length / 5 + 100_000,
            QueryDetail::Layout,
        ),
    ] {
        // Every scenario starts from a freshly opened file, so no scenario reads bytes an
        // earlier one left in the HTTP cache.
        source = open()?;
        let before = stats(&source);
        let started = Instant::now();
        let query = source.query_with_cancellation(
            interval(start, end)?,
            QueryOptions {
                detail,
                max_records: NonZeroUsize::new(1_000_000).expect("nonzero"),
                ..QueryOptions::default()
            },
            &never,
        )?;
        rows.push(measure(
            scenario,
            &source,
            started,
            before,
            query.batch.len(),
        ));
    }

    let parameters = CoveragePyramidParameters::DEFAULT;
    let level = (0..8)
        .rev()
        .find(|&level| {
            let tiles = parameters.tile_range(level, 0, length, length);
            tiles.end - tiles.start <= 4
        })
        .unwrap_or(0);
    source = open()?;
    let before = stats(&source);
    let started = Instant::now();
    let outcome = source.coverage_tiles(
        &CoverageTileRequest {
            parameters,
            contig: ContigId::new(contig),
            level,
            tiles: parameters.tile_range(level, 0, length, length),
            eligibility: CoverageEligibility::default(),
        },
        None,
        &never,
    )?;
    let tiles = match outcome {
        rgv_hts::CoverageTileOutcome::Complete(production) => production.tiles.len(),
        rgv_hts::CoverageTileOutcome::Cancelled => 0,
    };
    rows.push(measure(
        "whole-contig coverage",
        &source,
        started,
        before,
        tiles,
    ));

    let target = interval(length / 4, length / 4 + 50_000)?;
    source = open()?;
    let before = stats(&source);
    let started = Instant::now();
    source.begin_positioned_stream_with_admission(
        target,
        target,
        QueryOptions {
            detail: QueryDetail::Full,
            max_records: NonZeroUsize::new(1_000_000).expect("nonzero"),
            ..QueryOptions::default()
        },
    )?;
    let mut records = 0;
    while let PositionedAlignmentStreamCheckpoint::Block(block) =
        source.next_positioned_stream_checkpoint(&|| true)?
    {
        records += block.records.len();
    }
    rows.push(measure(
        "50 kb stream (full)",
        &source,
        started,
        before,
        records,
    ));
    Ok(rows)
}

fn print_table(rows: &[Measurement]) {
    println!(
        "| Scenario | Mode | RTT | Time (ms) | +50 Mbit/s (ms) | Round trips | Bytes | Records |"
    );
    println!("|---|---|---|---|---|---|---|---|");
    let mut scenarios = rows.iter().map(|row| row.scenario).collect::<Vec<_>>();
    scenarios.dedup();
    let mut seen = Vec::new();
    for scenario in scenarios {
        if seen.contains(&scenario) {
            continue;
        }
        seen.push(scenario);
        for row in rows.iter().filter(|row| row.scenario == scenario) {
            let elapsed = row.elapsed.as_secs_f64() * 1_000.0;
            #[allow(clippy::cast_precision_loss)]
            let at_bandwidth =
                elapsed + row.bytes as f64 * 8.0 / BANDWIDTH_BITS_PER_SECOND * 1_000.0;
            println!(
                "| {} | {} | {} ms | {elapsed:.0} | {at_bandwidth:.0} | {} | {} | {} |",
                row.scenario,
                row.mode,
                row.rtt_ms,
                row.requests,
                human_bytes(row.bytes),
                row.records
            );
        }
    }
}

fn human_bytes(bytes: u64) -> String {
    #[allow(clippy::cast_precision_loss)]
    let value = bytes as f64;
    if value >= 1e6 {
        format!("{:.1} MB", value / 1e6)
    } else if value >= 1e3 {
        format!("{:.0} KB", value / 1e3)
    } else {
        format!("{bytes} B")
    }
}

/// An in-process server whose link delays every byte by half a round trip each way.
struct DelayedServer {
    rtt: Duration,
}

impl Connector for DelayedServer {
    fn connect(&self, _target: &Target) -> io::Result<Link> {
        let (client_reader, delayed_server_writer) = io::pipe()?;
        let (delayed_server_reader, server_writer) = io::pipe()?;
        let (server_reader, delayed_client_writer) = io::pipe()?;
        let (delayed_client_reader, client_writer) = io::pipe()?;
        delay(delayed_server_reader, delayed_server_writer, self.rtt / 2);
        delay(delayed_client_reader, delayed_client_writer, self.rtt / 2);
        thread::spawn(move || {
            let _ = serve(
                server_reader,
                server_writer,
                ServerConfig {
                    rgv_version: "bench".to_owned(),
                    build: "bench".to_owned(),
                    threads: 4,
                },
            );
        });
        Ok(Link {
            reader: Box::new(client_reader),
            writer: Box::new(client_writer),
            child: None,
            diagnostics: Arc::default(),
        })
    }
}

/// Copies `from` to `to`, delivering each chunk `delay` after it was read.
fn delay(
    mut from: impl Read + Send + 'static,
    mut to: impl Write + Send + 'static,
    delay: Duration,
) {
    let (sender, receiver) = mpsc::channel::<(Instant, Vec<u8>)>();
    thread::spawn(move || {
        let mut buffer = vec![0_u8; 64 * 1024];
        while let Ok(read) = from.read(&mut buffer) {
            if read == 0
                || sender
                    .send((Instant::now() + delay, buffer[..read].to_vec()))
                    .is_err()
            {
                break;
            }
        }
    });
    thread::spawn(move || {
        for (due, bytes) in receiver {
            let now = Instant::now();
            if due > now {
                thread::sleep(due - now);
            }
            if to.write_all(&bytes).and_then(|()| to.flush()).is_err() {
                break;
            }
        }
    });
}

/// Serves `/sample.bam` and `/sample.bam.bai` by byte range, one round trip per request.
struct HttpFixture {
    url: String,
    stop: Arc<AtomicBool>,
    worker: Option<thread::JoinHandle<()>>,
}

impl HttpFixture {
    fn start(bam: Vec<u8>, index: Vec<u8>, rtt: Duration) -> Result<Self> {
        let server =
            Server::http("127.0.0.1:0").map_err(|error| anyhow::anyhow!(error.to_string()))?;
        let address = server.server_addr().to_ip().context("no IP address")?;
        let (bam, index) = (Arc::new(bam), Arc::new(index));
        let stop = Arc::new(AtomicBool::new(false));
        let worker_stop = Arc::clone(&stop);
        let worker = thread::spawn(move || {
            while !worker_stop.load(Ordering::Relaxed) {
                let Ok(Some(request)) = server.recv_timeout(Duration::from_millis(20)) else {
                    continue;
                };
                thread::sleep(rtt);
                let data = match request.url() {
                    "/sample.bam" => Arc::clone(&bam),
                    "/sample.bam.bai" => Arc::clone(&index),
                    _ => {
                        let _ = request.respond(Response::empty(StatusCode(404)));
                        continue;
                    }
                };
                let range = request
                    .headers()
                    .iter()
                    .find(|header| header.field.equiv("Range"))
                    .and_then(|header| parse_range(header.value.as_str(), data.len()))
                    .unwrap_or((0, data.len() - 1));
                let response = Response::from_data(data[range.0..=range.1].to_vec())
                    .with_status_code(StatusCode(206))
                    .with_header(header(
                        "Content-Range",
                        &format!("bytes {}-{}/{}", range.0, range.1, data.len()),
                    ))
                    .with_header(header("ETag", "\"served-bench\""));
                let _ = request.respond(response);
            }
        });
        Ok(Self {
            url: format!("http://{address}/sample.bam"),
            stop,
            worker: Some(worker),
        })
    }
}

impl Drop for HttpFixture {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}

fn parse_range(value: &str, length: usize) -> Option<(usize, usize)> {
    let (start, end) = value.strip_prefix("bytes=")?.split_once('-')?;
    let start = start.parse().ok()?;
    let end = end.parse::<usize>().ok()?.min(length.saturating_sub(1));
    (start <= end).then_some((start, end))
}

fn header(name: &str, value: &str) -> Header {
    Header::from_bytes(name.as_bytes(), value.as_bytes()).expect("valid header")
}
