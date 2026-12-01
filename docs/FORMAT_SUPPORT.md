# RGV format support matrix

Status date: 1 December 2026

This matrix records implemented semantics, not merely recognized filename extensions. **Complete**
means that decoding, bounded query behavior, layout, interaction, inspection, and project restore
are implemented where the format requires them. Broad release qualification is still scheduled for
Phase 9 of `docs/internal/plans/RGV_IGV_PARITY_ROADMAP.md`.

| Data family | Formats | Implementation | Access and important limits |
| --- | --- | --- | --- |
| Alignments | BAM/BAI or CSI, SAM, unindexed BAM | Complete (local); served over SSH (`rgv+ssh://`) | Indexed BAM locally and over SSH; plain-text `.sam` and small unindexed `.bam` files load into memory up to `MAX_IN_MEMORY_ALIGNMENT_BYTES`, locally, over SSH (decoded on the server), and in `rgv-snapshot`. The desktop logs a notice when a local BAM is read whole for want of an index; a larger one is refused. File → Build index for a file… writes a missing `.bai`, `.crai`, `.tbi`, `.csi` or `.fai` in the background. Downsampled or Complete read display, exact summaries, caches, and cancellation |
| Alignments | CRAM/CRAI; HTTP/S BAM and CRAM | Automated coverage + cluster-served | Open through the unified alignment scene with the same read display, summaries and stable read identity as local BAM. CRAM requires its reference FASTA; without one the track reports that a reference is needed |
| Reference | FASTA/FAI, bgzip FASTA (`.fa.gz`/`.fai`/`.gzi`) | Complete | Indexed local, HTTP/S, and `rgv+ssh://` from the desktop file/URL/server dialogs, CLI, automation, or projects; custom FAI persistence, dictionary validation, bounded slices, and optional soft-masking display |
| Reference | UCSC 2bit | Automated coverage + desktop toggle | Local, HTTP/S, and `rgv+ssh://`, read by range request behind the same interface as FASTA; unknown bases reported as `N`; optional soft-masking display toggle in reference track settings. Showing soft-masking for a 2bit read locally or over HTTP/S reads its mask tables once (the reference is reopened in place, alignment tracks untouched); hiding it again is a redraw. A 2bit served by `rgv-serve` always reports its masking. An optional `chrom.sizes` companion avoids one read per sequence at open |
| Genome | IGV genome JSON and hosted genome list | Complete | Genomes → Hosted genomes, Open genome configuration, drag-and-drop, or `--genome <id, path or URL>`. Reference, cytobands, alias table, `chromosomeOrder`, and default annotation tracks are honoured; small resources are cached for offline reuse. `chromosomeOrder` is saved in the project and dropped when a different reference is opened by itself. `hubs` and GenBank are not yet used |
| General annotation | BED/BED12, GFF3, GTF | Complete (local, HTTP/S, and `rgv+ssh://`) | Local plain/gzip text loaded into a bounded in-memory index (2,000,000 input lines), or bgzip with an adjacent tabix/CSI index read on demand with no row limit — both locally and over HTTP/S. Unindexed remote text annotations download whole (up to 256 MiB). GTF and GFF3 lines are assembled into one transcript model per transcript (GTF `transcript_id`; GFF3 `Parent`, several parents allowed), as IGV draws them |
| Transcript annotation | genePred, extended genePred, refFlat | Complete (local, HTTP/S, and `rgv+ssh://`) | Bounded plain/gzip text index or indexed bgzip/tabix; typed exons and CDS |
| Indexed annotation | generic BigBed | Complete | Indexed local, HTTP/S, and `rgv+ssh://` on-demand |
| Indexed transcripts | bigGenePred BED12+8 | Complete | Indexed local, HTTP/S, and `rgv+ssh://`; typed schema, on-demand; explicit format retained in projects |
| Peaks | narrowPeak BED6+4 | Complete (local, HTTP/S, and `rgv+ssh://`) | Bounded plain/gzip text index or tabix; typed statistics and summit |
| Indexed peaks | bigNarrowPeak BED6+4 | Complete | Indexed local, HTTP/S, and `rgv+ssh://`; typed schema, on-demand; explicit format retained in projects |
| Variants | VCF, bgzip VCF, BCF | Complete | Local indexed or bounded in-memory unindexed VCF/BCF; remote HTTP/S bgzipped VCF/BCF read via RGV's range reader and pure-Rust tabix/CSI index; a remote file with no index beside it, or a plain `.vcf`, is downloaded and read whole when under 128 MiB; typed variants, genotypes, search, filters, evidence, and export. On-track genotype matrix with site colouring by type, allele frequency, allele fraction (AC/AN), carrier fraction or any INFO field, genotype colouring by class, methylation rate or any FORMAT field, and sample sort, grouping and attribute filtering; drawn the same in the desktop and `rgv-snapshot`. At most 250,000 genotype cells are loaded per query; cells beyond that are drawn as "not loaded", never as no-calls |
| Quantitative | BigWig, TDF, bedGraph, fixedStep/variableStep WIG | Complete | BigWig and TDF are indexed local/HTTP/served sources; wide BigWig views read precomputed zoom levels (min/mean/max); text inputs are bounded plain/gzip sources, local or HTTP/S |
| Interactions | BEDPE, UCSC interact | Complete | Bounded plain/gzip text sources, local or HTTP/S, with endpoint indexing |
| Copy number | SEG/CBS | Complete | Bounded plain/gzip text source, local or HTTP/S, with typed samples and segments |
| Somatic mutations | GDC/TCGA Mutation Annotation Format | Complete | Bounded plain/gzip text source, local or HTTP/S |
| Additional annotation | broadPeak, nucleotide PSL | Complete (local, HTTP/S, and `rgv+ssh://`) | Bounded plain/gzip text index or tabix; typed peak statistics or target alignment blocks |
| Association summary | `.linear`, `.logistic`, `.assoc`, `.qassoc`, `.gwas` | Complete | Bounded plain/gzip source, local or HTTP/S; flexible IGV/PLINK headers, Manhattan layout, exact fields, search, navigation, and persisted display |
| Archived quantitative | TDF versions 1–4 | Complete | Indexed local/HTTP range access; compressed and uncompressed fixedStep, variableStep, BED, and named-BED tiles; bounded adaptive resolution; exact channel/dataset provenance |

