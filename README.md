<p align="center"><img src="packaging/icons/rgv.svg" width="112" alt="RGV logo: a stack of reads with the same red base in one column"></p>

<h1 align="center">RGV</h1>

<p align="center">
A fast, free genome browser for looking at sequencing data on your own computer.<br>
Open a BAM file and see every read, base and splice junction, instantly.
</p>

<p align="center">
<a href="https://github.com/alexcoulton/rgv/releases/latest"><b>Download</b></a> ·
<a href="#install-for-data-on-a-cluster"><b>Install for a cluster</b></a> ·
<a href="docs/USER_GUIDE.md">User guide</a> ·
<a href="docs/FEATURES.md">All features</a> ·
<a href="https://github.com/alexcoulton/rgv/issues">Report a problem</a>
</p>

![RGV showing RNA-seq reads over the GAPDH gene: coverage, splice-junction arcs with read counts, the gene model and the spliced reads below](docs/images/rgv-gapdh.png)

## What is RGV?

RGV (Rust Genome Viewer) is a desktop app for exploring aligned sequencing data: the reads in a
BAM or CRAM file, laid out against the reference genome. If you have used
[IGV](https://igv.org), it will feel familiar. RGV is written in Rust and draws on the GPU, so it
stays smooth when you pan and zoom through deep coverage or long reads.

It is for anyone who needs to look at reads: checking a variant call, seeing how a gene is
spliced, looking at methylation on long reads, or just making sure an alignment looks right.

> **RGV is early software.** It works well day to day, but expect rough edges and things that
> change between versions. If something looks wrong, please
> [open an issue](https://github.com/alexcoulton/rgv/issues).

## What you can do with it

- **See your reads.** Coverage, every read with its mismatches, insertions, deletions and clipped
  ends, and paired reads joined to their mates.
- **Check variants.** Hover over any base or event to see what it is and how many reads at that
  position share it. Click a read for its full details.
- **Explore splicing.** RNA-seq reads show their splice junctions as arcs with read counts
  (a sashimi plot), coloured by strand.
- **Look at long reads and methylation.** Nanopore and PacBio reads, with base modifications
  such as 5mC drawn on each read and summarised in their own track.
- **Find genes.** Human and mouse genes are built in: type a gene name to jump straight to it.
- **Add annotations.** Peaks, variants (VCF), signal tracks (BigWig, bedGraph), your own gene
  annotations and more.
- **Open files on a cluster.** BAMs, CRAMs and tracks on a Linux server or HPC cluster are read
  there by a small companion program over your own `ssh`; only what you are looking at comes to
  your computer. See [Data on a cluster or HPC server](#data-on-a-cluster-or-hpc-server).
- **Open files from the web.** Indexed files on an HTTP or HTTPS server are read on demand, a
  piece at a time.
- **Find a read by name.** Paste a read ID and go to it: RGV looks among the loaded reads, a
  region, a chromosome or the whole file, and lists the read's mate and other parts.
- **Follow split reads.** For a read whose parts align to different places, view every part side
  by side in split screen, or as a diagram of the read and where each part lands.
- **Save your work.** Sessions remember your files, tracks and view. IGV session files can be
  imported.

## Download and install

Get the latest version from the [releases page](https://github.com/alexcoulton/rgv/releases/latest).
RGV is free and runs on macOS, Windows and Linux.

| Your computer | Download | Then |
|---|---|---|
| **Mac with Apple silicon** (M1 or later) | `RGV-macos-arm64.dmg` | Open it and drag RGV into Applications. |
| **Mac with an Intel processor** | `RGV-macos-x86_64.dmg` | Open it and drag RGV into Applications. |
| **Windows 10 or 11** | `RGV-windows-x86_64.msi` | Run the installer. RGV appears in the Start menu. A portable `.zip` is also available. |
| **Linux** | `RGV-linux-x86_64.AppImage` | Make it executable (`chmod +x RGV-linux-x86_64.AppImage`) and run it. A `.tar.gz` is also available; it also contains `rgv-serve` for [data on a cluster](#data-on-a-cluster-or-hpc-server). Both run on glibc 2.28 or newer (RHEL/Rocky/Alma 8+, Ubuntu 20.04+). |

**The first time you open RGV**, your computer may warn you about it. RGV is not yet signed with
an Apple or Microsoft developer certificate, so the system cannot vouch for it. This happens once:

- **macOS** says it cannot verify the developer. Open **System Settings → Privacy & Security**,
  scroll down and click **Open Anyway**.
- **Windows** shows "Windows protected your PC". Click **More info**, then **Run anyway**.

## Install for data on a cluster

Your BAMs are on a Linux cluster and you want to look at them on your own computer: install
**RGV** on your computer and its companion **`rgv-serve`** on the cluster. `rgv-serve` reads the
files where they are and sends RGV only what is on screen, over your own `ssh`. No administrator
rights are needed anywhere. ([How it works](#data-on-a-cluster-or-hpc-server).)

You need: a Mac (or Windows or Linux computer), a Linux x86-64 cluster with glibc 2.28 or newer
(RHEL/Rocky/Alma 8+, Ubuntu 20.04+; `ldd --version` shows it), and a working
`ssh you@cluster.example.org`.

**1. On your Mac** (Terminal). Use `RGV-macos-x86_64.dmg` instead on an Intel Mac.

```sh
curl -fLO https://github.com/alexcoulton/rgv/releases/latest/download/RGV-macos-arm64.dmg
hdiutil attach -nobrowse RGV-macos-arm64.dmg
cp -R /Volumes/RGV/RGV.app /Applications/
hdiutil detach /Volumes/RGV
xattr -dr com.apple.quarantine /Applications/RGV.app
```

**2. On the cluster** (log in with `ssh`, then run):

```sh
mkdir -p ~/rgv && cd ~/rgv
curl -fLO https://github.com/alexcoulton/rgv/releases/latest/download/RGV-linux-x86_64.tar.gz
tar xzf RGV-linux-x86_64.tar.gz
~/rgv/RGV-linux-x86_64/bin/rgv-serve --check /path/to/one/of/your/files.bam
```

The last line should end with `rgv-serve 0.1.7 can serve this file.` (with the current version).
If the cluster cannot reach GitHub, run the `curl` line on your Mac and copy the file over with
`scp RGV-linux-x86_64.tar.gz you@cluster.example.org:~/rgv/`. Your `rgv-serve` is now at
`~/rgv/RGV-linux-x86_64/bin/rgv-serve`; RGV needs its full path, which this prints on the
cluster:

```sh
echo ~/rgv/RGV-linux-x86_64/bin/rgv-serve
```

**3. Connect.** Open RGV and choose **File → Connect to server…**:

| Field | Type |
|---|---|
| **Server** | `you@cluster.example.org` (as for `ssh`) |
| **rgv-serve on the server** | the full path printed above, e.g. `/home/you/rgv/RGV-linux-x86_64/bin/rgv-serve` |

Press **Connect**. Passwords, one-time codes and new host keys are asked for in a dialog. Browse
to your data and click the files to open: any number of BAMs or CRAMs and annotation tracks,
and the FASTA (with `.fai`) for the reference (a CRAM needs it). Paths can also be typed or
pasted with **+ Add a path**. Press **Open**. RGV remembers the server, the folder and the
files, and lists them again the next time you connect.

Or open files directly from the Mac's Terminal:

```sh
RGV_SERVE_COMMAND=/home/you/rgv/RGV-linux-x86_64/bin/rgv-serve \
/Applications/RGV.app/Contents/MacOS/rgv-desktop \
  --bam rgv+ssh://you@cluster.example.org/path/to/sample.cram \
  --reference rgv+ssh://you@cluster.example.org/path/to/genome.fa \
  --locus BRCA1
```

**To update**, run steps 1 and 2 again: RGV and `rgv-serve` must be **exactly the same version**,
and downloading both from `latest` at the same time keeps them so. The path stays the same. To
check, compare these two (on the Mac, then on the cluster):

```sh
defaults read /Applications/RGV.app/Contents/Info.plist CFBundleShortVersionString
~/rgv/RGV-linux-x86_64/bin/rgv-serve --version
```

**Asked for your password every time RGV reconnects** (for example after your Mac sleeps)? Let
`ssh` reuse one login: add this to `~/.ssh/config` on your Mac, then connect to `cluster` in RGV.

```
Host cluster
    HostName cluster.example.org
    User you
    ControlMaster auto
    ControlPath ~/.ssh/cm-%r@%h:%p
    ControlPersist 4h
```

On a **Windows** or **Linux** computer, install RGV from the table above instead of step 1; the
rest is the same (on Windows, `ssh` must log in with a key: there is no password dialog yet).
Problems? See [Troubleshooting](docs/USER_GUIDE.md#troubleshooting) in the user guide.

## Getting started

1. **Open your reads.** Choose **File → Open BAM/CRAM…** or drag a `.bam` file onto the window.
   It needs its index (`.bam.bai` or `.csi`) next to it.
2. **Add the reference genome.** Choose **Genomes → Open FASTA…** and pick the FASTA your reads
   were aligned to (it needs a `.fai` index next to it). This lets RGV show reference bases and
   mismatches. A CRAM file always needs its reference.

   For human (GRCh38/hg38, GRCh37/hg19, T2T-CHM13) and mouse (GRCm38/mm10, GRCm39/mm39)
   references, RGV recognises the genome and adds a **Genes** track and chromosome bands
   automatically. Nothing to download.

   No FASTA to hand? **Genomes → Hosted genomes** offers about 35 genomes, from human and mouse
   to fly, worm, zebrafish and yeast, read over the internet with their gene tracks. From the
   command line: `rgv-desktop --genome hg38 --bam sample.bam`.
3. **Go somewhere.** Type a gene name such as `EGFR`, or a position such as
   `chr7:55,019,017-55,211,628`, in the **Locus** box and press Enter.
4. **Add more tracks.** **Tracks → Add track…** (or drag files onto the window) adds genes,
   variants, peaks and signal tracks.

### Moving around

| To | Do this |
|---|---|
| Pan left and right | Drag the view |
| Zoom in and out | Scroll, or pinch on a trackpad (zooms around the pointer) |
| Scroll through the reads | Scroll over the track names, use the scrollbar, or hold Shift and scroll |
| See what something is | Hover over it |
| See a read's full details | Click it (details appear in the Properties panel) |
| Change a track's settings | Right-click its name, or click the settings button beside it |
| Go back and forward | Alt + Left / Alt + Right |
| Find any command | Ctrl + K (⌘K on a Mac) |
| Open settings | Ctrl + , (⌘, on a Mac) |

### Files RGV can open

| Kind of data | Formats |
|---|---|
| Aligned reads | BAM, CRAM, SAM |
| Reference genome | FASTA (with `.fai`), 2bit |
| Genes and features | GTF, GFF3, BED, BigBed, genePred, refFlat, PSL |
| Variants | VCF and BCF (indexed) |
| Signal | BigWig, bedGraph, WIG, TDF |
| Peaks | narrowPeak, broadPeak |
| Other | BEDPE and interact (loops), SEG (copy number), MAF (mutations), GWAS summaries |

Large text files (BED, GFF and so on) open fastest when compressed with `bgzip` and indexed with
`tabix`. The [format support matrix](docs/FORMAT_SUPPORT.md) has the details.

### From the command line

RGV can also be started from a terminal, which is handy for scripts. On macOS the program is
inside the app: `/Applications/RGV.app/Contents/MacOS/rgv-desktop`.

```sh
rgv-desktop --bam sample.bam --reference genome.fa --locus chr1:1000001-1100000
rgv-desktop --bam sample.bam --gff genes.gff3 --vcf calls.vcf.gz
rgv-desktop --session my-analysis.rgv.json
```

Run `rgv-desktop --help` for every option. The [user guide](docs/USER_GUIDE.md) covers sessions,
image export, batch automation and the rest.

## Data on a cluster or HPC server

When your BAMs live on a Linux cluster, keep them there and run RGV on your own computer. A small
companion program, `rgv-serve`, reads the files on the cluster; RGV asks it only for what the
view needs (the reads, coverage, reference bases and annotations of the region on screen) over
your own `ssh` connection. Menus, scrolling and drawing stay on your computer, so RGV stays
instant, which forwarding its window with `ssh -X` cannot offer.

```
 Your computer                                  Cluster (login node)
┌──────────────────────┐        ssh         ┌──────────────────────────────┐
│ RGV: menus, drawing, │ ─── requests ────▶ │ rgv-serve ──▶ BAM, CRAM,     │
│ everything you click │ ◀── this view's ── │   (read-only)  FASTA, tracks │
└──────────────────────┘   reads, coverage  └──────────────────────────────┘
```

`rgv-serve` opens no network port, runs as you, reads your files without changing them, and
stops when RGV disconnects. Nothing is installed with administrator rights.

To set it up, follow [Install for data on a cluster](#install-for-data-on-a-cluster). The
[user guide](docs/USER_GUIDE.md#data-on-a-cluster-or-server) covers everything else: updating,
troubleshooting, shared login nodes, and what an HPC administrator may want to know.

## Known limitations

- **Genomes without built-in genes.** Besides the human and mouse builds above, use
  **Genomes → Hosted genomes** (which downloads a gene track) or add your own gene annotation
  file, such as a GTF, to see genes and search them by name.
- **Remote files** are newly supported and have had less real-world use than local files.
- **Data on a cluster** needs `rgv-serve` of exactly the same version as RGV, on Linux x86-64
  with glibc 2.28 or newer: CentOS 7 and ARM clusters are not supported yet, and `rgv-serve` runs
  where `ssh` lands (normally a login node), not on a compute node.

## Learn more

- [User guide](docs/USER_GUIDE.md): everything RGV can do and how to use it
- [Feature reference](docs/FEATURES.md): the complete, detailed list of features
- [Format support](docs/FORMAT_SUPPORT.md): what each file format supports
- [Developing RGV](docs/DEVELOPMENT.md): building from source, tests and benchmarks
- [Changelog](CHANGELOG.md): what changed in each version

## License

RGV is free for any **non-commercial** use, under the
[PolyForm Noncommercial License 1.0.0](LICENSE): research and teaching at universities and
research institutes, non-profit organisations, government, and personal use. Commercial use needs
a separate licence; please [get in touch](https://github.com/alexcoulton/rgv/issues).

Versions up to and including 0.1.5 were released under the MIT or Apache 2.0 licences, and those
releases remain available under those terms. Third-party components keep their own licences, listed
in `THIRD_PARTY_LICENSES.txt` inside every download.
