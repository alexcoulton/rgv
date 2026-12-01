# RGV IGV-Parity Task Plan

Status: **Active** (created 1 December 2026, from source-level comparison of RGV `9fbc8e3` against IGV Desktop).

This is a sequential, one-task-at-a-time worklist for closing meaningful feature gaps between RGV and IGV Desktop without regressing RGV's architectural advantages (GPU rendering, bounded memory, exact summaries independent of downsampling, stable read stacking, `rgv-serve`, `rgv-snapshot`, `rgv-mcp`, Undo/Redo, and themes).

**Conventions:**
- Rough task sizes: **S** (≤1 day), **M** (2–4 days), **L** (1–2 weeks).
- Each task is self-contained and ends with targeted unit/integration tests, `cargo test --workspace`, and `cargo clippy --workspace --all-targets`.
- Where a task adds persisted state to `SessionDocument` / `TrackConfig` / `SessionFilters`, keep backwards-compatible `#[serde(default)]` fields or follow the schema migration policy in [`docs/SESSION_COMPATIBILITY.md`](SESSION_COMPATIBILITY.md).

---

## Progress Tracker

- [x] **Phase 1 — Quick Wiring & Desktop Polish** (`T1.1` – `T1.6`)
- [x] **Phase 2 — VCF / BCF On-Track Cohort & Genotype Parity** (`T2.1` – `T2.4`)
- [ ] **Phase 3 — Alignment Track Parity** (`T3.1` – `T3.6`)
- [ ] **Phase 4 — Annotation, Quantitative, Interaction & Copy-Number Parity** (`T4.1` – `T4.6`)
- [ ] **Phase 5 — Whole-Genome View, Navigation & Ecosystem Compatibility** (`T5.1` – `T5.7`)
- [ ] **Phase 6 — Track Hubs, Hosted Catalogues & Cloud Auth** (`T6.1` – `T6.3`)
- [ ] **Phase 7 — Optional / Specialist Formats, Views & Utilities** (`T7.1` – `T7.6`)

---

## Phase 1 — Quick Wiring & Desktop Polish

High-leverage fixes where most or all of the backend already exists in RGV.

### [x] T1.1 — Wire `.sam`, unindexed `.bam`, and `.fa.gz` into desktop open & drag-and-drop (**S**)
- **Why:** `ProductionAlignmentSource::open` already decodes local plain-text `.sam` and `open_in_memory` supports unindexed `.bam` (`crates/rgv-hts/src/remote_alignment.rs`), and `FastaReference` supports bgzipped FASTA (`.fa.gz`), yet desktop dialogs and source classification omit them.
- **Changes:**
  - `crates/rgv-core/src/source.rs`: add `GenomicSourceFormat::Sam` (or classify `"sam"` under alignment) and mark `Fasta` as `supports_gzip() == true` for `.fa.gz` / `.fasta.gz` / `.fna.gz`.
  - `apps/rgv-desktop/src/ui/frame/apply_requests.rs`: add `"sam"` to the Alignment file filter (`&["bam", "cram", "sam"]`) and `"gz"` to the Reference filter.
  - `crates/rgv-hts/src/remote_alignment.rs` (or desktop open path): when opening a local `.bam` fails specifically because no `.bai`/`.csi` index is found, automatically fall back to `open_in_memory` if within `MAX_IN_MEMORY_ALIGNMENT_BYTES` (with a clear status notice; if over cap, tell the user to run `samtools index`).
- **Done when:** `.sam`, small unindexed `.bam`, and `.fa.gz` open via File menu, drag-and-drop, and `--bam`/`--reference`, with unit tests covering classification and fallback.

### [x] T1.2 — Expose interactive SVG export in desktop File & track menus (**S**)
- **Why:** RGV already generates semantic SVG in `crates/rgv-render/src/semantic_export.rs`, `apps/rgv-snapshot`, automation, and the Sashimi inspector, but `File` menu only offers `Export PNG…`.
- **Changes:**
  - `apps/rgv-desktop/src/ui/menu.rs`: add `UiCommand::ExportSvg` and register `"Export SVG image"` in `SEARCHABLE_COMMANDS`.
  - `apps/rgv-desktop/src/ui/frame/menus.rs` & `apply_requests.rs`: add `File → Export SVG…` wired to the existing semantic SVG exporter, plus per-track `Save PNG…` / `Save SVG…` in the track gutter menu.
- **Done when:** Desktop File menu and command palette export valid SVG matching the settled view; automated desktop action test verifies SVG write.

