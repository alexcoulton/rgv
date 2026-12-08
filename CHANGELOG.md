# Changelog

All notable stable changes to RGV will be recorded here. The format follows Keep a Changelog and
versions follow Semantic Versioning.

## Unreleased

- On Windows, a session opened from a URL no longer looks on the web for a file it names by a
  path starting with `/`. Such a path is another computer's own and is now left alone, as on
  macOS and Linux.

## 0.1.7 — 2026-12-08

RGV 0.1.7 needs `rgv-serve` 0.1.7 on the server: the two must match.

- **Connect to server opens any number of files and remembers them.** The dialog's three
  fixed fields (one reads file, a reference, tracks by click only) are one list, **Files to
  open**: a row a file, with what it is opened as, its path and a button to take it off. Any
  number of reads files and tracks can be listed, by clicking them, with **+ Add a path**, or by
  pasting several paths one to a line; a reference stays one. Each server's `rgv-serve` path,
  last folder and files are kept in `servers.json` beside the settings file and restored on
  connecting; **Clear recent** removes it. Automation: workspace option `server_open`.

- **The junctions of a splicing comparison are a list to order and step through.** Beside a
  comparison the right-hand panel has a **Junctions** tab: every junction drawn, the exons it
  joins, the bases it skips and its reads in each sample, ordered by position, length, reads,
  difference between samples or junctions off the gene model first. Choosing one (a click,
  **Next** and **Previous**, or the arrow keys) picks it out in every row, moves the plot to it
  with the exons either side, and gives its coordinates, splice motif, and reads and share per
  sample. Automation: workspace options `splicing_list` and `splicing_junction`.
- **Isoforms from long reads.** An **Isoforms** tab groups each sample's long reads by the
  introns each read crosses and lists the isoforms drawn one under another, with their reads
  in each sample, ordered by reads, length, start, end, exon count or difference between
  samples; choosing one picks out all its junctions in the plot. Short-read samples are not
  grouped and say why; splice sites are exact unless a tolerance is set; an isoform that may be
  a longer one from truncated reads is drawn fainter. Automation: workspace option
  `splicing_isoform`.
- **The comparison says when to zoom in for the sequence,** under the gene's name, where
  before the reference strip was simply absent until a base was a point wide.
- **Resizing the panel beside a zoomed comparison no longer slides the view along the gene.**
- **The Review and Regions tabs fit the panel.** Their rows and the Review tab's filter were
  laid out for the wide windows they used to be, and ran past the panel's edge and under one
  another. Each row is now lines exactly as wide as the panel; **Use current view** and
  **Delete** are under **More**.

- **An empty annotation lane says why.** Where a BED, GTF or other annotation file held in
  memory has nothing in view, its lane says so and links to its nearest features either side;
  where the file has nothing on the contig, it says which contigs it does have, or that its
  contigs are not in the genome on screen; and a file that was not loaded says so in red in
  its lane, with the reason and what to do, where before the lane was simply blank and the
  reason was in the error log. A file over the limit of 2,000,000 features is told to be
  sorted, compressed with bgzip and indexed with tabix.
- **About this file.** The Display tab of an annotation track has a section saying how many
  features were read, how many lines could not be, which of the file's contigs the genome
  lacks, and what it holds on each contig, with a click on a contig going to its first
  feature and buttons for the first, previous and next feature of that file.
- **A minimum mapping quality no longer removes reads whose quality is 255.** STAR gives 255
  to every uniquely mapped read, and SAM uses the same value for "not available"; RGV took
  it as no quality at all and dropped such reads at any minimum, even zero, so the filter
  emptied STAR-aligned RNA-seq (reads, coverage and the splicing comparison alike). 255 is now
  compared as the number it is, as samtools and IGV compare it.
- **The rows of a splicing comparison can be hidden, reordered, resized and set up.** Each
  row's name has an eye and a settings button, as a lane has; **Rows** in the bar brings a
  hidden row back; a row is dragged by its name to reorder and by its bottom edge to resize;
  and a track's display settings open in the panel beside the comparison. The rows are the
  project's tracks, so one loaded later appears, and a sample keeps its colour whatever the
  order. Automation: workspace option `splicing_row`.
  A hidden row stays in place as a strip with its name and a closed eye, as a hidden lane
  does.
  A row is renamed by a double-click on its name. With a comparison on screen the Display
  panel shows only the settings that apply to it (an alignment file's filters and name). The
  sample attribute strip is drawn beside each sample's name, track groups are shown or hidden
  whole from **Rows**, and the bar folds two of its choices into **View** in a narrow window.
- Under the hood, a lane's controls (eye, settings button, name, resize edge, menu) and the
  working out of lane positions are parts of their own, which the comparison's rows use.
- **The splicing comparison reaches past the gene.** **Flank** in its bar shows and counts
  1 kb to 100 kb either side of the gene, named Upstream and Downstream, so splicing from a
  promoter insertion or into a downstream element can be compared. A junction with one end in
  view and the other outside is now drawn running off that edge with its reads and how far on
  its other end is, where before it was left out without a word; a click widens the flank to
  hold it. The flank is saved with the tab. Automation: workspace option `splicing_flank`.
  The flank can be typed or dragged, in kilobases up to 2,000, as well as picked from presets.
- **The splicing comparison shows what else is there.** Under the gene it draws a row for each
  gene and feature track that was showing when it was opened, with the neighbouring genes and
  the features of your own annotation files in the span shown, on the same axis as the reads.
  Hover one for its name, place, strand and track.
- The interface scale slider in Settings applies its value when the handle is let go. It
  applied while being dragged, which resized the slider under the pointer and made the
  handle jump.

## 0.1.6 — 2026-12-06

RGV 0.1.6 needs `rgv-serve` 0.1.6 on the server: the two must match.

- **Track settings are the Display tab of the right-hand panel**, beside Properties, in place of
  a floating window; the view changes as each setting does. An alignment file's two entries
  open different settings: its summaries under Annotations (coverage, modification summary,
  splice junctions) and its reads under Read data. Filters are set once, with the reads, and
  the summaries follow them. Settings fold into sections that show their state while folded,
  and a section for something the file has not been seen to hold (pairs, base modifications,
  splice junctions) is left out and named. Every other track type has the same shape. A read
  track's menu turns mismatches, base modifications and soft-clipped bases on and off.
- **Other windows are tabs.** Settings (now **File › Settings…**, with its categories down the
  left), Sample metadata, Gene lists, the user guide and Diagnostics open beside the tabs of
  tracks. Regions, Review and Messages are tabs of the right-hand panel. Command search is a
  list, and the Regions and Review lists say what they are for when empty.
- **The splicing comparison zooms and pans** within its gene (scroll or pinch, drag, or the
  bar's buttons). Zoomed in it draws the reference sequence with the bases at each end of a
  junction outlined, and an arc's card gives its splice motif. The reference may be a local
  file, a URL or a file on a paired server.
- **Mismatches are drawn on reads at every zoom where reads have a shape**, not only once a
  base is a pixel wide, so a zoomed-out view shows how noisy a file or a read is and where
  reads disagree with the reference together. Beyond roughly 300 bases per pixel the marks
  run together.
- Zoomed-out views of long reads draw only what can be seen, which took a 155 kb view of five
  long-read files from several gigabytes of drawn content to tens of megabytes; loads show a
  progress bar in place of a spinner.
- Memory: a refusal for want of memory is counted fairly across tracks, explained on screen and
  in the log, and no longer loops or stalls; wide regions loaded for an earlier view are
  released once zoomed in, keeping the most recent that fits; the margin loaded each side of
  the view is at most 250 kb, so the widest views that draw reads load where they were
  refused; the reference and annotation lanes keep a small allowance however full the read
  caches are, so the reference sequence no longer goes blank.
- Close-up panning after a wide view no longer crawls: the reference lane lays out only the
  stretch around the view.
- Each file's track has a focus button, and linked tracks share one coverage scale.
- The coverage autoscale figure in settings was always the first track's.

- A selected junction's count is always written on its arc in the Sashimi lane. Where two
  counts would overlap, the junction with more reads used to keep its count, so a weak
  junction that was selected could go unlabelled beside a strong one.
- A junction opened from a splicing comparison is selected in the tab of tracks it opens,
  so what was clicked can be found there: its arc is picked out in the Sashimi lane of the
  sample whose arc was clicked, exactly as a click on it there would, and a click anywhere
  else lets it go. That sample is brought to the top, and the tab is named after the
  junction ("BTF3 · exons 4 to 5"). A junction the Sashimi lanes would hide as weak beside
  its neighbours is drawn in that tab all the same, so there is always an arc to find.
  Scripts can open a junction the same way with the tab operation `splicing_junction`.
- Right-clicking a gene in a gene track offers **Compare Splicing in New Tab**, which opens
  the comparison on that gene whatever is selected or centred. The menu used to appear only
  for a gene with several transcripts folded to one; it now appears for any gene when there
  is an alignment track to compare.
- Scrolling the annotation section with its scrollbar or the wheel now moves the coverage and
  Sashimi lanes with their rows. With enough alignment tracks for the section to scroll, the
  row names moved and the lanes stayed where they were, drawn over other tracks' rows, until
  something else redrew the window.
- Splicing comparison: the junction under the pointer is shown as the inline Sashimi lane
  shows it (that junction a little heavier in every row, the other arcs faded) in place of a
  black line over it, and a junction is also picked up from its count and from a little off a
  thin arc. More of the tab answers the pointer: along a sample's row, a line down every row
  and the depth there in every sample; on the gene model, the exon (with its number and
  length) or intron (with its true length) under it, ringed as the Genes track rings the
  part under the pointer.
- **Splicing comparison, a new kind of tab** (View > Compare Splicing in New Tab). Every
  alignment track that is showing, over the selected gene or the gene at the middle of the
  view: one row per track with coverage and junction arcs and their read counts, the gene's
  exons to scale and its long introns squeezed with their true length written on each, and
  one scale for every row so rows compare directly. Hovering an arc shows that junction's
  count in every sample; clicking it opens the junction in a tab of tracks to see its reads.
  Controls: minimum junction reads, one scale or one per sample, squeezed or to scale, and
  Export SVG. The counts are of every read and no read is kept, so a comparison costs about a
  megabyte per track however deep the gene (BTF3, 79,583 reads: 0.2 s). Saved in projects.
  Automation: `tab` with `operation: "splicing"`; the snapshot's `tabs` carry `splicing_gene`.
- Fixed: hovering a gene or other feature in the second or a later panel drew no highlight
  ring, though its tooltip appeared. The ring was tested against a rectangle that only spans
  the first panel. The same mistake kept the ring off a hovered or selected variant in a later
  panel, and misfiled pointer events there in interaction recordings; both are fixed, and the
  row type now says what its rectangles mean and offers the comparison that is safe.
- Fixed: **a panel that had gone kept its reads held against the cache budget.** Closing a
  panel, or leaving a tab, let go of the panel but not of the engine's lane for it nor of its
  drawn scenes, so its reads stayed pinned for as long as the track was open. With several
  tabs at different deep loci this refused reads elsewhere ("Too many reads to show here")
  with only "Raise cache" on offer. Both are now released when the panel leaves the screen.
- Fixed: the whole-genome view's alignment estimate stopped short of the right edge (the last
  chromosomes drew nothing). It was clipped by a rectangle one gutter's width too narrow.
- Fixed: a spurious "Could not reset alignment scene lane" error when a new panel or tab
  changed chromosome.
- **Tabs.** A window can hold several views of the same loaded tracks, each with its own
  panels, loci, history, scroll, read height and selection. **+ Tab** in the toolbar (or
  View > New Tab, Cmd/Ctrl-T) opens one as a copy of the view on screen, and a strip of tabs
  appears under the menu. Click a tab to show it; double-click to name it; drag to reorder;
  × or middle-click to close; right-click for the rest. Cmd/Ctrl-W closes the tab on screen
  (and still closes the window when there is only one), Shift-Cmd/Ctrl-T brings back the tab
  closed last, Ctrl-Tab and Ctrl-Shift-Tab step through tabs, and Cmd/Ctrl-1 to 9 pick one.
  A tab that is not on screen holds no claim on the read cache; coming back, it shows what is
  still cached at once and reloads the rest. Each tab hides rows of its own: an eye turned
  off in one tab (a track, a group, the reference lane, the reads of a track) leaves the row
  showing in the others, while order, heights and settings stay shared. Automation has a
  `tab` command and lists `tabs`
  in the workspace snapshot. Tabs are saved in projects and autosaves, with their names, panels
  and scroll; a project with tabs opened by an older RGV shows the tab that was on screen
  (`docs/TABS_PLAN.md`).
- Fixed: two panels of the same track rebuilt from the read cache at the same moment could
  fail one of them with "Couldn't load reads here". The one whose work was replaced now
  starts over from the cache.
- **Drag up or down on a panel's ruler to zoom.** Take hold of the ruler at a base and drag
  down to zoom in or up to zoom out; that base stays under the pointer, so
  a stretch can be closed in on precisely. Dragging across still pans, and one drag can do
  both at once, as on the overview bar. The pointer is held for the length of the drag, so
  it is not stopped by the top of the screen.
- Fixed: the hover ring of a feature that runs off the edge of its panel no longer carries on
  across the panel beside it, which may be showing another chromosome.
- **The ruler's hover line runs down through every track.** With the pointer on a panel's
  ruler, the blue line that marks the position continues across the annotations and the whole
  read stack and moves with the pointer, so a position can be read against the reads.
- **A read height slider in the toolbar**, beside the genome zoom slider. Each has its own −
  and + buttons and a small arrow saying which way it works: lying flat for the genome,
  standing up for read height. The read height slider appears when the active panel shows
  reads, changes every read track in that panel, and keeps the middle row where it is. It is
  the same setting the read scrollbar's sideways drag changes. Automation sets it with the
  workspace option `read_height` (row height in points).
- **Click the orange "Downsampled" strip to see its details in Properties.** The strip grows
  under the pointer; a click shows how many reads are drawn there of how many, and offers
  how many reads each window draws (50 to 1,000), Complete where the loaded reads are within
  the track's limit (with the reason where they are not), and the track's read display
  settings.
- One pair of words for the two read displays everywhere: **Downsampled** and **Complete**.
  The notice's "Show a sample" button is now "Downsample", and the notice for a track set to
  Complete says so, with thousands separators: "Too many reads to show here: 995,176. This
  track is set to Complete, which shows every read up to 50,000."

- Fixed: at a very deep place, zooming in to per-base detail could be refused as "too many
  reads" although the wider view had just shown them. Reading the stretch again for the
  per-base counts held a second copy of every read's position for a moment.

- Fixed: where a track shows every read and there are more than its limit, the coverage lane
  was blank. It now shows coverage from the whole file, as it does when reads do not fit the
  cache.
- Fixed: the read panel could go on saying "Preparing complete reads" after the view had
  been refused (seen after changing the cache budget), until something else redrew it.

- **The "too many reads" notice offers the ways out that will work.** Where the reads do not
  fit the cache: raise the cache, and, if the track shows every read, show a sample instead.
  Where a track shows every read and there are more than its limit: zoom in, or show a
  sample. "Zoom in" is no longer offered where it cannot help: reads are loaded in stretches
  of 32,768 bases, so inside one stretch a narrower view loads the same reads.

- Fixed: in a downsampled view, the automation read export and alignment search failed, and
  "Mark reads with this base" could not see the reads that were not drawn. Each now has the
  view load every read first, does its work, and lets the view go back to its sample. At a
  place too deep to hold every read they say the reads are not available, as before.
- Fixed: in a downsampled view zoomed in to per-base detail, the list of inserted sequences
  in the coverage hover and inspector showed runs of `N` for reads that were not drawn. The
  sequences are now recorded as the reads load, with the per-base counts.

- Removed: when reads were refused for want of cache, RGV used to ask again without per-base
  detail. That no longer saves anything, since per-base detail is counted while loading, so
  a refusal is now simply reported, with the same ways out (zoom in, raise the cache).

- **A downsampled view shows where reads were left out.** An orange strip runs along the top
  of the read rows over every stretch where fewer reads are drawn than are there. Point at it
  to see how many (for example "100 of 30,412 reads drawn"). Coverage above always counts
  every read.

- **The memory saving of downsampling now covers almost every view.** View as pairs, linked
  reads, every grouping, every sort, and filters on a tag no longer load every read in full.
  Pairs and linked reads stay whole: the loader follows the same pair-by-pair choice the
  display makes, so both mates of a drawn pair are kept. Quick consensus uses the per-base
  counts taken while loading. What still loads everything: a filter on mismatched bases, IGV
  comparison mode, and downsampling turned off.

- **Zooming in at a very deep place now works on the default cache budget.** Per-base coverage
  (the coloured mismatch bars) needs the bases of every read, which is what used to be refused
  as "too many reads" when zooming in. The counts are now taken as the reads are loaded, after
  which only the reads that are drawn keep their bases. The counts are identical to before.
- Fixed: after zooming in to per-base detail and out again, the reads could stay on
  "Preparing complete reads" and never appear.

- **Deep places take much less memory.** Two internal lists that each cost 56 bytes for every
  loaded read are gone: which reads pass the filters is now one bit a read, and a read's
  identity is read from what is already stored. At a place with a million reads this is about
  160 MiB less, and such a place now fits the default cache budget with room to spare.

- **Downsampling now saves memory.** A downsampled view used to keep every read of the loaded
  stretch in full and only choose which to draw. It now keeps bases, qualities and tags only
  for the reads that may be drawn, and their positions for the rest, from which coverage,
  pairs and junctions are still counted exactly. That is what lets a very deep place show a
  sample of its reads instead of "too many reads". It applies where nothing shown depends on
  the reads that are not drawn; zooming in to per-base detail, viewing as pairs, grouping,
  sorting by anything but position, or filtering on tags or bases still loads every read.

- **Which reads a downsampled view draws no longer depends on how you got there.** Each read
  is now chosen in its own 50-base window, by its name alone. Before, a read followed its
  mate's fate, and which mate was decided first depended on where loading began, so the same
  place could draw different reads by different routes. The consequence: where a window holds
  more reads than are drawn, a read may be drawn without its mate. With **View as pairs** on,
  pairs are still always whole, and at ordinary depth nothing changes. Counts are unaffected.

- **A read you ask for is always drawn.** Going to a read's mate, finding a read by name, or
  opening a piece of a split read at a place with more reads than are shown used to leave the
  read out of the sample as often as not, so the view arrived with nothing selected. The read
  asked for now always takes one of its window's places.

- **"Too many reads" comes with ways out.** The notice in the reads area now has buttons:
  **Zoom in** (to at most half the width, so the view holds fewer reads) and **Raise cache to
  N MiB** (at least double, and applied at once). The two limits that can stop reads being
  shown, the cache and a track's limit on showing every read, are said the same way; the
  second offers **Show a sample**, which switches the track to downsampled reads. A refusal
  is never shown as a loading failure with a Retry that would only be refused again.
- **Reads already on screen stay when their per-base detail cannot be had.** Zooming in past
  two bases a pixel asks for per-base counts as well, which at a very deep place can be more
  than the cache allows. That used to blank the reads. The view is now asked for again
  without that detail, and the status bar says so.

- **No crash when the annotation tracks reach below a short track area.** Drawing the
  "Read data" header assumed the annotation pane ended inside the visible track area; when it
  did not (a small or shrinking window with tall annotation lanes), RGV stopped.

- **The Settings window scrolls.** It was taller than a small window and its lower settings
  could not be reached; it now opens no taller than the window and scrolls.
- **A crash leaves a record.** If RGV stops on an internal error, what went wrong, where, and
  the stack are written to `last-crash.txt` beside the settings (on macOS,
  `~/Library/Application Support/RGV`), since an app opened from the Dock has nowhere to
  print it.

- **A view with more reads than the cache holds still shows coverage.** At a very deep
  place (about a million reads on a highly expressed gene, for one) the reads are refused,
  and the coverage lane used to be left empty with them. It now draws from the coverage
  pyramid at any zoom when that happens, and the notice says in plain words how much the
  reads need, how much the cache allows, and to zoom in or raise the cache budget.

- **Reads as IGV shows them, for comparing the two side by side.** A new alignment preset,
  "IGV comparison", shows the reads IGV shows with its default preferences (duplicates and
  vendor-failed reads hidden, secondary and supplementary shown, every read given a row) on
  the rows IGV puts them on. The rows come from a new stacking mode, "As IGV packs", which
  follows IGV's packing rule over the stretch IGV would have loaded for the same sequence of
  jumps, and repacks when IGV would reload. Checked read by read against IGV 2.19.8's own
  packer on fifteen views of two files, the largest 10,556 reads on 398 rows, with no read
  on a different row. Two conditions: "Downsample reads" must be off in IGV (it otherwise
  shows a random subset, different on every load), and IGV's visibility range is taken to be
  its default 30 kb. `benchmarks/igv-comparison` holds the check.

- **Zoom to data.** A toolbar button beside Home closes the view in on the data it shows:
  the reads and the records of every track that lie in the view, with a little room each
  side. The view never widens, so data running past both edges is left as it is, and the
  status line says when there is nothing to zoom to. The reads are fitted up and down too:
  their rows take the height that fills the reads area, taller for a few reads (up to a
  limit) and thinner for many.

- **Right-click menus are plain rows again.** The menus on reads, features and variants drew
  every item as a filled button of its own width, which made them tall and heavy. Items are
  now text rows the width of the menu, closer together, lit under the pointer. A hover card
  no longer stays up beside an open menu.
- **A mutation's panel is named by its gene.** The title is the gene (with the protein change
  when the file gives one), or the kind of change when there is no gene, instead of the word
  "Mutation". A plain `.mut` file's extra column named `gene` is used for this.

