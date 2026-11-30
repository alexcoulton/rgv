# Corpus validation

## Adaptive workspace layout

Build release binaries, launch `rgv-desktop` with authenticated local control rooted at the
repository, then run the focused geometry qualification:

```sh
cargo build --release -p rgv-desktop -p rgv-mcp
python3 benchmarks/validation/adaptive_layout_mcp_qualification.py \
  --mcp-binary target/release/rgv-mcp \
  --control-url http://127.0.0.1:60159 \
  --secret-file /tmp/rgv-adaptive-layout.secret \
  --control-root "$PWD"
```

The harness opens MF-12 and a mixed-cytoband project, drives the window/Properties/text-scale
matrix through the public MCP protocol, and mechanically compares every reported header, canvas,
scrollbar, row, and Properties edge. After every reflow it verifies retained selections, performs
reversible viewport pan/zoom, annotation-scrollbar and read-panel-scrollbar changes, activates each
panel, and resizes a read track. It captures a continuous resize at start/midpoint/end, bounds
settled resize queries, and verifies that logical `visible_workspace` PNGs are cropped to the
committed workspace. The reviewable Retina PNGs and path-free report are written to
`adaptive-layout-evidence/`.

On a Retina-only Mac, the standard-scale native run uses macOS low-resolution app mode around the
same release binary. Stage a temporary app, change only its launch metadata, start it on a separate
control port, and point the same harness at it:

```sh
qualification_stage="$(mktemp -d /tmp/rgv-adaptive-1x.XXXXXX)"
python3 packaging/stage_package.py \
  --platform macos --architecture arm64 --version 0.1.0 --build-number 1 \
  --binary target/release/rgv-desktop --mcp-binary target/release/rgv-mcp \
  --destination "$qualification_stage/stage"
plutil -replace NSHighResolutionCapable -bool NO \
  "$qualification_stage/stage/RGV.app/Contents/Info.plist"
plutil -replace CFBundleIdentifier -string org.rgv.viewer.lowresqualification \
  "$qualification_stage/stage/RGV.app/Contents/Info.plist"
open -n "$qualification_stage/stage/RGV.app" --args \
  --session "$PWD/benchmarks/data/manual-suite/projects/mf-12-workspaces.rgv.json" \
  --control-port 60160 \
  --control-secret-file /tmp/rgv-adaptive-layout.secret \
  --control-root "$PWD"
python3 benchmarks/validation/adaptive_layout_mcp_qualification.py \
  --mcp-binary target/release/rgv-mcp \
  --control-url http://127.0.0.1:60160 \
  --secret-file /tmp/rgv-adaptive-layout.secret \
  --control-root "$PWD" \
  --evidence-directory benchmarks/validation/adaptive-layout-evidence-standard-1x
```

The standard evidence report must contain `display_scale: 1.0`; captures that merely downscale a
Retina surface do not satisfy this gate.

## Real ONT / IGV parity

The state-matched parity gate uses the existing ONT demo BAM, never a generated BAM fixture. Build
the release desktop and MCP binaries, open IGV Desktop with its command port enabled, then run:

```sh
cargo build --release -p rgv-desktop -p rgv-mcp
python3 benchmarks/validation/ont_igv_parity_qualification.py
```

The script verifies the pinned BAM/BAI/FASTA/FAI hashes, launches an authenticated loopback-only
RGV control endpoint with a mode-0600 ephemeral secret, loads the GRCh38 subset genome bundle,
navigates both viewers to `chr6:1-630038`, and captures IGV through one activate-and-screenshot
AppleScript command. It asserts 1,755 primary-plus-supplementary records and exact depth 167 by
default, then 3,469 records and exact depth 603 with secondary alignments enabled. Its report also
records bases per pixel, filter/exclusion provenance, Regional insertion counts, assembly subset
identity, cytobands, gene-track readiness, image hashes, and native window bounds.

`--skip-igv` runs the structured RGV half for headless diagnosis, but it does not satisfy the final
visual parity gate.

`rgv-validation-runner` hashes every alignment, index, and optional reference before opening it
through the production HTS path. Each named locus declares minimum record counts and semantic
features that must survive normalization. Reports contain timings and counts, never read names,
sequences, tags, paths, or credentials.

The deterministic development corpus can be generated and checked with:

```sh
cargo run --release -p rgv-alignment-bench -- generate
cargo run --release -p rgv-alignment-bench -- generate-variants
cargo run --release -p rgv-validation-runner -- \
  benchmarks/validation/synthetic-corpus.json \
  --output benchmarks/results/validation-synthetic-latest.json
```

## Complete manual fixture suite

The focused suite under `benchmarks/data/manual-suite` is the preferred starting point for broad
desktop testing. It maps every advertised desktop capability and supported format to a named
project or operational scenario, with exact truth and deliberate failures:

```sh
cargo run --release -p rgv-validation-runner --bin rgv-manual-fixtures -- generate
cargo run --release -p rgv-validation-runner --bin rgv-manual-fixture-check -- \
  verify --require-complete
cargo run --release -p rgv-validation-runner --bin rgv-manual-fixtures -- qualify
cargo run --release -p rgv-validation-runner --bin rgv-manual-fixtures -- list
```

The generated index is [`manual-suite/README.md`](manual-suite/README.md). `qualify` performs two
disposable generations and proves identical declared hashes, tamper/stale/missing rejection,
portable relocation, exact production-reader semantics, and the size budget. The deliberate CRAM
wrong-reference test prints an htslib MD5 mismatch while the verifier succeeds.

For the controlled remote matrix, build the validation binaries together and run:

```sh
cargo build --release -p rgv-validation-runner --bins
target/release/rgv-fixture-server-check --suite benchmarks/data/manual-suite
```

Fixture-ready means the data and workflows are ready for a person to test. It does not mean the
manual cards, representative real-data matrix, platform checks, or release qualification have
passed.

The checked-in synthetic manifest also pins `variants.bam`, its BAI, and the matching FASTA. Its
`chrVariants:13991-15120` truth locus requires all three Ultima records to survive indexed file
decoding with usable flow-indel evidence: directional `tp` insertion Q40, read-group-`mc` deletion
Q0, and `t0` single-base deletion Q35. The alignment-benchmark tests additionally assert those
three exact evidence sources through the production normalized query path.

For the first broad desktop pass, generate or verify the two handoff workspaces and open them
separately:

```sh
cargo run --release -p rgv-validation-runner --bin rgv-demo-corpus
target/release/rgv-desktop --session benchmarks/data/demo-tracks/rgv-demo-project.json
target/release/rgv-desktop \
  --session benchmarks/data/demo-tracks/rgv-alignment-review-project.json
```

The generator writes a SHA-256 manifest, reopens the portable project and its alignment/reference,
opens both named TDF channels, and requires non-empty production-engine queries from all 19
auxiliary tracks. It also reopens the four-panel alignment project, verifies its six-item Review
queue, and requires proper pairs, 10,000 junctions, long/supplementary/modified-base/SMRT/SBX
evidence, and the 70,000-operation CIGAR to survive the production HTS query path. These projects
give manual testing common starting points; they do not replace the private representative-
technology matrix.

The focused native smoke batch proves that the desktop restores and settles that exact project,
exports its track inventory, renders a visible-workspace SVG, and exits:

```sh
target/release/rgv-desktop \
  --session benchmarks/data/demo-tracks/rgv-demo-project.json \
  --batch benchmarks/validation/demo-workspace-smoke.json \
  --automation-report benchmarks/results/demo-workspace-smoke-report.json

target/release/rgv-desktop \
  --session benchmarks/data/demo-tracks/rgv-alignment-review-project.json \
  --batch benchmarks/validation/alignment-review-workspace-smoke.json \
  --automation-report benchmarks/results/alignment-review-workspace-smoke-report.json
```

The repository also contains a deterministic four-controller desktop acceptance session. Three
entries open the generated mixed BAM with different settings; the fourth intentionally references a
missing BAM so failure isolation is visible and repeatable:

```sh
cargo run --release -p rgv-desktop -- \
  --session benchmarks/validation/four-track-session-v2.json
```

The session fixture is schema-validated in the core test suite. Manual acceptance must confirm that
the three healthy tracks remain queryable, reorderable, inspectable, and independently configurable
while the failed track reports its own error.

Session evolution has one checked-in fixture for every released boundary:

- `session-v1.json` proves deterministic version-1 migration and track-ID collision avoidance;
- `four-track-session-v2.json` proves version-2 multi-track migration;
- `multi-panel-four-track-session-v3.json` proves the current version-3 representation; and
- `future-session-v99.json` proves that unknown future schemas are rejected safely.