### [x] T1.3 — Expose 2bit soft-masking toggle in reference settings (**S**)
- **Why:** `FastaOpenOptions::two_bit_soft_masking` exists in `crates/rgv-hts/src/reference.rs` (default `false`) but cannot be toggled by the user.
- **Changes:**
  - `crates/rgv-core/src/session.rs` (or reference settings): persist `show_soft_masking: bool` (default `false`), pass it into `FastaOpenOptions::two_bit_soft_masking`, and render lowercase bases distinctly (muted or lowercase glyph) in reference layout when enabled.
  - `apps/rgv-desktop/src/ui/track_settings.rs`: add checkbox in reference track settings.
- **Done when:** Soft-masked `.2bit` fixture renders masked vs. unmasked bases accurately when toggled, and persists across session save/load.

### [x] T1.4 — Honour `chromosomeOrder` from IGV genome JSON (**S**)
- **Why:** `crates/rgv-core/src/igv_genome.rs` already parses `chromosomeOrder`, but `docs/FORMAT_SUPPORT.md` notes it is unused when populating the contig dropdown / assembly dictionary.
- **Changes:**
  - `crates/rgv-hts/src/igv_genome.rs` & `apps/rgv-desktop/src/workspace/genomes.rs`: sort/prioritize `chromosomeOrder` contigs first in the assembly's presentation order (preserving exact dictionary contig IDs for I/O).
- **Done when:** Loading a genome JSON with `chromosomeOrder` displays contigs in that order in the contig selector and Genomes menu.

### [x] T1.5 — Add `File → New Session`, `Reload Session`, and `Load Session from URL…` (**S**)
- **Why:** Everyday IGV session workflow items currently absent from `apps/rgv-desktop/src/ui/frame/menus.rs`.
- **Changes:**
  - Wire `New Session` (with dirty-state confirmation), `Reload Session` (re-reads `current_session_path`), and `Load Session from URL…` (bounded fetch of RGV JSON or IGV XML via `read_remote_object_bounded`).
- **Done when:** All three commands work from the File menu and command palette, respecting unsaved-changes checks.

### [x] T1.6 — Sync user-facing docs with implemented reality (**S**)
- **Why:** `docs/FORMAT_SUPPORT.md` (11 Nov) and `docs/FEATURES.md` lag behind recent features (remote tabix, remote bgzip FASTA, SAM, dark/colour-blind themes, Undo/Redo, `rgv-snapshot`, `rgv-serve`, read search, split-read view).
- **Changes:** Update `docs/FORMAT_SUPPORT.md` and `docs/FEATURES.md` to reflect verified code state.
- **Done when:** No documented capability contradicts the source code.

---

## Phase 2 — VCF / BCF On-Track Cohort & Genotype Parity

The single largest everyday visualization gap relative to IGV Desktop (`org.igv.variant.VariantTrack`).

### [x] T2.1 — On-track VCF genotype matrix (`Show Genotypes`) & display modes (**L**)
- **Why:** RGV decodes and filters genotypes and displays them in the Variant Inspector, but does not render the per-sample genotype rows directly below the variant site band as IGV does.
- **Changes:**
  - `crates/rgv-core/src/track.rs`: extend `VariantTrackSettings` (with `#[serde(default)]`) with `display_mode: FeatureDisplayMode` (Collapsed / Squished / Expanded), `show_genotypes: bool`, `genotype_row_height: f32`, `site_band_height: f32`.
  - `crates/rgv-layout/src/track_layout.rs`: extend `layout_variants` to emit:
    1. Variant site band at top (packed rows when overlapping in Expanded/Squished).
    2. Scrollable per-sample genotype rows below (hom-ref, het, hom-alt, no-call, phased indicator), respecting `sample_subset` and bounded row caps.
  - `apps/rgv-desktop/src/display/auxiliary.rs` & `ui/track_settings.rs`: render sample-name sub-labels in the track gutter (aligned to genotype rows), support hover/click picking on individual `(variant, sample)` cells, and expose `Show genotypes` + display mode controls.
- **Done when:** Multi-sample VCF/BCF renders variant calls + per-sample genotype rows in Collapsed/Squished/Expanded modes, clicking a cell selects that variant and focuses that sample in the inspector, and session round-trip preserves settings.