- **The Modifications lane answers the pointer.** A site under the pointer is lit and ringed
  as a coverage column is, and once the pointer rests a card gives the place and the share
  of reads modified there.

- **A split screen's panel title no longer covers the overview bar.** The title's backing
  ran the width of the panel and a little too deep, hiding the top of the bar, the top of
  the box that marks the view, and the chromosome's length. It now sits only behind its own
  words.

- **A split read's pieces are numbered along the read.** In the Properties panel's diagram,
  piece 1 is now the read's first bases (5′ to 3′) whichever record was clicked, so the
  read row always counts up and only the genome row can be out of order. Each box names its
  chromosome and strand where there is room, the read row says "5′ to 3′", the second
  row is called "Genome order", and the table of pieces is numbered and listed the same way.

- **A click on a piece of a split read goes to that piece.** In the Properties panel's
  diagram of a split read, a click on a piece now shows it with room around it and the read
  selected there; before, the view was cut to exactly the piece and nothing was selected.
  In a split screen, where each piece already has a panel, the click goes to that piece's
  panel instead of moving the one you were in.

- **The Properties panel says the important things first.** For every kind of selection
  (a read, a variant, a coverage position, a gene or feature, a splice junction, a
  copy-number segment, a mutation, a GWAS association, a signal value, an interaction, a
  base-modification site, a split read) the panel now opens with a header (what it is, where
  it is from, its name, place and size, and a few words about it), up to three numbers as
  tiles, and one picture: a read's alignment as a bar, a variant's genotypes across the
  samples, the bases counted at a coverage position, a gene's exons, a copy-number value
  on the loss-to-gain scale, a GWAS point against the significance line. Details are rows
  with the value beside its label; rows that only said "unknown" or "none" are gone, and
  what is seldom read (counting rules, provenance, raw columns) is in closed sections.
  A few facts are new: how the other samples stand at a copy-number segment, how many
  samples have a mutation in the same gene, whether a GWAS point is the lead among its
  neighbours, and how many interactions share an end. Copying details and automation
  return the same fields as before.
- **A click on the ruler centres the view on that base, and a drag on it pans the view**,
  the genome moving with the pointer as it does when the tracks are dragged.
- **Fixed: the position box kept the old range after a click moved the view.** A click on
  the overview strip (and now the ruler) moved the view and left the toolbar's position
  box showing where it had been.
- **The ruler says which base the pointer is over.** A line appears on the ruler under the
  pointer with the position beside it (`chr1:2,174`), fading in and out. On the
  whole-genome view it gives the chromosome and the position on it.
- **Chromosome and position share one field** in the toolbar: the chromosome selector sits
  inside the position box, which takes a position or a gene name as before.
- **Regular-weight type and flat controls.** The interface is set in Ubuntu Regular (with
  Medium for headings), shipped with the app, in place of the toolkit's light weight.
  Buttons and selectors are flat rounded pills with a chevron, icon buttons are bare until
  the pointer is on them, and the zoom slider is a slim rail that fills as it goes. The
  fonts are under the Ubuntu Font Licence (`apps/rgv-desktop/assets/fonts/UFL.txt`).
- **Feature names are set in the interface's typeface**, as the track names beside them
  are, on screen and in SVG exports. Base letters and values, which line up in columns,
  stay monospace.
- **Plainer words and softer controls.** The status bar says `76 reads loaded` where it
  said `76 complete alignments · all 3 rows prepared`; the toolbar's first selector is
  labelled **Genome**, the scale reads `4.6 bp per pixel`, and the panel selector `1 panel`.
  Section headers are small capitals, and buttons, fields and menus have rounded corners.
- **A quieter look.** The interface is one pale tone and the data is on white, in the
  annotation lanes as in the reads; the bands across the section headers and most of the
  rules between areas are gone or softened; the overview rails beside the tracks are pale
  until the pointer is on them; the centre line is fainter. The Properties panel stays
  closed, as a labelled tab, until a selection gives it something to show, so the tracks
  have the window's width.
- **The coverage lane answers the pointer.** The column under the pointer is lit and ringed
  with the same highlight and fade as a hovered read, and once the pointer rests a card
  gives the depth, the position, the reference base and the bases counted there.
- **The user guide window reads as a document.** It showed the guide's Markdown source
  as written: marks and all, broken at the source's line length, with no margins. It is now
  set as text: paragraphs flow to a readable column, headings, lists, code and tables are
  drawn as such, and a contents list down the side jumps to each section.
- **The sample attribute strip rings the cell under the pointer**, with the same highlight
  and fade as a hovered read or variant (and no fade under reduced motion).
- **Regions can be selected and deleted on the tracks.** Each region has a small bar along
  the top of the tracks. Clicking the bar selects the region (its outline strengthens) and
  **Delete** removes it; Undo brings it back. A click anywhere else lets go of it.
- **Fitting a lane is easier to reach.** The double-click that fits a lane to its content now
  works anywhere along the lane's bottom boundary, across the data as well as the names
  column, and **Fit height to content** is in each track's menu. The edge's drag target is
  a little taller too.
- **Fixed: selecting a feature in thin rows broke the lane.** In a feature lane whose rows
  are too thin for names, the selected feature's name was still given room, which pushed
  that row's features down over the row below. A name is now drawn only in a row that has
  room for it; the selection outline and the Properties panel still show what is selected.
