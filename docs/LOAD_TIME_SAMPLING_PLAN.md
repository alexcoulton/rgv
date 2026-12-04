# Load-time read sampling: plan

Status: proposed, 3 December 2026. Nothing in this plan is built.

## 1. The problem in one paragraph

RGV keeps every read of a loaded stretch in memory, in full, and only afterwards chooses which
to draw and works out coverage and the other counts. Downsampling therefore tidies the picture
but saves no memory. At a deep place the reads do not fit the cache and RGV shows none of them.
IGV, on the same file, shows a sample across the whole region, because it counts every read as
it loads and keeps only the sample.

Measured on `ENCFF686MTA.bam` (ENCODE RNA-seq) at GAPDH, `chr12:6534000-6539000`:

| | Value |
|---|---|
| Reads in the 5 kb view | 998,590 |
| Reads RGV would draw (100 per 50 bases) | about 13,000 |
| Memory RGV asks for | about 410 MiB |
| Memory the default 512 MiB budget allows reads | 410 MiB |
| Result | refused, by 71 KiB |

## 2. Goal and non-goals

**Goal.** With downsampling on (the default), memory follows the reads that are drawn, not the
reads that exist. The picture and every count stay exactly as they are today.

**Non-goals.**

- "Show every read" (Complete) mode is unchanged. It needs every read and keeps its limits.
- No change at ordinary depth, where every read is drawn anyway.
- No change to which reads the sampler picks.

## 3. How it works today

Sources: a code survey made for this plan, plus direct reading. File and line references are
as of commit `3dc19ae`. Items marked *(survey)* were reported by the survey and not re-read.

- **Loading.** The source scans each read cheaply (position, CIGAR, flags), decides whether it
  is eligible, and keeps eligible reads in full up to a limit
  (`crates/rgv-hts/src/backend_record.rs:1341-1420`). With downsampling on, that limit is ten
  million (`crates/rgv-core/src/session.rs:2561`), so in practice everything is kept.
- **Storage.** Each read is stored in two parts: placement (about 200 to 230 bytes) and a
  payload of sequence, qualities and tags (about 400 to 450 bytes for a short read, tens of
  kilobytes for a long read with modification tags). Payload is all-or-nothing for a whole
  chunk, not per read *(survey: `evidence.rs:17-22`, `payload.rs:15-61`)*.
- **Counts.** Depth, alleles, junctions, pairs and modifications are computed after loading,
  from every retained read *(survey: `scene_build.rs:325-391`, `store.rs:784-1355`)*. Alleles
  and modifications need sequence, qualities and tags.
- **Sampling.** Reads are placed in fixed 50-base windows by start. In each window the reads
  with the smallest stable hash of their name are kept, up to 100. A template's first decision
  is carried to its other alignments, so a pair is never split
  (`crates/rgv-alignment-scene/src/sampling.rs:76-139`). The sampler does not need the reads
  it declines, only its decisions *(survey)*.
- **Recounting.** A filter change, or zooming in to where per-base detail switches on,
  recomputes from memory without reading the file again *(survey: `reconcile.rs:113-117`)*.

IGV's loader does the counting and the sampling in one pass, per read
(`AlignmentTileLoader.addRecord`): coverage, then junctions, then keep or drop.

## 4. Design

### 4.1 Principle

For each read as it comes off the file:

1. Add it to the counts the current view needs.
2. Ask the sampler whether it is drawn.
3. If drawn, keep it in full. If not, keep only its placement.

### 4.2 Counts tallied at load

| Count | Needs | Notes |
|---|---|---|
| Depth | placement, read name, mate fields | Overlapping mates count once: see 4.3 |
| Junctions | placement, strand tags | |
| Pairs | placement | |
| Alleles | sequence, qualities | Only where per-base detail is on |
| Modifications | sequence, modification tags | Only where modifications are shown |

A tally belongs to one loaded stretch under one set of counting rules (filters, base-quality
floor, mate policy). The existing filter summary already works this way, from counters made at
load *(survey: `filter_summary.rs:62-129`, `coverage.rs:7-15`)*, and the coverage pyramid is a
second precedent for depth.

### 4.3 The mate rule

Depth counts the overlap of two mates once. Today both mates are in memory when depth is
computed. While streaming, the first mate arrives before the second.

Proposed: because placement is kept for every read (4.4), depth, junctions and pairs can be
tallied from placement once the stretch is loaded, exactly as today, with no change to the
rule. Only alleles and modifications, which need payload, are tallied as reads stream. Their
mate handling needs the first mate's bases at the overlap when the second arrives; a small
table of pending mates, keyed by name and dropped once the scan passes the mate's position,
supplies that.

