# ADR 0010: remote server (`rgv-serve`) for data on another machine

Status: accepted, 30 November 2026. Phase 1 is implemented (`crates/rgv-remote-protocol`,
`crates/rgv-remote-server`, `crates/rgv-remote-client`, `apps/rgv-serve`, `benchmarks/served`)
and verified end to end against a Rocky Linux 8.7 cluster login node from macOS. Phase 2 is
implemented: **File → Connect to server…** (`apps/rgv-desktop/src/ui/server_browser.rs`),
askpass prompts (`apps/rgv-desktop/src/askpass.rs`), recent servers in settings,
`--browse-server`, and connection chips in the status bar.

## Context

Sequencing data usually lives on a compute cluster, not on the laptop of the person who wants to
look at it. Copying BAMs down is slow and often not allowed, so people run a viewer on the
cluster and forward its window with `ssh -X`.

We tried that with RGV on a real cluster: a Rocky Linux 8.7 login node with no GPU, reached from
macOS through XQuartz. It works, once RGV is built against glibc 2.28 and its OpenGL backend is
given the window's display handle, but the interface is very slow: opening a menu takes
noticeably long. X forwarding sends every redrawn frame across the network as an image (about
6 MB uncompressed for a 1600 × 1000 window), egui redraws the whole window on every change, and
the cluster draws with a software rasteriser on a shared CPU.

RGV's existing remote reading ([ADR 0004](0004-remote-backends.md)) keeps the interface local
and fetches byte ranges from an HTTP server. That fixes the interface, but it has limits that a
server cannot remove while it only serves bytes:

- **Opening a file downloads its whole index:** the BAI, CSI or CRAI. That's 4.6 MB for a
  targeted-panel BAM, and about 8–9 MB for a whole-genome BAM.
- **A new view costs one or more round trips** after the index lookup, and a resumed or long
  stream costs more.
- **Coverage over a wide view means downloading every read in it,** which can be tens or hundreds
  of MB for a deep whole-genome BAM.
- **A remote CRAM also needs the reference bases** it was compressed against, sent across the same
  network.
- **Nobody runs the HTTP server.** A cluster doesn't offer one, and starting one on a shared login
  node exposes the user's files to other users of that node.

## Decision

RGV gets a headless companion program, `rgv-serve`, which runs on the machine that holds the data
and is reached over the user's own `ssh`. The desktop app talks to it through new **served**
variants of its existing source types. The server opens files with the same local code RGV uses
today and returns *results*, not bytes: decoded reads with their pileup and junction summaries,
coverage tiles, reference slices and annotation tiles. Everything after the source boundary
(engines, layout, rendering, interface) is unchanged and runs on the user's machine.

```
User's machine                                         Cluster login node
┌───────────────────────────────────────┐              ┌──────────────────────────────────────┐
│ rgv-desktop                           │              │ rgv-serve --stdio                    │
│  engines, layout, GPU, interface      │              │  (started by ssh, runs as the user)  │
│   │                                   │   one ssh    │                                      │
│   ├─ ProductionAlignmentSource::Served ─┐ process's  │  handle table                        │
│   ├─ FastaReference (served)          │ │ stdin and  │   ├─ ProductionAlignmentSource       │
│   └─ ServedTrackTileSource            │ │ stdout     │   │    (LocalBam / LocalCram)        │
│                                       │ └──────────► │   ├─ FastaReference (local)          │
│  rgv-remote-client                    │ ◄─────────── │   └─ Box<dyn TrackTileSource>        │
│   framing, multiplexing, reconnect    │   frames     │  worker pool, cancellation           │
└───────────────────────────────────────┘              └──────────────────────────────────────┘
```

### Settled choices

| Question | Choice |
|---|---|
| What crosses the network | Results computed next to the data, not file bytes |
| Transport | `ssh` subprocess, framed messages over its stdin and stdout; no network port is opened |
| Installation | The user installs `rgv-serve` on the server; RGV never uploads binaries |
| Where it runs | Whatever machine `ssh` lands on, normally a login node; RGV doesn't submit scheduler jobs |
| Versions | Client and server must be the same RGV version; checked when connecting |
| Access | Read-only, as the user, limited to what that user can already read over `ssh` |