- **Double-click a lane's bottom edge to fit its content.** A sample lane (copy number,
  mutations, variant genotypes) takes its samples at the row height a new track has; a
  feature lane takes exactly the rows its features stack into in the view; any other lane
  returns to the height new tracks open at. A double-click never makes a lane taller than
  600 points.
- **Dragging a variant lane's edge resizes its sample rows.** A variant track showing
  genotypes is as tall as its samples, so its edge could not be dragged. Dragging it now
  makes every sample row taller or thinner (2 to 40 points), with all samples still filling
  the lane. Setting the track's height from a script does the same.
- **Fixed: hover boxes drawn beside what they outline.** Zoomed in to bases with the view
  resting between two bases, the outline around a hovered variant, genotype cell, feature
  part or density column was up to a base to one side of it. Outlines are now placed from
  the view's exact position.
- **More of IGV's script language runs.** `overlay` and `separate` for signal tracks;
  `colorBy` (strand, insert size, sample, read group, a tag, and more); `sort` and `group` by
  a tag, `reverse` on a sort, and more of IGV's sort and group options; `load` with
  `format=` and `index=`; and `genome hg38` to pick a hosted genome by name, which the rest
  of the script waits for.
- **A button from the whole-genome view into a chromosome.** Where reads would be, the
  whole-genome view now offers **Go into chrN here**, which opens the chromosome at the
  middle of the view at the place being looked at. Zooming never leaves the genome view by
  itself.
- **IGV's port protocol, opt-in.** `--igv-port <port>` makes RGV answer what tools and web
  links send to a running IGV: batch commands over a socket, and the `/load`, `/goto` and
  `/execute` links. It is off unless asked for and listens on this machine only. Unlike IGV,
  it refuses a request from a web page unless that page's origin was allowed with
  `--igv-port-origin`, and refuses one that names another host. The protocol has no
  authentication, so RGV's own control service remains the interface to prefer.
- **Export an IGV session.** **File > Export IGV session** writes the workspace as an IGV
  JSON session for someone who uses IGV: the reference, every panel's locus, the regions of
  interest and each track with its file, name, height, colours and scale. What IGV has no
  place for (alignment display settings, cohort ordering, the sample table, and so on) is
  left out and listed in a `.report.txt` written beside the session. Automation: export kind
  `igv_session`.
- **IGV's command line is understood.** `rgv reads.bam,genes.bed chr1:100-200 -g hg38` opens
  the files and goes to the locus, as the same line does for IGV: the first alignment file
  opens as `--bam` does and the others as if dropped on the window. `-l` is the locus, `-n`
  names the files in order, `-b` runs an IGV batch script, and `--version` prints the
  version. A script's `load` of an IGV session file opens the session.
- **More IGV script commands, and the options behind them.** Scripts can now use `setColor`,
  `setAltColor`, `setDataRange` (a range or `auto`), `setLogScale`, `collapse`, `squish` and
  `expand` (feature tracks), `setTrackHeight`, `renameTrack`, `sortByAttribute`,
  `showAttributes` and `scrollToTop`, each for a named track or for every track it applies
  to. The same things are new automation options for any batch: `quantitative_fixed_range`,
  `quantitative_scale_mode`, `quantitative_log_scale`, `feature_display_mode`, `feature_color`
  and `feature_negative_strand_color`.
- **IGV batch scripts run.** `--igv-batch <file>` and **Tools > Run IGV batch script** run an
  IGV batch script: `new`, `genome`, `load`, `goto` (a locus or a gene), `snapshotDirectory`,
  `snapshot`, `region`, `sort`, `group`, `viewaspairs`, `zoomin`, `zoomout`, `remove`,
  `saveSession`, `echo` and `exit`. Each line runs as the RGV automation command it stands
  for, so a script and a batch share one engine, and a snapshot waits for the view to finish
  loading. A script containing a command RGV cannot run does not start: the message names
  the command and its line. Results are written beside the script as `<script>.report.json`.
- Fixed: after a track was removed at a zoom that shows bases, the workspace never reported
  itself settled, so an automation `wait_until_settled` (and a snapshot after it) timed out.
- **Reload tracks from disk, and a default height for new tracks.** **Tracks > Reload tracks
  from disk** reads every annotation track's file again as it now is, keeping each track's
  settings, place and height. **Settings** has the height a newly added annotation track
  opens at (80 to 600 points; gene and GWAS tracks keep their own). Automation:
  `reload_tracks`, `default_track_height`.
- **A whole-genome view.** The chromosome list has an **All** entry (and the locus box takes
  `All`) that lays the main chromosomes end to end on one axis. The overview box, panning and
  zooming work on it as they do on a chromosome, so you can sit on the whole genome or on a
  stretch across several chromosomes. The ruler names each chromosome, shows its own
  coordinates when there is room, and a click on a name goes into that chromosome. Copy-number
  cohorts, GWAS tracks (a Manhattan plot, coloured by chromosome), quantitative tracks,
  mutations, features and variants draw across the genome, each read chromosome by chromosome
  within a budget so no file is loaded whole for it. Tooltips and the guide line give
  chromosome positions. Feature and gene lanes draw as a density there. A region drawn on the axis is kept as chromosome coordinates, and a
  session saved on the axis reopens there, as does an IGV session whose locus is `All`. An
  alignment track's coverage lane shows where its BAM index places alignments along each
  chromosome (an estimate, labelled as one, read from the index without decoding reads).
  Reads, exact coverage and the reference sequence are not drawn on the axis,
  and a click there selects nothing: go into a chromosome to inspect. Mitochondrial,
  alternate, unplaced and decoy contigs are left off the axis.
- **Recent sessions, a user guide and About, and tooltip preferences.** **File > Recent
  sessions** lists the sessions opened lately. **Help > User guide** shows the guide shipped
  with the build and **Help > About RGV** the version. **Settings** can turn the tooltips of
  the tracks off (the ring still shows what the pointer is on) or change how long the
  pointer rests before one appears. Automation: `hover_tooltips`, `tooltip_delay_ms`,
  `help_window`.
- **The track names column can be resized and hidden, and panels can be named.** Drag the
  right edge of the track names to make the column wider or narrower (72 to 480 points); the
  width is remembered. **View > Track names** hides the column and gives its width to the
  tracks. **View > Name the focused panel** gives a locus panel a name, which replaces
  `Panel N` in its header and is saved with the session. Automation: `track_names_width`,
  `hide_track_names`, and the panel option `name`.
