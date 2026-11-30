# Feature plan

How we intend to build the features in [FEATURE_WISHLIST.md](FEATURE_WISHLIST.md), in order.
Each step says what changes, where in the code, how it is tested, and when it is done. Sizes are
rough: **S** is about a day of work, **M** a few days, **L** a week or more.

Every step ends with the full test suite passing and a commit. Steps that change behaviour on a
server are also checked against the cluster: the 52 GB whole-genome CRAM, the panel BAM, and the
long-read BAMs.

## Order and reasoning

1. **Cluster responsiveness fixes (4.1–4.3).** Small, and they affect every session on a
   cluster today.
2. **Find a read by name (1).** The largest new feature. Its whole-file search shares machinery
   with parallel coverage.
3. **Split screen (2) and the supplementary diagram (3).** Both extend code that already exists.
4. **Smaller reads over the network (4.4)** and **the server-file margin (4.5).**
5. **Faster coverage (4.6).**
6. **Deferred items (4.7)**, only when wanted.

## Step 1: cluster responsiveness — S each

### 1a. Drop stale reads and shrink the head start (4.1)

- **Server** (`crates/rgv-remote-server/src/lib.rs`): the writer thread drops queued stream
  items whose request has been cancelled. `Connection::send` tags frames with their request id;
  the writer checks the in-flight map before writing.
- **Protocol** (`crates/rgv-remote-protocol/src/message.rs`): `Credit::INITIAL` becomes about
  2 MB in up to 256 items.
