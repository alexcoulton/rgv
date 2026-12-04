# RGV IGV-Parity Plan, version 2

Status: **Proposed** (written 1 December 2026 against RGV `ae5cb5d` and IGV Desktop `854587b71`).

This plan supersedes [`IGV_PARITY_TASK_PLAN.md`](IGV_PARITY_TASK_PLAN.md). It keeps that plan's
unfinished work, adds the gaps found by the independent source audit of 1 December 2026, and adds
follow-ups for the Phase 1 and Phase 2 work that the audit found incomplete. Old task numbers are
given in brackets, for example *(was T3.4)*, so history can be traced.

**How the evidence was gathered.** Everything here comes from reading source in both repositories.
Nothing was exercised in the running application, and only a handful of unit tests were run. Items
marked **verify first** rest on a code reading whose user-visible effect has not been reproduced;
the first step of those tasks is a failing test or a manual reproduction. The legacy track path
was audited; the opt-in tile pipeline (`TrackPipeline::Tiles`) was not.

---

## 1. What "parity" means in this plan

Parity is measured in **what a user can do**, not in how IGV does it. A task is finished when an
IGV user can accomplish the same thing in RGV at least as well. RGV is free to use a different
algorithm, a different control, or a different default when that is better, and each task below
says where we intend to do so.

Two things follow from that.

1. **Where IGV defines a quantity, RGV matches the quantity.** Allele frequency, allele fraction,
   genotype class, indel start coordinate, sort order at a locus: a user comparing the two
   browsers must see the same numbers. Improvements go in presentation, speed, and robustness,
   not in silently redefining a value. If RGV offers a different quantity it gets its own name.
2. **Where an ecosystem depends on IGV's exact interface, RGV speaks that interface.** Batch
   scripts, the port protocol, command-line flags, session files, `track` lines, hub files. These
   are compatibility layers that translate into RGV's own typed model; they never replace it.

### 1.1 RGV behaviour that must not regress

These are RGV improvements over IGV. No task in this plan may weaken them, and a task that
touches one must say so in its pull request.

| Area | Protected behaviour |
| --- | --- |
| Rendering | Instanced GPU rendering; transactional pan/zoom previews that switch atomically; preview pixels never shown as evidence. |
| Memory | The bounded cache hierarchy (512 MiB default), allocation ledger, bounded queries, generation-based cancellation. No new unbounded buffer. |
| Summaries | Coverage, allele, junction and modification summaries count every eligible read, independent of downsampling. |
| Stacking | Stable read stacking; downsampling by stable hash of read name so the subset does not change while panning. |
| Alignment model | One columnar batch, selective tag decoding, all CIGAR operations, missing sequence/quality states. |
| Assay modes | Bisulfite contexts, SMRT kinetics, Ultima flow-indel, SBX evidence, `MM`/`ML` overlays, with their legends and "unavailable" states. |
| Reads | Whole-file read-name search, chimeric split screen, supplementary diagram, highlight predicates, richer record filters. |
| Reference | Independent pinned reference track, six-frame translation, built-in gene landmarks. |
| Remote | `rgv-serve` and `rgv+ssh://`, the pure-Rust range reader, request coalescing, validators, safe redirects, credential redaction. |
| Automation | Typed JSON batches, the authenticated control service (no open port by default), `rgv-mcp`, `rgv-snapshot`. |
| Shell | Undo/Redo, four themes, command search, autosave recovery, versioned JSON sessions, diagnostics off unless enabled. |
| Tracks | Inline Sashimi lane with scale/label/threshold options, quantitative-track arithmetic, overlay groups, shared autoscale groups, review lists, sample metadata table. |

**Regression gates.** Every task ends with `cargo test --workspace` and
`cargo clippy --workspace --all-targets`. Tasks that touch alignment rendering also run the GPU
readback tests and the interaction-stress runner; tasks that touch query paths re-run the
benchmarks in `benchmarks/` and report any change.

### 1.2 Rules for building something better than IGV

Apply these to every task. They are the reason a feature lands "better", so they are part of the
definition of done, not optional polish.

1. **Bounded and cancellable.** Work happens off the UI thread, under a memory budget, and is
   dropped when the viewport generation changes.
2. **No silent truncation.** If a cap is hit, the track says so on the track itself (gutter note
   or marker) and in the inspector. A truncated value is never drawn as a real value.
3. **Stable under navigation.** Colours, sample order, row assignment and scale ranges do not
   change because the user panned. Anything view-dependent is opt-in and labelled.
4. **Deterministic.** The same file and settings produce the same picture on every machine and in
   every session, including in `rgv-snapshot`.
5. **One implementation, many formats.** Prefer a shared layer (text source, contig resolver,
   session intermediate model) over per-format special cases.
6. **Whole chain or not done.** Model field → I/O or layout → render → desktop control →
   hit-test and inspector → session round trip → automation and MCP → `rgv-snapshot` → tests that
   assert behaviour, not only serialisation → docs.
7. **Defaults are safe for old sessions.** New persisted fields use `#[serde(default)]` with the
   old behaviour as the default for existing documents, following
   [`SESSION_COMPATIBILITY.md`](SESSION_COMPATIBILITY.md). A changed default applies to new
   tracks only.
8. **Secrets never reach logs, status text, sessions or snapshots.**

Sizes: **S** up to a day, **M** two to four days, **L** one to two weeks.

---

## 2. Progress tracker