This is the part of the design most likely to produce a subtle wrong number, and it gets its
own verification (section 7).

### 4.4 What is kept

| | Drawn reads | Undrawn reads |
|---|---|---|
| Placement | kept | kept |
| Sequence, qualities, tags | kept | not kept |

Keeping placement for every read is a deliberate first step. It leaves these working from
memory, unchanged: finding a read by name, filters on position, strand, flags and mapping
quality, re-running the sampler after a filter change, and export (which already re-reads the
file for the records themselves).

Expected saving at GAPDH: from about 410 MiB to about 220 MiB of placement plus about 6 MiB of
payload. That fits the default budget. A place with more than roughly two million reads would
still not fit; section 6, stage 7 covers that.

This needs payload to be per read, not per chunk, which is a change to the store.

### 4.5 When counts must be tallied again

A tally is fixed when the stretch is loaded. These need the stretch read again:

- A filter that depends on tags or on the read's bases.
- Zooming in to where per-base detail switches on, if alleles were not tallied at load.
- Turning modification display on.

To make the common case free, alleles are tallied at load whenever the loaded stretch is
narrow enough that per-base detail could be asked for without a new load.

### 4.6 When a declined read is wanted after all

A filter change re-runs the sampler, which can pick a read it declined before. That read has
placement but no payload. Its payload is fetched from the file by its recorded position. The
same route serves any feature that needs the full detail of an undrawn read.

### 4.7 Which reads are drawn: decided 3 December 2026

Sampling at load has to give the same answer for a read however the view was reached, because
the answer now decides whether the read's payload is kept. Today's rule has two parts: the
100 lowest name hashes in each 50-base window, and a pair's mates following whichever was
decided first. The second part depends on which mate was met first, so on where loading began.

Agreed:

1. **Each read is decided in its own window.** A pair can have one mate drawn and the other
   not, only where a window holds more than 100 reads.
2. **In "view as pairs", every pair drawn is whole.** The other mate's payload is fetched from
   the file when it was not kept (4.6).
3. **A read asked for by name is always drawn**: a mate gone to, a read found by name, a piece
   of a split read. Built on today's sampler already (`sought_template` in the layout
   contract): the read takes one of its window's places. Before this, a read sought in a deep
   place could be left out of the sample and so not appear.

Rule 1 is not yet in force: today's sampler still carries a mate's decision. It changes when
sampling moves to load, so that the picture changes once.

One refinement found while building: the drawn set need not equal the kept set. The loader can
keep the payload of a little more than the sampler will draw, and any drawn read whose payload
was not kept is fetched (4.6). That makes the loader's choice a prediction with a safety net,
not a second authority that must agree with the layout exactly.

## 5. What changes for someone using RGV

| Situation | Today | After |
|---|---|---|
| Ordinary depth | reads shown | the same |
| Deep place, downsampling on | "too many reads" | a sample of reads shown |
| Coverage, junctions, allele counts | exact | exact |
| Filter on position, strand, MAPQ | instant | instant |
| Filter on a tag or on bases, at a deep place | instant | re-reads the stretch |
| Zoom in to per-base detail, at a deep place | instant | instant if tallied at load, else re-reads |
| "Mark reads with this base here" | all reads | re-reads the stretch |
| Hover: insertion and deletion counts | all reads | from a tally |
| Quick consensus | recounts on every redraw | from the allele tally |
| Complete mode at a deep place | refused | refused, as today |

## 6. Stages

Each stage ends with the full suite passing and is useful or harmless on its own.

**Stage 1. Measure.** A repeatable measurement at three places (ordinary depth, GAPDH, a
long-read locus): peak memory, time to first reads, time to settle. Recorded in this file.
*Done when* the numbers are reproducible within a few percent.

*Stage 1 result, 3 December 2026.* Optimised build at `3dc19ae`, Apple M4, three runs each,
with `benchmarks/load-sampling/measure.py` (it starts RGV at an empty place, goes to the view,
and times until the count of reads held stops changing, sampling resident memory throughout).

