# Feature wishlist

Features we would like RGV to have, described from the user's side: what it should do and why.
How we intend to build them is in [FEATURE_PLAN.md](FEATURE_PLAN.md). Each entry says what RGV
already does today, so the gap is clear.

Status: **wanted** (not started), **partial** (some of it exists), **planned** (in the plan).

## 1. Find a read by its name — done (the read-name index is still optional and later)

**What:** type a read's name (its ID, the BAM `QNAME`) and go straight to it, with the read
selected and its details shown.

**Why:** read IDs come from many places (a variant caller's supporting reads, a pipeline log, a
colleague's message, a Nanopore run report), often without a position.

**How it should behave:**

- A **Find read…** command, in the command palette (⌘K / Ctrl+K) and the read right-click menu,
  with a choice of where to look:
  - **Loaded reads:** the reads in and around the view. Instant.
  - **A region:** a locus, a gene, or the current chromosome. Seconds.
  - **Whole file:** every read, unmapped reads included. Minutes on a whole-genome file, with
    progress and a Cancel button.
  - **Auto** (the default) tries the cheap scopes first and only offers the whole file, with a
    time estimate, when they find nothing. It never starts an expensive search on its own.
- One hit is enough: a read's other alignments (supplementary, secondary, its mate) are found
  from the hit itself, through its `SA` tag and mate position, so a whole-file search can stop
  at the first match.
- For files on a server, the search runs on the server, in parallel, and only matches cross the
  network.
- Names match leniently: Illumina `/1` and `/2` suffixes and trailing comments are ignored.
- Results appear as they are found: each alignment's position, kind (primary, supplementary,
  secondary, mate), strand and mapping quality. Choosing one goes there and selects the read.
- Not in the Locus box: Illumina names contain colons and would be mistaken for positions.

**Later, optional:** a read-name index for a file, built once with a full pass, after which any
name is found instantly. It can be gigabytes for a whole genome, so it must be opt-in and stored
where the user chooses.

## 2. View chimeric alignments in split screen — done

**What (as in IGV):** right-click a split (chimeric) read and choose **View chimeric alignments in
split screen**. The view becomes one panel per part of the read, side by side, each centred on
that part, with the read highlighted in all of them.

**Today:** the read menu has **Open supplementary segments**. It *adds* a panel for each other
segment beside the panels already open, selects the read in each, and opens at most as many as
fit under the 16-panel limit, reporting "Opened N of M". There is no IGV-style split view.

**Wanted:**

- A **View chimeric alignments in split screen** entry that *replaces* the current panels with
  one panel per segment, the clicked segment included.
- Panels ordered by the segments' order along the read (the order the molecule was sequenced
  in), with genome order as an alternative.
- Each panel padded around its segment, so the junction is visible and the read is not pinned to
  the panel edge. Each panel is labelled with its segment (contig:position, strand, which part
  of the read).
- The read highlighted in every panel.
- **Back to previous view**, restoring the panels as they were.
- More segments than fit: say so up front and let the user choose, rather than silently opening
  the first few.

## 3. Supplementary alignments diagram — done

**What (as in IGV):** right-click a split read and choose **Show diagram of supplementary
alignments**. A diagram shows the whole read as a bar along its own length, coloured by which
part aligns where, next to where each part lands on the genome: contig, position, strand. It
makes rearrangements (translocations, inversions, large deletions) readable at a glance.

**Today:** the **Properties** panel shows a small supplementary chain diagram for the selected
split read, built from its `SA` tag, and clicking a segment in it goes there. There is no
right-click entry, and the diagram is constrained to the Properties panel's width.

**Wanted:**

- A **Show supplementary alignments diagram** entry in the read right-click menu that opens the
  diagram in its own resizable window.
- Two views: **read order** (the read from start to end, each part coloured and labelled with
  where it aligns) and **genome order** (the alignments along the reference, with arrows for
  strand).