Core tests also relocate a complete project directory and verify project-relative source
resolution, replace a project repeatedly through the atomic writer, and prove that a failed save
leaves the previous complete document readable.

Phase 7 has a checked-in native automation smoke batch. It opens the generated mixed BAM, creates
two panels, applies grouping and centre-base sorting, waits for the exact completed generations,
writes deterministic SVG and structured outputs, saves a project, writes an atomic result report,
and exits:

```sh
cargo run --release -p rgv-desktop -- \
  --batch benchmarks/validation/automation-smoke.json \
  --automation-report benchmarks/results/automation-smoke-report.json

cargo run --release -p rgv-validation-runner \
  --bin rgv-automation-qualification -- \
  benchmarks/validation/automation-smoke-qualification.json \
  benchmarks/results/automation-smoke-report.json \
  --output benchmarks/results/automation-smoke-verification.json
```

Run it twice and compare both `benchmarks/results/automation-smoke.svg` and
`benchmarks/results/automation-full-panel.svg` byte-for-byte. The reviewed hashes from the current
release build are, respectively,
`ea837d45815dba8ed16e73f3ed65f536c6010a9b9fcb76e534703033ec4d54f9` and
`027ecb709c3432fc93db082ffe00154c797cf976054ab3bf7cfcc6e5e57574df`. The batch schema itself is
parsed by the core test suite. The report must contain nineteen ordered successful command results;
the alignment, pileup, modification, junction, and selected-evidence exports must be present; the
track-name TSV must name stable track 1; and the saved project must restore both panels and the
grouping/sort settings.

The qualification command proves those requirements mechanically. It matches all nineteen report
entries to the checked-in batch by index and command identity, requires every generated file to be
present and non-empty, verifies the two reviewed SHA-256 values, checks schema-v3 panel/track and
group/sort state, recomputes frame summaries from the raw samples, enforces the declared native
frame and GPU bounds, and writes a path-free artifact-digest and telemetry record. It fails on a
changed reviewed artifact, a mismatched/failed/skipped command, missing output, invalid project
identity, inconsistent telemetry, dropped samples, truncated frames, or a breached frame budget.

Schema-v3 multi-panel acceptance uses the same four controllers across two ordered loci and starts
with the second panel active:

```sh
cargo run --release -p rgv-desktop -- \
  --session benchmarks/validation/multi-panel-four-track-session-v3.json
```

Confirm that `chr1:900001-920000` appears on the left, `chr2:1-200000` appears on the right, the
right panel is active, all three healthy tracks query both panels, and the fourth track's expected
failure remains local. Save and reopen the session, then verify that panel IDs, order, loci, active
panel, track order, and track settings are unchanged.

The private release manifest uses the same schema and must be invoked with
`--require-complete-matrix`. That gate requires Illumina paired-end, ONT, PacBio HiFi, PacBio CLR,
PacBio SMRT kinetics, RNA-seq, amplicon, bisulfite, tagged single-cell, high-depth, SV-heavy, SBX,
Ultima, and reference-dependent CRAM categories. Labels alone do not satisfy the gate. The named
datasets must declare the applicable paired, long-read, modified-base, spliced,
bisulfite-context, valid kinetic-array, cell-barcode/UMI, supplementary, SBX, and Ultima
expectations, which are then checked against normalized records. Amplicon and high-depth rows have
explicit minimum-record thresholds; reference-dependent CRAM must name a `.cram` source and pinned
reference. Restricted source data stays outside the repository; the manifest pins its SHA-256 and
is retained with the release qualification record.

The deterministic local/remote format and failure matrix is complementary to that private corpus.
Its current evidence is archived in
[`benchmarks/results/BACKEND_QUALIFICATION.md`](../results/BACKEND_QUALIFICATION.md).
Passing the controlled matrix does not satisfy `--require-complete-matrix` or replace broad manual
review of the private real-world data.

The user-led release pass follows
[`MANUAL_QUALIFICATION.md`](MANUAL_QUALIFICATION.md). It begins with ordinary navigation and visual
review, then covers alignment evidence, multiple tracks/loci, variants and auxiliary tracks,
projects/recovery, exports/automation, accessibility, remote failures, platforms, and soak. Its
finding template deliberately excludes private sequence, read names, credentials, and signed URLs.