### Non-goals

- A shared, multi-user or long-running server. Each connection starts its own `rgv-serve`, which
  exits when the connection closes.
- Writing to the server, running commands there, or forwarding other traffic.
- Replacing HTTP remote reading. Public URLs stay on the [ADR 0004](0004-remote-backends.md) path.
- Running `rgv-serve` inside Slurm or another scheduler.

## Components

### `apps/rgv-serve`

A small binary with no window or GPU dependencies: no wgpu, winit or egui. It depends on
`rgv-hts`, `rgv-model`, the track-source factory from `rgv-engine`, and the new protocol crate.
Because it doesn't draw anything, it needs no Mesa or OpenGL on the server, unlike running
`rgv-desktop` there.

- Ships in the Linux release tarball as `bin/rgv-serve`, built against glibc 2.28 so it runs on
  RHEL/Rocky 8 and later. The Linux release build moves to a Rocky 8 (or `manylinux_2_28`)
  container as a prerequisite. macOS and Windows builds of `rgv-serve` are possible but not
  shipped at first.
- `rgv-serve --stdio` is the only mode in normal use. `rgv-serve --version` prints the version,
  and `rgv-serve --check <path>` opens a file and prints what the server sees (format, index,
  reference, contigs) so users can check an installation from a shell.
- Threads: a worker pool sized to `min(available cores, 4)` by default (`--threads N` overrides
  it), with at most one operation at a time per open handle, matching how the engines already
  call sources. On a login node this keeps the server polite.

### `crates/rgv-remote-protocol`

Message types, the frame codec and the protocol version. It has no I/O, so it can be tested and
fuzzed on its own.

### `crates/rgv-remote-client`

This crate:

- starts and supervises the `ssh` process;
- multiplexes requests over it and maps cancellation;
- reconnects after a dropped connection;
- exposes connection status (connected, round-trip time, throughput, errors) to the interface.

It provides the served implementations:

- `ProductionAlignmentSource::Served(Box<ServedAlignmentSource>)`: a new variant, so every caller
  of `ProductionAlignmentSource` works unchanged.
- A served variant of `FastaReference` (alongside its local and HTTP variants).
- `ServedTrackTileSource`, implementing the public `TrackTileSource` trait.

## Locations

A file on a server is written

```
rgv+ssh://[user@]host[:port]/absolute/path/to/file.bam
```

`host` can be an alias from `~/.ssh/config`, which is how jump hosts, keys and multiplexing are
normally configured. Paths are absolute on the server. The server finds companion files (index
beside a BAM, `.fai` beside a FASTA) exactly as local opening does, so the client never guesses
remote paths. An explicit index or reference location in the same `rgv+ssh` form is also
accepted, and must be on the same host as the file it belongs to.

Every place that currently tests for `http://` or `https://` (alignment, reference, track, TDF,
session and IGV-session code) learns the third scheme through one shared parser in `rgv-core`,
rather than another copy of `starts_with` checks. Sessions store `rgv+ssh` locations as they are.
Loading a session reconnects. A session that mixes local, HTTP and served files is valid.

## Transport

The client runs:

```
ssh -T -o ServerAliveInterval=15 -o ServerAliveCountMax=4 [-p port] [user@]host <server-command> --stdio
```

- `<server-command>` is set per host in RGV's settings, and defaults to `rgv-serve`. Commands run
  over `ssh` often don't get the login environment, so a full path, such as
  `/nemo/project/…/RGV-linux-x86_64/bin/rgv-serve`, is the reliable choice, and the settings
  dialog says so.
- **Authentication** is whatever `ssh` does: keys, agent, `ControlMaster`, Kerberos. Phase 1
  requires non-interactive authentication. Phase 2 adds password and 2-factor prompts through
  `SSH_ASKPASS`, pointed at a small RGV helper that shows a dialog.