| View | Cache | Outcome | Time (s) | Peak resident (MiB) |
|---|---|---|---|---|
| TP53, `chr17:7668000-7688000` (RNA-seq) | 512 | 17,579 reads held | 0.37, 0.40, 0.42 | 147, 192, 209 |
| GAPDH, `chr12:6534000-6539000` (RNA-seq) | 2,048 | 970,154 reads held | 3.04, 3.18, 3.19 | 1,012, 1,088, 1,128 |
| GAPDH, same view | 512 | refused | 1.05, 1.07, 1.07 | 541, 631, 632 |
| Long reads, `chr20:100000-150000` (mean 15.6 kb) | 512 | 1,278 reads held | 0.95, 1.03, 2.51 | 437, 531, 652 |

Times agree within a few percent, except the first long-read run. Resident memory is noisier:
the process had 63 to 260 MiB resident before the view was asked for, depending on how much
start-up work had finished, so peaks are comparable to within about 100 MiB, not a few percent.
Three things the numbers show: holding GAPDH's reads costs about 1 GiB of real memory, more
than twice the 410 MiB the reads alone were reported to need; a refusal there takes about a
second and still fills 540 to 630 MiB on the way; and 1,278 long reads cost as much as several
hundred thousand short ones.

**Stage 2. Tally alleles and modifications at load, in shadow.** Compute them while
streaming, alongside the existing computation, and compare. Nothing shown changes.
*Done when* the two agree on every position of the test corpus and at the three measured
places, including pairs whose mates overlap.

*Stage 2 result, 3 December 2026.* Both counts turned out to be nearer to this than the plan
assumed. The per-base (allele) count was already a loop over reads in listed order, with the
mate overlap handled as the reads go by (`AlignmentMateOverlapCollapser`), and the
modification count was already built one read at a time (`ModificationSummaryBuilder`). The
allele loop is now `AlleleTally` (`allele_summary.rs`): `add` one read, `finish` for the bins.
The existing builder uses it, so the two cannot differ, and the suite passes unchanged (2,634).
What is not yet done is feeding either tally from the loader instead of from reads already
held: that needs the loader-side driver, which belongs with stages 4 and 5.

**Stage 3. Use the load-time tallies.** Allele and modification summaries, quick consensus
and the hover counts read the tallies. The existing computation stays as a check in tests.
*Done when* the picture is pixel-identical on the snapshot tests.

*Stage 3 design, 3 December 2026, after reading the build path.* Why it matters: per-base
counts are built a whole summary tile at a time (32,768 bases), so zooming in at GAPDH asks
for the bases of every read of the gene, and is refused on the default budget. Four things
stand between a loader-side tally and a right answer, each with its answer here:

| Obstacle | Answer |
|---|---|
| A block already held is skipped by the next load, so its reads never pass a tally | A load that tallies does not skip: it decodes every block of its stretch (held blocks are recognised and not stored twice) |
| A tile is often loaded in pieces, and counting overlapping mates once does not add up across pieces | A load that tallies always covers whole tiles (the loaded stretch is already tile-aligned) and never only a missing edge |
| The file lists equal-start reads in another order than memory does, and which mate counts in an overlap depends on that order | The tally holds back reads sharing a start and adds them in memory's order (start, end, file position) |
| Settings that change the counts (base-quality floor, mate rule, filter) rebuild today without touching the file | The tally's settings are part of what the load promises, so a change asks for a new load. A stretch loaded with every read's payload still serves any setting from memory |

How it is carried: the rule for drawn-reads payload gains the tally's settings and tile
width. The loader keeps one `AlleleTally` per tile, feeds every eligible read that passes
the view's filter before thinning it, and on completion hands the finished tiles to the
store, which files them where the summary stage already looks (`exact_allele_summary`'s
cache). If such a tile has been evicted and the reads no longer hold bases, the stretch is
loaded again rather than failing.

*Done when* tiles tallied at load equal tiles computed from memory on the test corpus,
including overlapping mates across block boundaries, and zooming in at GAPDH shows per-base
coverage on the default budget.

*Stage 3 result, 3 December 2026.* Built as designed above. Where a sampled view shows
per-base detail, the load takes the counts as its reads go by and the bases of undrawn reads
are then let go.

- Counts taken at load equal counts from reads held in memory: a test over 60 generated
  cases, and in the app at 300 positions of a million-read pile (after zooming, panning and
  returning) and at 400 positions of real paired-end exome data at TP53. No position differed.
- The million-read pile, zoomed in to 300 bases, shows per-base coverage on the default 512
  MiB budget. Before, that view was refused.
- Found on the way: the desktop accepted a published scene only if its payload contract was
  exactly the one asked for, while the engine reuses reads held with more. After zooming in
  and out again the reads never appeared. The desktop now judges it as the engine does.