- Labels on every part: contig and position, strand, mapping quality, and the clipped lengths at
  each end.
- Hover for details. Click a part to go there, or open it in a new panel.
- Works for files on a server too. The `SA` tag is among the tags lean reads keep.

## 4. Working with files on a cluster — from testing on a real cluster

These came out of testing `rgv-serve` (ADR 0010) with a 52 GB whole-genome CRAM and long-read
BAMs on the cluster.

### 4.1 Zooming in should not wait for reads nobody needs any more — done

When the user zooms in, RGV abandons loading the wider area. But the server may already have
sent, or queued, up to 16 MB of reads for it, and those must still arrive before the reads for
the new area. That is several seconds on a slow link.

- The server should drop queued reads for a cancelled request instead of sending them.
- The server's head start should be much smaller (1–2 MB): enough to keep the link busy, small
  enough that a cancel wastes a fraction of a second.

Done: on the cluster CRAM, zooming in to 1 kb while a 20 kb view's reads were still streaming
settled in 0.3–0.4 s.

### 4.2 Reads loaded for too wide an area after zooming in — not a bug

The default margin loads one view-width of reads on each side (three times the view). The
nine-times spans seen while testing came from a saved setting: the read browsing buffer was
400%, four view-widths on each side, and the prepared spans matched it exactly. Over a network
that setting costs three times the bytes of the default, which is what 4.5 addresses.

### 4.3 Say why a file could not be opened — done

When a file fails to open (no permission, wrong path, server version mismatch), its reader
stops, and the track shows "the engine actor is disconnected" on every later request instead
of the real reason. The track should keep showing the original error, for example "Permission
denied: …".

### 4.4 Smaller reads over the network — measured; not built, one option open

The guess was that sending bases as differences from the reference (as CRAM does) would cut
transfer about four-fold. Measured on 28,579 reads of the whole-genome CRAM
(`rgv-served-bench --anatomy`), re-encoded as the protocol sends them (postcard, then zstd as one
stream), the compressed bytes split as:

| Part | Share |
|---|---|
| Base qualities | 69% |
| Bases | 13% |
| Names | 8% |
| Tags | 4% |

zstd already compresses bases well, so encoding them against the reference saves only 8%: not
worth a wire-format change. Qualities are the lever, and lossless packing does not beat zstd.

**Open decision:** binning qualities to Illumina's eight levels would save 47%, but it changes
the data RGV shows (quality shading and minimum-base-quality filters would see binned values).
It could be an opt-in setting for files on a server.

### 4.5 A smaller default read margin for server files — done

One view-width on each side is generous over a network. Half a view-width would halve the bytes
for a small cost in pre-loaded panning room. Settings now has a separate **Read browsing buffer
for files on a server**, half a view on each side by default; the local setting is unchanged.

### 4.6 Faster coverage for wide views of big files — mostly done

Exact coverage over a wide region of a whole-genome file means decoding every read there: five
minutes for one chromosome on one thread. Wanted:

- Coverage work in its own lane on the server, so reads, reference and tracks never wait behind
  it.
- Coverage split across all the server's threads.
- A cheap overview, from the file's index, shown until exact coverage is ready.

Done: coverage runs on readers of its own on the server, so reads never wait behind it, and a
coarse tile is computed as its children in parallel and merged exactly. Exact coverage of
chromosome 21 of the whole-genome CRAM took 52.5 s before and 16.8 s after on four threads (8
threads: 14.6 s; 16: 18.9 s on the shared login node, so four stays the default). Still open:
the index overview as a stand-in while exact coverage computes.

### 4.7 Deferred

- **A coverage cache on the server.** Bounded, coarse levels only (about 20 MB per genome), in a
  folder the user chooses. Deferred: home directories on clusters are small.
- **Running `rgv-serve` on a compute node.** Through `srun` from the login node, or by `ssh` to
  the node, with thread defaults taken from the Slurm allocation. Deferred until wanted.