- `ssh`'s stderr is captured. Messages before the handshake (host key failures, "command not
  found", permission denied) are shown to the user verbatim, with a hint for the common cases.
- Windows uses the OpenSSH client built into Windows 10 and 11.

### Framing

Each frame:

```
u32  length of the rest of the frame (little-endian, at most 64 MiB)
u8   flags: bit 0 = payload is zstd-compressed, bit 1 = final frame of this response
u8   kind (request, response, stream item, error, cancel, credit, ...)
u64  request id (chosen by the client; 0 for connection-level messages)
...  payload: postcard-encoded message
```

- Payloads of 4 KiB or more are compressed with zstd at level 3; smaller ones are sent as they are.
- Message types derive `serde` behind a `wire` feature on `rgv-model` and `rgv-hts`, so the
  in-process types aren't duplicated.
- Since both ends must be the same version, the encoding needs no schema-evolution rules: the
  version check replaces them.

### Handshake

The client sends `Hello { protocol, rgv_version, build }`. The server answers
`Welcome { protocol, rgv_version, build, hostname, cores, threads, limits }` or a version
mismatch error. When the versions differ, RGV says which version is installed where and links to
the matching release. Nothing proceeds until the versions match exactly.

### Multiplexing, ordering and cancellation

- Several requests can be in flight at once, each with its own id. The server answers them in any
  order. Operations on one handle run one at a time, in the order received. Operations on
  different handles run in parallel, up to the worker limit.
- Engines pass cancellation in as a `keep_going` closure, a `RemoteCancellation` or a
  `TrackCancellation`. While a served call waits for its answer, it polls that every 10 ms. When
  it reports cancelled, the client sends `Cancel { id }` and returns the engine's cancelled
  outcome straight away, without waiting for the server. The server sets the operation's own
  cancellation flag, which the existing local code already polls. Anything the server sends later
  for that request is dropped.
- `Ping` and `Pong` run every few seconds while idle. They measure round-trip time for the status
  display and detect dead connections sooner than TCP does.

### Flow control for streams

The positioned read stream is pull-based in-process: the engine calls
`next_positioned_stream_checkpoint` once per chunk. Turning each call into a round trip would
make streaming a region cost one round trip per BGZF block, so the served stream runs ahead
instead:

- `BeginStream` starts the stream on the server, which then *pushes* checkpoints as stream items.
  Each item carries one block and its receipt, or the final completion or cancellation.
- The client grants credit: a number of items and bytes the server may send before more credit
  arrives. It starts at 8 items or 16 MiB, and the client tops it up as the engine takes items.
  So a stream costs about one round trip in total, and memory stays bounded on both sides.
- `next_positioned_stream_checkpoint` takes the next buffered item, waiting only when the buffer
  is empty.
- Cancelling or dropping a stream sends `Cancel`, and buffered items are discarded.

## Messages

Every request has a matching response or error. "Stream" means the response arrives as several
items followed by a final frame.

### Connection

| Request | Response | Notes |
|---|---|---|
| `Hello` | `Welcome` | Version handshake (above) |
| `Ping` | `Pong` | Round-trip time and liveness |
| `Cancel { id }` | none | Best effort; the request ends with a `Cancelled` error |
| `ServerStats` | counters | Open handles, CPU time, bytes before and after compression |
| `Close { handle }` | `Closed` | Also implicit when the connection ends |

### Files

| Request | Response | Notes |
|---|---|---|
| `ListDirectory { path }` | entries | Name, kind, size, modified time, recognised format, and whether an index or `.fai` is present. Used by the file browser |
| `Stat { path }` | entry | As above, for one path |
| `Home` | path | The server-side home directory, the browser's starting point |

### Alignments

`OpenAlignment { path, index_path?, reference_path?, backend? }` answers with
`AlignmentOpened { handle, header, dictionary, index_overview, normalization_mapped_records,
stamp }`. Everything that `ProductionAlignmentSource` returns from accessors today arrives in this
one reply, so those accessors stay synchronous on the client.

How each `ProductionAlignmentSource` method is served:

| Method | Served as |
|---|---|
| `open` (an `rgv+ssh` location) | `OpenAlignment`, one round trip |
| `header_metadata`, `index_overview`, `normalization_mapped_records`, `source_stamp` | Cached from `AlignmentOpened`, no round trip |
| `query_with_cancellation(interval, options, cancel)` | `AlignmentQuery { handle, interval, options }` returns `AlignmentQuery`: reads, pileup, junctions, pairs and reference slice |
| `coverage_tiles(request, budget, cancel)` | `CoverageTiles { handle, request }` returns `CoverageTileOutcome`, including the mate-overlap fallback |
| `begin_positioned_stream_with_admission` | `BeginStream { handle, interval, admission, options, skip: [] }` (stream) |
| `begin_positioned_stream_resuming(…, skip)` | `BeginStream` with `skip` set; the reply carries the skipped count |
| `next_positioned_stream_checkpoint(keep_going)` | Next pushed item from the local buffer |
| `take_positioned_chunk_receipt` | The receipt that came with the last block |
| `cancel_positioned_stream` | `Cancel` for the stream's request id |
| `set_remote_cancellation` | Kept on the client and applied as above |
| `set_remote_transfer_budget`, `remote_io_stats` | Counted on the client against requests and wire bytes (see Accounting) |

`QueryOptions` already says what each caller needs: `detail` (`Layout`, `Sequence`, `Full`),
`retained_auxiliary_tags` and `layout_requires_sequence`. The server runs the same code with the
same options, so a layout query never carries base qualities or unrelated tags across the
network. This needs no new mechanism. Phase 3 adds
`AlignmentRecordDetails { handle, record identity }`, so a full query can be replaced by fetching
one read's details when it's clicked.

### Reference

| Request | Response |
|---|---|
| `OpenReference { path }` | `{ handle, dictionary }` |
| `ReferenceSlice { handle, interval }` | `ReferenceSlice` |

A served CRAM opened with a served reference on the same host is decoded entirely on the server,
so reference bases cross the network only when RGV draws them.

### Annotation tracks (phase 3)

**As built.** The desktop draws nearly every track kind through the legacy pipeline
(`TrackPipeline::Legacy` is the default, and even `Tiles` routes only plain BED, bigBed, GFF3 and
GTF to tiles). Both pipelines open tracks through one factory, `open_track_with`, and the tile
pipeline wraps those same sources. So tracks are served at that factory, not at the tile
contract proposed below:

- `rgv-engine` has a public, owned twin of its private track-source trait, `TrackReader`
  (`crates/rgv-engine/src/served_track.rs`): `query`, `adjacent_feature`, `search`, `channels`,
  `diagnostics`, `set_cancellation`.
- `rgv-serve` opens a track with `open_local_track_reader`, which uses the desktop's own readers
  for every kind (BED, GFF/GTF, genePred, peaks, PSL, VCF/BCF, BigWig, BigBed, TDF channels,
  bedGraph/WIG, BEDPE/interact, SEG, MAF, GWAS), with one TDF cache per connection.
- The desktop registers an opener for `rgv+ssh://` tracks; `open_track_with` hands such tracks to
  it first, and the served reader is used through the private trait like any local source, so
  both pipelines show served tracks.
- Messages: `OpenTrack { path, kind }` → `TrackOpened { handle, channels, diagnostics }`;
  `TrackQuery`, `TrackAdjacentFeature` and `TrackSearch` return their result together with the
  source's diagnostics after it, which the client keeps for the synchronous `diagnostics()`.
  Query results travel as an owned copy of `TrackSnapshotData` (whose variants are `Arc`s).
- The 38 result types in `rgv-model/src/tracks.rs` derive serde behind `wire`.
- Parity tests compare served and local answers for BED (queries, search, adjacent features and
  malformed-line diagnostics), GFF3, VCF and bedGraph.

**Original proposal, kept for the record.** The server would open tracks with
`open_tile_source` and serve the public `TrackTileSource` contract, whose results "must depend
only on the request", so the client's tile cache keeps working unchanged.