### [x] T2.2 — Variant site colouring by Allele Frequency / Fraction & arbitrary `INFO` field (**M**)
- **Why:** IGV's `VariantTrackMenuHelper` lets users colour the variant band by Allele Frequency (bars or colour scale), Allele Fraction, or any VCF `INFO` field (categorical up to 500 values or continuous scale).
- **Changes:**
  - `crates/rgv-core/src/track.rs`: extend `VariantColorMode` with `AlleleFrequency { bars: bool }`, `AlleleFraction { bars: bool }`, and `InfoField { key: String }`, plus optional colour scale bounds.
  - `crates/rgv-layout/src/track_layout.rs`: render stacked ref/alt AF bars or continuous/categorical colours using decoded `INFO` values.
  - `apps/rgv-desktop/src/ui/track_settings.rs`: add site-colouring selector populated dynamically from the VCF header's `INFO` schema, plus legend display.
- **Done when:** Multi-allele and annotated VCF fixtures colour accurately by AF, allele fraction, numeric INFO, and categorical INFO.

### [x] T2.3 — Genotype row colouring by `FORMAT` field & Methylation Rate (`MR`/`GB`) (**M**)
- **Why:** IGV supports colouring sample genotype cells by Genotype, Methylation Rate (when `MR` and `GB` FORMAT lines exist), or any VCF `FORMAT` field (with a dedicated copy-number scale for `CN`).
- **Changes:**
  - `crates/rgv-core/src/track.rs`: add `VariantGenotypeColorMode` (`Genotype`, `MethylationRate`, `FormatField { key: String }`).
  - `crates/rgv-layout/src/track_layout.rs`: evaluate per-sample `FORMAT` values into continuous/categorical colours (using copy-number red/white/blue neutral-at-2 defaults for `CN`, and 0–100% red/blue scale for `MR` gated by `GB`).
  - `apps/rgv-desktop/src/ui/track_settings.rs`: expose genotype colouring dropdown dynamically from VCF header `FORMAT` lines.
- **Done when:** VCFs with `DP`, `GQ`, `CN`, and `MR`/`GB` render distinct per-sample colour scales in the genotype matrix and inspector.

