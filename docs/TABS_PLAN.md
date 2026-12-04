# Tabs plan

Status: **all five stages built** (4 December 2026). What each left undone is listed in its
results below. Written 4 December 2026.

## 1. Goal

Let one RGV window hold several views of the same loaded data, each in its own tab: another
locus, another arrangement of panels, or another kind of view (the first being the Sashimi
comparison, `F6` in `IGV_PARITY_PLAN_V2.md`, which waits for this).

## 2. Decisions already made

- **A tab is a view over the same loaded tracks**, not a separate workspace. Files, the genome,
  track settings, regions of interest and sample metadata belong to the window. (Decided
  4 December 2026.)
- **The Sashimi comparison waits for tabs** and is built as a kind of tab, not as a mode.
  (Decided 4 December 2026.)

## 3. What a tab owns and what it shares

| Owned by each tab | Shared by the window |
|---|---|
| Its panels: loci, zoom, order, names, which is active | Open files and the genome |
| Navigation history of each panel | Track list, order, settings and colours |
| Read scroll and read height per panel and track | Regions of interest, review items, gene lists |
| Annotation scroll | Sample metadata |
| Selection, and what Properties shows | The memory budget |
| Its name and its kind (tracks, later Sashimi comparison) | Settings, undo history, notifications |
| Later (stage 4): which tracks it shows | |

Panels stay as they are. Panels put loci side by side on screen; tabs keep separate views that
are looked at one at a time.

## 4. Design

### 4.1 Where tabs fit in the code

The session already keeps everything a tab owns in one object: `Session.panels`, a
`PanelWorkspace` (the panels, which is active, annotation scroll). The rest of the code reaches
the current view through `session.panels` in about 600 places.

The plan keeps that true. The session gains a list of parked workspaces beside the current one:

- `session.panels` stays "the workspace on screen", so those 600 call sites do not change.
- Switching tabs swaps the current workspace with a parked one.
- A tab also carries the small amount of view state that lives outside `PanelWorkspace` today
  (selection, the Properties target, pending reveals). Stage 1 starts by listing these, because
  anything missed would leak from one tab into the next.

Panel ids are made unique across all tabs, not only within one. Several caches are keyed by
panel id (each alignment track's per-panel projections, the desktop's per-panel display and
GPU state), and unique ids mean a parked tab's entries can never be mistaken for the current
tab's.

### 4.2 Switching tabs

Leaving a tab:

1. Finish any gesture in progress and record its place in history.
2. Park the workspace.
3. Tell each alignment track that the parked panels no longer need reads (see 4.3).

Entering a tab:

1. Make its workspace current.
2. Size its panels to the window as it is now (it may have been resized since).
3. Request data for its panels through the ordinary path, exactly as after a navigation.

Entering goes through the same path as navigating, so there is one way data is requested, not
a second one for tabs.

### 4.3 Memory

All tabs share the one cache budget. A tab that is not on screen holds no claim on it:

- Its panels' read requests are withdrawn when it is parked, so its reads become ordinary
  cached data that the budget may evict when the tab on screen needs the room.
- Coming back, reads still cached appear at once; evicted ones reload. At a deep locus that is
  the one to six seconds measured at GAPDH this week.
- Counts taken as reads load (coverage, junctions) follow the same rule.

Nothing is pinned for background tabs. The first version does not try to keep the last tab
warm; whether that is worth doing is decided from use.

### 4.4 Saving

- The project file gains a list of tabs, each with its panels as saved today, plus its name
  and kind, and which tab is current. This is an additive change to session schema 4 (a minor
  version bump): a project with no tab list opens as one tab, and an older RGV opening a newer
  project sees the current tab's panels where it has always found them.
- Autosave follows the same format.
- IGV session export writes the current tab only. IGV sessions with several loci keep
  importing as panels of one tab.

### 4.5 Undo

Undo history stays one list for the window. Track edits (settings, order, visibility) are
window-wide and undo from any tab. Opening and closing a tab are undoable steps, so a tab
closed by mistake comes back with its panels.

### 4.6 Automation and the control service

- Commands that name no tab act on the current one, so every existing script keeps working.
- New commands: list tabs, new tab, select tab, close tab, rename tab.
- The workspace snapshot reports the tabs and which is current.
- Panel ids stay valid across tabs because they are unique window-wide; a command aimed at a
  panel in a parked tab is refused with a message naming the tab, rather than switching to it
  silently.
- Every new schema field is documented in `docs/MCP.md`, as the project rules require.

### 4.7 What the user sees

- A tab strip above the toolbar's locus controls, shown only once there is more than one tab,
  with a **+** at its end.
- **New tab** copies the current view (same panels and loci), so it opens useful and is then
  navigated elsewhere.