| Request | Response |
|---|---|
| `OpenTrack { spec }` | `{ handle, channels, metadata }` |
| `TrackTile { handle, request }` | `TrackTile` |
| `AdjacentFeature { handle, contig, position, forward }` | `Option<FeatureRecord>` |
| `TrackSearch { handle, search }` | `Option<TrackTileSearchHits>` |
| `TrackDiagnostics { handle }` | `Option<TrackSourceDiagnostics>` |

BigWig and TDF zoom levels, and the name-search index of a large annotation file, are then read
or built on the server. Only tiles and search hits cross the network.

## Wire types

A survey of everything reachable from the alignment and reference payloads (30 November 2026)
found 64 types:

- Five are in `rgv-core` and already derive `serde`, with `try_from` validation.
- 59 are in `rgv-model` (48) and `rgv-hts` (11), and none of those derive it yet.
- About 54 of the 59 need only a derive behind the `wire` feature.

No type from noodles, rust-htslib or bigtools appears in a payload. The exceptions are handled
like this:

- **`AlignmentBatch`** is stored as shared column arrays (`Arc`) with integrity checks, optional
  zero-copy projections and composites, content-derived stable ids, and a hand-written
  `PartialEq` that ignores source positions. A derived encoding would ship whole backing storages
  for a projection, send ids that can be recomputed, and widen every aux integer to 8 bytes. It
  gets a hand-written wire form instead:
  - per-record lengths rather than cumulative offsets;
  - start positions sent as differences from the previous read;
  - byte arenas sent as raw bytes;
  - aux values in their natural widths;
  - the filtered-record spans and their completeness flag.

  Decoding rebuilds the storage, recomputes the stable ids, and must pass `validate()`; accessors
  `expect` a valid batch. The estimate is 45–55 bytes of fixed data per record for layout queries,
  against roughly 100 for a derive.
- **`AlignmentQuery.header`** is an `Arc` of a header that can hold 16,384 read groups, identical
  on every query. It is not sent: the client attaches the header it cached from
  `AlignmentOpened`.
- **`CoveragePyramidParameters` and `CoverageTile`** have validating constructors. They decode
  through those constructors (`try_from`), never around them.
- **`AlignmentError`** wraps `io::Error`, `rust_htslib` and `reqwest` errors, which can't be
  serialised. A separate wire error carries the kind, message, I/O kind and HTTP status. The
  client maps it back to the `AlignmentError` cases callers match on: `SourceChanged`,
  `UnknownContig`, cancellation, transfer budget, and so on.
- **`AlignmentOpenOptions`** isn't sent as a whole. `OpenAlignment` carries only the paths and the
  backend preference, and the server chooses its own thread count. Paths are sent as bytes,
  because Linux paths need not be UTF-8.
- **`AlignmentIndexOverview`** keeps 256 bins per contig. On an assembly with hundreds of
  thousands of scaffolds, that reaches tens of MB. Contigs without data are sent sparsely, and
  the 64 MiB frame limit is checked with a fragmented-assembly fixture.
- **`AlignmentSourceStamp`** hashes only the canonical path. A served stamp also hashes the host,
  so the same path on two servers can never be confused in a cache.

## Receipts and reconnection

`PositionedChunkReceipt` lets a resumed stream skip chunks the client already holds. Receipts can
hold an entry per record, so sending them back and forth would be heavy. Instead the server keeps
the receipts it issues in a per-connection store, and the client holds a small token: the
receipt's id plus the public facts the engine reads from it. `BeginStream { skip }` sends tokens.
If the server no longer has a token (after a reconnect, or when the store is full), it reports
which ones, and the stream treats those chunks as not held. That's correct, just less efficient.

The engine (`crates/rgv-engine/src/local_bam_source.rs`) reads exactly these from a receipt:

- `compressed_offset()` and `cram_slice_landmark()`, which together key it;
- `estimated_bytes()`, which counts against an 8 MiB receipt budget;
- `can_resume(target, options)`;
- `Clone`.

A token therefore carries:

- its id and the owner offset;
- the CRAM landmark;
- the decoded interval;
- the eligibility fingerprint;
- the three completeness flags.

