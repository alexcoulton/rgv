# ADR 0010: remote server (`rgv-serve`) for data on another machine

Status: proposed, 30 November 2026. Not implemented.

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

The server opens tracks with the same factory the engine uses (`open_tile_source` in
`crates/rgv-engine/src/track_engine.rs`, which becomes public for this) and serves the public
`TrackTileSource` contract. Its results "must depend only on the request", so the client's tile
cache keeps working unchanged.

| Request | Response |
|---|---|
| `OpenTrack { spec }` | `{ handle, channels, metadata }` |
| `TrackTile { handle, request }` | `TrackTile` |
| `AdjacentFeature { handle, contig, position, forward }` | `Option<FeatureRecord>` |
| `TrackSearch { handle, search }` | `Option<TrackTileSearchHits>` |
| `TrackDiagnostics { handle }` | `Option<TrackSourceDiagnostics>` |

BigWig and TDF zoom levels, and the name-search index of a large annotation file, are then read
or built on the server. Only tiles and search hits cross the network.

## Receipts and reconnection

`PositionedChunkReceipt` lets a resumed stream skip chunks the client already holds. Receipts can
hold an entry per record, so sending them back and forth would be heavy. Instead the server keeps
the receipts it issues in a per-connection store, and the client holds a small token: the
receipt's id plus the public facts the engine reads from it. `BeginStream { skip }` sends tokens.
If the server no longer has a token (after a reconnect, or when the store is full), it reports
which ones, and the stream treats those chunks as not held. That's correct, just less efficient.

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

## Open questions

- **How much encoding helps.** Do served reads (postcard plus zstd) come out smaller than the BGZF
  blocks they came from? If not by much, columnar packing of positions, CIGARs and bases moves
  into phase 1. Measure before deciding.
- **Coverage caches on the server.** Coverage sidecars and the summary index are normally written
  next to local data. On a server they go under `~/.cache/rgv/serve/`, keyed by the source stamp,
  because project directories are often not writable or are shared. How large this may grow, and
  how it is pruned, is to be decided.
- **The default worker limit** on login nodes (4 threads), and whether to lower the server's
  scheduling priority (`nice`) by default.