- Found on the way: a load that restarts kept its thinner from the abandoned pass, which
  counts each read it is offered. It now starts afresh.

Not done in this stage: quick consensus and modification counts still read reads held in
memory (quick consensus asks for every read's payload; reads carrying modification tags are
never thinned). Crossing into per-base detail loads the stretch again, since counts cannot
be taken from reads already let go; taking them at every load of a narrow stretch (4.5)
would avoid that.

**Stage 4. Payload per read.** The store accepts a chunk in which some reads have payload and
some do not, and every consumer that asks for payload handles its absence.
*Done when* a chunk with mixed payload round-trips and every consumer in section 8 has a test
for the undrawn case.

*Stage 4 progress, 3 December 2026.* Two of its parts are in, neither used yet:

- A payload batch can keep the payload of only some of its records
  (`AlignmentPayloadBatch::keeping`, `e4c1558`). A record let go reads as not loaded, and
  asking for its tags is an error, never "no such tag".
- A payload contract has a scope, every read or drawn reads only (`PayloadScope`). A block
  holding payload for some reads is accepted under the second and refused under the first;
  held-for-every-read serves a need for the drawn ones, never the reverse.

Still to do in this stage: an evidence root built under the drawn-reads scope, and each
consumer in section 8 handling a read whose payload is not held.

*A first working version, 3 December 2026 (stages 4 and 5 together, in part).* The loader now
thins each block as it packs it, when the view asks for payload of the drawn reads only.

- **The rule** (`DrawnReadsThinner`): a read keeps its payload if, when met, it is among the
  100 lowest-priority reads met so far in its window. That set always contains what sampling
  draws, in whatever order and in however many pieces a window loads, and is a few hundred
  reads where a window holds tens of thousands. Only reads the view's filter passes are
  ranked, since those are what sampling chooses from: a first version ranked every read in the
  block and left out eight reads of 3,668 it should have kept, found by comparing the drawn
  reads with an untouched build.
- **Kept regardless**: a read sought by name; any read carrying base-modification tags. A
  read let go still answers for the strand tags junction counts read.
- **When a view asks for it**: reads are sampled, and nothing shown is decided from the bases
  or tags of reads not drawn. So not with per-base detail (under 2 bases a pixel), quick
  consensus, view as pairs, linked reads, a grouping, a sort other than by start, IGV packing,
  or a filter on tags or bases. Those views ask for every read's payload, and the store's
  existing route re-reads the stretch.
- **Checked** on a local pile of 5,873 reads: the same 3,668 reads on the same rows as an
  untouched build. **Not yet measured** at GAPDH: the drive holding that file was not
  connected.

*Tried on a local pile, 3 December 2026.* A made-up file of a million 100-base reads in
5,000 bases, release builds, default 512 MiB budget: the build before this work refuses
("Too many reads"); this one draws a sample of the pile over exact coverage, and reports all
1,000,000 reads counted.

Memory could not be measured properly that day: the machine was swapping heavily (16 GB of
swap in use), which makes resident-memory readings meaningless, and the GAPDH file was not
connected. Two things were seen and need a proper measurement:

- **Graphics memory, not the read store, is the large peak.** Going to the pile, the
  process's footprint peaks near 4.9 GB, of which about 3.8 GB is graphics memory
  (`IOAccelerator (graphics)` in `vmmap -summary`), falling back within seconds. The build
  before this work does the same, at either budget, and even when it refuses the reads, so
  it is not the drawn reads. Going to an empty place peaks under 1 GB. Nothing in the cache
  budget counts this memory. Cause not yet found.
- **The heap seemed to peak around 1 GB** while the pile loaded. This was first put down to
  a block's payload being decoded whole before it is thinned. That is wrong: the loader
  already works one physical block (a few hundred reads) at a time, so the unthinned
  payload in hand is small. The reading itself was taken on a swapping machine and
  includes freed memory not yet returned; it needs taking again before anything is built
  on it.

`measure.py` did not work on this file (the view stayed on "checking" while it polled);
why is not known.

*GAPDH, and where the memory really was, 3 December 2026.* With the drive back, GAPDH
(`chr12:6534000-6539000`, 970,154 reads) loads on the default 512 MiB budget and draws a
sample. The read store was still 380 MiB, so the app's own ledger was read by kind:

| MiB | what |
|---|---|
| 228 | positions of every read (names 46, source positions 24, alignment descriptions 27, a 56-byte handle per read 54, the rest fixed columns) |
| 103 | the list of reads passing the view's filter: a 56-byte handle per read, held by two roots |
| 47 | payload after thinning, of which about 37 is per-read bookkeeping for reads let go |
| 2 | row layout |