That's enough to answer `can_resume` on the client without a round trip. Its `estimated_bytes` is
the token's own small size; the server's store enforces its own limit.

Receipts must never be serialised and replayed across server processes. Their `stream` number
comes from a process-wide counter, and consecutive ordinals of one stream are treated as a single
run the reader may seek across. After a server restart, numbers collide, and a replayed receipt
could make the server skip records the client doesn't hold. Tokens that the store doesn't
recognise are treated as not held, which avoids this.

When the `ssh` process exits unexpectedly:

1. The connection is marked lost, and the interface shows it on every affected track.
2. The client reconnects with backoff: 1 s, 2 s, 4 s, then every 30 s, plus a manual "Reconnect"
   action.
3. Handles are reopened by path. A changed stamp (size, modified time, inode) means the file
   changed, and its track reloads as though newly opened.
4. Requests that were in flight are sent again. Every request is a read with no side effects, so
   repeating one is safe. Streams restart using the tokens that are still valid.

## Accounting and limits

Served sources report through the existing `RemoteIoStats`: `requests` counts round trips and
`response_bytes` counts compressed wire bytes. `RemoteTransferBudget` therefore keeps its meaning
of "how much this operation may cost the network". A served-only breakdown adds server compute
time and bytes before compression, for diagnostics and the benchmark below.

The server enforces:

- frame size (64 MiB);
- open handles (256);
- the receipt store (64 MiB);
- one stream per handle at a time;
- and, through the existing local code, the same per-query limits as local reads.

## Security

- The server runs as the user, under that user's `ssh` login. It can read nothing the user
  couldn't already read with `cat` over the same `ssh`.
- It opens no network listener of its own. Its only input is its stdin, which only the user's
  `ssh` session can write to. Other users of a shared login node have nothing to connect to.
- It is read-only. It only writes its own optional log and cache under
  `~/.cache/rgv/serve/`. It never runs commands, follows requests to other hosts, or opens
  devices or non-regular files as data.
- Paths are canonicalised before use, and errors don't echo file contents.
- The frame decoder rejects oversized or malformed frames before allocating, and is fuzzed.

## Interface (phase 2)

- **File → Connect to server…**: choose or add a host (alias, user, port, server command), then
  connect. Hosts and server commands are remembered in settings, never passwords.
- **A server file browser** built on `ListDirectory`. It marks files RGV can open, flags missing
  indexes, and can pair a BAM with a FASTA.
- Recent remote files appear in **File → Open Recent**.
- Each connection shows a status indicator (connected or reconnecting, round-trip time,
  throughput) and the server's version.
- The command line accepts `rgv+ssh://` anywhere it accepts a path or URL:
  ```
  rgv-desktop --bam rgv+ssh://coultoa@login006/nemo/…/V2d1.bam \
              --reference rgv+ssh://coultoa@login006/nemo/…/ucsc.hg19.fasta --locus VHL
  ```
- Automation and MCP see served tracks like any other track. No new automation commands are
  needed beyond locations being accepted.

## Testing

- **Protocol:** encode and decode every message, check frame limits, and fuzz the frame decoder
  (`fuzz/`).
- **Differential parity:** extend the existing local/remote differential suite with a third leg,
  served. Queries, coverage tiles, and positioned streams (including resume, cancel and resume
  after a lost token) must give results identical to opening the same file locally, for BAM and
  CRAM.
- **Loopback transport:** an in-process transport (no `ssh`) with injected latency, bandwidth
  limits and connection drops, built like the HTTP latency harness in
  `crates/rgv-hts/src/remote.rs`. Most tests use this.
- **Real `ssh`:** a Linux CI job runs `sshd` in a container, connects through the real `ssh`
  client, and covers authentication failure, "command not found", version mismatch and
  reconnection.
- **Cancellation:** a cancelled request returns within one polling interval on the client and
  stops work on the server.

## Measurement plan

Measure before optimising, and publish the numbers in this ADR as it moves to accepted.