- **Sample attributes are drawn as a strip beside the track names.** With a sample table
  loaded, each sample row of a copy-number, mutation or variant lane, and each track that
  belongs to a sample, has a row of small coloured cells at the right of its name, one to an
  attribute (the table's first six). Point at a cell to read the attribute and value; click a
  cell of a sample row to sort that lane's samples by the attribute, and again to reverse the
  order. The strip appears only when something on screen has a sample, and **View > Sample
  attribute strip** turns it off. The sample metadata window can now **Sort tracks by** and
  **Group tracks by** an attribute.
- **IGV sample-information and trio files.** The sample table can be imported from a file with
  `#sampleTable`, `#sampleMapping` (which track shows which sample) and `#colors` sections,
  whose colours the strip uses, and from a `.trio` file (child, father, mother to a line).
- Fixed: sorting copy-number samples by a region from the regions window's **More** menu did
  nothing, because the window's own copy of the track settings was written back over it.
- **Gene lists.** **Regions > Gene lists** keeps named lists of gene names and loci: import a
  `.gmt` file (one list to a line), a `.grp` file, a BED file of loci or any text of names,
  or type a list in. Lists are kept in your settings, so they are there in every session and
  for any genome. **Open as panels** opens a page of the list, one panel to an entry (4 to a
  page by default, up to 16), and the arrows beside it open the previous and next page.
  Names are found in the loaded annotation; one that is not found is left out and named in
  the status line and notifications, and the rest still open. Automation: `import_gene_list`,
  `open_gene_list`, `remove_gene_list`.
- **Regions can be drawn on the tracks, copied as sequence, and used to sort samples.**
  **Regions > Draw a region** makes the next drag across the tracks mark a region, showing
  its extent as it grows; Esc cancels, and outside that mode a drag pans as it always has.
  `Ctrl-R` adds the current view as a region and `Ctrl-Shift-R` the base at its centre, as in
  IGV. In the regions window each region has a **More** menu: **Copy sequence** copies its
  forward-strand reference bases (going to the region first when they are not loaded; up to
  1 Mb), and **Sort copy-number samples by this region** orders the samples of every
  copy-number track by amplification or deletion over it, or puts them back in file order,
  as one edit that Undo reverses. Automation: `add_region`, `draw_region`,
  `copy_region_sequence`, `sort_samples_by_region`.
- **The locus box finds mutations named against a gene, and opens several names at once.**
  `BRAF:V600E`, `BRAF:p.Val600Glu`, `BRAF:c.1799T>A`, `BRAF:1799T>A`, intron positions such as
  `BRAF:c.1799+5` and `chr7:g.140753336` go to that codon or base with 20 bases either side.
  The gene is found in the loaded annotation and the place is counted along its transcript
  with the longest coding sequence that reaches it, offline. When the reference there has
  loaded, a note beside the box says whether it reads the residue or base that was typed, and
  warns that another transcript or assembly may be meant when it does not. Several names,
  mutations and loci separated by spaces open as one panel each; if any of them does not
  resolve, nothing opens and the note says which. **Settings** has a new *bases shown either
  side of a searched gene or feature* (0 by default, as before). Automation: `locus_box`,
  `search_flank_bases`.
- **A guide line at the pointer, and Delete removes selected tracks.** **View > Guide line at
  the pointer** draws a vertical line through every lane of the panel under the pointer, with
  the position it stands on, so what lines up across tracks can be read off; it is a saved
  preference, off by default, and takes no input. Delete (or the Mac's delete key) removes the
  tracks selected on their headers in one step that Undo brings back. It does nothing when the
  selection came from clicking a read or anything else drawn in a track. Automation:
  `cursor_guide`, `press_key`.
- **The other annotation lanes have targets of their own too.** An interaction is picked by
  what is drawn under the pointer: its arc when the pointer is on the curve (no longer
  anywhere beneath it), or either of its ends, which is ringed by itself with the arc
  outlined behind, says where it and the other end lie, and when clicked is shown as the
  selected part of the interaction. The frequency band of a copy-number lane says how many of
  the drawn samples are amplified and deleted at the pointer. A mutation of another track
  marked on a copy-number row can be pointed at and clicked like the mutation it is. Where
  several mutation calls sit on one spot in a sample, the tooltip lists them and each further
  click selects the next. A column of a feature lane's density view says how many features
  it stands for. Mutations and features only a pixel or two wide can be picked from a few
  points to either side.
- **The parts of a feature can be pointed at and selected, as the events on a read can.** On
  gene and feature lanes the pointer takes the most specific part under it: an exon, an
  intron, the untranslated or coding region of an exon that has both, and at base resolution
  a single codon. The part is ringed, with the feature it belongs to outlined faintly behind
  it, and its tooltip says which part it is (`Exon 3 of 11`, `Intron 2 of 10`, `Codon 27`),
  where it lies and how long it is; a codon's gives its residue and bases. Exons and introns
  are numbered along the transcript, so from the right on the reverse strand.
  - Clicking a part selects it. The inspector shows a *Selected part* section above the
    feature's own details, the part keeps a ring in the selection colour, and *Copy ...
    sequence* copies that part as the feature's strand reads it.
  - A feature's name is the handle for the whole feature: pointing at or clicking the name
    takes the feature, as does a part too narrow to aim at (under four pixels).
  - This replaces the *Copy exon N sequence* action, which depended on remembering where the
    feature had been clicked.
- Automation: the `pointer` key takes `"click": true` to click the canvas at a position.
- **Fixed: quantitative tracks lost most of their values at some zoom levels.** Between about
  one and two bases per pixel (and wherever a screen window was not a whole number of bases),
  values were assigned to a window by one rounding and tested against its bounds by another;
  where the two disagreed the value was dropped. A bedGraph with a value per base could draw
  one bar in eight and lose its peaks. Every value now reaches the window that covers it.
- **Fixed: hover on a quantitative track ringed the wrong place.** The hover laid the track
  out again over the view alone, which scaled it differently from the lane as drawn. It now
  uses the lane's own layout, so the ring sits on the bar under the pointer. The tooltip gives
  the value the bar plots (with the window function and its span when the bar covers several
  bases) rather than the value of one record beneath it.
- **A lane's contents fill it; nothing is cut off and nothing is left empty.** A lane's height
  is whatever you set, and what it holds shares that height exactly.
  - *Feature and gene lanes*: the rows the features stack into share the lane. Two rows of
    features are two tall rows; forty are forty thin ones. Before, a lane always had twelve
    rows: a deep stack lost everything past the twelfth, and a shallow one left most of the
    lane empty at every size. Squished draws the same rows without names.
  - *Copy-number and mutation lanes*: every sample shares the lane. Before, rows kept a fixed
    height and samples that did not fit were silently missing; any SEG file with seven or
    more samples opened that way. The sample row height setting is gone from these tracks'
    settings, since the lane's height now decides it.
  - As rows thin, names and value labels drop out first, then rows lose the gaps between
    them, and beyond one point they run together. A cohort lane too thin to name its samples
    says how many it holds.
  - A little clear space is kept under the last row, so a lane's contents do not run into
    the lane below.
  - Clicks and hover follow the rows as drawn. Row size changes when the lane is resized or
    its contents change, not while panning within what is loaded.
- **Fixed: resizing a lane stopped at the reads panel.** Dragging a lane's bottom edge down
  past the bottom of the annotation pane ended the resize, because the edge's handle only
  existed while the edge was in view. A resize in progress now keeps its handle, so the lane
  goes on growing as the pointer travels over the reads, and the annotation pane scrolls along
  to keep the edge being dragged in view.
- **Dragging a lane to reorder it now shows what is happening.** Holding a lane by its label
  and moving it dims the lane where it lies, as if lifted out; a chip with its name follows
  the pointer; and a line marks the boundary it will land on, gliding from one boundary to the
  next as the pointer crosses lanes. Where letting go would leave the order unchanged, no line
  is shown. Before, nothing changed on screen until the button was released. The pointer shows
  a grabbing hand throughout, and with reduced motion the feedback appears without fading.
- **Fixed: lane text written over the lane below.** A lane's shapes were cut off at its bottom
  edge but its text was not, so in a short copy-number lane the value labels of the sample
  rows that did not fit were drawn across the next lane. Text that does not fit wholly inside
  its lane is no longer drawn; a row cut by the edge shows its colour without a label.
- **Hover on every annotation lane, as on reads.** A feature, a GWAS point, a quantitative bar,
  a copy-number segment, a mutation or an interaction under the pointer is now ringed with the
  same highlight a hovered read gets (a ring that grows out as it fades in, with a soft halo)
  and, once the pointer rests, named by the same tooltip card: what it is, where it lies, and
  its value. Before, only reads and variant cells had it. The ring follows what the lane draws:
  it holds a whole spliced transcript, sizes to a scaled GWAS point, and runs along an
  interaction's arc. Timing, reduced-motion behaviour and the copy shortcut are the reads' own.
- **A spliced feature is one target.** Pointing or clicking between the exons of a feature now
  lands on that feature; before, only its drawn blocks and the thin connector did.
- Automation: the workspace key `pointer` holds the pointer at a place in the window so hover
  highlights and tooltips can be captured.
- **GWAS track options.** New GWAS tracks take the top of their scale from the loaded
  associations (the largest -log10 p, rounded up) so no point is cut off or squashed; a fixed
  maximum is still available, and tracks in saved projects keep theirs. Points can grow with
  significance, between the point size and a largest size. The axis and its scale labels can
  be hidden. Headers also accept the column names `CHR_ID`, `CHR_POS` and `SNPS`, as IGV does.
  Automation: the `gwas_*` track keys.
- **Cohort samples by attribute.** Copy-number (SEG) and mutation tracks can sort their samples
  by columns of the sample table, group them by a column (a line separates the groups and the
  label column names each sample's group), and show only the samples that meet conditions on
  their attributes. The track's own order (file order, or by value at a locus) breaks ties,
  and a track keeps all its samples when no table is loaded. Clicks follow the rows as drawn.
- **Copy-number frequency summary.** A band above the rows shows the share of the drawn
  samples amplified (upwards) and deleted (downwards) at each position, with adjustable
  thresholds from the neutral value (0.1 each by default).
- **Mutations on copy-number rows.** A copy-number track can mark the mutations of a mutation
  track on the rows of the samples the two share by name, in that track's colours.
- **Copy-number rows as bars, points or a line**, as well as the heatmap.
- **Mutation class colours.** A mutation track can give any class (`Missense_Mutation`, ...)
  its own colour, replacing the built-in one.
- **`.mut` and MAF-lite files.** IGV `.mut` files (chromosome, start, end, sample and type in
  the first five columns; zero-based unless `#coords=1`) and MAF-lite files now load as
  mutation tracks. MAF column names match without regard to case and with IGV's aliases
  (`chr`, `start`, `end`, `tumor_barcode`, `ref_allele`, `alt_allele`); only the locus and the
  sample are required.
- Automation: the `cohort_*`, `copy_number_*` and `mutation_class_colors` track keys, and the
  workspace key `sample_metadata` to load a sample table as tab-separated text.
- **Interaction track options.** Arc height by score (as before) or *by span (nested)*, where
  the longest loaded interaction is the tallest arc and shorter ones sit inside it; show all
  interactions reaching the view, those *with an end in view*, or those *with both ends in
  view*; arcs *hanging downwards* from the top of the lane; endpoint blocks under arcs on or
  off; *line thickness* 1 to 5; a *track colour* for interactions without their own; and
  *opacity*. Automation: the `interaction_*` track keys of `set_option`.
- **More window functions for quantitative tracks.** Median, 2nd, 10th, 90th and 98th
  percentile, absolute maximum (the value furthest from zero, with its sign) and count (data
  points per screen window) join mean, minimum and maximum. Percentiles are weighted by the
  bases each value covers and are exact whenever the track's own values are loaded; when a
  BigWig or TDF answers from its precomputed summaries the track says *Approximate* in its
  label column, where IGV falls back without saying so.
- **Quantitative display options.** *Flip the value axis*; horizontal *guide lines* at chosen
  values (up to eight, labelled); a *three-stop heatmap* (negative colour at the minimum, a
  middle colour at the baseline, positive colour at the maximum); and *DynSeq*, which colours
  each bar by the reference base under it and letters it at base resolution, the letter
  growing with the bar. Automation: the `quantitative_*` track keys of `set_option`.
- **TDF coverage normalisation.** A TDF coverage track can be scaled to counts per million by
  the total read count igvtools stored in the file, so tracks of different depth compare.
  Files without a total count are drawn as they are.
- **Copy a feature's sequence.** A selected feature's inspector offers *Copy sequence* (its
  genomic extent), and for gene models *Copy spliced sequence* (exons joined), *Copy coding
  sequence*, and *Copy exon N sequence* for the exon that was clicked. Each is the reference
  as the feature's strand reads it (reverse-complemented on the reverse strand; soft-masking
  case is kept). Bases come from what is loaded, or from a local reference file when the
  feature is wider than the view; with a remote reference the feature must be in view.
  Automation: `copy_feature_sequence`.
- **Export features.** `rgv_export` gains `features` (the features drawn in view on the shown
  feature and gene tracks, as BED6 or BED12 with a `track` line per track; features a track's
  settings hide are left out), `source_features` (the overlapping lines of the first shown
  text feature file, unchanged, in its own format: BED, GFF3, GTF, genePred, refFlat,
  narrowPeak, broadPeak or PSL; local files) and `feature_sequence` (FASTA of the selected
  feature: genomic, spliced, coding and each exon).
- **Amino acids in coding exons.** At base resolution (3 pixels a base or more) the coding
  exons of gene models and of BED features with a thick region are divided into codons, each
  lettered with its residue, the start codon green and stop codons red. Codons are counted
  along the spliced coding sequence, so a codon an intron splits is read across the junction
  and both strands read correctly. Letters need a feature body of 9 points; a lane whose rows
  cannot hold a name above that leaves the names out while residues show. Per track:
  *Amino acids in coding exons* (automation `feature_show_amino_acids`). The coding sequence
  is taken to start in frame; a transcript with an incomplete 5' end is not corrected for it.
- **Every NCBI genetic code.** The genetic code list now holds all 27 NCBI translation tables
  (it had two), used by the translation frames and by amino acids in exons. With the standard
  code, mitochondrial contigs (`chrM`, `MT`) are read with the vertebrate mitochondrial code;
  any other choice applies to every contig.
- **Feature track controls.** A feature or gene-model track's settings now offer: hide feature
  names (a selected feature is still named); label features with the record's name or any
  attribute (`gene_id`, `transcript_id`, `ID`, a bigBed extra field), falling back to the usual
  label where a feature lacks it; name size (6 to 18 points); group by strand (forward and
  unstranded features on the upper rows, reverse-strand features directly under them);
  alternate exon shading; and shade by score for any scored format (0 to 1000, low is paler).
  Automation: the `feature_*` track keys of `set_option`.
- **Feature visibility window, with density instead of a blank lane.** A track can draw single
  features only in views up to a chosen width. In a wider view it draws how many features
  overlap each few pixels, so it stays visible where the features are (IGV shows "zoom in").
  The features are still read from the file at every zoom, so this changes what is drawn, not
  how much is loaded.
- **Feature links.** A selected feature offers *Open this feature's link* in the inspector: the
  feature's own `url` attribute, or the track's link template with `$$` replaced by the
  feature's name. Only http and https addresses are offered.

- **More ways to group reads.** *Reference concordance* separates reads that sit on the
  reference as expected from discordant ones (soft-clipped, supplementary, or paired without
  the proper-pair flag; unlike IGV an unpaired read is not discordant for lacking that flag).
  *Marked reads* separates the marked reads from the rest and regroups as marks change.
- **Colour by which value a tag contains.** With colour by tag, a list of values classes each
  read by the first listed value its tag contains (IGV's tag value list); reads containing
  none share one more colour. Track settings, or automation (`color_tag_values`).
- **Hide tags in the read inspector.** A list of SAM tags (for example `SA, MD, MM, ML`) is left
  out of the inspector's tag list, with a line saying how many were left out. Track settings →
  Tags hidden in read details, or automation (`hidden_read_tags`). The default lists every tag.
- **Exported pictures show group names.** The name chips of a grouped read stack are in the
  PNG and SVG view exports as they are in the window.
- **Marked reads each take their own colour.** Marked read names take eight colours in turn
  (in name order), and every alignment of a name shares its colour, so several marked reads
  can be told apart and followed across a split. The colour rides in the interaction buffer
  that is only built while something is marked, hovered or selected; the per-read record is
  unchanged.
- **Export a region's reads from a URL or a served file.** The BAM/SAM region export now
  works for alignment files opened by URL and for files on a server reached over `ssh`. These
  are read through RGV's own source layer with every field and tag kept and written out
  again, so the alignments and their values are the same, but the header is rebuilt from the
  reference sequences and read groups (other header lines such as `@PG` are not carried) and
  at most two million reads are written per export. Local files are still copied record for
  record under their own header.
- **Link reads** is also in the track settings window (it was in the read menu only).
- **Split reads say where the rest of the read is.** Where a read is clipped because the
  adjoining part of it aligns to another contig (an `SA` tag), the clip's length label also
  names that contig, for example `30 chr5`. A split within the same contig keeps the plain
  length. The label follows read order, so on a reverse-strand alignment the earlier part of
  the read is named at the right end.
  The clip mark itself is coloured by where the rest of the read is: light red for the same
  contig and strand, strong red for the other strand (an inversion), and a colour per contig
  for another contig.
- **Presets can be named, deleted, exported and imported.** Track settings → Presets: apply
  a preset to the track, save the track's settings under a name you type, choose the preset
  new tracks start with, delete a saved preset, and export or import a preset as a small JSON
  file to move it between machines. The read context menu's quick save still names the preset
  after the track.
- **Base modifications: CpG-only and strand split.** Two display options for modification
  calls on the reads. *Cytosine modifications in CpG context only* hides cytosine calls that
  are not in a `CG` of the sequenced molecule. *Split modification cells by strand* draws a
  call on the reference's forward strand in the upper half of its base and one on the reverse
  strand in the lower half (IGV's "distinguish strands"); rows under four points tall keep
  whole cells. Track settings, or automation (`modification_cpg_only`,
  `modification_strands`). The CpG option filters what is drawn; unlike IGV's cytosine-context
  preference it does not change how `MM` tags are counted, and the modification frequency lane
  is not filtered by it.
- **Fixed: a view snapshot failed whenever no splice junction was in view.** The junction
  lane draws its baseline even with nothing to show, which was more than the snapshot had
  reserved, so `capture` and semantic exports ended with "allocation exceeds reservation".
- **Fixed: a colour mode's overlay could be drawn underneath its reads and so not appear.**
  The order pages are painted in compared an internal hash before the kind of page, so for
  some modes the per-base overlay (bisulfite, modified bases, SMRT kinetics, SBX, Ultima,
  Fiber-seq) was painted first and the reads covered it. Pages are now always painted reads
  first, then overlays, then labels; picking and hover follow the same order.
- **NOMe-seq.** A bisulfite context that reads `HCG` (endogenous CpG methylation, black for
  methylated and white for unmethylated) and `GCH` (GpC accessibility, green for methylated and
  pink for unmethylated) together, in IGV's colours. Colour by → Bisulfite → NOMe-seq, or
  automation (`{"bisulfite": "nome_seq"}`). The coverage bars count both contexts.
- Automation: `read_menu_action` runs a read context-menu action on the selected read as the
  menu runs it (marking, read-group filters, presets, consensus copy), so those entries can be
  driven and checked without a pointer.
- **Junction strand selection.** The Sashimi lane can draw the junctions of one strand only
  (forward or reverse); junctions of the other strand, and of unknown strand, are hidden.
  Track settings → Junction strand, or automation (`junction_strand`).
- **Fixed: one read stored without base qualities made a whole region fail to load.** With
  quality-weighted allele counting on (the default), a read whose qualities are absent (`*` in
  SAM) stopped the coverage build with "Couldn't load reads here". Its bases are now counted at
  the standard weight, as a base with a missing quality already was and as IGV counts them.
- **Logarithmic coverage scale.** Coverage bars can be drawn on a log scale, so low coverage
  stays visible beside very high coverage: track settings → Coverage transform, or automation
  (`coverage_scale_transform`: `logarithmic`).
- **Filter by read group from a read.** Read context menu → Filter reads → Hide this read's
  read group, or Only this read's read group. Hiding several groups in turn builds an exclusion
  list; each is listed with the track's other filters and can be removed there.
- **SBX: grey discordant insertions.** In the SBX colour mode, insertions whose evidence is
  partly or fully discordant can be drawn mid or light grey instead of the insertion colour
  (IGV's option): track settings → SBX, or `grey_discordant_insertions` in the colour mode.
- The filtered BAM/SAM region export identifies a BAM's records by their position in the file
  where the view read that file directly, which tells apart records alike in name, flags and
  position.
- Automation: a track's state reports why its scene is in its phase (`scene_phase_detail`),
  which for a failed load is the error.
- **Fiber-seq.** The nucleosomes, methylation-sensitive patches (MSPs) and FIRE elements
  fibertools calls on a read (`Ma`/`Aq` tags, the upper-case `MA`/`AQ`, or the legacy
  `ns`/`nl`/`as`/`al`/`aq`) can be drawn over the reads: Colour by → Fiber-seq annotations.
  A FIRE is stronger the higher its quality. Reads can be grouped or sorted by what they carry
  at the clicked position (FIRE, MSP, nucleosome, none), hovering an annotation names it with
  its extent and quality, and the read inspector counts them. Unlike the per-base overlays,
  annotations stay drawn one zoom level further out (to 1,000 bases per pixel). Automation:
  colour mode `molecular_annotations`, group and sort mode `molecular_annotation`.
- **Export the reads of a region to BAM or SAM.** Read context menu → Export region writes
  the records of the shown region under the source file's own header, either every record of
  the file or only the reads passing the track's filters. Records are read from the source on
  a background thread, so the file is exact and is not limited by display downsampling. Local
  SAM, BAM and CRAM sources. Automation: `export` kinds `source_alignments` and
  `filtered_source_alignments`.
- **Copy consensus.** Export region → Copy consensus sequence copies the majority base of
  each shown position (the IUPAC code on a tie, `-` where a deletion has the majority, `N`
  without coverage); Copy base counts copies a position frequency matrix. Automation:
  `export` kind `consensus` writes FASTA.
- **Marked reads.** Any number of reads can be marked alongside the selected one and stay
  emphasised: Ctrl- or Cmd-click a read, **Mark this read** in the read context menu, a list of
  names by automation (`marked_reads`), or every read carrying a given base at a position,
  reads that match the reference there included (**Mark reads with this base here**,
  `mark_reads_with_base`). A mark is a read name, so all alignments of that read are marked and
  marks survive moving away and back. Marks are saved with the project.
- **Alignment presets.** A preset is a named copy of a track's whole display settings. Three
  are built in with IGV's per-experiment values (Short reads, RNA, Long reads); any track's
  settings can be saved as another, and one can be chosen as the starting point for new tracks.
  Read context menu → Presets, or automation (`alignment_preset`, `save_alignment_preset`,
  `default_alignment_preset`). A file whose read groups say PacBio or ONT is pointed to the
  Long reads preset in the status line; nothing is applied without being chosen.
- **Linked reads.** Reads can be joined on one row with a line across each gap: by read name
  (the parts of a split alignment, and both mates) or by a tag such as the barcode `BX` or
  molecule `MI`. Reads can also be grouped into linked and not linked. Read context menu →
  Arrange reads → Link reads, or automation (`read_linking`).
- **Fixed: display settings changed in the track settings window or by automation were not
  drawn.** Settings such as read base display, shading and the clip and indel thresholds were
  stored but the reads were not redrawn until something else refreshed them. The read context
  menu was not affected.
- **Grouped reads are named.** Each group of a grouped read stack has its name at the top-left
  of its first row (the sample, the strand, the tag value, and so on) and a thin line above
  it. Previously groups were drawn with no indication of what each one was.
- **Read inspector and copy.** The inspector shows a read's read group, sample and library. The
  read context menu can copy the left or right soft clip, or the insertion at the click.
- **More ways to colour, group and sort reads.** Colour by sample, library, read order, read
  name, PacBio movie or ZMW, split reads, or a read's own colour (`YC` tag). Group by sample,
  library, movie, ZMW, mapping quality or duplicate flag. Sort by sample, library or
  supplementary flag. Sample and library come from the read group's header line (`SM`, `LB`).
  All are in the read context menu, the track settings window and automation, and IGV sessions
  using them import.
- **"Insert size" in menus.** The colour and sort modes and the bounds setting formerly
  labelled "Template length" now say "Insert size", the term IGV users look for. The read
  inspector still reports the SAM field as "Template length".
- **Insert-size bounds from the data, fixed once.** A new alignment track sets its expected
  template length from its own reads the first time enough proper pairs are in view: the
  lengths at IGV's 0.5th and 99.5th percentiles. They are then stored with the track and do
  not move as you navigate. The track settings window can set them again from the current view.
  Previously the bounds were only inferred for display and nothing used them unless overridden.
- **Quick consensus.** On the reads, a mismatch can be shown only where its position's
  alternate alleles reach the coverage allele-fraction threshold, so isolated sequencing errors
  are hidden and likely variants stand out. It uses the coverage lane's own rule and counts, so
  a column coloured in coverage is exactly a column whose mismatches are drawn. Off by default:
  read context menu → Display, the track settings window, or automation (`quick_consensus`).
- **Soft-clipped bases read as part of their own read.** Where clipped bases are drawn beyond
  a read's arrow end, the arrowhead is now on the outermost of them, so the read is one shape
  from body to tip; a clip on the other end stops just short of the next read on the row.
  Previously the arrowhead stood between a read and its clipped bases, which then looked as if
  they belonged to the neighbouring read.
- **Clip display.** Clips shorter than a chosen size can be left unmarked ("Mark clips ≥" in
  the track settings window; `minimum_clip_size`), and the faint soft-clipped bases drawn at
  base-level zoom can be switched off (read context menu → Display; `show_soft_clipped_bases`).
- **One alignment per row.** Every read (or pair, when viewed as pairs) can be given a row of
  its own instead of sharing rows end to end: read context menu → Arrange reads, the track
  settings window, or automation (`one_alignment_per_row`).
- **Base-quality shading now works.** "Shade read bases by quality" had no visible effect on
  the read stack; base cells are now shaded by their base quality, with IGV's thresholds (faint
  below 5, solid from 20) adjustable in the track settings window and automation
  (`base_quality_shading_minimum`, `base_quality_shading_maximum`). The setting was already on
  in most sessions, so low-quality mismatches will look fainter than before.
- **Unmapped-mate flag.** Reads whose mate is unmapped can be outlined in the unmapped-mate
  colour (off by default, as in IGV): read context menu → Display, the track settings window,
  or automation (`flag_unmapped_mate`).
- **Centre line.** New alignment tracks draw a guide line down the centre of the panel, the
  position `S` sorts by. Toggle it from the read context menu (Display), the track settings
  window, or automation (`show_read_center_line`). Existing sessions load without it.
- **Read choices for every alignment track at once.** With more than one alignment track, the
  read context menu has "Apply to all alignment tracks": colour, display and arrangement
  choices then go to every track (filters and highlights stay with the track clicked). `S`
  sorts every alignment track by the base at the centre of the view.
- **Reads faded by mapping quality.** Reads of mapping quality 0 are drawn faint with a thin
  outline on new alignment tracks, as in IGV (the outline is in exports and snapshots too), and any track can shade every read by mapping quality between
  two thresholds (fading either the low or the high end). This is independent of the colour
  mode, and is set from the read context menu, the track settings window or automation
  (`flag_zero_mapping_quality`, `mapping_quality_shading`). Existing sessions are unchanged.
- **A track says when its file lacks the contig.** A lane that is empty because the file has no
  contig matching the one in view (under any spelling) is labelled "Not in this file" in the
  gutter, instead of looking like a region with nothing in it.
- **Missing indexes.** File > Build index for a file… writes the `.bai`, `.crai`, `.tbi`, `.csi`
  or `.fai` a local BAM, CRAM, bgzipped VCF, BCF or FASTA lacks, in the background; an existing
  index is never replaced. A remote VCF/BCF with no index beside it (or a plain `.vcf`) is
  downloaded and read whole when it is under 128 MiB, instead of failing to open.
- **Text tracks open the same way everywhere.** bedGraph, WIG, BEDPE, interact and SEG now open
  gzip-compressed; those, mutation MAF and association files now open from an HTTP/S URL.
  Compression is detected from content, `.bgz` is accepted, and a generic last suffix
  (`.bed.txt`, `.seg.tsv`) is ignored. A local file whose name does not identify it is
  recognised from its content, and the project remembers the format. A `.bb` file opens as
  bigGenePred or bigNarrowPeak when its autoSql describes one (by table name or columns). A
  track URL that does not end in the file's suffix takes a format from the Open URL dialog or
  a `format=` query parameter.
- **IGV XML sessions import more.** Signal data ranges, log scale, colours, graph type and
  windowing function; feature and variant display modes and colours; alignment colour mode,
  grouping, view-as-pairs and the duplicates option; regions of interest; explicit remote index
  URLs; and a multi-locus view as several panels (this also applies to JSON sessions).
- **Opening files.** File > Open alignment and Tracks > Add track take several files at once;
  index files selected with their data are skipped. Open URL accepts an explicit tabix or CSI
  index URL for a remote VCF/BCF or bgzipped text track, for indexes that are not beside the
  data or are signed separately, and the project remembers it.
- **IGV JSON sessions open.** The format IGV Desktop now saves (and igv.js uses) is imported
  from File > Open session, drag-and-drop and Open session from URL: tracks in IGV's order with
  name, height and visibility; alignment index URLs and the duplicates option; signal colour,
  range, log scale, graph type and windowing function; feature and variant display modes and
  colours; regions of interest; and an expanded reference. The import report lists what had no
  equivalent.
- **Variants are drawn where they differ from the reference**, as in IGV. An indel is drawn
  after the padding base VCF puts before it (a deletion `AT>A` at POS 100 is drawn at 101), and
  a symbolic allele such as `<DEL>` from the base after POS. A gVCF reference block
  (`<NON_REF>` only) is drawn muted rather than as a structural variant. A structural variant
  whose `CHR2` is another contig is drawn at its breakpoint, not as a span to an `END` on that
  other contig. The inspector and exports still report the VCF `POS`.
- **Tracks that name contigs differently now show their data.** A BED, GFF, VCF/BCF, bigWig,
  bigBed, bedGraph/WIG, BEDPE, SEG, MAF or GWAS file that says `1` where the genome says `chr1`
  (or `MT` for `chrM`) is queried under its own spelling instead of appearing empty.
- **Feature colours from the file.** BED `itemRgb` and a GFF/GTF `color` attribute colour each
  feature. A UCSC `track` line at the top of a local BED, bedGraph, WIG or GFF sets a newly added
  track's name, colour and reverse-strand colour, and for signal tracks its range, autoscale,
  graph type and windowing function. Feature tracks gain a track colour and an optional
  reverse-strand colour in track settings.
- **New alignment tracks hide duplicates and reads that failed quality checks**, as IGV does.
  This applies to coverage and summaries as well as to the reads drawn, so coverage on a newly
  opened BAM can be lower than before. Track settings has **Show duplicate reads** and **Show
  reads that failed quality checks**; projects saved earlier keep showing every read.
- **Next and previous variant.** `F` and `B` (with or without Ctrl/Cmd) now jump between
  variants of a VCF or BCF, found through the index however far away. With a track selected the
  jump stays within that track.
- **Variant tracks show the same numbers as IGV.** "Allele fraction" is now `AC ÷ AN`, as in IGV;
  the previous quantity (the share of called samples carrying an alternate allele) is kept as
  **Carrier fraction**. Allele frequency reads `AF`, then `GMAF`, and sums across alternate
  alleles. A project that used "Allele fraction" now shows `AC ÷ AN`; choose Carrier fraction to
  get the old picture. The Variant inspector names the source of each value.
- **Variant colours no longer change while you pan.** A categorical INFO or FORMAT value has one
  colour everywhere; a numeric field's range is fixed when first shown and kept per field. Allele
  frequencies use a log rarity scale by default. The legend is drawn from the track's own colours
  and its values can be recoloured.
- **Genotypes that were not loaded are no longer drawn as no-calls.** They have their own colour
  and the track says how many there are. Variants too close to draw side by side share a column
  that shows the most notable call.
- **A sample sort stays put.** Sorting or grouping samples at a variant is fixed at that variant's
  values and survives navigation and saving. Attribute sorts take tie-breaking columns, and the
  attribute filter takes several conditions with comparisons. The right-click menu works on the
  track background and can filter samples.
- **New variant tracks** show genotypes by default (with thinner rows for large cohorts) and use
  methylation colouring for files that declare `MR` and `GB`, with IGV's threshold of 10 good
  bases. Projects saved earlier keep what they showed.
- **Variant tooltips, legends and exports.** Resting the pointer on a variant or genotype cell
  shows what it is. PNG and SVG exports include each variant track's colour legend. A track's
  gutter menu exports that track's row alone. The rarity colour stops can be edited per track.
- **`rgv-snapshot`** draws the variant site band and genotype matrix as the desktop does and
  accepts `.sam`. Automation and MCP gain `variant_*` settings, and the workspace snapshot reports
  each variant track's presentation.
- **Sessions:** New Session keeps the current genome; Reload works after an IGV import or a
  session opened from a URL; relative sources in a session opened from a URL resolve against that
  URL. A remote session URL is redacted in status and error text. `chromosomeOrder` is saved in
  the project.
- **Reference soft-masking** is a display choice: hiding it is a redraw, showing it for a 2bit
  reads the mask tables once without reloading alignment tracks, and it now works for a 2bit
  served by `rgv-serve`.
- **Unindexed BAM** opens over `rgv+ssh://` under the same size cap as locally, and the desktop
  logs a notice when a BAM is read whole for want of an index.
- **Security updates for dependencies:** rustls 0.23.46 and rustls-webpki 0.103.17 (TLS
  certificate checks and handshake handling, used for HTTPS files and hosted genomes),
  webpki-root-certs 1.0.12 (distrusted intermediates), url 2.5.9 (a crash on nested `blob:` URLs),
  libz-sys 1.1.33 (a heap overflow), tokio 1.54.1, and rmcp 3.12 (unbounded buffering in the MCP
  bridge's HTTP transport). Two yanked crates (async-executor, clipboard-win) are replaced.
- **Licence:** RGV is now free for non-commercial use under the PolyForm Noncommercial License
  1.0.0 (`LICENSE`); commercial use needs a separate licence. Releases up to and including 0.1.5
  remain available under MIT or Apache 2.0.

## 0.1.5 — 2026-11-30

The first release for **data on a cluster**: RGV on your computer reads BAMs, CRAMs and tracks on
a Linux server through `rgv-serve`, included in the Linux `.tar.gz`. See "Data on a cluster or HPC
server" in the README and the user guide.

- **Files on a cluster or server.** RGV opens `rgv+ssh://user@host/path` locations: a small
  companion program, `rgv-serve`, reads the files on the server and sends back only what the view
  needs, over your own `ssh`. Menus and drawing stay local, a file opens without downloading its
  index, and zoomed-out coverage is computed on the server (a whole-contig coverage view moved
  104 bytes instead of 12.8 MB in our benchmark). See "Data on a cluster or server" in the user
  guide and ADR 0010.
- **File → Connect to server…** browses a server's files and opens a BAM or CRAM with its
  reference in a few clicks. Passwords, one-time codes and new host keys are asked for in a
  dialog (macOS; Linux with zenity, kdialog or ssh-askpass). Recent servers are remembered,
  `--browse-server SERVER` opens the window connecting, and the status bar shows each server
  connection.
- Annotation tracks on a server (genes, VCF/BCF, BigWig, BigBed, TDF, bedGraph/WIG, peaks, SEG,
  MAF, GWAS, BEDPE and the rest) open as `rgv+ssh://` locations too, from the server browser or
  the command line, and are read there.
- Served connections are compressed as one stream, so even full-detail reads move about a
  quarter of the bytes of the BAM they come from.
- The Linux release is built on Rocky Linux 8, so it runs on systems with glibc 2.28 or later
  (RHEL/Rocky/Alma 8 and newer), which covers most compute clusters. It also contains
  `rgv-serve`.
- On Linux without Vulkan (for example a cluster login node reached with `ssh -X`), RGV now draws
  through OpenGL, including Mesa's software renderer.
- **Find read by name** (Edit menu, command palette and the read context menu) goes to a read
  given its name. It looks among the loaded reads first, then in a region, the current
  chromosome or the whole file, unmapped reads included, in parallel, with progress and Cancel.
  A found read's other alignments come from its `SA` tag and mate. Files on a server are
  searched there. Automation has `find_reads` and `go_to_found_read`, and
  `rgv-serve --check FILE --find-read NAME` times a search on a server.
- Zooming in on a file on a server no longer waits behind reads for the wider area it left:
  `rgv-serve` drops a cancelled request's queued reads, and runs at most 2 MB ahead of RGV.
- **Split reads**: the read context menu has **View chimeric alignments in split screen** (one
  panel per part of the read, in read order, captioned, with **Back to previous view**) and
  **Show supplementary alignments diagram…** (the read drawn along its length, parts coloured by
  where they align, plus a genome-order view; click a part to go there).
- Going to several loci at once (for example `chr1:1-100 chr2:1-100` in the Locus box, or
  automation `goto` with several loci) no longer crashes RGV when it adds panels while reads are
  shown.
- Files on a server have their own **read browsing buffer** in Settings, half a view on each
  side by default, since every read in it crosses the network. The local setting is unchanged.
- Exact coverage of wide views of files on a server is computed on the server's threads in
  parallel, on readers separate from the reads: a whole chromosome of a 52 GB whole-genome CRAM
  took 17 s instead of 53 s on four threads.
- Each view panel has a close button (**×**) in its header while two or more are open, and the
  command palette has **Close the active view panel**.
- With several panels open, base letters (and other text) from one panel no longer spill into
  the next: letters from two panels overlapped at their border, and stayed after the
  neighbouring panel zoomed out.
- When a reads track cannot be opened (no permission, a missing file, a server version
  mismatch), the track keeps showing why instead of "the engine actor is disconnected".

## 0.1.4 — 2026-11-24

- Gene tracks from UCSC's RefSeq bigGenePred files (the hosted T2T/hs1 genome's gene track)
  show one transcript per gene again: those files repeat each transcript's accession as its gene
  name, which no longer counts as a gene id, so transcripts group by gene symbol (BRCA1 shows as
  `BRCA1 +367` instead of 368 rows).

## 0.1.3 — 2026-11-24

- Hosted genomes work again. igv.org's genome list now serves only the IGV applications, so RGV
  reads the same list from the IGV team's public `igv-data` repository on GitHub (IGV Desktop 3's
  `genomes3.tsv` layout; the older layout is still accepted). GenBank entries, which RGV cannot
  open, are left out.
- A gene search whose exact matches are several transcripts of one gene (RefSeq lists GAPDH
  twice) goes to the gene instead of asking which transcript.

## 0.1.2 — 2026-11-24

- Built-in genes for human (GRCh38, GRCh37, T2T-CHM13) and mouse (GRCm38, GRCm39). The gene
  landmark bundles (gene names for search, one representative transcript per gene, all
  transcripts, cytobands and chromosome aliases; about 51 MB) are in `resources/landmarks` and
  ship inside every package, so a matching reference gets a Genes track and gene-name search with
  nothing to install. Linux packages keep them in `share/rgv/landmarks`.
- A rewritten README for first-time users: what RGV is, a screenshot, downloads, getting
  started, controls and supported files. The detailed feature list is now `docs/FEATURES.md`
  and the developer material `docs/DEVELOPMENT.md`.

## 0.1.1 — 2026-11-24

- An app icon: a stack of reads with one variant column. It is the macOS app icon, the Windows
  executable, installer and Start menu icon (with version information in the executable), the
  Linux desktop and AppImage icon and the window icon. Sources and the script that renders them
  are in `packaging/icons`.

- Windows packages (MSI installer and portable zip). Windows builds use the MinGW target
  (`x86_64-pc-windows-gnu`) so they read files through the same HTSlib as macOS and Linux;
  `hts-sys` and `rust-htslib` are vendored with small Windows patches (see `vendor/README.md`).
  CI builds and tests Windows the same way.

## 0.1.0 — 2026-11-24

First release: unsigned packages for macOS (Apple silicon and Intel) and Linux (AppImage and
tarball). Windows packages will follow.

- Repository and build hygiene from the 2026-11-20 review: pinned the toolchain in
  `rust-toolchain.toml` (1.93.1) and made every workflow use it; split CI into separate
  build-and-test and formatting/Clippy jobs per operating system; run each fuzz target as its own
  job; added `[profile.release]` (thin LTO, one codegen unit, stripped debuginfo) and a fat-LTO
  `[profile.dist]` used by the signed-release workflow; excluded `rgv-alignment-bench` from the
  workspace default members. Documentation now states that the matched IGV comparison has not
  been run, that local CRAM uses the `noodles` decoder, that "VCF and genotype review" is partial,
  and where SVG export, landmark gene bundles, and read filter predicates are reachable.

- Added a deterministic, ready-to-open mixed-format manual-test project under
  `benchmark-data/demo-tracks`. It combines the checked-in alignment/reference truth with 19
  auxiliary track examples and a SHA-256 manifest. The generator reopens the portable project,
  alignment, reference, every auxiliary source, both named TDF channels, and requires a non-empty
  production-engine query for every track before reporting success. A focused native Metal smoke
  additionally restored all 19 configured sources, expanded the two TDF channels, settled, exported
  the complete track inventory, rendered an SVG, and exited successfully.

- Added a companion four-panel alignment-review project backed by the checked-in semantic BAM. Its
  six-item Review queue covers paired, deep, RNA, structural-pair, long/supplementary/modified/
  SMRT/SBX, and 70,000-operation-CIGAR truth; generation fails if the core panel evidence is not
  queryable. A native Metal smoke restored all four panels, settled, exported the track inventory
  and a non-empty visible-workspace SVG, and exited successfully.

- Added an ordinary **File → Open URL** workflow for remote BAM/CRAM, FASTA, indexed VCF/BCF,
  BigWig, TDF, BigBed, bigGenePred, and bigNarrowPeak data. The dialog accepts custom
  alignment/reference indexes and an
  optional CRAM reference; each alignment now owns and persists its own custom BAI/CSI/CRAI URL,
  while the project persists its reference FAI URL. Signed source URLs retain their query for I/O
  but use redacted track and status labels. Desktop inference now also recognizes the advertised
  `.bed.gz`, `.gff3.gz`, and `.gtf.gz` paths and resolves indexed formats correctly through signed
  URL query strings. Custom index fields accept only bounded HTTP/S URLs attached to remote
  sources, and project serialization strips embedded credentials, query strings, and fragments
  from them just as it does for source URLs.

- Strengthened `--require-complete-matrix` so a private release corpus cannot pass by attaching
  technology labels to generic alignments. The gate now requires fourteen roadmap categories,
  including PacBio SMRT kinetics, SBX, Ultima, and reference-dependent CRAM, plus declared and
  observed paired, long-read, modified-base, spliced, bisulfite-context, kinetic-array,
  cell-barcode/UMI, supplementary, SBX, and Ultima evidence as applicable. Amplicon and high-depth
  rows require explicit depth minima, while the CRAM row requires a pinned reference and CRAM
  source. The synthetic corpus now makes its eight valid SMRT-kinetic records required truth.

- Added a strict packaged-automation qualification verifier. It matches every result to the exact
  checked-in command and order, rejects failed or incomplete reports, verifies every generated
  file and reviewed SVG digest, checks the saved multi-panel project identities and grouping/sort
  state, recomputes native frame summaries, enforces declared frame/GPU bounds, and emits a
  machine-readable digest-and-telemetry record. Tampered output and mismatched command identity
  have explicit regressions.

- Hidden tracks no longer consume routine viewport queries. Auxiliary-track requests now carry the
  exact stable-ID membership for the current workspace: visible tracks are queried, unrelated
  hidden tracks are skipped, and a hidden quantitative source is retained only when a visible
  arithmetic track depends on it. Hiding or showing a track advances every affected panel's
  generation so unread results cannot restore stale data; alignment visibility changes now apply
  the same stale-result invalidation to their independent BAM/CRAM projections.

- Fixed alignment-track removal and replacement across multi-locus workspaces. Every panel now
  drops selections, hover state, frames, and pending read navigation owned by the deleted stable
  track ID; promoting a replacement primary track synchronizes its retained query and statistics
  into every panel before redraw. Surviving tracks are re-queried with rebalanced workspace bounds.
  Cancelled BAM/CRAM actors are joined by bounded retirement tasks rather than blocking the native
  event thread, including when a complete controller set is replaced.

- Fixed auxiliary-track removal so stable track IDs are removed from the bounded background actor,
  not only from the active panel's visible configuration. Removal now invalidates unread results,
  refreshes every panel from the surviving actor state, clears stale selections, hover targets,
  search hits, settings panels, automation state, and quantitative arithmetic operands, and releases
  a shared TDF reader only after its final embedded channel is removed. Single-track and metadata
  bulk removal use the same path; actor-ordering, multi-panel state, arithmetic dependency, and
  shared-source lifetime regressions cover it.

- Added indexed read-only TDF versions 1–4 for archived IGV quantitative data. Local and HTTP/S
  sources read only bounded header, index, dataset, and overlapping tile ranges; compressed and
  uncompressed fixedStep, variableStep, BED, and named-BED tiles are supported. Adaptive raw or
  precomputed resolution feeds the existing quantitative layouts and controls, while the
  inspector and structured export preserve format, genome, dataset, window-function, compression,
  and selected-channel provenance. Multi-channel sources expand asynchronously into independent
  source-ordered tracks which share one reader and bounded tile cache; exact channel indices persist
  without duplicate expansion after restore. CLI, file/drop inference, project restoration, resource-limit,
  malformed-input, compressed-fixture, and fuzz paths are included.

- Added first-class bounded GWAS Manhattan tracks for plain/gzip `.linear`, `.logistic`, `.assoc`,
  `.qassoc`, and `.gwas` summaries. Flexible IGV/PLINK header aliases locate chromosome,
  one-based position, identifier, and p-value columns; all additional columns and the original
  p-value spelling remain available for exact inspection. Rendering applies `-log10(p)` with a
  safe zero-p-value ceiling, stable chromosome, alternating, or uniform colours, selectable point
  sizes and vertical maximum, two-dimensional point picking, visible bounded-query provenance,
  identifier search, previous/next navigation, CLI/file/drop integration, session persistence,
  structured selected-evidence export, and malformed/gzip/fuzz coverage.

- Added bounded ENCODE broadPeak and UCSC nucleotide PSL tracks. broadPeak preserves its BED6+3
  score, strand, signal, and optional p/q statistics without inventing a point summit. PSL accepts
  the standard 21 fields and optional table bin, skips standard psLayout headers, validates count,
  span, insertion and block arrays, maps reverse query and target coordinates, retains alignment
  counts and query provenance, and rejects translated protein blocks rather than drawing them at
  nucleotide scale. Plain/gzip I/O, CLI, file/drop/session inference, name search, previous/next
  navigation, inspection, and export use the existing bounded feature path. Feature and gene
  tracks now persist true collapsed, squished, and expanded row layout modes, with picking kept in
  exact lockstep with rendered packing.

- Added typed indexed UCSC bigGenePred and ENCODE bigNarrowPeak tracks through the existing local
  and HTTP range-backed BigBed reader. Canonical field counts, coordinate bounds, integer scores,
  strands, exon arrays, CDS states, frames, peak statistics, and summits are validated; gene/CDS
  and peak/summit rendering, picking, and copyable inspection reuse the existing typed models.
  Queries, records, blocks, feature search, and adjacent-feature navigation have explicit bounds.
  `--big-gene-pred` and `--big-narrow-peak`, recognized long extensions, file dialogs,
  drag-and-drop, generated indexed binary truth, malformed-record errors, and an explicit saved
  format hint cover ambiguous `.bb` project restoration without eager loading.

- Corrected the execution order to finish the remaining major feature gaps before broad manual and
  performance qualification. Added persisted, reference-aware bisulfite colouring for CG, CHG,
  CHH, HCG, GCH, and WCG contexts on both strands. Grey/sage bodies encode first-of-pair strand;
  red and blue marks distinguish protected and converted evidence at read and base detail. The
  mode has a copyable legend, missing-reference disclosure, bounded marker rendering with omitted
  counts, per-read inspector summaries, session round trips, and exact context/strand tests.

- Added persisted PacBio SMRT kinetic colouring for subread/CLR `ip` and `pw` arrays and CCS
  forward/reverse `fi`, `ri`, `fp`, and `rp` arrays. Tag selection and array indexing account for
  alignment orientation; the documented red-to-yellow-to-cyan scale is visible at read and base
  detail. Integer type, non-negative values, sequence length, and a per-record safety bound are
  validated. Missing or malformed evidence leaves the read visible and is disclosed in the gutter
  and inspector, while a separate display cap reports omitted kinetic marks.

- Added persisted Ultima flow-indel evidence with directional `tp` or minimum-homopolymer quality
  methods, printable `t0` single-deletion qualities, read-group `PL`/`mc` metadata, an explicit
  track-level `mc` override, and the same 44-step Q0–Q42 jet convention as IGV. Confidence is
  encoded by both colour and position inside the ordinary insertion/deletion marker. Exact quality,
  signed direction, evidence source, homopolymer base, missing/malformed state, unavailable-event
  reason, and bounded-display omissions are exposed through the legend, gutter, and inspector.
  Generated indexed BAM/FASTA truth covers directional insertion Q40, maximum-homopolymer Q0, and
  `t0` deletion Q35 through the production query path.

- Added an explicit persisted SBX evidence mode with configurable discordant-base and simplex-tail
  quality thresholds. Insertion markers distinguish concordant, partly discordant, and fully
  discordant evidence; low-quality read-end tails can be highlighted, hidden, or left unchanged at
  both read and base detail. Reverse orientation, adjacent and containing-homopolymer checks,
  missing qualities, bounded tail rendering, gutter disclosure, copyable legends, read inspection,
  and generated full/partial/concordant truth are covered without inferring instrument type.

- Completed the controlled alignment-backend matrix retained for Phase 9 qualification. Local BAM now has explicit BAI/CSI,
  missing-index, corrupt-index, and truncated-source regression coverage. Remote BAM exercises both
  conventional BAI and CSI names plus custom indexes; remote CRAM exercises both CRAI names plus a
  custom index, authenticated signed FASTA/FAI, reference mismatch, and truncated data. Range tests
  cover redirects, transient failures, cancellation before and during a request, validators, short
  bodies, bounded eviction, and reopen recovery. Qualification fixed disk-cache files not being
  removed or counted on capacity eviction and converted a `rust-htslib` null-header panic for a
  severely truncated indexed BAM into an explicit `InvalidAlignmentHeader` error. The archived WAN
  report now separates range-only and total time and includes retry, eviction, and cancellation
  counters.

- Completed reproducible package staging for macOS, Linux, and Windows. Development artifacts are
  now an app ZIP, Linux tarball, and Windows portable ZIP/MSI rather than raw executables, while the
  signed DMG/MSI/AppImage workflow reuses the same verified layouts. Packages contain the MIT and
  Apache-2.0 project licenses, full deduplicated dependency license/attribution texts, a locked-graph
  CycloneDX 1.6 SBOM, credential-safe build provenance, and an internal SHA-256 manifest. Final
  platform-named SBOM/provenance files, checksums, and GitHub build attestations are published beside
  release artifacts. Four standard-library-only packaging tests cover dependency reachability,
  every platform layout, metadata integrity, and mutation detection.

- Added observable pure-Rust remote CRAM/CRAI and indexed FASTA/FAI access beside the existing
  remote BAM path. Remote BAM now discovers both conventional BAI/CSI filename forms; CRAM does the
  same for CRAI, and both accept custom signed index URLs. Bounded index downloads, exact range and
  object-validator checks, disk-backed range caching, bearer authentication, credential-safe
  errors, transient probe/data retries, redirect-hop accounting, HTTPS downgrade rejection, and
  cooperative generation cancellation are shared across alignment and reference traffic. CRAM
  reference decoding has a 512 MiB per-query cap and clears full-contig decoder state after every
  query. A generated reference-dependent CRAM fixture verifies authenticated remote/local core,
  CIGAR, pileup, junction, and pair parity, custom and conventional CRAI discovery, request/cache
  observability, signed-query preservation, and malformed CRAI rejection.

- Added the first end-to-end deterministic desktop automation slice. A bounded versioned JSON
  format covers workspace, genome/track, locus/panel, option, grouping, sorting, filtering,
  selection, settled-state, snapshot, export, project-save, and exit commands. Local paths resolve
  beside the batch; source opens wait for actual background-reader readiness; settled state checks
  completed generations rather than elapsed time; asynchronous saves and exports route results by
  command identity. Visible workspace/panel and bounded offscreen full-panel PNG/SVG snapshots,
  alignment, pileup, modified-base, junction, variant/genotype, quantitative-window,
  selected-evidence, region BED, and track-name exports run off the UI thread with source-safe
  provenance and explicit bounds. The first failure skips remaining commands, reports stable error
  codes, and an exit waits for an atomically flushed credential-safe report. A checked-in
  nineteen-command two-panel BAM smoke batch produced byte-identical visible and full-panel SVGs on
  repeated release runs.

- Added an opt-in local control service that reuses the versioned batch vocabulary and returns the
  same structured command results from the live desktop window. It is disabled by default, binds
  exclusively to IPv4 loopback, requires a bounded bearer secret loaded from a protected file,
  never logs or persists that secret, serializes bounded requests, and stops cleanly with the
  application. Local input/output paths are confined lexically to an explicitly selected control
  root. Transport, authorization rejection, secret validation, path confinement, and the live
  release executor are covered.

- Added the native AccessKit window integration and an accessibility implementation pass. Custom
  genome and track overview controls now expose named slider values, keyboard pan/zoom/scroll/density
  behavior, and visible focus rings; track labels expose selection state plus keyboard settings,
  visibility, collapse, ordering, removal, and resizing; supplementary-chain segments and the
  genomic canvas expose semantic nodes. Keyboard command search covers panels, tracks, evidence,
  metadata, ROIs, and review queues, while status changes produce accessibility events. Persistent
  interface scaling (75–200%), increased contrast, and reduced-motion preferences are backward
  compatible with existing settings. The close audit added explicit names to metadata, ROI, review,
  variant, and track-setting controls and fixed light-theme activation so contrast and reduced
  motion affect the active UI. Automated AccessKit-tree tests cover custom sliders, track selection,
  resize handles, status, and supplementary segments.

- Completed portable project saving and recovery. Project-contained sources are persisted relative
  to the project JSON while external sources remain canonical absolute paths; relative paths reopen
  after relocating the complete directory and every missing local source is listed independently.
  Manual saves and opt-in periodic recovery snapshots serialize off the UI thread and atomically
  replace only a fully flushed validated document. Autosave interval and per-project retention are
  bounded, unclean exits offer explicit recovery selection, and a recovered snapshot opens unsaved
  to prevent accidental replacement. Ordered panels now retain independent read-stack scroll
  positions. Versioned migration/future-rejection fixtures cover every schema boundary, and IGV XML
  import now resolves relative resources, restores supported track state, and displays a bounded
  imported/approximated/ignored semantic report instead of silently dropping renderer state.

- Added UCSC genePred/refFlat and ENCODE narrowPeak tracks, including transparent gzip input and
  optional UCSC table-bin columns. Transcript parsing preserves validated exon arrays, coding
  regions, gene/transcript identity, extended status/frame fields, and renders coding exons thicker
  than UTRs. narrowPeak preserves score, signal, p/q statistics, and its called summit, which is
  rendered explicitly. Exact packed-row selection opens a bounded, copyable feature inspector;
  source lines, records, blocks, and panel results have deterministic failure limits.
- Added bounded GDC/TCGA Mutation Annotation Format review. Header-name parsing preserves stable
  tumour-sample identity, one-based coordinates, gene/classification/type/allele semantics, and
  ordered non-empty annotations with explicit source, field, column, and query caps. The desktop
  virtualizes sample rows, provides classification/type/uniform colours, repeated-call markers,
  exact picking, a scrollable copyable provenance inspector, and persisted track settings. The
  `.maf`, `.maf.txt`, and `.maf.gz` sources are interpreted as cancer Mutation Annotation Format;
  UCSC Multiple Alignment Format remains unsupported.
- Added first-class multi-sample SEG/CBS copy-number review. The bounded parser preserves sample
  identity and marker counts, converts standard one-based inclusive coordinates (or honours an
  explicit `coords=0` track directive), ignores invalid numeric rows with provenance, and infers
  log-ratio versus absolute-copy semantics without rewriting values. The desktop virtualizes sample
  rows, supports automatic/fixed/shared heatmap ranges, neutral baselines, colours, opacity,
  persisted base-weighted amplification/deletion sorting at a chosen locus, exact selection, and a
  copyable provenance inspector. Sessions retain every copy-number setting.
- Added the common quantitative and interaction workflow for local BigWig, bedGraph, WIG, BEDPE,
  and UCSC interact sources. Quantitative tracks now have deterministic raw/minimum/weighted-mean/
  maximum windows, automatic/fixed/shared scales, linear/signed-log transforms, four display modes,
  explicit missing-data behavior, colours, opacity, and bounded arithmetic composition. Persisted
  overlay groups now combine compatible signals in one frame, synchronize transforms and shared
  ranges, separate explicitly, retain exact member selection, and bound their gutter labels.
  Interaction tracks provide filtered arcs or blocks, cross-contig partner markers, exact
  inspection, and linked endpoint panels. Query, rendering, labels, and composition all expose
  deterministic caps.

- Added the persisted cohort-review workflow for variant tracks. Query-time filters now cover type,
  QUAL, PASS/named FILTER values, AF, genotype class, and typed INFO/FORMAT/GT conditions with
  explicit missing-value rules. A searched sample subset reduces decoding work, genotype rows can
  be grouped and coloured by call class, and marker colours can summarize the selected cohort.
  Sample membership uses linear-time lookup and the query discloses hard 100,000-header-sample,
  10,000-sample-per-record, and 250,000-cell limits. The variant inspector links exact pileup,
  indel, modification, pair/read context, and structural endpoints without mislabelling overlap as
  support. Bounded variant/genotype and evidence TSV exports are written off the UI thread and
  joined safely at shutdown.
- Replaced the lossy VCF/BCF record path with a bounded typed variant query. Header descriptions,
  all alleles, FILTER, typed INFO/FORMAT values, genotype allele indices and phasing, symbolic SV
  classes, declared `END`, and BND partner/orientation semantics now survive the engine snapshot.
  Variant rendering uses stable type colours; click selection opens a copyable inspector with
  header-described INFO, virtualized sample-searchable genotype rows, explicit truncation
  provenance, and linked-panel BND navigation. An indexed generated BCF truth fixture covers SNV,
  MNV, insertion, deletion, multi-allelic, symbolic deletion/inversion, BND, filters, INFO, missing
  values, and phased/unphased genotypes.
- Replaced the text-only supplementary-alignment workflow with a bounded, clickable two-lane chain
  diagram. Read order uses strand-aware clipped query coordinates; alignment order uses stable
  contig/position ordering; exact segment evidence remains available, and active or all segments
  can open in linked panels subject to the workspace cap. Exact loaded read/template-name selection
  and a non-persisted selected-to-top override now promote linked records ahead of configured sort
  order, invalidate row/layout caches correctly, and preserve stable identities without saving
  private read names.
- Completed bounded alignment evidence clipboard actions. The read inspector now copies its full
  visible details, CIGAR, reference-forward read sequence, all loaded tags or one selected tag, and
  the visible reference sequence; the pileup inspector exposes the same reference sequence beside
  its declared quality-weighted consensus. Read, reference, consensus, event, tag-value, and
  combined-tag payloads have explicit limits and report truncation instead of creating unbounded UI
  or clipboard work.
- Completed alignment ordering controls with independent natural/reverse group and sort direction,
  centre-base, strand, first-of-pair-strand, read-group, haplotype, and custom-tag sorting, plus an
  explicit re-pack action. Base sorting follows each panel independently, uses displayed
  reverse-strand orientation, distinguishes deletions/skips/unavailable sequence, remains bounded,
  and participates in row and layout-cache identity. All settings persist in backward-compatible
  schema-v3 sessions, whose custom style tags are now validated as SAM tags.
- Added ordered side-by-side loci with stable `PanelId`, panel-generation, and panel/track
  projection identities. Each panel owns its camera, history, selection, read-stack scroll,
  retained query, layout, auxiliary snapshots, and generation. The locus field accepts an
  atomically validated whitespace-separated coordinate list; the panel selector activates,
  reorders, and closes panels. Alignment and auxiliary engine results route independently by panel,
  unread viewport results coalesce per panel, layout cache entries include panel and track, and
  inactive panels cannot mirror an active panel's GPU selection ID. Window resize and
  query-affecting settings refresh every panel projection.
- Introduced session schema version 3 with ordered panel loci and an explicit active-panel stable
  ID. Version-1 and version-2 sessions migrate deterministically to one panel, invalid or excessive
  panel sets fail before viewer mutation, and both initial `--session` launch and in-app session
  application construct every saved panel and alignment-track/panel projection.
- Added linked-evidence panel actions for mapped mates and supplementary-chain segments. The origin
  panel remains intact, the destination uses the selected track's dictionary, and a pending stable
  read-name selection resolves against the destination query without coupling panel generations.
- Aligned corresponding downstream tracks across panel columns by reserving the tallest natural
  primary-alignment frame while retaining each panel's complete scrollable read stack. Added a
  reviewed deterministic multi-panel raster and a direct two-track/two-panel query-routing gate.
- Introduced session schema version 2 with ordered, stable-ID alignment-track records containing
  independent source, name, visibility, collapse, height, filters, and record cap. Version-1
  sessions migrate deterministically, all alignment resources survive IGV import, and every entry
  becomes a live controller with an independent engine, generation, lifecycle, query result, rows,
  cache statistics, and bounded rendering. Opening another BAM/CRAM adds a track and rebalances
  cache allocation; secondary tracks can be renamed, hidden, collapsed, resized, reordered, and
  removed. Decoded cache bytes and retained-record caps are divided across the workspace rather
  than multiplied per track, and persisted sources remain credential-free. Semantic read and
  aggregate inspection is routed by stable track ID, loci are resolved through each BAM/CRAM's own
  reference dictionary, and a missing chromosome or exhausted record allocation remains local to
  the affected track. The complete settings surface now targets any selected alignment track with
  independent draft/error state, and drag ordering can promote or demote the first track without
  reopening its controller or changing its stable identity.
- Expanded diagnostics from primary-only counters to workspace totals and per-alignment lifecycle,
  retained-record, and decoded-cache rows. Added a schema-tested four-track acceptance session with
  three distinct healthy controllers and one intentional source failure. An automated check proves
  that all three healthy controllers still complete deep-locus queries, and the interaction
  benchmark now records one/two/four-track scaling under shared record/cache budgets with native RSS.
- Added Shift/Ctrl/Cmd alignment-track multi-selection with group highlighting and compatible bulk
  visibility, collapse, and appearance actions. Bulk appearance explicitly preserves per-sample
  MAPQ/base-quality filters, SAM-tag predicates, inclusion switches, and record caps.
- Added sampling-independent splice-junction aggregation from CIGAR `N` operations, explicit
  `XS`/alignment-strand/invalid-tag provenance, a bounded strand-aware junction lane, persisted
  visibility and minimum-depth filtering, and copyable click-or-hover inspection.
- Completed the RNA implementation slice with exact query-time minimum-flank filtering, per-event
  strand-source and flank provenance, index-derived CPM denominators, collapsed/expanded Sashimi
  layouts, raw/CPM count labels, automatic/fixed/shared multi-sample scales, transcript-aware
  annotated/novel/unknown markers, and background-written bounded junction BED and Sashimi PNG/SVG
  exports. The generated indexed BAM now contains exact `XS:+`, `XS:-`, missing, and malformed
  strand truth.
- Added session-persisted visibility for the reference, coverage, modification-frequency, and read
  lanes; automatic or fixed coverage scaling with an observed-depth label; and expanded, squished,
  and collapsed read-density presets that remain compatible with continuous vertical zoom, plus a
  persisted click-or-hover inspector activation preference.
- Added semantic CIGAR-event picking for insertions, deletions, skips, clipping, and padding, with
  event coordinates, bounded sequence/quality previews, reverse-strand orientation, and capped
  sequence copying in the read inspector.
- Added session-persisted mismatch-only, all-base, and hidden read-base modes, optional
  base-quality shading, and independent minimum indel-marker and event-label thresholds.
- Added session-persisted modified-base visibility, probability, stable per-type colour, legend,
  and mono/two-colour controls. A pinned, pickable modification-frequency lane now aggregates exact
  or binned raw and probability-weighted evidence from every eligible read, split by modification
  strand, alignment strand, and optional haplotype, with explicit missing-`ML`, malformed-tag,
  unavailable-sequence, incomplete-query, and bounded-series provenance.
- Added bounded `SA` parsing and supplementary-chain inspection with current/declared segment
  coordinates, strand, MAPQ, edit distance, CIGAR, breakpoints, malformed/truncated provenance,
  chain-wide loaded-segment highlighting, and direct/previous/next navigation. Alignment settings
  now include session-persisted chimeric/supplementary/clip grouping and aligned-length/clip sorting.
- Added a normalized paired-read model with stable template identity and explicit proper,
  concordant, discordant-length, discordant-orientation, inter-chromosomal, unmapped, missing, and
  out-of-view mate states. The session-persisted **View as pairs** mode packs both primary ends and
  one connector onto a stable row and one pick target. A deterministic 4,096-template summary
  infers robust expected-length bounds from all eligible proper templates before display sampling;
  track settings expose sample provenance and validated overrides. Pair-aware colour, group, sort,
  and copyable inspector fields cover template length, orientation, unexpected status, mate
  chromosome, first-of-pair strand, and read order. Pileup now counts overlapping primary mates
  once by default with a bounded, provenance-reporting leftmost-end policy; a persisted count-both
  option remains available.
- Replaced depth-only coverage vectors with bounded allele-aware pileups carrying A/C/G/T/N,
  insertion/deletion, strand, base-quality, mapping-quality, and full-evidence provenance. Exact
  base views now colour reference-discordant support at a configurable fraction, expose a copyable
  pileup inspector and base-only consensus, and persist pileup controls in version-1 sessions.
- Accepted partial and differently ordered FASTA dictionaries by validating shared contigs and
  resolving reference slices by contig name, preventing BAM startup from remaining on the
  synthetic placeholder for subset references.
- Froze the reference and coverage lanes above the vertically scrollable read stack, including
  matching pinned gutter labels and clipping that prevents reads from entering the header region.
- Increased base-label legibility with larger glyphs, dark base-specific reference lettering, and
  fully opaque contrast-adaptive lettering on read mismatch blocks.
- Kept alignment body colors continuous across the Reads-to-Bases detail boundary; exact matches
  retain the configured read color while only true mismatches receive strong nucleotide colors.
- Corrected mapped flags and BAM bins in generated corpora so indexed queries beginning inside an
  alignment return that alignment at extreme zoom, rather than only finding reads when the query
  includes their starting coordinate.
- Replaced rectangle-built 3×5 base and alignment-event glyphs with Retina-aware anti-aliased
  monospace text, including deterministic font rendering in PNG exports, and let a lone alignment
  track fill otherwise unused canvas height.
- Added Ableton-style two-axis overview navigation: chromosome pan/zoom gestures and vertical
  scroll/read-density gestures with pointer anchoring, live scale-coupled pan sensitivity,
  simultaneous diagonal control, hidden captured-pointer input for unbounded motion, matching
  navigator styling, fractional base-scale camera motion, and commit-on-release history.
- Extended vertical magnification from 21-pixel to approximately 64-pixel alignment rows, while
  scaling auxiliary tracks more gently above their normal height.
- Decoupled horizontal level-of-detail transitions from vertical alignment geometry, keeping the
  reference, coverage, and read stack anchored while zooming through base detail.
- Added viewport-independent alignment row maps shared across Regional, Reads, and Bases detail,
  with stable read identities that carry row assignments into refined queries.
- Fine-scale chromosome-handle presses now enter relative pointer capture immediately and cannot be
  misclassified as chromosome-wide rail clicks when the intended drag is below the GUI threshold.
- Zoom-out gestures retain and render the overlapping portion of the current query instead of
  blanking the track, while throttled refinement queries fill the expanding viewport before release.

### Added

- Opened indexed FASTA as a standalone genome source through the command line, the Genomes menu,
  drag-and-drop, and sessions. FASTA indexing and sequence fetches run in a bounded background
  actor; the dictionary drives navigation without a BAM, and base-detail sequence renders in its
  own pinned reference track and powers the bounded visible-reference copy action.
- Added portable schema-versioned genome configuration files for a FASTA, assembly name, local
  cytobands, explicit contig aliases, and default annotations. Relative paths resolve from the
  bundle, aliases reject canonical conflicts or missing targets, and the resulting genome metadata
  persists in RGV sessions.
- Added bounded background indexes for text-annotation names, aliases, gene/transcript identifiers,
  and locus-bar autocomplete. Results are deterministically ordered, unique exact matches navigate
  directly, ambiguous matches expose their track and coordinates for explicit selection, and the
  Regions menu navigates to the nearest previous or next annotation feature.
- Added lazy bounded VCF/BCF ID indexing to submitted locus-bar searches without adding a
  whole-file variant scan to normal track startup or ordinary annotation autocomplete.
- Added persisted reference-strand display and selectable +1/+2/+3/−1/−2/−3 translation lanes with
  explicit standard and vertebrate-mitochondrial genetic codes; visible-reference copy follows the
  selected strand.
- Added complete regions-of-interest and review-queue workflows. Named, colored regions can be
  created, relocated, navigated, deleted, imported/exported as BED, persisted in sessions, and
  rendered as clipped overlays across every matching panel and track. Current loci or selected
  annotation features can enter a bounded review queue with wrapping previous/next navigation,
  status filtering, editable notes and assignment, versioned TSV interchange, and no automatic
  capture of read names or sequence. Imports and exports run off the UI thread with explicit byte,
  record, string, note, rendering, and task bounds.
- Added bounded sample-attribute TSV import, a resizable virtualized metadata table, stable
  per-track sample associations, cross-type selection by attribute value, and session persistence.
  Metadata selections drive compatible visibility, collapse, rename, height, alignment setting and
  filter, quantitative autoscale/overlay/separation, same-type appearance/color, and confirmed
  removal operations. Variant genotype rows now support explicit pedigree ordering from recognized
  parent columns with a visible VCF-order fallback. Inputs are capped at 64 MiB, 100,000 samples,
  256 attributes, one million cells, and bounded field sizes.
- Native Rust desktop genome viewer with GPU alignment, coverage, reference, feature, gene,
  variant, and quantitative rendering.
- Local and remote BAM/CRAM plus essential genomic track formats.
- Version 1 JSON sessions and partial IGV XML import.
- Bounded caches, deterministic deep-coverage sampling, performance gates, corpus validation, and
  signed cross-platform release workflows.
- Packed columnar alignment storage with lazy selected-tag decoding and on-demand inspector record
  materialization.
- Bounded actor output mailboxes that retain the newest unread viewport result without dropping
  control events, plus deadlock-free shutdown when result queues are full.
- IGV-like light desktop shell with application menus, compact assembly/contig/locus navigation,
  locus history, cytoband-aware ideograms, adaptive coordinate ruler, fixed track-label gutter,
  integrated track scrolling, compact status, and opt-in diagnostics.
- Contextual track settings with naming, visibility, collapse, height, colour/group/sort/filter
  controls where applicable, drag resize/reorder, source tooltips, accessible labels, and current-view
  export.
- Pale outlined reads with bounded event labels and distinct mismatch, insertion, deletion,
  reference-skip, clipping, mate-connector, hover, and selection semantics.

### Security

- Diagnostics default off; authentication and URL credentials are redacted from logs, settings,
  and sessions.

### Fixed

- Rectangle renderer pipeline validation on strict GPU backends by exposing the shared screen
  uniform to both the vertex and fragment shader stages that read it.
- Zoom navigation now retains the last useful frame and immediately relayouts prefetched data when
  possible instead of flashing an empty canvas while a new query settles.
- Vertical alignment navigation now has a persistent right-edge scrollbar, toolbar buttons, and
  Page Up/Down and arrow-key bindings; Shift+wheel also handles the horizontal wheel deltas emitted
  by macOS.
- Alignment tracks now use an IGV-like white workspace, light application chrome, grey default
  reads and coverage, and pink/purple strand colouring. Deep retained reads are packed into a
  bounded scrollable row stack instead of being capped at the first 90 rows.
- Deep-coverage sampling now uses stable 50-base genomic windows rather than one viewport-wide
  competition, preventing surrounding regions from reshuffling reads already in view. A black bar
  below coverage marks sampled alignment views.
- Regional-detail alignments now reuse rows after earlier genomic spans end instead of assigning
  rows by record index, preventing reads from collapsing into sparse vertical stripes when zooming
  out across the Reads-to-Regional detail boundary.