### [x] T2.4 — On-track VCF sample sorting, grouping & filtering (**M**)
- **Why:** IGV allows sorting VCF sample rows at a clicked variant by Genotype, Sample Name, Depth (`DP`), or Quality (`GQ`), and sorting/grouping/filtering by Sample Attributes.
- **Changes:**
  - `crates/rgv-core/src/track.rs`: add `VariantSampleSort` (FileOrder, SampleName, GenotypeAtLocus, DepthAtLocus, QualityAtLocus, SampleAttribute) + direction + anchor variant position.
  - `crates/rgv-layout/src/track_layout.rs` & `apps/rgv-desktop/`: apply deterministic sample row order (sharing sample-attribute lookup with RGV's Sample Metadata table) and expose sort actions in the variant right-click menu.
- **Done when:** Right-clicking a variant sorts on-track genotype rows by genotype/DP/GQ/name/attribute and persists in the session.

---

## Phase 3 — Alignment Track Parity

Closes the remaining alignment visualization, grouping/sorting, linking, and specialist-assay gaps against `org.igv.alignment`.

### [ ] T3.1 — Quick consensus mode, MAPQ alignment shading, duplicate texturing & `Full` mode (**M**)
- **Why:** Frequently used IGV alignment review toggles missing in `SessionFilters`.
- **Changes:**
  - `crates/rgv-core/src/session.rs`: add `quick_consensus_mode: bool`, `shade_alignments_by_mapq: AlignmentMapqShading` (`None`, `High`, `Low`), `duplicate_display: DuplicateDisplayMode` (`Filter`, `Show`, `Texture`), `single_alignment_per_row: bool`, `flag_zero_mapq: bool`, `flag_unmapped_pairs: bool`.
  - `crates/rgv-alignment-scene/` & `crates/rgv-render/`: suppress read mismatches below `minimum_allele_fraction` when `quick_consensus_mode` is on; modulate alpha by MAPQ; draw diagonal stripe/outline for textured duplicates and MAPQ=0 reads; assign 1 read per row in `Full` mode.
  - `apps/rgv-desktop/src/ui/alignment_settings.rs` & context menu: wire controls.
- **Done when:** All six options render accurately in headless GPU/CPU scene tests and persist in sessions.

### [ ] T3.2 — Missing IGV alignment colour/group/sort keys & clipboard shortcuts (**M**)
- **Why:** IGV supports several standard SAM/PacBio keys not yet in `AlignmentColorMode` / `AlignmentGroupMode` / `AlignmentSortMode`, plus direct context-menu copy of clipped/inserted bases.
- **Changes:**
  - `crates/rgv-core/src/session.rs` & `crates/rgv-model/`:
    - Extract `@RG` `SM` (Sample) and `LB` (Library) lookup from header metadata, and PacBio `Movie` / `ZMW` parsing from `QNAME`.
    - Add Colour modes: `YcTag` (SAM `YC` RGB colour), `Sample`, `Library`, `Movie`, `Zmw`, `ReadOrder`, `Split`, `ReadName` (capped at ≤1,000 loaded reads like IGV).
    - Add Group modes: `Sample`, `Library`, `Movie`, `Zmw`, `Phase` (`HP` + `PS` block), `MappingQuality`, `Selected`, `Duplicate`, `ReferenceConcordance`.
    - Add Sort mode: `Sample`.
  - `apps/rgv-desktop/src/app/alignment_context.rs`: add `Copy left-clipped sequence`, `Copy right-clipped sequence`, and `Copy insert sequence` when right-clicking a clipped read or insertion.
- **Done when:** Each new mode is covered by layout/packing tests and reachable from settings and the read context menu.

### [ ] T3.3 — Interactive paired-end insert-size percentile settings (**S**)
- **Why:** IGV's `InsertSizeSettingsDialog` lets users choose auto-computed percentiles (e.g., 0.5% / 99.5%) or fixed bp bounds for insert-size colouring.
- **Changes:**
  - `crates/rgv-core/src/session.rs`: add `infer_template_length_bounds: bool`, `minimum_template_length_percentile: f32`, `maximum_template_length_percentile: f32`.
  - `crates/rgv-model/src/pair.rs` & `apps/rgv-desktop/src/ui/alignment_settings.rs`: compute bounds from `PairSummary` percentiles when enabled and expose the controls cleanly.
- **Done when:** Auto-percentile and manual bounds switch deterministically and update unexpected-pair / template-length colouring immediately.

### [ ] T3.4 — Same-row alignment linking (`READNAME` supplementary & arbitrary tag / 10x `BX`/`MI`) (**L**)
- **Why:** Essential for long-read split alignments and 10x Genomics / linked-read inspection; currently RGV links paired mates on one row (`view_as_pairs`) but not supplementary segments or arbitrary tags.
- **Changes:**
  - `crates/rgv-core/src/session.rs`: add `link_reads_by: Option<AlignmentLinkMode>` (`SupplementaryByReadName`, `Tag([u8; 2])`).
  - `crates/rgv-alignment-scene/` (row oracle & semantic page): group linked segments in the current interval onto one row with thin horizontal connectors (reusing pair-connector geometry), plus optional `Group by linked` mode.
  - `apps/rgv-desktop/src/app/alignment_context.rs`: add `Link supplementary alignments` and `Link by tag…` (with quick `BX`/`MI` presets).
- **Done when:** Multi-segment supplementary reads and `BX`-tagged reads pack onto shared rows with connectors, hit-testing resolves the specific segment under the cursor, and unlinking restores normal packing.

### [ ] T3.5 — Fiber-seq molecular annotations (`Ma`/`Aq` and legacy `ns`/`nl`/`as`/`al`/`aq`) (**M**)
- **Why:** IGV recently added first-class Fiber-seq rendering (`org.igv.alignment.fiberseq.FiberseqRenderer`), grouping, and sorting for nucleosomes, MSPs, and FIRE elements.
- **Changes:**
  - `crates/rgv-model/`: add `fiberseq.rs` decoding `Ma`/`Aq` and legacy `ns`/`nl`/`as`/`al`/`aq` tags into molecular-order nucleosome and MSP/FIRE intervals mapped across CIGAR blocks and gaps.
  - `crates/rgv-core/src/session.rs`, `rgv-alignment-scene`, `rgv-render`: add `AlignmentColorMode::MolecularAnnotation`, `AlignmentGroupMode::MolecularAnnotation`, `AlignmentSortMode::MolecularAnnotation`, gap-aware interval rendering with FIRE alpha ramp, and inspector breakdown.
- **Done when:** Synthetic Fiber-seq BAM fixture (both `Ma`/`Aq` and legacy tags, forward and reverse strand, with deletions) matches IGV's coordinate mapping and grouping/sorting semantics.

### [ ] T3.6 — NOMe-seq bisulfite mode & coverage bar enhancements (**M**)
- **Why:** IGV supports NOMe-seq (`GCH` accessibility + `HCG` endogenous methylation simultaneously) and stacked bisulfite/strand-specific/log-scale bars in `CoverageTrack`.
- **Changes:**
  - `crates/rgv-model/src/bisulfite.rs` & `crates/rgv-core/src/session.rs`: add `BisulfiteContext::NomeSeq` (dual GCH/HCG classification) and `CoverageScaleTransform::Log10`, plus optional bisulfite-methylation and strand-split coverage bar modes.
  - `crates/rgv-alignment-scene/` & `crates/rgv-render/`: render bisulfite methylated/unmethylated stacks and log-scaled coverage heights.
- **Done when:** NOMe-seq fixture classifies GCH and HCG independently on both strands and coverage log/bisulfite modes pass rendering tests.

---

## Phase 4 — Annotation, Quantitative, Interaction & Copy-Number Parity

### [ ] T4.1 — Feature / annotation track controls & BED export (**M**)
- **Why:** IGV exposes strand grouping, label attribute choice, custom track/strand colours, exon sequence copy, visibility window, and in-view BED export on feature tracks.
- **Changes:**
  - `crates/rgv-core/src/track.rs`: extend `FeatureTrackSettings` with `group_by_strand: bool`, `show_labels: bool`, `label_attribute: Option<String>`, `color: Option<[u8; 4]>`, `negative_strand_color: Option<[u8; 4]>`, `visibility_window_bp: Option<u64>`.
  - `crates/rgv-layout/src/track_layout.rs`: support strand-split packing, custom label attribute lookup, custom colours, and visibility-window gating.
  - `apps/rgv-desktop/`: add `Copy feature/exon reference sequence` and `Export visible features (BED)…` to feature track menus.
- **Done when:** BED/GFF3/GTF tracks group by strand, label by chosen attribute (e.g. `gene_id` / `Name`), export valid BED for the current view, and copy strand-aware reference sequence.

### [ ] T4.2 — Parse UCSC / IGV `track` header lines (**M**)
- **Why:** BED, bedGraph, WIG, and GFF files commonly embed `track name=... color=... altColor=... graphType=... viewLimits=... autoScale=... windowingFunction=...` directives that RGV currently skips.
- **Changes:**
  - `crates/rgv-hts/src/tracks/`: parse `track ` header lines into a typed `TrackHeaderHints` struct returned on open.
  - `apps/rgv-desktop/src/workspace/tracks.rs`: apply parsed defaults when creating a new `TrackConfig` (never overwriting explicit user edits saved in a session).
- **Done when:** Opening a BED/bedGraph/WIG with a UCSC `track` line automatically adopts its name, colours, scale range, autoscale, and graph type.

### [ ] T4.3 — Quantitative track polish: Median/Percentile windowing, Heatmap colour stops & `DynSeq` (**M**)
- **Why:** IGV supports Median & 2/10/90/98th percentile windowing, multi-stop heatmap scales, and `DynSeq` (sequence-logo bases scaled by BigWig value).
- **Changes:**
  - `crates/rgv-core/src/track.rs`: add `Median`, `Percentile2`, `Percentile10`, `Percentile90`, `Percentile98` to `QuantitativeWindowFunction`; add `DynSeq` to `QuantitativeDisplayMode`; add optional 3-stop heatmap scale (`min_color`, `mid_color`, `max_color`, `mid_value`).
  - `crates/rgv-layout/src/track_layout.rs` & `rgv-render`: implement exact per-bin quantile aggregation and reference-coupled `DynSeq` letter scaling (positive upward, negative inverted).
- **Done when:** Quantile windowing matches reference calculations on synthetic signals and `DynSeq` renders scaled reference bases accurately at base resolution.

### [ ] T4.4 — Interaction track polish (Proportional arcs, endpoint filter, direction, blocks+arcs) (**S/M**)
- **Why:** IGV's `InteractionTrack` supports Nested vs. Proportional arcs, `All` / `One End` / `Both Ends` filtering, `UP`/`DOWN` direction, and showing anchor blocks simultaneously with arcs.
- **Changes:**
  - `crates/rgv-core/src/track.rs`: extend `InteractionTrackSettings` with `arc_style: Nested | Proportional`, `endpoint_filter: All | OneEndInView | BothEndsInView`, `arc_direction: Up | Down`, `show_blocks: bool`.
  - `crates/rgv-layout/src/track_layout.rs` & `apps/rgv-desktop/src/ui/track_settings.rs`: implement layout variants (and smooth arc geometry) and wire UI controls.
- **Done when:** BEDPE and UCSC `interact` fixtures render all four options cleanly and persist in sessions.

### [ ] T4.5 — Copy-number `CNFreq` cohort frequency summary track (**M**)
- **Why:** IGV pairs `SegTrack` with `CNFreqTrack` showing the fraction of samples amplified/deleted across the cohort at every locus.
- **Changes:**
  - `crates/rgv-layout/src/track_layout.rs` & `crates/rgv-core/src/track.rs`: add `show_frequency_summary: bool`, `amplification_threshold: f32`, `deletion_threshold: f32` to `CopyNumberTrackSettings`, and render a synchronized red/blue cohort-frequency histogram above the SEG heatmap.
- **Done when:** Multi-sample SEG files show accurate per-interval amplification and deletion fractions matching IGV's `FreqData` computation.

### [ ] T4.6 — Enable remote HTTP/S loading for remaining text track formats (**S/M**)
- **Why:** `bedGraph`, `WIG`, `BEDPE`, `interact`, `SEG`, `MAF`, and `GWAS` currently have `supports_remote() == false` in `crates/rgv-core/src/source.rs`.
- **Changes:**
  - Route HTTP/S URLs for these formats through the same bounded download cache (`read_remote_object_bounded`, 256 MiB cap) already used by `TextFeatureSource`, plus remote tabix where a `.tbi`/`.csi` is present.
- **Done when:** All advertised RGV track formats open from `File → Open URL…` with proper credential redaction and transfer budgets.

---

## Phase 5 — Whole-Genome View, Navigation & Ecosystem Compatibility

### [ ] T5.1 — Whole-genome (`All`) cross-chromosome view (**L**)
- **Why:** Essential for SEG/CBS, GWAS Manhattan plots, cancer MAF cohorts, and genome-wide BigWig/TDF scans; also eliminates the biggest approximation when importing IGV sessions at `locus="All"`.
- **Changes:**
  - `crates/rgv-core/`: introduce a `WholeGenomeProjection` mapping ordered main chromosomes (respecting `chromosomeOrder` or canonical chromosome filtering) into a continuous virtual coordinate space with chromosome boundaries and clickable chromosome headers.
  - `crates/rgv-hts/` & `crates/rgv-layout/`: add genome-wide summary queries for SEG, GWAS, MAF, BigWig/TDF (coarsest zoom level), and alignment index overview (`AlignmentIndexOverview`).
  - `apps/rgv-desktop/`: add `"All"` entry at the top of the contig selector; clicking a chromosome in `All` view zooms straight to that chromosome.
- **Done when:** Selecting `All` renders multi-chromosome SEG, GWAS, MAF, BigWig/TDF, and alignment overview side-by-side with labelled chromosome boundaries and click-to-zoom.

### [ ] T5.2 — Inline colour-coded Sample Attribute panel alongside tracks (**M**)
- **Why:** RGV has a strong Sample Metadata dialog, whereas IGV also displays compact colour-coded attribute columns directly beside tracks/samples (`AttributePanel`) for instant visual grouping.
- **Changes:**
  - `apps/rgv-desktop/src/ui/`: add an optional toggleable `View → Show attribute strip` column between track/sample names and the genomic canvas, painting categorical/numeric swatches for selected metadata columns with hover tooltips and click-to-sort/group.
- **Done when:** Importing a sample-info TSV displays inline colour swatches next to matching tracks and VCF/SEG sample rows, and clicking a column header sorts tracks/samples by that attribute.

### [ ] T5.3 — Persistent Gene Lists (`.gmt` / `.grp`) & multi-locus launch (**M**)
- **Why:** IGV's `Regions → Gene Lists…` lets researchers maintain reusable gene/locus sets (e.g. cancer panels, pathway lists) and open them as a multi-panel split view in one click.
- **Changes:**
  - `crates/rgv-core/`: add `.gmt` and `.grp` parsers and persistent user gene-list store.
  - `apps/rgv-desktop/src/ui/workspace_dialogs.rs` & `menus.rs`: add `Regions → Gene lists…` dialog with import, edit, and "Open in split view" (respecting panel capacity with explicit pagination/choice when a list exceeds the 16-panel limit).
- **Done when:** Importing a `.gmt` file resolves genes against built-in/loaded annotations and opens them cleanly in multi-panel view.

### [ ] T5.4 — HGVS & mutation-syntax locus search (`GENE:A123B`, `GENE:123G>C`) (**M**)
- **Why:** IGV's `SearchCommand` resolves protein/coding mutation strings (e.g. `BRAF:V600E`, `TP53:742C>T`) and HGVS notations directly to genomic coordinates.
- **Changes:**
  - `crates/rgv-core/` & `apps/rgv-desktop/src/workspace/navigation.rs`: parse `SYMBOL:<ref><pos><alt>` (AA and NT) and basic HGVS (`c.`/`p.`/`g.`) against loaded/built-in gene models + reference sequence, jumping straight to the mutated codon/nucleotide.
  - Optionally add an opt-in UCSC SearchAPI fallback (disabled offline / when privacy mode is on).
- **Done when:** Searching `BRAF:V600E` or `EGFR:L858R` on hg38 with built-in genes + reference navigates directly to the exact codon.

### [ ] T5.5 — Deeper IGV XML & JSON session import (**M**)
- **Why:** `crates/rgv-core/src/session/igv.rs` currently imports resources, genome, first locus, track name, visibility, and height, ignoring multi-locus panels, `DataRange`, `RenderOptions`, colours, `Resource.index`, and IGV's newer JSON session format.
- **Changes:**
  - Extend `crates/rgv-core/src/session/igv.rs` to import:
    - Multi-locus `Session.locus` strings into multiple RGV panels (up to 16).
    - `Resource.index` into explicit remote index URLs.
    - `<DataRange>` (`minimum`, `maximum`, `baseline`, `type="LOG"`), `autoScale`, `color`/`altColor`, `displayMode`, and `<RenderOptions>` (`colorOption`, `groupByOption`, `sortOption`, `viewPairs`, `showMismatches`, `showAllBases`, `shadeBases`).
  - Add IGV JSON session importer (`JSONSessionReader` equivalent) producing the same `IgvImportReport`.
- **Done when:** Real IGV `.xml` and `.json` sessions from `/Users/alexcoulton/work/external.repos/igv/test/sessions/` import with high fidelity and accurate import reports.

### [ ] T5.6 — IGV text batch-script & opt-in port-60151 compatibility layer (**M**)
- **Why:** Existing bioinformatics pipelines and tools (e.g. `igv-reports`, Jupyter notebooks, Snakemake rules, variant review portals) speak IGV's line-oriented command vocabulary (`genome`, `load`, `goto`, `snapshot`, `snapshotDirectory`, `sort`, `group`, `colorBy`, `expand`/`squish`/`collapse`, `viewaspairs`, `new`, `exit`).
- **Changes:**
  - `crates/rgv-automation/`: add a translator from IGV batch text commands to RGV's typed automation commands (`--igv-batch <file>`).
  - `apps/rgv-desktop/src/control_service.rs`: add an **explicitly opt-in** `--igv-port <port>` (loopback-only, disabled by default) adapter translating IGV socket commands into RGV control actions and replying `OK` / `ERROR`.
- **Done when:** Standard IGV batch scripts execute end-to-end in RGV (including settled PNG/SVG snapshots) without modifying existing user scripts.

### [ ] T5.7 — Dedicated multi-track Sashimi comparison window (**M**)
- **Why:** RGV's inline Sashimi subtrack is strong per sample, while IGV's `SashimiPlot` window stacks multiple RNA-seq tracks vertically with compressed introns and a shared gene model underneath for publication figures.
- **Changes:**
  - `apps/rgv-desktop/src/ui/`: add `Sashimi comparison window…` (from RNA alignment context menu) allowing track selection, intron-compression ratio, shared/fixed arc scale, gene model panel, and vector SVG/PNG export.
- **Done when:** Multi-sample RNA-seq fixture renders stacked coverage + splice arcs with compressed introns and exports publication-ready SVG.

---

## Phase 6 — Track Hubs, Hosted Catalogues & Cloud Auth

### [ ] T6.1 — UCSC Track Hubs (`hub.txt`, genome hubs & GenArk) (**L**)
- **Why:** Modern IGV Desktop loads most reference annotations and public datasets via UCSC Track Hubs (`org.igv.ucsc.hub`).
- **Changes:**
  - `crates/rgv-hts/`: implement `hub.txt` / `genomes.txt` / `trackDb.txt` stanza parser (including `useOneFile`, `compositeTrack`, `superTrack`, `bigDataUrl`, `type`, `visibility`, `color`, `autoScale`, `viewLimits`, `groups`) with parallel time-budgeted fetching like IGV's `HubParser`.
  - `crates/rgv-core/src/igv_genome.rs`: act on the `hubs` array in IGV genome JSONs.
  - `apps/rgv-desktop/`: add `Tracks → Select Public Track Hub…`, `Add Track Hub from URL…`, `Remove Hubs…`, track-chooser dialog per hub, and GenArk assembly browsing in `Genomes`.
- **Done when:** Public UCSC hubs and IGV genome-embedded hubs load tracks cleanly with failed-hub isolation (never blocking genome open).

### [ ] T6.2 — ENCODE & 4DN track choosers (**M**)
- **Why:** One-click access to ENCODE ChIP/signals/other and 4DN tracks for supported genomes (`hg38`, `hg19`, `mm10`, etc.).
- **Changes:**
  - Fetch and cache IGV's public ENCODE / 4DN metadata TSV indices, presenting a filterable table dialog (cell type, target, assay, biosample) under `Tracks` for supported assemblies.
- **Done when:** Selecting entries from the ENCODE chooser opens their remote BigWig / BigBed tracks directly.

### [ ] T6.3 — Cloud storage & authentication (`s3://`, `gs://`, OAuth2/PKCE, GA4GH `htsget`) (**L**)
- **Why:** Clinical and large-cohort genomic data commonly lives in private AWS S3, Google Cloud Storage, or `htsget` servers rather than anonymous HTTP/S.
- **Changes:**
  - `crates/rgv-hts/src/remote.rs`:
    - Add `s3://` range backend (AWS SigV4 / standard credential chain + presigned URL refresh + optional S3 bucket browser dialog).
    - Add OAuth2 Authorization Code + PKCE flow (`rgv-desktop` loopback callback + OS keychain/in-memory token store) for `gs://` / authenticated HTTP endpoints, keeping secrets out of session files.
    - Add GA4GH `htsget` client for BAM/CRAM and VCF endpoints (`htsget://` or auto-detected metadata JSON).
- **Done when:** Authenticated `s3://`, `gs://`, and `htsget` fixtures pass mocked/wire integration tests with zero credential leakage into logs or saved sessions.

---

## Phase 7 — Optional / Specialist Formats, Views & Utilities

Tackle selectively based on user demand; none of these block core IGV replacement for standard sequencing review.

### [ ] T7.1 — Motif Finder & UCSC BLAT integration (**M**)
- **Motif Finder:** IUPAC/regex sequence search over the loaded reference producing an interactive Motif feature track (forward/reverse matches).
- **BLAT:** Opt-in UCSC BLAT web query from read, clipped sequence, insertion, or feature context menus, displaying hits in a results table + temporary alignment track.

### [ ] T7.2 — Additional BigBed autoSql schemas & modern formats (`bigPsl`, `bigChain`, `bigRmsk`, `bigInteract`, `PAF`, `bedMethyl`) (**M**)
- Auto-detect BigBed `autoSql` schemas (`bigPsl`, `bigChain`/`bigLink`, `bigRmsk`, `bigInteract`), plus local/remote text readers for minimap2 `.paf` alignments and ONT modkit `.bedMethyl` files.

### [ ] T7.3 — Merged track lists (`.bam.list`, `.vcf.list`) & CRAM `M5`/`UR` reference lookup (**M**)
- Virtual merged alignment/variant readers combining multiple indexed files into one track, plus optional EBI Refget / local MD5 cache lookup for CRAM headers carrying `M5`/`UR` tags.

### [ ] T7.4 — Hi-C (`.hic`) & 2D Contact Map view (**L**)
- Binary `.hic` parser (resolutions + VC/KR/GW normalization vectors), arc/interaction rendering, and a 2D triangular/square contact heatmap panel.

### [ ] T7.5 — Circular (Circos) structural-variant view (**L**)
- Interactive chord diagram window receiving discordant read pairs, split reads, VCF structural variants, and BEDPE interactions, with click-to-navigate back to linear panels.

### [ ] T7.6 — Explicitly Deferred Legacy / Niche IGV Features
Keep out of scope unless a concrete user workflow asks for them:
- Multiple Alignment Format (`.maf` / Multiz), FigWig (`.fw`), RNA secondary structure (`.bp`/`.ct`/`.db`/`.dp`) & SHAPE/MAP, Expression/Cufflinks (`.gct`/`.fpkm_tracking`/`.gene_exp.diff`), legacy copy-number/cancer formats (`.igv`, `.cn`, `.loh`, `.gistic`, Birdsuite, `.dranger`, BioNano `.smap`), SPRITE `.clusters`, DSI, GenBank `.gbk`, legacy `.genome` zips, and `igvtools` preprocessing/sorting/indexing utilities (standard CLI tools `samtools`/`bcftools`/`tabix`/`bedtools` already cover this ecosystem better).