- **Test:** an in-process server with an injected slow link (the benchmark's delay pipe). Start
  a stream over a wide region, cancel it, start a narrow one, and assert the narrow one's first
  block arrives within one round trip plus its own transfer.
- **Done when:** a zoom-in on the WGS CRAM over the real link starts drawing within about a
  second, measured with `benchmarks/served` and by hand.

### 1b. Find and fix the over-wide scene after zooming in (4.2) — resolved, not a bug

The prepared spans matched the saved read browsing buffer of 400% exactly. No code change.

- **Reproduce:** with automation, go to a 1 Mb view, then a 20 kb view, and read
  `scene_prepared_start/end` from `describe_workspace`. Repeat across widths and contigs.
- **Suspects:** the preparation camera's span right after a zoom (`crates/rgv-session/src/
  alignment/lanes.rs`, `viewport.resized`), and the coordinator keeping a wider prepared
  interval (`crates/rgv-engine/src/alignment_scene_coordinator/lane/camera.rs`,
  `prepared_interval`).
- **Test:** a session-level test that zooms in from a wide view and asserts the prepared span is
  the view plus the configured margin on each side.
- **Done when:** the prepared span always follows the new view.

### 1c. Keep the real open error visible (4.3)

- When the scene, coverage or track worker reports an open failure, the session marks the
  track as failed with that message (`crates/rgv-session/src/alignment/events.rs`) and stops
  sending it work. "The engine actor is disconnected" then cannot appear for a track whose
  source never opened.
- **Test:** open a served path that does not exist, and an unreadable local file. The track
  shows the open error, and no later request produces a disconnection error.

## Step 2: find a read by name — L in total

### 2a. Search loaded reads and a region (local and served) — M

- **rgv-hts:** `find_reads(source, names, interval, keep_going)` scans an interval, comparing
  names only. Each read is checked as cheaply as the decoder allows; where possible, bases,
  qualities and tags are not decoded.
- **Protocol and server:** `Request::FindReads { handle, names, intervals }`, answered as a
  stream: matches as found, then progress.
- **Desktop:** a **Find read…** dialog (command palette and read menu), with a name field and a
  scope (loaded reads, a region or gene, this chromosome, whole file, auto) and a result list.
  Choosing a result navigates there and selects the read (`PendingReadSelection::by_name`
  already exists).
- **Name matching:** exact, ignoring `/1` and `/2` suffixes and anything after whitespace.
- **Tests:** a fixture with known names. Every scope finds them locally and served, with
  identical results; a missing name reports "not found in …".

### 2b. Whole-file search with progress, cancel and early stop — M

- The file is split into chunks using its index (BAI/CSI bins, CRAI containers), plus the
  unmapped reads at the end. Chunks are searched in parallel on all available threads: on the
  server for served files, on a local pool otherwise.
- Progress is reported as the fraction of chunks done, with an estimate of the time left.
  Cancel stops all chunks.
- **Early stop:** stop at the first hit unless "find every alignment" is ticked.
- **Test:** on a multi-contig fixture, the whole-file search finds names on every contig and
  unmapped; cancelling stops promptly; results equal a brute-force scan.
- **Measure:** the WGS CRAM and a long-read BAM on the cluster. Record the times in the user
  guide.

### 2c. Follow a hit to its other alignments — S

- From any hit, its supplementary alignments (`SA` tag) and its mate (mate contig and position)
  are looked up by position, not by another scan. The result list shows them all.

### 2d. Optional read-name index — L, later

- Only if whole-file searches prove frequent. An index file per BAM/CRAM, opt-in, stored where
  the user chooses, never in a hidden cache.

## Step 3: split screen and the supplementary diagram

### 3a. View chimeric alignments in split screen — S/M

- **Starting point:** `open_all_chain_segments_in_panels`
  (`apps/rgv-desktop/src/inspection/navigation.rs`).
- **Behaviour:**
  - A new menu entry replaces the panels with one per segment, the clicked one included.
  - Panels are ordered by position along the read (from the chain diagram's read order), with a
    genome-order option.
  - Each panel is padded around its segment (for example 20% of the segment's span, at least
    100 bases) and labelled.
  - The read is highlighted in every panel.
- **Back to previous view:** the panel layout before the split is kept and restored by one
  command.
- **Too many segments:** say so and offer "the first N in read order" or cancel.
- **Test:** a fixture with a three-segment chimeric read. The split view has three panels in
  read order, each containing its segment with padding and the read selected; "back" restores
  the original panels.

### 3b. Supplementary alignments diagram window — M

- **Starting point:** `supplementary_chain_diagram` (`apps/rgv-desktop/src/inspection/rna.rs`)
  and `paint_supplementary_chain_diagram` (`apps/rgv-desktop/src/ui/inspectors.rs`). The model
  already has both read order and alignment order.
- **Window:** a resizable window opened from the read menu, with read-order and genome-order
  tabs, full labels (contig:position, strand, mapping quality, clipping) and hover details.
  Clicking a part goes there; a right-click on a part opens it in a new panel.
- **Test:** snapshot the diagram model for a fixture chain, checking order, labels and clipping;
  check that clicking navigates.

## Step 4: smaller reads over the network — M/L

- **4.4:** the server sends each read's bases as differences from the reference over the read's
  span (CRAM-style), and qualities in a packed form. The client rebuilds full bases using
  reference slices it fetches once per stream interval, from the served reference or its own.
  Version the change through the protocol.
- **Test:** served reads rebuilt on the client equal local reads exactly, at every detail
  level; benchmark bytes per read before and after.
- **4.5:** a separate default read margin for server files (half a view-width each side), shown
  in Settings next to the existing margin.

## Step 5: faster coverage for wide views — M

- **Coverage lane:** `CoverageTiles` requests run on their own server threads, separate from
  reads, reference and tracks.
- **Parallel coverage:** each 4 Mb unit is computed as finer tiles on all coverage threads and
  merged upwards with `CoverageTile::from_children`, which is exact.
- **Overview stand-in:** while exact coverage computes, wide views show the index overview.
- **Test:** parallel coverage equals single-threaded coverage tile for tile; the whole-
  chromosome time is measured on the cluster before and after.

## Step 6: deferred

The coverage cache and compute-node launching (wishlist 4.7) are designed in ADR 0010 and the
discussion behind it. They are not scheduled.