The following are tracked in [docs/IGV_PARITY_PLAN_V2.md](IGV_PARITY_PLAN_V2.md) (either upcoming parity work or explicitly deferred):
whole-genome (`All`) view, UCSC track hubs / ENCODE choosers, cloud auth (`s3://`, `gs://`, OAuth2, `htsget`), Hi-C matrices / circular views, multiple-alignment MAF, RNA secondary-structure and chemical-reactivity tracks, Birdsuite/GISTIC/LOH specialist formats, BLAT / motif search, and `igvtools` transformations.

## Remote text annotations

BED, GFF3, GTF, genePred, refFlat, narrowPeak, broadPeak, and PSL sources may be given as an
HTTP/S URL (File → Open URL, or a remote track source in a project). When a bgzipped file has an
adjacent `.tbi` or `.csi` index, RGV reads it on demand over HTTP range requests. Otherwise RGV
downloads the whole file, up to 256 MiB, into a local cache directory (`RGV_REMOTE_TRACK_CACHE_DIR`,
defaulting to `rgv-remote-tracks` under the system temporary directory) and reads it locally. A
file larger than 256 MiB without an index fails to open. If a download fails and an earlier copy of
the same URL is still in the cache, that earlier copy is used.

The other text families in the table — bedGraph/WIG, BEDPE/interact, SEG/CBS, mutation MAF, and
association summaries — open the same way: plain or gzip-compressed, from a file or an HTTP/S URL
(downloaded whole under the same 256 MiB limit and cache). They have no indexed reading.

Every text format is opened through one layer. Compression is detected from the file's first
bytes, so a gzip or bgzip file opens whatever it is called (`.gz`, `.bgz`, or neither). A generic
last suffix is ignored when the one before it names a text format (`regions.bed.txt`,
`segments.seg.tsv.gz`, `calls.maf.txt`).

A local file whose name does not say what it is, is recognised from its first 64 KiB: a
`##fileformat=VCF` or `##gff-version` line, a `track type=` line, wiggle step lines, a MAF, SEG
or association header row, or the column shape of BED, bedGraph, BEDPE, GTF and GFF3 records. The
name wins when it does identify a format, and content that is not recognised is refused, not
guessed. The format found is saved with the track in the project.

A URL is not read to find out what it is. When its path does not end in the file's suffix
(`https://example.org/download?id=7`), choose the format in File → Open URL, or add
`format=<suffix>` to the query (`…?id=7&format=bed`, as IGV accepts). The path wins over the
query, the dialog's choice wins over both, and the format is saved with the track.

A BigBed file ending in `.bb` or `.bigBed` is opened as what its embedded autoSql describes:
bigGenePred (at least 20 fields, and either that table name or the `cdsStartStat`, `cdsEndStat`
and `exonFrames` columns, so UCSC's renamed tables such as MANE's `manePred` are recognised) or
bigNarrowPeak (exactly 10 fields, and that table name or the `signalValue`, `pValue`, `qValue`
and `peak` columns). A local file opens as a gene-model or peak track accordingly; a remote one
is decoded with the schema but opened as a feature track unless the format is chosen.
`--big-gene-pred` and `--big-narrow-peak` remain for files without autoSql, and a saved RGV
project retains the schema.

Every embedded channel in a multi-channel TDF opens as an independent quantitative track in source
order. The tracks share one indexed reader and bounded tile cache, while exact channel indices and
names survive project save/restore. The inspector and structured export report the selected channel
and total channel count; distinct signals are never averaged or merged.