- Rename by double-click; close with the tab's × or middle-click; drag to reorder.
- A tab is named after its locus or gene until the user names it.
- Shortcuts: Cmd-T new, Cmd-W close, Ctrl-Tab and Ctrl-Shift-Tab to move between tabs,
  Cmd-1 to Cmd-9 to pick one.
- "Open in new tab" wherever "open in new panel" is offered today (a mate, a chain segment, a
  breakend, a region of interest).
- Closing the last tab is not offered.

## 5. Stages

Each stage ends with something that can be used and checked. Commit per stage, changelog entry
per stage, self-tested in the running app before it is reported.

### Stage 1 — Tabs in the session, no interface

- List every piece of view state outside `PanelWorkspace`; move each into the tab or decide
  it is window-wide.
- Window-wide unique panel ids.
- Parked workspaces, switch, new (copy of current), close, rename, reorder, as session actions
  with undo.
- Switching withdraws and re-requests reads as in 4.2 and 4.3.
- Automation commands and snapshot fields (4.6), so the stage can be driven and tested.

**Done when:** a scripted run makes three tabs at different loci, switches among them and gets
each one's own loci, panels, scroll and selection back unchanged; the full suite passes; with
one tab, behaviour and memory are identical to before.

### Stage 2 — The tab strip

- Strip, **+**, close, rename, reorder, shortcuts, tab names (4.7).
- "Open in new tab" beside each "open in new panel".

**Done when:** all of 4.7 works with a real pointer and keyboard in the running app.

### Stage 3 — Saving and memory

- Project format and autosave (4.4), with round-trip tests and an old-project test.
- Measure three and six tabs at deep loci on the 512 MiB budget: no refusal caused by a
  background tab, and switch times recorded in this document.

**Done when:** a project saved with several tabs reopens exactly; the measurements are in the
table below and none of them is a regression against one tab.

### Stage 4 — Tracks shown per tab

- Each tab may hide tracks without changing the others. Order and settings stay shared.
- Saved in the project.

**Done when:** a tab showing only RNA tracks sits beside a tab showing everything, and both
survive save and reopen.

### Stage 5 — Kinds of tab, and the Sashimi comparison

- A tab has a kind. "Tracks" is today's view.
- The Sashimi comparison is built as the second kind, to the design agreed separately
  (stacked samples, compressed introns, shared gene model, shared scale, vector export).

**Done when:** `F6` in the IGV parity plan is done.

## 6. Risks

- **View state missed in stage 1.** Something left window-wide by mistake (a hover target, a
  pending reveal, a selection) would show up in the wrong tab. The stage-1 inventory and the
  three-tab scripted test are the guard.
- **Per-panel caches on the desktop side.** Display and GPU state is keyed by panel. Parked
  panels must release theirs, or graphics memory grows with every tab. Measured in stage 3;
  note that a graphics-memory spike of about 3.8 GB seen earlier this week is still
  unexplained and predates this work.
- **Switch time at deep loci.** A few seconds to come back to an evicted tab may feel slow.
  If so, the fix is to keep the previous tab's reads claimed while there is room; not built
  until it is shown to be needed.
- **Size.** Stage 1 touches the session, the action path, automation and the desktop's
  per-panel state. It is the largest stage and shows the least.

## 7. Not in this plan

- Tabs with their own files or genome (a second project in the same window).
- Tearing a tab off into its own window.
- Showing two tabs side by side; that is what panels are for.

## 8. Open questions

1. **New tab starts as a copy of the current view** (proposed), or empty at the whole genome?
2. **A limit on tabs?** Proposed: none enforced, since parked tabs cost almost nothing.
3. **Stage order.** Per-tab track visibility (stage 4) could come after the Sashimi comparison
   (stage 5) if the comparison is wanted sooner.
4. **Tab strip position:** above the toolbar (proposed) or between the toolbar and the tracks?

## 9. Results

### Stage 1 (4 December 2026)

Built as planned, with these differences from the design above:

- **A closed tab comes back through "reopen closed tab"**, not through Undo. The last ten
  closed tabs are remembered with their panels, history and scroll, and return to the place
  in the strip they left. Undo stays a list of edits to the document; a tab is not one.
- **A parked panel is rebuilt, not kept.** It keeps identity, camera, history, scroll and
  selection, and starts otherwise as fresh as a newly added panel, with its generation moved
  on so that no answer to an earlier request is taken for a new one. A selected read is kept
  by name and selected again when its tab returns.
- **Replacing the genome ends the tabs that are not on screen**, since their loci belong to
  the genome let go. Opening a project also returns the window to one tab until stage 3
  saves them.