- [~] **Phase A** — Finish Phase 1 and Phase 2 properly (`A1`–`A9`): implemented 1 December 2026
  except the items listed under [Phase A status](#phase-a-status)
- [~] **Phase B** — Everyday correctness gaps (`B1`–`B9`): B1, B3, B4, B5, B7, B8 and B9 done; B6 mostly: one
  text opener (plain, gzip by content, HTTP/S) for every text format, suffix stripping, content
  recognition for local files, bigBed type from autoSql (table name or columns; a local file opens
  as a gene-model or peak track), and a `format` hint from the Open URL dialog or a `format=`
  query parameter. Left in B6: reading a URL to recognise it (it would block the UI thread as
  the open path stands; the hint covers the case), a `format` field on automation's
  `load_track`, and tabix for the non-feature text formats. B2
  partly (a lane whose file lacks the contig in view now says so; alias tables, the tile
  pipeline and `rgv+ssh` tracks remain). B9 was checked against the 51 sessions in IGV's `test/sessions`, all of which import;
  not imported: sort options, panel assignment, attribute visibility, and bisulfite or tag
  colour modes. B7 is done: explicit index URL, multi-file open, an unindexed remote VCF read
  whole under 128 MiB, and File > Build index for a file… (the index is built on request, not
  offered automatically when a file is opened, and an open file must be reopened to use it).
  B8 was
  checked against the 36 valid JSON sessions in IGV's own test suite, all of which import; XML
  and JSON still have separate parsers rather than one intermediate model, and several loci
  import as the first only. B5 leaves one
  item: a "go to mate" action for `CHR2`/`END` structural variants (breakends already have
  one). In B2 the `chr`
  prefix and mitochondrial spellings are reconciled for every local and HTTP track kind, verified
  by reproducing the empty track first. Still open in B2: using the genome's alias table and
  `chromAliasBbURL` (RefSeq/GenBank accessions), telling the user on the track when none of a
  file's contigs match, and the opt-in tile pipeline and `rgv+ssh://` tracks, which resolve
  names on their own paths. Not done within the others: B1's
  third duplicate state ("Mark", a hatch on duplicates left visible); in B3, adjusting a file's
  colours for contrast against the theme, `track` lines of remote files, and the less common
  directives (`useScore`, `yLineMark`, `gffTags`, `featureVisibilityWindow`).
- [x] **Phase C** — Alignment tracks (`C1`–`C10`)
- [x] **Phase D** — Annotation, quantitative, interaction and copy-number tracks (`D1`–`D8`)
- [~] **Phase E** — Navigation, whole-genome view, regions and sample attributes (`E1`–`E8`): E2–E7 done, E1 and E8 partly
- [~] **Phase F** — IGV ecosystem compatibility (`F1`–`F6`): F3–F5 done, F1 and F2 in part, F6 built as a kind of tab (4 December 2026; see its entry)
- [ ] **Phase G** — Network, hubs and cloud (`G1`–`G6`)
- [ ] **Phase H** — Specialist formats and views (`H1`–`H6`)

Phases A and B come first because they fix things that are wrong or surprising today. C to F can
be reordered by demand. G and H are large and mostly independent.

---

## 3. Phase A — Finish Phase 1 and Phase 2 properly

The audit found nine of the ten "done" tasks complete with caveats and two (T1.6, T2.2) partial.
Nothing was stubbed, but several values differ from IGV's, two caps truncate silently, and several
"Done when" tests were never written.

### Phase A status

Implemented on 1 December 2026 and covered by unit and headless integration tests. **None of it
has been exercised in the running desktop application**: the settings panel, right-click menu,
gutter note, tooltip, per-track export and soft-masking reload were written against the code and
compile. The genotype matrix, colours and sorting were looked at once in the running app on a
40-sample 1000 Genomes slice and looked right; the rest still needs a hands-on pass.

| Task | State | Still open |
| --- | --- | --- |
| A1 | Done | — (the rarity stops are editable per track, defaulting to IGV's) |
| A2 | Done | — (the legend is in track settings and in PNG/SVG exports) |
| A3 | Partly | Done: unloaded genotypes have their own colour and a gutter note; cells are laid out only near the screen; close variants are aggregated; touching rows merge; layout and hit-test use the same anchor. **Not done:** the reader still loads at most 250,000 genotype cells per query and decodes every FORMAT field of every loaded cell. Decoding only visible sample rows and the fields in use needs the query to carry a row window, and has not been started. No 1000 Genomes-scale fixture has been run. |
| A4 | Done | SEG and mutation tracks adopting the same sort/group/filter model is D7. |
| A5 | Done | The site band packs as many rows as its height allows (and spreads overflow) rather than growing without limit. |
| A6 | Done | Done: `rgv-snapshot` draws the matrix through the same layout as the desktop; automation and MCP have `variant_*` settings and report variant presentation in the workspace snapshot. A hover tooltip covers variant markers and genotype cells. |
| A7 | Done | Reload and load-from-URL are tested at the level of their helpers, not through a running window. |
| A8 | Done | Done: `.sam` in `rgv-snapshot`; unindexed BAM over `rgv+ssh://`; an unindexed-BAM notice; soft-masking as a layout choice, including for served 2bit; `chromosomeOrder` saved in the project and dropped for a different reference. The gutter's export items write the clicked track's row alone, a test writes real SVG and PNG files through the export path, and a served 2bit is tested end to end for its soft-masking. **Waiting on B2:** matching `chromosomeOrder` names through the contig resolver. |
| A9 | Done | — |

One behaviour change to be aware of: a project that used the "Allele fraction" site colour now
shows IGV's `AC ÷ AN`. The previous quantity is available as "Carrier fraction".

### [x] A1 — Variant site quantities match IGV (**M**) *(fixes T2.2)*
- **Problem.** "Allele fraction" is the fraction of called samples carrying an ALT
  (`crates/rgv-layout/src/variant_layout.rs:202-227`); IGV uses sum(AC)/AN. One het sample gives
  1.0 in RGV and 0.5 in IGV. Allele frequency takes max(AF) and ignores `GMAF`; IGV sums AF and
  reads `GMAF`. The AF colour scale is linear 0–1, so everything under about 5% looks alike.
- **Approach.**
  - Allele frequency: `AF` (summed across ALT alleles for bars, as IGV), then `GMAF`, then AC/AN.
  - Allele fraction: sum(AC)/AN from INFO, falling back to counting alleles in loaded genotypes.
  - Keep the current quantity as a separately named mode, **Carrier fraction**, so the RGV
    addition survives under an honest label.
  - AF colour scale uses log rarity stops by default (IGV's stops as the preset), editable.
- **Better than IGV.** The inspector states which source produced the value (`AF`, `GMAF`,
  `AC/AN`, or genotypes) so a reviewer can tell an annotated frequency from a cohort-derived one.
- **Done when.** Multi-allelic, `GMAF`-only, AC/AN-only and genotype-only fixtures produce IGV's
  numbers; tests set `AlleleFraction` explicitly and assert bar heights, not rectangle counts.

### [x] A2 — Stable, visible variant colours and legends (**M**) *(fixes T2.2, T2.3)*
- **Problem.** Categorical INFO/FORMAT palettes and numeric ranges are rebuilt from the loaded
  records on every layout, so a value changes colour while panning. One min/max pair is shared by
  AF and every INFO key. `site_legend` and `genotype_legend` are computed and never displayed.
- **Approach.**
  - Categorical colour is a pure function of the value string (hash into a fixed, theme-aware,
    colour-blind-safe palette), with persisted per-value overrides and a `*` wildcard.
  - Numeric range is stored per field key. It is seeded from the header where one is declared,
    otherwise fixed the first time the field is shown, with an explicit **Rescale to view**
    action. Never recomputed on pan.
  - Draw the legend from `site_legend` / `genotype_legend` in the track settings panel and
    include it in PNG/SVG export.
  - Ship built-in schemes for `CLNSIG`, `SVTYPE` and `VT`, and treat gnomAD-style frequency
    fields as rarity scales by default.
  - Multi-valued fields: use the per-ALT value for `Number=A`, skip the REF entry for
    `Number=R`, and offer min/max/first for the rest.
- **Better than IGV.** IGV must persist a colour table because it assigns colours in encounter
  order. A hash-based palette needs no table, is identical across sessions and machines, and
  cannot drift between two tracks showing the same field.
- **Done when.** A pan across a region does not change any value's colour; the legend is visible
  and exported; overrides round-trip in a session.

### [~] A3 — Genotype matrix without silent truncation (**L**) *(fixes T2.1)*
- **Problem.** The reader stops at 250,000 genotype cells per query and the layout at 65,536
  rendered cells; omitted genotypes are drawn as no-call with no marker. At 2,504 samples that is
  about 100 variants per query. The layout budget is spent left to right over the whole loaded
  interval, so off-screen variants use it first.
- **Approach.**
  - Decode only what can be seen: restrict FORMAT decoding to the sample rows inside the vertical
    scroll window (plus a margin) and the variants inside the visible interval.
  - When variants are denser than one per pixel, or rows shorter than one pixel, draw an
    aggregated cell (dominant class, or stacked class proportions) computed from all contributing
    genotypes instead of dropping any.
  - Give "not loaded" its own visual state, distinct from no-call, and show a gutter note when
    any cell is aggregated or pending.
  - Layout and hit-test resolve the sort anchor from the same interval.
- **Better than IGV.** IGV has no cap and becomes unusable on large cohorts. Row and column
  virtualisation keeps memory bounded while every drawn cell is true.
- **Done when.** A 1000 Genomes-scale fixture scrolls and pans with bounded memory, no cell is
  ever drawn as a false no-call, and a hit-test test confirms the picked sample is the drawn row.

### [x] A4 — Sample order that stays put (**M**) *(fixes T2.4)*
- **Problem.** The sort is recomputed from loaded records; when the anchor variant leaves the
  query, rows reorder. Attribute sort is single-key. The attribute filter is one column equal to
  one value, in the settings window only.
- **Approach.**
  - Sorting resolves an order once, by fetching the anchor record on demand if it is not loaded,
    and persists the anchor plus the resolved order. Panning never reorders.
  - Multi-key attribute sort. Attribute filter with the usual operators (equals, not equals,
    contains, numeric comparisons, is set) combined with all/any.
  - Add sort, group and filter to the right-click menu on the track background as well as on a
    variant.
  - The same sample sort/group/filter model serves SEG and mutation tracks (see D7).
- **Done when.** Rows are identical before and after panning away from and back to the anchor;
  GQ sort, name sort and the right-click path have tests.

### [x] A5 — Variant defaults and genotype classes (**S**) *(fixes T2.1, T2.3)*
- **Changes.** For new tracks: show genotypes when the file has samples (capped in height, since
  A3 makes this cheap); select methylation colouring automatically when the header declares `MR`
  and `GB`; hide the methylation option when it does not; default GB threshold 10. Classify a
  haploid ALT as hom-var and a half-missing genotype such as `./1` as its own "partial call"
  class. Lift the 3–4 row limit on the site band so overlapping records pack fully.
- **Done when.** Existing sessions keep their saved values; new tracks get the new defaults.

### [x] A6 — Variant features outside the desktop draw path (**M**) *(fixes T2.1)*
- **Problem.** `layout_variant_query` has one caller, the desktop. `rgv-snapshot` draws variants
  as plain boxes. No automation or MCP command sets variant display mode, genotypes, colour mode,
  or sample sort.
- **Approach.** Move the variant lane drawing behind a function both the desktop and
  `rgv-snapshot` call. Add `AutomationSetting` entries and MCP tools for every variant setting.
  Add a hover tooltip for `(variant, sample)` cells.
- **Done when.** A snapshot of a multi-sample VCF matches the desktop picture, and a JSON batch
  can reproduce any state reachable from the UI.

### [x] A7 — Session commands: redaction and IGV behaviour (**S**) *(fixes T1.5)*
- **Changes.**
  - Redact remote session URLs in the "Opening …" status and in every failure message
    (`apps/rgv-desktop/src/app/tasks.rs:480,586,767-783`); these also reach the notification log.
  - New Session keeps the current genome and reference.
  - Reload works after an IGV import or a URL load by remembering the origin.
  - Relative sources in a remote session resolve against the session URL.
  - Behavioural tests for New, Reload and URL load.

### [x] A8 — Phase 1 loose ends (**M**) *(fixes T1.1–T1.4)*
- `.sam` accepted by `rgv-snapshot`; unindexed-BAM fallback available over `rgv+ssh://` under the
  same size cap; a status notice whenever the in-memory fallback is used.
- Soft-masking: honoured for served 2bit; toggling re-renders without reopening the reference or
  rebuilding alignment tracks. Decide the default (IGV always shows masked bases in lower case).
- `chromosomeOrder`: persisted in the session, reset when a different reference is opened, and
  matched through the contig resolver from B2 rather than by exact name.
- The gutter Export items export the clicked track only, with a separate whole-view item.
- The missing "Done when" tests: SVG-write action test, a real 2bit fixture through the toggle,
  soft-masking session round trip, genome-import-to-selector ordering.

### [x] A9 — Documentation matches the code (**S**) *(fixes T1.6)*
- Correct `docs/FORMAT_SUPPORT.md` (genotype rows listed as upcoming; soft-mask and unindexed BAM
  over SSH) and `docs/FEATURES.md` (right-click filtering). Re-check the two limitations removed
  from the CRAM/remote row. Do this last in the phase so it reflects A1–A8.

---

## 4. Phase B — Everyday correctness gaps

Things a first-time user coming from IGV will hit in the first hour. None were in the old plan
unless noted.

### [x] B1 — Duplicate and QC-fail reads (**M**) *(extends T3.1)*
- **Problem.** `AlignmentFilter` defaults to `excluded_flags = 0`, so duplicates and
  vendor-failed reads are shown and counted. The only desktop "Duplicate" control keeps
  duplicates *only*. IGV hides both by default.
- **Approach.** Add explicit include/exclude controls for duplicate and QC-fail reads beside the
  secondary/supplementary ones. New tracks exclude both by default; existing sessions keep what
  they saved. Add a third duplicate state, **Mark**, drawn with a GPU instance flag (hatch or
  outline) so it costs no extra query.
- **Better than IGV.** Because RGV summaries count every eligible read, the coverage lane states
  how many reads the filter removed, so hidden duplicates are never invisible.
- **Decision needed.** Changing the default changes coverage numbers for new tracks. See §11.

### [~] B2 — One contig-name resolver for every source (**M**) **verify first**
- **Problem.** User-opened BED, VCF, bigWig and similar tracks are registered with an empty alias
  map (`apps/rgv-desktop/src/workspace/session_controller.rs:220-225`) and queried verbatim, so a
  `1`-named file on a `chr1` genome appears empty. Only alignments, locus typing and TDF
  reconcile names.
- **Approach.** Build a single resolver per assembly: the explicit alias table, `chromAliasBbURL`
  (see G4), then automatic rules (`chr` prefix, `M`/`MT`, `23`/`X`, RefSeq and GenBank accessions
  with versions). When a source opens, map its own contig dictionary through the resolver once
  and store the result; queries then cost one lookup.
- **Better than IGV.** The track reports how many of its contigs matched the assembly and names
  the ones that did not. IGV shows an empty track with no explanation.
- **Done when.** `1`-named BED, VCF, bigWig and BEDPE fixtures render on a `chr1` genome, and a
  file with no matching contigs says so on the track.

### [x] B3 — Feature colours and UCSC `track` lines (**M**) *(was T4.2, extended)*
- **Problem.** BED column 9 (`itemRgb`) and GFF `color=` are never read; `track` and `browser`
  lines are discarded; feature tracks have no user colour.
- **Approach.** Carry an optional colour on `FeatureRecord`. Parse `track` lines and `#`
  directives into typed `TrackHeaderHints` (name, color, altColor, itemRgb, useScore, visibility,
  viewLimits, autoScale, graphType, windowingFunction, featureVisibilityWindow, yLineMark, gffTags)
  applied as defaults for a new track, never over a saved setting. Add track colour and
  negative-strand colour to `FeatureTrackSettings`. Apply the same to the tile pipeline.
- **Better than IGV.** Per-feature colours are adjusted for contrast against the active theme, so
  an `itemRgb` chosen for a white background stays legible in dark mode.

### [x] B4 — Next and previous variant (**S**)
- Implement `adjacent_feature` for local and remote variant sources using the tabix/CSI index.
  Bind plain `F`/`B` and scope the jump to the selected track when one is selected.

### [x] B5 — VCF coordinate and record semantics (**M**)
- **Changes.** Trim the shared padding base so indels start where IGV draws them; symbolic
  alleles start at POS+1. Recognise gVCF `<NON_REF>` and `<*>` reference blocks and draw them as
  a muted band rather than as structural variants. Handle inter-chromosomal SVs through `CHR2`
  and BND mates, with a "go to mate" action.
- **Better than IGV.** Reuse the chimeric split-screen so a BND opens both breakends side by side
  in one action.

### [~] B6 — Recognise files by content, and one text-source layer (**M**) *(absorbs T4.6)*
- **Problem.** Format detection is by extension only. bedGraph, WIG, BEDPE, interact and SEG
  cannot be gzipped; those plus mutation MAF, GWAS and SAM cannot be remote. `.bgz`, `.txt` and
  `.xls` suffixes are not stripped. There is no `format=` hint.
- **Approach.**
  - A bounded sniff of the first few kilobytes (through gzip, and by one range request for a
    URL): magic bytes, `##fileformat`, `track` line, wiggle step lines, column shape.
  - Extension wins when it is unambiguous; sniffing resolves the rest. A `format` hint in the
    Open URL dialog, automation and the URL query string overrides both.
  - A single text-source layer supplying plain, gzip, bgzip plus tabix/CSI, and HTTP/S (bounded
    download cache, or remote tabix when an index exists) to every text parser. Formats stop
    declaring `supports_gzip` / `supports_remote` individually.
  - bigBed type from its autoSql, so bigGenePred and bigNarrowPeak need no flag or extension.
- **Done when.** Every text format opens plain, gzipped, tabix-indexed and remote from the same
  code path.

### [x] B7 — Opening files: index URLs and multiple files (**S**)
- The Open URL dialog keeps an explicit index URL for VCF and tabix tracks. File → Open accepts
  several files and pairs data files with their indexes. Unindexed remote VCF opens under the
  in-memory cap. Offer to build a missing `.bai`, `.tbi`, `.csi` or `.fai` off-thread for local
  files (this replaces the only part of igvtools users rely on).

### [x] B8 — Import IGV JSON sessions (**M**) *(was part of T5.5, raised in priority)*
- **Why now.** This IGV version saves and autosaves JSON only (`.xml` is rewritten to `.json` on
  save). RGV currently treats a non-genome `.json` as its own session format.
- **Approach.** Detect IGV JSON by content. Parse XML and JSON into one intermediate IGV-session
  model, then convert once. The import report lists every attribute that was understood and
  every one that was dropped.

### [x] B9 — Deeper IGV session import (**M**) *(was T5.5)*
- Using B8's intermediate model: multi-locus sessions into panels, `Resource.index`, track order
  and panel assignment, colour and altColor, `DataRange` and autoscale, display mode, window
  function, renderer, alignment `RenderOptions`, variant display state, regions of interest, and
  attribute visibility. Unknown resource types are reported, not guessed. Works in
  `rgv-snapshot`, automation and MCP as well as the desktop.
- **Done when.** The sessions under IGV's `test/sessions/` import with accurate reports.

---

## 5. Phase C — Alignment tracks

### [x] C1 — Review toggles (**M**) *(was T3.1)*
- **Status.** Done: fading by mapping quality (MAPQ-0 flag with an outline around each
  aligned block, and shading between low/high thresholds, independent of colour mode; the
  outline is square at the arrow end and is the read's own colour, where IGV's is grey), the unmapped-mate
  outline (RGV's unmapped-mate orange, where IGV's is red), and base-quality shading with
  adjustable thresholds (the existing toggle drew nothing before; base letters are not shaded,
  only their cells), one alignment per row, and the clip-size threshold with a soft-clipped
  bases toggle (RGV keeps its own defaults: every clip marked and its bases shown faintly,
  where IGV hides both), and quick consensus (the tile's alleles are counted once per evidence root and
  shared by its pages; measured at about 20 ms per 100x of depth for a full 32,768-base tile,
  release build, against 4 to 5 ms to build a page without it). IGV's "connected chromosome name" label belongs to split reads, not
  mates, and moves to C5, and the centre line (drawn down the whole panel, not only
  over the read stack). The opacity is part of the read style, so toggling
  rebuilds read pages but does not re-query or re-stack. The rest of this list is open.
- Quick consensus mode, shading by MAPQ with low/high thresholds independent of colour mode,
  MAPQ-0 and unmapped-mate flags, one alignment per row, centre line over the read stack,
  configurable base-quality shading thresholds, soft-clip display and clip-flag threshold, mate
  contig label on inter-chromosomal reads.
- **Better than IGV.** These are per-instance attributes evaluated in the shader, so toggling
  them redraws without re-querying or re-packing, and stacking stays stable.

### [x] C2 — Colour, group and sort keys (**M**) *(was T3.2)*
- **Status.** Done: colour by sample, library, read order, read name, movie, ZMW, split, the
  `YC` tag and a tag value list; group by sample, library, movie, ZMW, mapping quality,
  duplicate flag, reference concordance, linked and marked; sort by sample, library and
  supplementary flag; sample and library from `@RG`, shown in the inspector, with a
  hidden-tags setting; copy of clipped and inserted sequence; group names on the read stack
  and in exported pictures. Numeric tag ramps were listed here but are not something IGV
  does (it colours tag values as categories, which RGV does); they are not a parity gap.
- Colour: sample, library, read order, movie, ZMW, split, read name, `YC` RGB tag, numeric tag
  ramps and explicit tag value lists.
- Group: sample, library, movie, ZMW, mapping quality, duplicate flag, reference concordance,
  linked, selected.
- Sort: sample, supplementary flag.
- Resolve sample and library from `@RG`, and show them in the read inspector with a hidden-tags
  setting. Copy left-clip, right-clip and insertion sequence from the context menu.
- **Better than IGV.** Categorical colours use the same value-hash palette as A2, so a read group
  has the same colour in every track and session. No 1,000-read limit on read-name colouring.

### [x] C3 — Apply to all alignment tracks (**S**)
- **Status.** Done as "Apply to all alignment tracks" in the read context menu (there is no
  track multi-selection to target) and the `S` key, which sorts every track by base at the view
  centre: IGV's Ctrl-S, whose chord saves the session here. The switch is not saved with the
  session. Optional auto-sort is not done.
- Sort, group and colour actions can target the clicked track, the selection, or all alignment
  tracks. `Ctrl-S` repeats the last sort at the current position. Optional auto-sort.

### [x] C4 — Insert-size settings (**S**) *(was T3.3)*
- **Status.** Done differently from the wording below. There is no whole-file pair summary to
  read, so the bounds are taken from the first view with at least 100 proper pairs and then
  stored with the track, which gives the same stability. They are IGV's 0.5 and 99.5
  percentiles, per track (IGV computes per library), and the percentiles are not adjustable.
- Percentile-based bounds as well as fixed ones, computed from the whole-file pair summary rather
  than the loaded region so they do not shift with the view.

### [x] C5 — Linked reads (**L**) *(was T3.4)*
- **Status.** Done in the row oracle: linking by read name or by any tag (menu presets `BX`
  and `MI`), with connectors, and grouping by linked. Reads of one link that overlap each other
  are drawn over one another on their row, as IGV draws them. A split read's clip label names
  the contig of the adjoining part when it is another contig, and its clip mark is coloured
  as IGV colours it (same strand, inversion, or a colour per contig). Linking is in the read menu, the track
  settings window and automation.
- Link supplementary alignments by read name, or by tag (`BX`, `MI` presets) onto one row with
  connectors, plus "group by linked". Implemented in the row oracle so stable stacking holds.

### [x] C6 — Experiment presets and defaults for new tracks (**M**)
- **Status.** Done: three built-in presets with IGV's per-type values, user presets saved in the
  desktop settings, a default for new tracks, and a status-line pointer for long-read files.
  Presets are named, deleted, exported and imported as files from the track settings window.
  RNA is not detected from the header (it has no reliable marker).
- **Problem.** IGV has experiment types (Other, RNA, third-generation, SBX) with per-type
  defaults, and global preferences for new alignment tracks. RGV settings live only per track in
  the session.
- **Approach.** Named presets holding a full alignment-settings bundle, a user-chosen default
  for new tracks, and auto-suggestion from the header (`@PG`/`@RG PL`) that the user confirms.
- **Better than IGV.** Presets are user-editable, exportable files rather than a fixed set of
  three, and "apply compatible appearance" already exists to spread one across tracks.

### [x] C7 — Selection and base-level picking (**S**)
- **Status.** Done as marked reads: modifier-click, by name (automation takes a list), and by
  base at a position including reference-matching reads. Marked reads take eight colours in
  turn by name (carried in the interaction buffer, not the read instance),
  and marks are saved with the project. The insertion view at a position was already covered:
  the coverage inspector lists the inserted sequences at a position with their read counts.
  Open: a comma-separated list in the Find read window.
- Multi-read selection (modifier-click and comma-separated names) with distinct selection
  colours; select reads by base at a position including reference-matching reads; expanded
  insertion view at a position.

### [x] C8 — Export and consensus (**M**)
- **Status.** Done for local sources. The filtered export writes the source records whose
  name, flags and start the committed scene kept, so every filter type is honoured without a
  second filter implementation; it needs individual reads to be shown. URL and served sources are exported through the
  source layer (same records, rebuilt header). Open: export of a typed range other than the
  shown region.
- Export the alignments in the visible region to BAM or SAM, streamed off-thread with the
  original header, with the option to honour the current filters. Copy consensus over a range,
  as a base string or a position frequency matrix.
- **Better than IGV.** Export reads directly from the source, so it is exact and not limited to
  what was downsampled for display.

### [x] C9 — Fiber-seq (**M**) *(was T3.5)*
- **Status.** Done: both tag encodings, a colour mode drawn through the specialist overlay
  page (kept one level further out than the per-base overlays), group and sort by annotation
  at a position, hover text and inspector counts. Colours are IGV's defaults and are not yet
  user-editable. Checked on synthetic fibertools-style reads, not on a real Fiber-seq BAM.
- Decode `Ma`/`Aq` and the legacy `ns`/`nl`/`as`/`al`/`aq` tags; colour, group and sort by
  nucleosome, MSP and FIRE; inspector breakdown.

### [x] C10 — Assay-mode completions (**M**) *(was T3.6, extended)*
- **Status.** Done: coverage log scale; SBX grey discordant insertions; read-group filters
  from the clicked read (an exclusion list is several of them; alignment score and any other
  tag were already filterable as a tag expression such as `AS>=30` in the track's filters);
  NOMe-seq dual `GCH`/`HCG` classification; junction strand selection; base-modification
  CpG-only display and strand split (the CpG option filters what is drawn on reads, it does
  not recount `MM` as IGV's preference does). Bisulfite coverage bars already existed.
  IGV's strand coverage bar is unused code there (defined, never called), so it is not a gap.
- NOMe-seq dual `GCH`/`HCG` classification. Coverage log scale and bisulfite/strand-split bars.
- Base modifications: per-modification colours, cytosine-context restriction, strand toggle.
- SBX indel grey toggle. Junction strand selection (combined, forward, reverse). Named filters
  for alignment score and read-group lists.

---

## 6. Phase D — Annotation, quantitative, interaction and copy-number tracks

**Decision needed first:** whether new track work targets the legacy path, the tile pipeline, or
both. See §11.

### [x] D1 — Feature track controls (**M**) *(was T4.1)*
- Show/hide names, label field choice, group by strand, alternate exon colouring, per-track font
  size, feature visibility window with a coverage-style density fallback when zoomed out, score
  shading for any scored format, feature URL click-through.
- **Better than IGV.** Instead of a blank "zoom in" message beyond the visibility window, show a
  feature-density summary so the user can see where the features are.

### [x] D2 — Unlimited feature rows (**M**)
- Replace the 12/24 row cap and overflow strip with virtualised rows and vertical scrolling
  inside the lane, packing only the visible interval.

### [x] D3 — Amino acids in coding exons (**S**)
- Draw codon blocks and residue letters inside CDS at base resolution, phase-aware across splice
  junctions, reusing the six-frame translation code. All standard NCBI translation tables, with
  a per-contig default (mitochondrial for `chrM`).

### [x] D4 — Feature export and sequence copy (**S**) *(was T4.1)*
- Copy the strand-aware reference sequence of a feature or exon. Export visible features as BED
  or in the source format. Reachable from automation.

### [x] D5 — Quantitative track options (**M**) *(was T4.3, extended)*
- Windowing: median, 2/10/90/98th percentiles, absolute max, count. Three-stop heatmap scale.
  DynSeq. Flip Y axis. Horizontal guide lines. TDF coverage normalisation.
- **Better than IGV.** Percentiles are exact whenever the underlying base-level data for the
  view fits the query budget, and the track labels the result "approximate" when it has to fall
  back to zoom-level summaries. IGV falls back without saying so.

### [x] D6 — Interaction tracks (**S/M**) *(was T4.4)*
- Nested and proportional arcs, endpoint filter (all, one end, both ends in view), arc direction,
  blocks with arcs, line thickness, track colour and transparency.

### [x] D7 — Copy-number and mutation cohorts (**M**) *(was T4.5, extended)*
- Sample sort, group and filter by attribute for SEG and mutation tracks, using the model from
  A4. CN frequency summary with amplification and deletion thresholds. Mutations overlaid on
  copy-number rows. SEG as bar, points or line. Configurable mutation class colours. `.mut` and
  MAF-lite files.

### [x] D8 — GWAS (**S**)
- Data-driven Y maximum, value-scaled points, axis toggle, the extra column aliases IGV accepts.
  The whole-genome Manhattan view lands with E1.

---

## 7. Phase E — Navigation, whole-genome view, regions and sample attributes

### [~] E1 — Whole-genome view (**L**) *(was T5.1)*
- **How it is built.** The genome is a contig of its own, `All`, as long as the main
  chromosomes end to end (`GenomeProjection`). A view of it is an ordinary viewport, so the
  zoom box, panning, zooming, history and the locus box (`All`, `All:start-end`) work as they
  do on a chromosome. Main chromosomes are the assembly's declared order, else the contigs
  named like chromosomes (mitochondrial, alternate, unplaced and decoy contigs are left out),
  else the largest contigs.
- Done: an `All` entry at the top of the chromosome list; the ruler reads by chromosome, with
  each chromosome's own coordinates when it has room, and a click on a name goes into that
  chromosome; boundaries through the overview and the tracks. Each track is asked for every
  chromosome in view as a view of that chromosome would ask, and the results are joined on
  the axis within a budget (signal averaged into windows; the longest segments and features
  and the strongest associations kept): copy-number cohorts, GWAS (the Manhattan plot),
  quantitative tracks, mutations, features and variants. Tooltips and the guide line read
  places as chromosome coordinates.
- `Home` is unchanged (it does not go to `All`), as agreed.
- Decided: zooming stays on the genome axis; it never drops into a chromosome by itself. In
  place of reads the view has a **Go into chrN here** button, which opens the chromosome at
  the middle of the view at the same place (as does a click on its name on the ruler).
- Done since: checked at hg38 scale (a 200-sample cohort, a million-association GWAS,
  genome-wide signal: about 3 s to fill); each sample's sub-window copy-number segments
  merge so a large cohort fills the axis; each chromosome's result is thinned as it is read;
  an alignment track's coverage lane shows where its index places alignments (an estimate
  from the BAM index, labelled as one; nothing for CRAM or SAM); regions made on the axis are
  kept as chromosome coordinates and drawn in place; a session saved on the axis, and an IGV
  session whose locus is `All`, open on it.
- Done since: feature and gene lanes draw as a density on the axis, from an even sample of
  the genome's features (so dense chromosomes keep their height; the tooltip gives no count).
- Not yet: variants as a density (they are an even sample, drawn as variants);
  interactions; selecting and inspecting on the axis (a click says to go into a chromosome,
  and the tooltip gives the true chromosome coordinates; making each inspector translate axis
  coordinates back is a change to seven inspectors that has not been made);
  bigWig and TDF checked on real files (they take the same path as text signal, which was
  checked); headless snapshots; exact coverage on the axis (it would mean decoding every
  read once).

### [x] E2 — Cursor guide line and Delete (**S**)
- **Reduced on purpose.** RGV moves with its own zoom boxes (drag the box on the overview strip
  to pan and zoom, the box beside the reads to scroll and change density). IGV's ruler click,
  ruler drag, double-click zoom and `Home`/`End`/page keys are its substitutes for those and
  were not added: they would be a second, competing way to move, and `Home` and the page keys
  already mean something here.
- Done: an optional guide line at the pointer with its position (**View > Guide line at the
  pointer**, a saved preference; automation `cursor_guide`), and Delete removes the tracks
  selected on their headers as one undoable step (never after picking something drawn in a
  track; automation `press_key`).

### [x] E3 — Locus search (**M**) *(was T5.4)*
- Done: `GENE:V600E`, `GENE:p.Val600Glu`, `GENE:c.1799T>A`, `GENE:1799T>A`, intron offsets
  (`c.123+5`) and `contig:g.N`, resolved against the loaded annotation along the transcript
  with the longest coding sequence that reaches the place. Once the reference there loads, the
  residue or base it reads is compared with what was typed and said beside the locus box.
  Several names, mutations and loci at once open as one panel each; nothing opens if any item
  fails. A search-flank preference (Settings; default 0, so a gene still fills the view).
  Automation: `locus_box`, `search_flank_bases`.
- **Better than IGV.** Resolved locally and offline from the loaded annotation.
- Not built: the opt-in remote search service fallback; `c.-N` and `c.*N` (untranslated
  positions); choosing among transcripts by which one reads the typed residue (the longest
  coding sequence is taken and a mismatch is reported instead).

### [x] E4 — Regions of interest (**M**)
- Already there: add the view as a region, the regions window (rename, colour, go, delete,
  BED import and export), regions drawn across the tracks, import from IGV sessions.
- Done: **Regions > Draw a region** (a one-shot mode: the next drag across the tracks marks the
  region, Esc cancels; outside the mode a drag pans as always), `Ctrl-R` adds the view and
  `Ctrl-Shift-R` its centre base, **More > Copy sequence** on a region (goes to it first when
  its bases are not loaded; up to 1 Mb), **More > Sort copy-number samples by this region**
  (amplification, deletion, file order; every copy-number track, one undoable edit), and
  automation (`add_region`, `draw_region`, `copy_region_sequence`, `sort_samples_by_region`).
- Not built: sorting the sample rows of mutation and variant tracks by a region.

### [x] E5 — Gene lists (**M**) *(was T5.3)*
- Done: **Regions > Gene lists**: import `.gmt` (one list to a line, with `#group=`), `.grp`,
  BED (as loci) and plain text; make, edit and delete lists; lists are kept in the user's
  settings, not in a session. **Open as panels** opens a page of the list (1 to 16 panels to a
  page, 4 by default) and the arrows open the previous and next page. Names resolve through
  the loaded annotation as the locus box does; a name that is not found is left out and
  named, so one unknown gene does not hide the rest. Automation: `import_gene_list`,
  `open_gene_list`, `remove_gene_list`, `gene_lists_window`.
- Not built: IGV's bundled lists; gzip-compressed list files; export of a list.

### [x] E6 — Sample attribute strip (**M**) *(was T5.2)*
- Done: a strip of coloured cells at the right of the track names, one column to an attribute
  (the table's first six), beside each sample row of copy-number, mutation and variant lanes
  and beside each track that has a sample (its sample key, the table's track mapping, or its
  name). It is there only while a sample table is loaded and something on screen has a
  sample; **View > Sample attribute strip** turns it off. Pointing at a cell names the
  attribute and value; clicking a cell of a sample row sorts that lane's samples by the
  attribute, and again reverses it.
- Done: **Sort tracks by** and **Group tracks by** an attribute in the sample metadata window
  (filtering tracks by attribute was already there as select, then show or hide).
- Done: sample-information files with `#sampleTable`, `#sampleMapping` and `#colors` sections
  (value colours, `*`, numeric ranges and two-colour scales), and `.trio` files, which become
  Family, Father, Mother and Relation columns that pedigree ordering reads.
- Automation: `sample_metadata` (now also sectioned text or `{"file_name", "text"}`),
  `sample_strip`, `sort_tracks_by_attribute`, `group_tracks_by_attribute`.
- Not built: a sample table from a URL (there is no shared remote text reader yet; it belongs
  with B6); choosing which columns the strip shows; sorting a variant lane's samples from the
  strip (it has its own sample-order settings); naming groups after their value.

### [x] E7 — Panels and gutter (**S/M**)
- Done: the track names column is as wide as the user makes it (drag its right edge, or
  **Settings**; 72 to 480 points, saved) and can be hidden (**View > Track names**), which
  gives its width to the tracks. A locus panel can be named (**View > Name the focused
  panel**); the name replaces `Panel N` in its header and is saved with the session.
  Automation: `track_names_width`, `hide_track_names`, panel option `name`.
- **Not built, on purpose: user-defined track panels.** IGV lets tracks be dragged between any
  number of separately scrolling panels. RGV has two panes, annotations and reads, each with
  its own way of scrolling, and track groups within them (which can be made, named, collapsed
  and dragged, and since E6 made from a sample attribute). More scrolling panes would be a
  second layout model beside that one; groups are RGV's answer to the same need.

### [~] E8 — Shell conveniences (**S**)
- Already there: reload session, genome selection from the toolbar, open a genome
  configuration, hosted genomes, restore default genes, autosave on an interval, interface
  scale, recent sessions (in Settings).
- Done: **File > Recent sessions**; **Help > User guide** (the guide shipped with the build,
  shown in a window) and **Help > About RGV** with the version; tooltip preferences (on or
  off, and the delay; with tooltips off the ring still shows what the pointer is on).
  Automation: `hover_tooltips`, `tooltip_delay_ms`, `help_window`.
- Done since: **Tracks > Reload tracks from disk** (every annotation track is closed and
  opened afresh with its settings, place and height; automation `reload_tracks`), and the
  height a new annotation track opens at (**Settings**; automation `default_track_height`).
- Not built: removing cached genomes from the interface, loading a genome from a URL in the
  Genomes menu, tooltips on click, nucleotide colours, autosave on exit as its own option.
  Reload does not re-read alignment files, which are read from disk as the view moves.

---

## 8. Phase F — IGV ecosystem compatibility

All of this is translation into RGV's typed automation model. There is one execution engine.

### [~] F1 — IGV batch scripts (**M**) *(was T5.6)*
- Done: `rgv_automation::igv_batch` reads a script into statements; a whole script becomes an
  automation batch of `igv` commands (a wait for the view to settle goes before each
  `snapshot` and `saveSession`). Each statement is turned into the RGV command it stands for
  when it runs, against the tracks then open, by the one executor. Reachable as
  `--igv-batch <file>` (report beside the script), **Tools > Run IGV batch script**, and as
  `igv` commands in any batch a control client or MCP sends.
- Runs: `new`, `genome` (a file or URL), `load` (one or several files, `name=`), `goto` (loci,
  or one gene name), `snapshotDirectory`, `snapshot` (PNG or SVG; named for the locus when
  unnamed), `region`, `sort` (base, position, strand, firstOfPairStrand, quality, readName,
  readGroup, haplotype, alignedReadLength, insertSize, pairOrientation), `group` (none,
  strand, readGroup, haplotype, chimeric, supplementary, pairOrientation, mateChr),
  `viewaspairs`, `zoomin`, `zoomout`, `remove`, `saveSession`, `echo`, `exit`; IGV-only
  tuning commands (`setSleepInterval`, `maxPanelHeight`, …) are accepted and do nothing.
- A command RGV cannot run stops the script before anything runs, naming the command and its
  line; a failure while running names the line.
- More commands run since F2 (see there). Still refused: `preference` (IGV's preferences
  have no RGV equivalent), `setSequenceStrand`, `setSequenceShowTranslation`,
  `scrollToTrack`, `fitTracks`, `showDataRange`, `setRowHeight`; `load` of a local file with
  an index anywhere but beside it. `rgv-snapshot` does not run scripts.

### [~] F2 — Fill the automation gaps (**M**)
- Done, as options any batch can set and as the IGV commands that use them: a region
  (`add_region`; `region`), a track's colour and alternate colour (`quantitative_positive_color`
  and `_negative_color`, `feature_color` and `feature_negative_strand_color`; `setColor`,
  `setAltColor`), data range and log scale (`quantitative_fixed_range`,
  `quantitative_scale_mode`, `quantitative_log_scale`; `setDataRange`, `setLogScale`),
  feature display mode (`feature_display_mode`; `collapse`, `squish`, `expand`), track height
  and name (`setTrackHeight`, `renameTrack`), sort by attribute and show attributes
  (`sort_tracks_by_attribute`, `sample_strip`; `sortByAttribute`, `showAttributes`), and
  `scrollToTop`. `load` takes `name=`.
- Done since: `overlay <name> <track>…` and `separate [<name>]` (signal tracks share a lane
  and scale; the name is kept for `separate`, as RGV makes no merged track); `colorBy`
  (strand, first-of-pair strand, insert size, pair orientation, unexpected pair, read order,
  sample, read group, library, movie, ZMW, split, YC tag, molecular annotation, bisulfite,
  `TAG <tag>`, none); `sort tag <tag>` and a trailing `reverse` on any sort, plus sample,
  library, readOrder, mateChr and supplementary; `group tag <tag>` and sample, library,
  firstOfPairStrand, readOrder, movie, zmw, linked, mappingQuality, duplicate,
  referenceConcordance, `base_at_pos` and `insertion_at_pos` with a locus; `load` with
  `format=` and with `index=` (a URL's index; a local index beside its file); `genome` by
  hosted id (`genome hg38`), URL or genome description, which the next line waits for;
  a script's `load` of an IGV session `.xml`.
- Not yet: sequence strand and translation; `scrollToTrack` and `fitTracks`; a local index
  kept somewhere other than beside its file; `collapse`/`squish`/`expand` for alignment
  tracks (RGV packs reads with the read pane's density, which has no three-way equivalent);
  `colorBy` base modification, SMRT kinetics, NOMe-seq, mapped size and link strand (RGV
  sets these elsewhere or not at all); `group` by cluster or selected.
- Not verified: `load` of a URL with `index=` (no server to test against).

### [x] F3 — IGV port protocol, opt-in (**M**) *(was T5.6)*
- Done: `--igv-port <port>` (`-p`) answers IGV's batch commands over a socket (`OK`, `ERROR …`,
  `echo`) and the HTTP links `/load` (`file`, `locus`, `name`, `genome`, `merge`), `/goto` and
  `/execute`. Each command is a line of an IGV script, run by the one executor.
- **Better than IGV.** Off unless asked for; loopback only; an HTTP request naming another
  host is refused, and so is one from a web page unless its origin was allowed with
  `--igv-port-origin`. RGV's authenticated control service remains the recommended interface.
- Not built: turning it on from a persisted setting. Files a client names are opened as given
  (the protocol has no notion of a permitted folder), which is why it is opt-in.

### [x] F4 — IGV command-line flags (**S**)
- Done: `rgv file[,file…] [locus]`, with `-g` (genome), `-l` (locus), `-n` (names, in the
  order of the files), `-b` (an IGV batch script), `-i` (accepted; RGV finds a file's index
  beside it) and `--version`. The first alignment file opens as `--bam` does and the rest as
  if dropped on the window, each recognised by what it is.
- `-p` is the IGV port (F3). URLs among the files are not opened this way yet (use `--bam` or
  **File > Open URL**).

### [x] F5 — Export an IGV session (**M**)
- Done: **File > Export IGV session** and the automation export kind `igv_session` write the
  workspace as IGV JSON: the reference (or the genome's name), every panel's locus, the
  regions of interest, and each track with its file, index, format, name, height, colours,
  scale and feature display mode. An account of what was written, approximated and left out
  is written beside it as `<session>.report.txt`. What is exported reads back through RGV's
  own IGV JSON importer as the same tracks, loci and regions (tested).
- The keys match those IGV's `JSONSessionReader` reads; an exported file has not been opened
  in IGV itself.

### [x] F6 — Sashimi comparison window (**M**) *(was T5.7)*
- **Built as a tab, not a window** (4 December 2026): View > Compare Splicing in New Tab.
  Stacked rows of coverage and junction arcs with counts, exons to scale and introns squeezed
  with their true lengths, a shared gene model, a shared or per-row scale, a minimum-reads
  control, hover and click on arcs, SVG export. One gene at a time; no panning. Not built:
  PNG export from the tab, a transcript picker, per-row hiding from inside the tab. See
  `TABS_PLAN.md`, stage 5.
- Multi-track stacked Sashimi with compressed introns, a shared gene model and vector export.
  The inline lane and its options stay as they are.

---

## 9. Phase G — Network, hubs and cloud

### [ ] G1 — Proxies, basic auth and per-host headers (**M**) **verify first**
- Honour system and environment proxies, with settings for host, port, authentication and a
  bypass list. Prompt for HTTP basic credentials on a 401 and store them in the OS keychain or
  memory only. Per-host bearer tokens and headers, settable at runtime and from automation,
  replacing the single `RGV_REMOTE_BEARER_TOKEN`.
- **First step.** Establish whether the current `reqwest` build already honours `HTTPS_PROXY`.

### [ ] G2 — UCSC track hubs and GenArk (**L**) *(was T6.1)*
- Parser for `hub.txt`, `genomes.txt` and `trackDb.txt`; public hub list; add hub from URL;
  remove hubs; track chooser; hubs embedded in genome JSON; GenArk assemblies in Genomes.
- **Better than IGV.** Hub files are fetched in parallel under a time budget, cached with HTTP
  validators so reopening is instant and works offline, and a failed hub never blocks a genome
  from opening.

### [ ] G3 — ENCODE and 4DN choosers (**M**) *(was T6.2)*

### [ ] G4 — Genome JSON completeness (**M**)
- `cytobandBbURL`, `chromAliasBbURL` (feeding B2), `twoBitBptURL`, compressed-index URLs,
  `defaultPos`, `nameSet`, and per-track properties (index URL, colour, height, display mode,
  visibility window, range, label field, search index). `.chrom.sizes`-only genomes. Full
  download of a genome for offline use, including sequence.

### [ ] G5 — Cloud storage and OAuth (**L**) *(was T6.3)*
- `s3://` with the standard credential chain and presigned-URL refresh; `gs://` including
  requester-pays; OAuth 2 with PKCE; Google Drive and Dropbox link rewriting.

### [ ] G6 — htsget (**M**) *(was part of T6.3)*
- BAM, CRAM and VCF over GA4GH htsget, through the existing range reader and cache.

---

## 10. Phase H — Specialist formats and views

Build on request. None blocks replacing IGV for ordinary sequencing review.

### [ ] H1 — Motif finder and BLAT (**M**) *(was T7.1)*
- Motif search (IUPAC or regular expression, both strands) as a streaming, cancellable scan that
  produces a feature track. BLAT as an opt-in web query from reads, clips, insertions, features
  and regions.

### [ ] H2 — More bigBed schemas and modern text formats (**M**) *(was T7.2)*
- bigInteract, bigPsl, bigChain, bigRmsk; PAF, bedMethyl, Picard interval lists, gappedPeak,
  junction BED drawn as arcs, RepeatMasker, eQTL.

### [ ] H3 — Merged lists and CRAM reference lookup (**M**) *(was T7.3)*
- `.bam.list` and `.vcf.list`; CRAM `M5`/`UR` reference lookup.

### [ ] H4 — Hi-C and contact map (**L**) *(was T7.4)*

### [ ] H5 — Circular view (**L**) *(was T7.5)*

### [ ] H6 — Multiple-alignment MAF and matrix data (**M** each)
- Multiz MAF tracks (today `.maf` always means mutation MAF; B6's sniffing must tell them apart).
  Multi-sample numeric matrices: GCT, `.igv`, `.cn`, `.xcn`, `.snp`, `.loh`.

### Not planned
Kept out unless a concrete workflow asks for them: FigWig, RNA secondary structure and SHAPE,
Cufflinks, GISTIC, Birdsuite, dRanger, Bionano SMAP, SPRITE clusters, DSI, GenBank, legacy
`.genome` archives, UCSC session files, FTP, `data:` URLs, Tribble `.idx` indexes, legacy
"load from server" trees, IGV's clustering experiment, and igvtools `count`/`toTDF`/`sort`
(`samtools`, `bcftools`, `tabix` and `bedtools` cover these; index building is in B7).

---

## 11. Decisions needed before work starts

1. **Duplicate and QC-fail default (B1).** Recommended: exclude both for new tracks, as IGV does,
   and leave existing sessions unchanged. This changes coverage numbers for new tracks, which is
   why it needs a decision rather than a quiet change.
2. **Genotypes shown by default (A5).** Recommended: yes for files with samples, once A3 lands.
3. **Soft-masking default (A8).** IGV always shows masked bases in lower case; RGV defaults off.
   Recommended: keep RGV's default and the toggle.
4. **Legacy path or tile pipeline (Phase D).** Track features added to the legacy path will need
   porting if tiles become the default. Recommended: decide the tile pipeline's future before
   D1, and until then put new layout logic in shared functions both paths call.
5. **This plan and the existing roadmap.** `docs/internal/plans/RGV_IGV_PARITY_ROADMAP.md` is
   referenced from `FEATURES.md` and was not reconciled with this document.

## 12. Evidence

The six audit reports behind this plan (per-item IGV and RGV file and line references) were
written to a temporary session directory. If they should be kept, copy them into
`docs/internal/` before that directory is cleaned up.