Two of these were duplication and are gone: the filter list is one bit a read, and a block
derives its handles from the revision and positions it already holds. The store is now
223 MiB at GAPDH. The refusal message's "they need N MiB" is the store's pinned total at the
moment of refusal, not what the view would need; it under-reads when loading stops early.

Still to take, in order of size: the per-read bookkeeping of a thinned payload (about 37
MiB), columns a position-only record never uses (about 13), and slack in names and
alignment descriptions (about 16).

What this leaves of the plan: per-base and modification counts taken at load, so that
zooming in at a deep place does not need every read's payload (stage 3); fetching one read's
payload on demand (4.6), which view as pairs and "mark reads with this base" need at such
places; the per-window count of reads left out; and stage 6.

*The views that still loaded everything, 3 December 2026.* Read through one by one, most
needed nothing from undrawn reads after all.

- **Grouping and sorting.** Sampling runs before either and does not depend on them; group
  and sort keys are read only from the reads that are drawn. Both now use the thinned load
  unchanged.
- **View as pairs and linked reads.** Sampling there keeps templates whole: a read follows
  the decision made for its template where it was first met. The loader now follows the
  same rule as it goes (`WholeTemplates`): a window is settled once the load has passed it,
  so the decision for a later mate is known exactly when the mate arrives, and no read has
  to be fetched afterwards. Such a load reads its whole stretch in one pass.
- **A filter on a tag.** Judged as each read loads; the tags the filters read are kept for
  every read, so the filter stage can still be judged over reads let go.