- **No per-tab tag on undo steps yet.** An undo step that names a panel (closing one) applies
  to the tab on screen. To settle in stage 2.

Found on the way: two panels of one track built from the read cache at the same moment could
fail one of them (each replaced the roots the other was about to build pages over). Tabs made
this common, since both panels of a returning tab are served from cache together. The build
now starts over from the cache instead of failing.

Checked in the running app through the control service: three tabs at three loci, one with
two panels and one on a pile of a million reads; each tab returned its own panels and loci;
a tab scrolled and with taller reads came back pixel-identical; a closed tab reopened with
its panels; 24 switches in a row left no warning in the log. Full suite passes.

Not yet checked: memory with many tabs (stage 3), anything with a pointer (there is no strip
until stage 2), a selected read surviving a round trip, tabs on the external RNA-seq data.

### Stage 1 (4 December 2026)

Built as planned, with these differences from the design above:

- **A closed tab comes back through "reopen closed tab"**, not through Undo. The last ten
  closed tabs are remembered with their panels, history and scroll, and return to the place
  in the strip they left. Undo stays a list of edits to the document; a tab is not one.
- **A parked panel is rebuilt, not kept.** It keeps identity, camera, history, scroll and
  selection, and starts otherwise as fresh as a newly added panel, with its generation moved
  on so that no answer to an earlier request is taken for a new one. A selected read is kept
  by name and selected again when its tab returns.
- **Replacing the genome ends the tabs that are not on screen**, since their loci belong to
  the genome let go. Opening a project also returns the window to one tab until stage 3
  saves them.
- **No per-tab tag on undo steps yet.** An undo step that names a panel (closing one) applies
  to the tab on screen. To settle in stage 2.

Found on the way: two panels of one track built from the read cache at the same moment could
fail one of them (each replaced the roots the other was about to build pages over). Tabs made
this common, since both panels of a returning tab are served from cache together. The build
now starts over from the cache instead of failing.

Checked in the running app through the control service: three tabs at three loci, one with
two panels and one on a pile of a million reads; each tab returned its own panels and loci;
a tab scrolled and with taller reads came back pixel-identical; a closed tab reopened with
its panels; 24 switches in a row left no warning in the log. Full suite passes.

Not yet checked: memory with many tabs (stage 3), anything with a pointer (there is no strip
until stage 2), a selected read surviving a round trip, tabs on the external RNA-seq data.

| Measure | One tab | Three tabs | Six tabs |
|---|---|---|---|
| Store memory at GAPDH, 512 MiB budget | | | |
| Time to return to an evicted tab | | | |
| Graphics memory | | | |

### Stage 2 (4 December 2026)

Built: the tab strip between the menu and the toolbar, shown from two tabs up; **+ Tab** in
the toolbar while there is one tab and **+** at the end of the strip after; click to show,
double-click to rename in place, drag to reorder, × and middle-click to close, a right-click
menu (Rename, Move left, Move right, Close, Close other tabs, Reopen closed tab); View menu
entries; Cmd/Ctrl-T, Shift-Cmd/Ctrl-T, Cmd/Ctrl-W, Ctrl-Tab, Ctrl-Shift-Tab, Cmd/Ctrl-1 to 9.
A tab with several panels is titled by its focused locus and "+N".

Cmd/Ctrl-W used to close the window. It now closes the tab on screen when there are several
and still closes the window when there is one.

Not built in this stage:

- **"Open in new tab"** beside each "open in new panel" (a mate, a chain segment, a breakend,
  a region of interest). Still to do.
- **Undo steps tagged with their tab.** Still to do.

Checked in the running app: the strip's appearance and layout with three tabs, a long name
cut short, the tracks moving down to make room, and the selected tab following a switch made
through the control service. Not checked: every pointer and keyboard action on the strip
(click, double-click, drag, middle-click, right-click menu, shortcuts). These need a real
pointer and keyboard.

### Stage 3 (4 December 2026)

**Saving.** A project saves its tabs when there is more than one, or one with a name: each
tab's name and panels, and which was on screen. The tab on screen stays in the document's
own `panels`, so a build without tabs opens that view; the others are listed in `tabs`. This
is session schema 4, minor revision 2. Panel ids are checked to be unique across tabs. A tab
restored from a project is placed on the genome the first time it is shown, keeping its
saved scroll. Checked in the running app: three tabs (one named, one with two panels, one
scrolled) saved, the app restarted from the project, and every tab came back with its name,
panels, loci and scroll, and drew.

**Memory.** Measured on the local pile of a million reads in 5 kb, 512 MiB budget, release
build, touring six loci:

| | Read store charged | Process memory |
|---|---|---|
| One tab, at the pile | 180 MiB of 511 | 634 MiB |
| One tab, toured six loci twice | 245 MiB | 890 MiB |
| Six tabs, one locus each | 249 MiB | 1,030 MiB |
| Six tabs, toured four times (24 switches) | 250 MiB | 1,210 to 1,430 MiB |

- The read store holds the same with six tabs as with one tab visiting the same places, so a
  tab that is not on screen claims nothing, as designed. No refusal occurred.
- Returning to a tab took 0.2 to 0.4 s here, all of it served from cache.
- **Process memory is about 0.5 GB higher when touring tabs than when touring the same loci
  in one tab.** It levels off (it did not grow between the first and fourth tour) and so is
  not a leak in the ordinary sense, but its cause is not established. Not measured: graphics
  memory, and whether it falls back after a pause.

Not done in this stage: the measurements on the external RNA-seq data at GAPDH, where a
return to an evicted tab is expected to take seconds; three-tab figures separately from six.

### Stage 4 (4 December 2026)

Each tab hides rows of its own. The window keeps one arrangement of tracks (order, heights,
grouping, settings); what differs per tab is which rows have their eye off: the reference
lane, tracks in either pane, groups, and overlay composites. A tab remembers what it hides
as it leaves the screen and gets it back on return, through the same edits the eye makes,
outside Undo. A new tab hides what the tab it was copied from hides. A row added since a tab
was last shown is visible there; a row removed since is passed over. Saved per tab in the
project.

Checked in the running app: a tab hiding the reference lane and a track's reads beside tabs
showing both; the same after saving, restarting from the project and switching.

Known limit: Undo of an arrangement edit restores the whole arrangement as it was, hidden
rows included. Undoing such an edit made in another tab therefore brings that tab's hidden
rows to the tab on screen. This goes with tagging undo steps with their tab, still to do.

### Correction to stage 3's memory finding (4 December 2026)

The stage 3 measurement toured six tabs on one pile, where every tab shares the same read
tiles, and concluded that a tab off screen claims nothing. That was wrong for tabs at
different loci. Two things kept an off-screen panel's reads pinned: the engine's scene lane
for the panel was never removed (only the session's record of it), and the window kept the
panel's committed scene store. Neither was new with tabs (a closed panel leaked the same
way), but tabs made it bite: four tabs (two wide views at GAPDH, VHL, a locus on chr5) pinned
551 MiB of a 511 MiB budget and the chr5 view was refused.

Both are now released when a panel leaves the screen. The same four tabs after the fix:

| Tab shown | Read store charged | Pinned |
|---|---|---|
| GAPDH, 34 kb wide | 490 MiB | 486 MiB |
| VHL | 254 MiB | 26 MiB |
| chr5:73.50 Mb | 110 MiB | 38 MiB |

Pinned memory now follows the tab on screen, and the chr5 view loads with its reads, genes
and junctions.

### Stage 5 (4 December 2026)

The splicing comparison is a kind of tab. Decided with the user: one gene at a time, no
panning beyond it; arcs above the coverage only; one colour per sample; counts for every
sample in the hover card; rows scroll when there are too many to fit.

**How it gets its numbers.** No new loading engine was needed. A plain region query already
counts every eligible read into its coverage and junction summaries and stops *keeping*
reads at its limit; asked with a limit of one it returns the counts and nothing else. Each
compared track runs that query for the gene on a thread of its own with its own handle on
the file. Measured on BTF3 in the ENCODE RNA-seq file: 79,583 reads counted in 34 ms, 645 KB
held, and the junction counts equal those the inline Sashimi lane shows (13,172, 11,267,
10,842, 9,837).

**How it is drawn.** The gene's transcripts are merged into one set of exons. An axis maps
the gene across the plot with every exon at one scale and each stretch between exons that
would be wider than 72 points drawn at 72 points. Counts and axis become a list of shapes,
which the window paints and the SVG export writes, so the export is the picture on screen.

**How it sits in the window.** The tab keeps a copy of the panels it was opened from, with
every row hidden, and asks for no reads on their account; the comparison is painted over the
track area. Its settled state is that of its counts.

Checked in the running app: the comparison of BTF3 with the same file loaded as two tracks
(rows identical, as they must be), opening in 0.2 s; going back to the tracks tab restores
tracks and reads; the project saves the comparison with its gene and exons.

Not checked, needing a pointer: the hover card, a click on an arc opening a tab of tracks,
the three controls in the toolbar, and the Export SVG dialog. The SVG text itself is covered
by a unit test.

Not built: PNG export from the tab; picking one transcript; hiding a row from inside the
tab; panning or zooming; a second real sample to compare (only one RNA-seq file is in the
test set, so every comparison so far is of a file with itself).