- **Data:**
  - a targeted-panel BAM (like the one that motivated this work);
  - a 30× whole-genome BAM;
  - the same genome as CRAM;
  - an Oxford Nanopore long-read BAM.
- **Networks:** round trips of 2, 30 and 100 ms; bandwidths of 1 Gbit/s and 50 Mbit/s.
- **Compared:**
  - served;
  - HTTP range reading of the same files;
  - local disk as the lower bound.
- **Metrics:**
  - time to open;
  - time until reads are shown for a new region;
  - time to coverage for 1 Mb and 50 Mb views;
  - round trips and wire bytes per action.

Targets:

- open in one round trip after connecting;
- a new region's reads in one round trip plus transfer;
- wide-view coverage using under 1% of the HTTP path's bytes on whole-genome data;
- no regression against HTTP reading in any scenario.

### First measurements (phase 1)

`cargo run --release -p rgv-served-bench` reads `benchmarks/data/mixed.bam` (two 3 Mb contigs,
282,017 reads) from local disk, by HTTP ranges, and served, at the same round-trip time. Each
scenario opens the file afresh, so no scenario reads another's cached bytes. Bandwidth is not
throttled; bytes are counted. Apple M4, 30 November 2026, 30 ms round trip:

| Scenario | HTTP: round trips, bytes, ms | Served: round trips, bytes, ms |
|---|---|---|
| Open | 4, 2.1 MB (the index), 149 | 1, under 1 KB, 84 (includes the handshake) |
| 10 kb of reads, layout detail | 1, 453 KB, 45 | 1, 7 KB, 46 |
| 10 kb of reads, full detail | 1, 513 KB, 40 | 1, 47 KB, 48 |
| 100 kb of reads, layout detail | 1, 677 KB, 60 | 1, 63 KB, 68 |
| Coverage of a whole 3 Mb contig | 3, 12.8 MB, 275 | 1, 104 B, 114 |
| 50 kb positioned stream, full detail | 1, 864 KB, 43 | 1, 1.1 MB, 47 |

What this shows:

- **Latency.** Every served operation costs one round trip, and opening a file costs no index
  download.
- **Bytes.** Layout-detail reads are 11–65 times smaller served, because the server drops what
  the view does not draw. Whole-contig coverage is about 100,000 times smaller.
- **Time.** On a fast link the times are close. On 50 Mbit/s the byte differences dominate:
  12.8 MB of coverage costs about two extra seconds over HTTP and nothing served.
- **One case is worse.** A full-detail positioned stream is 27% *larger* served than as BAM.
  Each streamed block is a separate frame compressed on its own, so zstd has no context from
  earlier blocks, and bases travel one byte each. The first open question below is now
  answered: encoding does matter for full-detail streams. The fixes, in order of expected gain,
  are compression with context across the frames of a stream, then packed bases.

**Resolved in phase 3:** each direction of a connection is now one continuous zstd stream,
flushed per batch of frames (`CompressedLink`, protocol version 2), instead of frames compressed
one by one. The same 50 kb full-detail stream then moved 223 KB, four times less than the
864 KB of BGZF the HTTP path reads, with the same timings elsewhere. Compressed bases at one
byte each turned out not to matter once zstd had context.

**Measured on a real cluster (30 November 2026).** A 52 GB whole-genome CRAM (about 47x, b37)
on a Rocky Linux 8 login node, read from macOS over `ssh`:

- Reads are cheap per request: 10 kb in 0.2–0.4 s, a 50 kb stream in 0.75 s.
- Coverage of a whole chromosome computed from reads took 302 s on one thread. Normal browsing
  did not trigger it, because whole-chromosome views use the index overview.
- Browsing cost was dominated by read volume. A 100 kb view first moved 63 MB in 20 s (287,000
  reads at about 220 bytes each), then 20 MB in 6 s (96,000 reads) once the scene was not
  over-wide; see "Zooming in" below. Over the network a read costs about 200 bytes, against
  about 50 in the CRAM, which stores bases against the reference.