- **Quick consensus.** It counted bases for itself from reads in memory. It is only ever
  applied with per-base detail, under the same counting rules, so it now reads the tile
  the load tallied: an evidence root built under a tallying contract carries those tiles.
  (A first version had every root carry every cached tile, which kept them charged past
  eviction; the store's accounting property test caught it.)
- **Still every read in full:** a filter on mismatched bases (it needs the reference at
  load), IGV packing, and Complete sampling.

Checked on paired-end exome data at TP53 under ten layouts (plain, pairs, linked, four
sorts, two groupings, grouping with pairs): the same reads on the same rows as the same
build holding every read in full. A test of 80 generated cases holds the whole-template
loader to the sampler's own answer.

Fetching one read's payload on demand (4.6) turned out not to be needed for any of this and
is not built.

**Stage 5. Sample at load.** The sampler runs as reads stream; undrawn reads keep placement
only. Declined reads wanted later are fetched by position.
*Done when* GAPDH shows reads on the default budget, the drawn set is identical to today's on
the test corpus, and memory at GAPDH is under 250 MiB.

Also in this stage: **how many reads were left out, window by window.** The sampler knows, for
each of its windows, how many reads it declined. That count is kept with the loaded stretch and
shown where the sample is thin against the real depth, as IGV marks its downsampled intervals.
Today RGV gives one total for the whole view. *Done when* the count per window is exact on the
test corpus and a deep place shows where reads were left out.

*Done, 3 December 2026.* The row atlas counts, once and on the worker, each sampling window
in which fewer reads hold rows than were eligible (`SamplingShortfall`). The read pane draws
a strip over those stretches, neighbouring windows merged, with a card on hover. Seen in the
app over the local pile; the hover card is covered by a test of its text, not by a pointer
in the running app.

Filters are applied after loading today. Counts must cover only the reads that pass, so the
filter is evaluated as reads load too. This was not in the first draft of the plan.

**Stage 6. Remove what this makes unnecessary.** The retry without per-base detail and the
flag that quietens the idle-worker check while it is in flight (commit `3dc19ae`) come out.
The notice and its buttons stay, for Complete mode.

*Stage 6 done, 3 December 2026.* The retry without per-base detail, the remembered refused
view and the flag that quietened the idle-worker check are removed. Per-base detail no longer
costs memory in a sampled view, and in the views that still hold every read it never did, so
the retry had nothing left to give. A real refusal was provoked (the million-read pile on a
128 MiB budget, zoomed in): it settles on the notice with its buttons, coverage stays, and
no liveness failure is raised.

*Stage 7 not built, 3 December 2026.* It was conditional on need. After the cuts above the
read store at GAPDH (970,154 reads) is 223 MiB against a cap of 410 on the default budget,
so the default now holds about 1.8 million spliced reads in one loaded stretch, and each
further 512 MiB of budget about 2.2 million more. Dropping placement would cost finding a
read by name, filters on position and re-sampling after a filter change at such places. If
a place of several million reads becomes ordinary, the first thing to take is the 46 MiB of
read names of undrawn reads (kept only for sampling priority and find-by-name), before the
positions themselves.

**Stage 7, only if needed. Drop placement for undrawn reads at extreme depth.** Above a
threshold of reads per stretch, undrawn reads are counted and not kept at all. Find-by-name
and placement filters then re-read the file there.

## 7. Verification

- **Shadow comparison (stage 2).** The new tallies must equal the existing summaries exactly.
  This is the main defence against a subtle counting error.
- **Same picture.** Snapshot tests before and after; the drawn set compared read by read.
- **IGV comparison harness** (`benchmarks/igv-comparison`), which already compares rows read
  by read, re-run after stage 5 in Complete mode to confirm that mode is untouched.
- **Measured memory and time** from stage 1, repeated after stages 3 and 5.

## 8. Features that touch undrawn reads

From the survey; each needs a decision recorded and a test at stage 4.

| Feature | Uses today | After |
|---|---|---|
| Find read by name, select by name | placement of all reads | unchanged (placement kept) |
| Split-read lookup from a found read | SA tag of that read | fetch its payload by position |
| File export | identities of all reads, then the file | unchanged |
| Automation read export | full payload of all reads | fetch from the file |
| "Mark reads with this base here" | sequence of all reads | re-read the stretch |
| Modification legend | tags of the first 10,000 reads | from the tally |
| Marked-read resolution | names of all reads | unchanged |
| Grouping, sorting, colouring, linking | drawn reads only | unchanged |

*Worked through, 4 December 2026.* This list was not gone through item by item when
thinning went in, and two things on it broke. Both are fixed.

| Feature | What happened | Now |
|---|---|---|
| Automation read export, alignment search | Asked for whole records of every read and were told "unavailable" under a thinned load | The command has the panel hold every read (`every_read_wanted`), waits for the view to rest, runs, and lets go. Same 3,581 records as the build before on the local pile |
| "Mark reads with this base here" | The same route | The same switch, with the marking carried out once every read is held. Seen to colour the same reads as the build before |
| Inserted sequences in the coverage hover and inspector | Read the bases of every read over a position; a read let go answered with `N`s, silently | Counted as reads load, with the per-base tally (`InsertedSequences` on the tile), from one definition shared with the in-memory count. A test of 40 generated cases holds the two equal |
| Deletion and soft-clip counts in the hover | Read the alignment description only | Unaffected: that is kept for every read |
| Find by name, marked-read resolution, file export | Placement only | Unaffected |
| Modification legend | Reads carrying modification tags are never let go | Unaffected |

Fetching one read's payload on demand (4.6) was not what these needed: they read every
read, so they ask for every read. At a place too deep to hold them all, they report that
the reads are not available, as they did before this plan.

Not checked in the running app: the inserted-sequence list itself (covered by the test).

## 9. Risks and open questions

1. **Mixed payload in one chunk** changes an invariant of the store (a chunk satisfies its
   payload contract, or is rejected). The size of this change is not yet known; it is the
   first thing to scope in stage 4.
2. **The allele tally's mate handling** (4.3) must match the existing rule exactly.
3. **A template's decision carried from its first-seen alignment** depends on which alignment
   is seen first. Sampling at load must give the same answer as today's left-to-right pass.
   If it cannot, the alternative is a rule that depends only on the name and the window, which
   would change which reads are drawn; that would need agreement first.
4. **Cost of counting alleles during the scan.** Decoding sequence for every read makes the
   scan slower. Not measured. Stage 1 gives the baseline and stage 2 the cost.
5. **Remote and served files, and CRAM**, load through other paths. Each needs checking.
6. **The engine treats "every eligible read is retained" as the meaning of a loaded stretch**
   *(survey: `coverage.rs:33-60`)*. Its reuse checks need a second notion: counted in full,
   retained as sampled.
7. **Sessions and presets** need no change if the sampling setting keeps its meaning. To be
   confirmed.

## 10. Related, and not part of this plan

- The default cache budget (512 MiB). Raising it to about 2 GiB would make GAPDH work today
  and is independent of this plan. Not decided.
- "Refuse early": stopping the keep during the scan once the budget is plainly exceeded. It
  makes a refusal quick and gives an exact count. It was set aside as a patch over the problem
  this plan removes; it would still help Complete mode and could be revisited after stage 5.