- Lean reads (below) saved about 10% on this CRAM, whose tags are small. They save far more on
  CRAMs that keep recalibration qualities (`OQ`, `BI`, `BD`). A first measurement suggesting
  tags were 90% of the bytes was wrong: the tag-less query ran right after the full one on the
  same region, so the shared zstd stream compressed the second against the first.

**Lean reads and the read cap (phase 3).** For served sources, a full-detail request becomes
sequence detail with the tags RGV draws from (`SA`, `MC`, `MM`, `ML`, `MN`, `RG`, `HP`, `PS`,
`NM`, `MD`, `XS`, plus any a display mode names). The Properties panel fetches a selected read's
complete record from the server (`Request::AlignmentRecord`, by its position in the file).
Served queries and streams admit at most 150,000 reads, so wide views show coverage and a
"too dense" notice instead of loading every read; with downsampling on, the desktop otherwise
lifts its limit to ten million reads.

**Zooming in (open).** Twice, right after a 1 Mb view, a 20 kb view prepared 180 kb of reads
(nine times the view) instead of 60 kb (three times, the default margin). Fresh views prepared
three times. The cause is not yet known.

The first run also found a stream stall. With an initial credit of 8 items, a 50 kb stream took
four round trips. The initial credit is now 16 MiB in up to 1,024 items, and the stream takes
one.

## Phases

1. **Protocol and alignments.**
   - `rgv-remote-protocol`, `rgv-remote-client`, and `rgv-serve --stdio`.
   - Served alignment sources (queries, coverage tiles, positioned streams with credit and
     receipts) and the served reference.
   - `rgv+ssh://` on the command line and in sessions.
   - Loopback and real-`ssh` tests, the differential parity leg, and the first measurements.
   - The Linux release built against glibc 2.28, with `rgv-serve` in the tarball.

   Exit criteria: parity tests pass, and opening `V2d1.bam` from the cluster works end to end
   from a Mac.
2. **Interface.**
   - Connect dialog, server file browser, recent files, status indicator and reconnection in the
     interface.
   - `SSH_ASKPASS` prompts.
   - Documentation in the user guide ("Viewing data on a cluster").
3. **Tracks and refinements.**
   - Served annotation tracks (VCF, BigWig, TDF, BED and GFF, BigBed).
   - Read details on demand.
   - Bounded server-side prefetch of neighbouring regions and the next zoom level, at low thread
     priority.
   - Whatever the measurements show is worth doing next, for example columnar read encoding.

   **Phase 3 as built:**
   - **Served annotation tracks:** done, for every track kind, through the engine's track
     factory rather than the tile contract (see "Annotation tracks").
   - **Connection-wide compression:** done; it was what the measurements showed to be worth
     doing next (see "First measurements"). Columnar read encoding is not needed.
   - **Real-`ssh` test:** `crates/rgv-remote-client/tests/real_ssh.rs` and the CI job
     `served-over-ssh`, which starts an `sshd` on the runner. It also checks that a version
     mismatch, a missing `rgv-serve` and an unreachable host each fail promptly with a message.
   - **Read details on demand: not built.** The scene already asks for the payload each view
     needs (detail level, sequence and retained tags) through its payload contract, and with
     the compressed link a full-detail stream moves a quarter of the BAM's bytes. Fetching
     details read by read would mean a new engine contract for little measured gain.
   - **Server-side prefetch: not built.** The desktop already queries three times the visible
     width (the read-browsing buffer), so a pan normally lands on loaded data, and a server
     prefetching on its own would compete with real requests on a shared login node. Revisit
     only if measurements over a slow link show stalls when panning.

## Open questions

- **How much encoding helps.** Answered: with one compressed stream per direction, served reads
  are smaller than BGZF at every level of detail measured, so columnar packing is not needed.
- **Coverage caches on the server.** Coverage sidecars and the summary index are normally written
  next to local data. On a server they go under `~/.cache/rgv/serve/`, keyed by the source stamp,
  because project directories are often not writable or are shared. How large this may grow, and
  how it is pruned, is to be decided.
- **The default worker limit** on login nodes (4 threads), and whether to lower the server's
  scheduling priority (`nice`) by default.
