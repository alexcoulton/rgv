use std::path::Path;

use crate::TrackKind;

/// A concrete genomic source format inferred from a source path or URL.
///
/// This is intentionally more specific than [`TrackKind`]: callers use it to
/// choose an I/O backend while `kind` describes the user-facing track family.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GenomicSourceFormat {
    Bam,
    Cram,
    Sam,
    Fasta,
    Bed,
    Gff3,
    Gtf,
    GenePred,
    RefFlat,
    NarrowPeak,
    BroadPeak,
    Psl,
    Gwas,
    Vcf,
    Bcf,
    BigWig,
    Tdf,
    BedGraph,
    Wig,
    BedPe,
    Interact,
    Seg,
    MutationMaf,
    BigBed,
    BigGenePred,
    BigNarrowPeak,
}

impl GenomicSourceFormat {
    pub const fn kind(self) -> TrackKind {
        match self {
            Self::Bam | Self::Cram | Self::Sam => TrackKind::Alignment,
            Self::Fasta => TrackKind::Reference,
            Self::Bed
            | Self::NarrowPeak
            | Self::BroadPeak
            | Self::Psl
            | Self::BigBed
            | Self::BigNarrowPeak => TrackKind::Feature,
            Self::Gff3 | Self::Gtf | Self::GenePred | Self::RefFlat | Self::BigGenePred => {
                TrackKind::GeneModel
            }
            Self::Gwas => TrackKind::Gwas,
            Self::Vcf | Self::Bcf => TrackKind::Variant,
            Self::BigWig | Self::Tdf | Self::BedGraph | Self::Wig => TrackKind::Quantitative,
            Self::BedPe | Self::Interact => TrackKind::Interaction,
            Self::Seg => TrackKind::CopyNumber,
            Self::MutationMaf => TrackKind::Mutation,
        }
    }

    /// The format a short name refers to: a file suffix without its dot (`bed`, `gtf`, `bw`,
    /// `bedgraph`, …), in any case. This is what a `format` hint is written as.
    pub fn from_name(name: &str) -> Option<Self> {
        format_for_extension(&name.trim().trim_start_matches('.').to_ascii_lowercase())
    }

    /// Whether this is a text format. Every text format is read through one text-source
    /// layer, so each opens plain or gzip-compressed, from a file or over HTTP(S).
    pub const fn is_text(self) -> bool {
        matches!(
            self,
            Self::Fasta
                | Self::Bed
                | Self::Gff3
                | Self::Gtf
                | Self::GenePred
                | Self::RefFlat
                | Self::NarrowPeak
                | Self::BroadPeak
                | Self::Psl
                | Self::Gwas
                | Self::Vcf
                | Self::BedGraph
                | Self::Wig
                | Self::BedPe
                | Self::Interact
                | Self::Seg
                | Self::MutationMaf
        )
    }

    /// Whether RGV supports this source as gzip-compressed text.
    pub const fn supports_gzip(self) -> bool {
        self.is_text()
    }

    /// Whether the current desktop I/O stack can open this format remotely. Text formats
    /// without an index are downloaded whole; the others are read by range request.
    pub const fn supports_remote(self) -> bool {
        self.is_text()
            || matches!(
                self,
                Self::Bam
                    | Self::Cram
                    | Self::Bcf
                    | Self::BigWig
                    | Self::Tdf
                    | Self::BigBed
                    | Self::BigGenePred
                    | Self::BigNarrowPeak
            )
    }

    /// Suffixes accepted for a companion index, in preference order.
    ///
    /// An empty slice means that the format is either self-indexing or is read
    /// sequentially by RGV.
    pub const fn companion_index_suffixes(self) -> &'static [&'static str] {
        match self {
            Self::Bam => &[".bai", ".csi"],
            Self::Cram => &[".crai"],
            Self::Fasta => &[".fai"],
            Self::Vcf => &[".tbi", ".csi"],
            Self::Bcf => &[".csi"],
            _ => &[],
        }
    }

    pub const fn requires_companion_index(self) -> bool {
        !self.companion_index_suffixes().is_empty()
    }

    /// Stable human-readable name used when no more specific label is known.
    pub const fn display_name(self) -> &'static str {
        match self {
            Self::Bam => "BAM alignment",
            Self::Cram => "CRAM alignment",
            Self::Sam => "SAM alignment",
            Self::Fasta => "FASTA reference",
            Self::Bed => "BED features",
            Self::Gff3 => "GFF3 annotations",
            Self::Gtf => "GTF annotations",
            Self::GenePred => "genePred annotations",
            Self::RefFlat => "refFlat annotations",
            Self::NarrowPeak => "narrowPeak features",
            Self::BroadPeak => "broadPeak features",
            Self::Psl => "PSL alignments",
            Self::Gwas => "GWAS associations",
            Self::Vcf => "VCF variants",
            Self::Bcf => "BCF variants",
            Self::BigWig => "BigWig signal",
            Self::Tdf => "TDF signal",
            Self::BedGraph => "bedGraph signal",
            Self::Wig => "Wiggle signal",
            Self::BedPe => "BEDPE interactions",
            Self::Interact => "Interact interactions",
            Self::Seg => "SEG copy number",
            Self::MutationMaf => "mutation MAF",
            Self::BigBed => "BigBed features",
            Self::BigGenePred => "bigGenePred annotations",
            Self::BigNarrowPeak => "bigNarrowPeak features",
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ClassifiedGenomicSource {
    pub format: GenomicSourceFormat,
    pub compressed: bool,
}

impl ClassifiedGenomicSource {
    pub const fn kind(self) -> TrackKind {
        self.format.kind()
    }

    pub const fn is_supported(self) -> bool {
        !self.compressed || self.format.supports_gzip()
    }
}

/// Classify a local path or URL without inspecting its contents.
///
/// Query strings and fragments are excluded before extension parsing so signed
/// remote URLs are classified using the object path. Unknown extensions return
/// `None` and can be handled according to the caller's context.
pub fn classify_genomic_source(value: &str) -> Option<ClassifiedGenomicSource> {
    classify_by_name(value).or_else(|| {
        // A URL whose path does not say what it is may say so in its query, as IGV accepts:
        // `https://example.org/download?id=7&format=bed`.
        let format = format_hint_in_query(value)?;
        Some(ClassifiedGenomicSource {
            format,
            compressed: false,
        })
    })
}

/// The format a `format=` parameter in the query of `value` names, if it has one.
pub fn format_hint_in_query(value: &str) -> Option<GenomicSourceFormat> {
    let query = value.split_once('?')?.1;
    let query = query.split('#').next().unwrap_or(query);
    query.split('&').find_map(|parameter| {
        let (key, name) = parameter.split_once('=')?;
        key.eq_ignore_ascii_case("format")
            .then(|| GenomicSourceFormat::from_name(name))
            .flatten()
    })
}

/// Classifies by the file name alone, ignoring any query.
pub fn classify_by_name(value: &str) -> Option<ClassifiedGenomicSource> {
    let path = value.split(['?', '#']).next().unwrap_or(value);
    let name = Path::new(path)
        .file_name()?
        .to_string_lossy()
        .to_ascii_lowercase();
    let (name, compressed) = match name
        .strip_suffix(".gz")
        .or_else(|| name.strip_suffix(".bgz"))
    {
        Some(inner) => (inner, true),
        None => (name.as_str(), false),
    };
    let (stem, extension) = name.rsplit_once('.')?;
    // A text file is often given a generic last suffix (`calls.bed.txt`, `study.seg.tsv`); the
    // suffix before it says what the file is.
    let format = if matches!(extension, "txt" | "tsv" | "tab" | "xls") {
        format_for_extension(stem.rsplit_once('.')?.1).filter(|format| format.is_text())?
    } else {
        format_for_extension(extension)?
    };
    if compressed && extension == "2bit" {
        return None;
    }
    Some(ClassifiedGenomicSource { format, compressed })
}

fn format_for_extension(extension: &str) -> Option<GenomicSourceFormat> {
    Some(match extension {
        "bam" => GenomicSourceFormat::Bam,
        "cram" => GenomicSourceFormat::Cram,
        "sam" => GenomicSourceFormat::Sam,
        "fa" | "fasta" | "fna" | "2bit" => GenomicSourceFormat::Fasta,
        "bed" => GenomicSourceFormat::Bed,
        "gff" | "gff3" => GenomicSourceFormat::Gff3,
        "gtf" => GenomicSourceFormat::Gtf,
        "genepred" | "gp" => GenomicSourceFormat::GenePred,
        "refflat" => GenomicSourceFormat::RefFlat,
        "narrowpeak" => GenomicSourceFormat::NarrowPeak,
        "broadpeak" => GenomicSourceFormat::BroadPeak,
        "psl" => GenomicSourceFormat::Psl,
        "linear" | "logistic" | "assoc" | "qassoc" | "gwas" => GenomicSourceFormat::Gwas,
        "vcf" => GenomicSourceFormat::Vcf,
        "bcf" => GenomicSourceFormat::Bcf,
        "bw" | "bigwig" => GenomicSourceFormat::BigWig,
        "tdf" => GenomicSourceFormat::Tdf,
        "bedgraph" | "bdg" => GenomicSourceFormat::BedGraph,
        "wig" | "wiggle" => GenomicSourceFormat::Wig,
        "bedpe" => GenomicSourceFormat::BedPe,
        "interact" => GenomicSourceFormat::Interact,
        "seg" | "cbs" => GenomicSourceFormat::Seg,
        "maf" | "mut" | "maflite" => GenomicSourceFormat::MutationMaf,
        "bb" | "bigbed" => GenomicSourceFormat::BigBed,
        "biggenepred" => GenomicSourceFormat::BigGenePred,
        "bignarrowpeak" => GenomicSourceFormat::BigNarrowPeak,
        _ => return None,
    })
}

/// Recognises a format from the first bytes of a source, already decompressed, for a file whose
/// name does not say what it is. `None` when the content is not recognised; a name that does
/// identify the format should be preferred to this.
pub fn sniff_genomic_source_format(head: &[u8]) -> Option<GenomicSourceFormat> {
    // Binary containers, by signature. BAM and BCF signatures are seen after decompression.
    for (signature, format) in [
        (&b"BAM\x01"[..], GenomicSourceFormat::Bam),
        (b"CRAM", GenomicSourceFormat::Cram),
        (b"BCF\x02", GenomicSourceFormat::Bcf),
        (b"TDF", GenomicSourceFormat::Tdf),
        (&[0x26, 0xFC, 0x8F, 0x88], GenomicSourceFormat::BigWig),
        (&[0x88, 0x8F, 0xFC, 0x26], GenomicSourceFormat::BigWig),
        (&[0xEB, 0xF2, 0x89, 0x87], GenomicSourceFormat::BigBed),
        (&[0x87, 0x89, 0xF2, 0xEB], GenomicSourceFormat::BigBed),
    ] {
        if head.starts_with(signature) {
            return Some(format);
        }
    }
    let text = std::str::from_utf8(head)
        .or_else(|error| std::str::from_utf8(&head[..error.valid_up_to()]))
        .ok()?;
    // The last line may be cut short by the size of the sample.
    let complete = text.rfind('\n').map_or(text, |end| &text[..end]);
    let mut shape = None;
    for line in complete.lines().map(str::trim_end).take(200) {
        if line.is_empty() {
            continue;
        }
        let lower = line.to_ascii_lowercase();
        if lower.starts_with("##fileformat=vcf") {
            return Some(GenomicSourceFormat::Vcf);
        }
        if lower.starts_with("##gff-version") {
            return Some(GenomicSourceFormat::Gff3);
        }
        if lower.starts_with("##maf") {
            // A multiple-alignment MAF, which RGV does not read.
            return None;
        }
        if lower.starts_with("@hd\t") || lower.starts_with("@sq\t") {
            return Some(GenomicSourceFormat::Sam);
        }
        if line.starts_with('>') {
            return Some(GenomicSourceFormat::Fasta);
        }
        if lower.starts_with("pslayout") {
            return Some(GenomicSourceFormat::Psl);
        }
        if lower.starts_with("fixedstep") || lower.starts_with("variablestep") {
            return Some(GenomicSourceFormat::Wig);
        }
        if lower.starts_with("track") {
            if lower.contains("type=bedgraph") {
                return Some(GenomicSourceFormat::BedGraph);
            }
            if lower.contains("type=wiggle_0") {
                return Some(GenomicSourceFormat::Wig);
            }
            continue;
        }
        if line.starts_with('#') || lower.starts_with("browser") {
            continue;
        }
        let columns = line.split('\t').collect::<Vec<_>>();
        if let Some(table) = sniff_table_header(&columns) {
            return Some(table);
        }
        // Every sampled record must have the same shape; a file that changes its mind is not
        // one RGV should guess at.
        let found = sniff_record(&columns)?;
        if shape.is_some_and(|shape| shape != found) {
            return None;
        }
        shape = Some(found);
    }
    shape
}

/// A tabular format named by its header row.
fn sniff_table_header(columns: &[&str]) -> Option<GenomicSourceFormat> {
    let has = |name: &str| {
        columns
            .iter()
            .any(|column| column.eq_ignore_ascii_case(name))
    };
    if has("Hugo_Symbol") && (has("Start_Position") || has("Start_position")) {
        return Some(GenomicSourceFormat::MutationMaf);
    }
    // MAF-lite (`chr start end ... tumor_barcode`) and IGV `.mut` (`chr start end sample
    // type`).
    if has("chr")
        && has("start")
        && has("end")
        && (has("tumor_barcode") || (has("sample") && has("type")))
    {
        return Some(GenomicSourceFormat::MutationMaf);
    }
    if has("loc.start") && has("loc.end") {
        return Some(GenomicSourceFormat::Seg);
    }
    if (has("CHR") || has("chromosome")) && (has("BP") || has("POS")) && (has("P") || has("pvalue"))
    {
        return Some(GenomicSourceFormat::Gwas);
    }
    None
}

/// A positional format, from the shape of one record.
fn sniff_record(columns: &[&str]) -> Option<GenomicSourceFormat> {
    let integer = |index: usize| {
        columns
            .get(index)
            .is_some_and(|column| column.parse::<u64>().is_ok())
    };
    if columns.len() == 9 && integer(3) && integer(4) {
        return Some(if columns[8].contains("gene_id \"") {
            GenomicSourceFormat::Gtf
        } else {
            GenomicSourceFormat::Gff3
        });
    }
    if columns.len() >= 6 && integer(1) && integer(2) && !integer(3) && integer(4) && integer(5) {
        return Some(GenomicSourceFormat::BedPe);
    }
    if columns.len() == 4 && integer(1) && integer(2) && columns[3].parse::<f64>().is_ok() {
        return Some(GenomicSourceFormat::BedGraph);
    }
    (columns.len() >= 3 && integer(1) && integer(2)).then_some(GenomicSourceFormat::Bed)
}

/// Derive a concise source label without exposing URL query parameters.
pub fn default_genomic_source_label(value: &str) -> Option<String> {
    let path = value.split(['?', '#']).next().unwrap_or(value);
    let path = Path::new(path);
    let classified = classify_genomic_source(value)?;
    let mut stem = path.file_name()?.to_string_lossy().into_owned();
    if classified.compressed {
        stem = Path::new(&stem).file_stem()?.to_string_lossy().into_owned();
    }
    Path::new(&stem)
        .file_stem()
        .map(|label| label.to_string_lossy().into_owned())
        .filter(|label| !label.is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classifies_every_advertised_track_family() {
        for (source, format, kind) in [
            ("reads.bam", GenomicSourceFormat::Bam, TrackKind::Alignment),
            ("reads.sam", GenomicSourceFormat::Sam, TrackKind::Alignment),
            (
                "reference.fa",
                GenomicSourceFormat::Fasta,
                TrackKind::Reference,
            ),
            (
                "reference.fa.gz",
                GenomicSourceFormat::Fasta,
                TrackKind::Reference,
            ),
            (
                "genes.gtf.gz",
                GenomicSourceFormat::Gtf,
                TrackKind::GeneModel,
            ),
            (
                "cohort.vcf.gz",
                GenomicSourceFormat::Vcf,
                TrackKind::Variant,
            ),
            (
                "signal.bigWig",
                GenomicSourceFormat::BigWig,
                TrackKind::Quantitative,
            ),
            (
                "association.logistic",
                GenomicSourceFormat::Gwas,
                TrackKind::Gwas,
            ),
            (
                "cohort.cbs",
                GenomicSourceFormat::Seg,
                TrackKind::CopyNumber,
            ),
            (
                "mutations.maf.txt",
                GenomicSourceFormat::MutationMaf,
                TrackKind::Mutation,
            ),
            (
                "loops.bedpe",
                GenomicSourceFormat::BedPe,
                TrackKind::Interaction,
            ),
            (
                "genes.bigGenePred",
                GenomicSourceFormat::BigGenePred,
                TrackKind::GeneModel,
            ),
        ] {
            let classified = classify_genomic_source(source).unwrap();
            assert_eq!(classified.format, format, "{source}");
            assert_eq!(classified.kind(), kind, "{source}");
        }
    }

    #[test]
    fn signed_urls_use_the_object_path() {
        let classified =
            classify_genomic_source("https://example.test/data/cohort.vcf.gz?token=secret#ignored")
                .unwrap();
        assert_eq!(classified.format, GenomicSourceFormat::Vcf);
        assert!(classified.compressed);
        assert!(classified.is_supported());
    }

    #[test]
    fn compressed_binary_formats_are_classified_but_not_supported() {
        let classified = classify_genomic_source("cohort.bcf.gz").unwrap();
        assert_eq!(classified.format, GenomicSourceFormat::Bcf);
        assert!(classified.compressed);
        assert!(!classified.is_supported());

        let fasta_gz = classify_genomic_source("genome.fa.gz").unwrap();
        assert_eq!(fasta_gz.format, GenomicSourceFormat::Fasta);
        assert!(fasta_gz.compressed);
        assert!(fasta_gz.is_supported());
        assert_eq!(classify_genomic_source("genome.2bit.gz"), None);
    }

    #[test]
    fn unknown_sources_are_explicit() {
        assert_eq!(classify_genomic_source("notes.txt"), None);
        assert_eq!(classify_genomic_source("no-extension"), None);
    }

    #[test]
    fn declares_remote_and_index_policy() {
        assert!(GenomicSourceFormat::Bam.supports_remote());
        assert!(GenomicSourceFormat::Bam.requires_companion_index());
        assert_eq!(
            GenomicSourceFormat::Bam.companion_index_suffixes(),
            &[".bai", ".csi"]
        );
        assert!(GenomicSourceFormat::Bed.supports_remote());
        assert!(GenomicSourceFormat::BedGraph.supports_remote());
        assert!(!GenomicSourceFormat::BigWig.requires_companion_index());
    }

    #[test]
    fn default_labels_hide_url_credentials_and_extensions() {
        assert_eq!(
            default_genomic_source_label("https://example.test/data/cohort.vcf.gz?token=secret"),
            Some("cohort".to_owned())
        );
        assert_eq!(default_genomic_source_label("notes.txt"), None);
    }

    #[test]
    fn generic_and_block_gzip_suffixes_are_stripped() {
        for (name, format, compressed) in [
            ("calls.vcf.bgz", GenomicSourceFormat::Vcf, true),
            ("regions.bed.txt", GenomicSourceFormat::Bed, false),
            ("segments.seg.tsv.gz", GenomicSourceFormat::Seg, true),
            ("study.maf.txt", GenomicSourceFormat::MutationMaf, false),
            (
                "https://example.org/a/signal.bedgraph.gz?sig=x.bam",
                GenomicSourceFormat::BedGraph,
                true,
            ),
        ] {
            let classified = classify_genomic_source(name).unwrap();
            assert_eq!(
                (classified.format, classified.compressed),
                (format, compressed),
                "{name}"
            );
            assert!(classified.is_supported(), "{name}");
        }
        for name in [
            "notes.txt",
            "signal.bw.txt",
            "reads.bam.txt",
            "noextension",
            "x.2bit.gz",
        ] {
            assert_eq!(classify_genomic_source(name), None, "{name}");
        }
    }

    #[test]
    fn every_text_format_supports_gzip_and_remote() {
        for format in [
            GenomicSourceFormat::BedGraph,
            GenomicSourceFormat::Wig,
            GenomicSourceFormat::BedPe,
            GenomicSourceFormat::Interact,
            GenomicSourceFormat::Seg,
            GenomicSourceFormat::MutationMaf,
            GenomicSourceFormat::Gwas,
            GenomicSourceFormat::Bed,
        ] {
            assert!(
                format.supports_gzip() && format.supports_remote(),
                "{format:?}"
            );
        }
        assert!(!GenomicSourceFormat::BigWig.supports_gzip());
        assert!(!GenomicSourceFormat::Sam.supports_remote());
    }

    #[test]
    fn content_identifies_formats_the_name_does_not() {
        use GenomicSourceFormat as Format;
        for (content, expected) in [
            (
                &b"##fileformat=VCFv4.3\n#CHROM\tPOS\n"[..],
                Some(Format::Vcf),
            ),
            (
                b"##gff-version 3\nchr1\t.\tgene\t1\t9\t.\t+\t.\tID=g\n",
                Some(Format::Gff3),
            ),
            (
                b"chr1\tsrc\texon\t1\t9\t.\t+\t.\tgene_id \"g\"; transcript_id \"t\";\n",
                Some(Format::Gtf),
            ),
            (
                b"chr1\tsrc\texon\t1\t9\t.\t+\t.\tID=e1;Parent=t\n",
                Some(Format::Gff3),
            ),
            (
                b"track type=bedGraph name=x\nchr1\t0\t10\t1.5\n",
                Some(Format::BedGraph),
            ),
            (
                b"track type=wiggle_0\nfixedStep chrom=chr1 start=1 step=1\n1\n",
                Some(Format::Wig),
            ),
            (b"variableStep chrom=chr1\n10\t2.0\n", Some(Format::Wig)),
            (
                b"# note\nbrowser position chr1:1-9\nchr1\t0\t10\tgene\t0\t+\n",
                Some(Format::Bed),
            ),
            (
                b"chr1\t0\t10\t0.25\nchr1\t10\t20\t3\n",
                Some(Format::BedGraph),
            ),
            (b"chr1\t0\t10\tchr2\t5\t15\tloop\n", Some(Format::BedPe)),
            (
                b"Hugo_Symbol\tChromosome\tStart_Position\tEnd_Position\nTP53\t17\t1\t2\n",
                Some(Format::MutationMaf),
            ),
            (
                b"ID\tchrom\tloc.start\tloc.end\tnum.mark\tseg.mean\ns\t1\t1\t9\t3\t0.1\n",
                Some(Format::Seg),
            ),
            (b"CHR\tSNP\tBP\tP\n1\trs1\t100\t0.01\n", Some(Format::Gwas)),
            (b"psLayout version 3\n", Some(Format::Psl)),
            (b"@HD\tVN:1.6\n@SQ\tSN:chr1\tLN:9\n", Some(Format::Sam)),
            (b">chr1\nACGT\n", Some(Format::Fasta)),
            (b"BAM\x01rest", Some(Format::Bam)),
            (b"CRAM\x03\x00", Some(Format::Cram)),
            (b"BCF\x02\x02", Some(Format::Bcf)),
            (&[0x26, 0xFC, 0x8F, 0x88, 0, 0], Some(Format::BigWig)),
            (&[0xEB, 0xF2, 0x89, 0x87, 0, 0], Some(Format::BigBed)),
            // A multiple-alignment MAF is not a mutation MAF, and prose is nothing.
            (b"##maf version=1\na score=1\n", None),
            (b"Dear colleague,\nplease find attached.\n", None),
            // Records that disagree about their shape are not guessed at.
            (
                b"chr1\t0\t10\tgene\nchr1\tsrc\texon\t1\t9\t.\t+\t.\tID=e\n",
                None,
            ),
            (b"", None),
        ] {
            assert_eq!(
                sniff_genomic_source_format(content),
                expected,
                "{}",
                String::from_utf8_lossy(content)
            );
        }
        // A record cut off by the end of the sample is not mistaken for a different shape.
        assert_eq!(
            sniff_genomic_source_format(b"chr1\t0\t10\tgene\t0\t+\nchr1\t20\t3"),
            Some(Format::Bed)
        );
    }

    #[test]
    fn a_format_parameter_names_a_url_whose_path_does_not() {
        for (url, expected) in [
            (
                "https://example.org/download?id=7&format=bed",
                Some(GenomicSourceFormat::Bed),
            ),
            (
                "https://example.org/get?FORMAT=BigWig#frag",
                Some(GenomicSourceFormat::BigWig),
            ),
            (
                "https://example.org/get?format=.gtf",
                Some(GenomicSourceFormat::Gtf),
            ),
            ("https://example.org/get?format=nonsense", None),
            ("https://example.org/get?informat=bed", None),
            ("/local/path/without/query", None),
        ] {
            assert_eq!(
                classify_genomic_source(url).map(|source| source.format),
                expected,
                "{url}"
            );
        }
        // The path wins when it identifies the file, and a query never counts as a name.
        assert_eq!(
            classify_genomic_source("https://example.org/calls.vcf.gz?format=bed")
                .unwrap()
                .format,
            GenomicSourceFormat::Vcf
        );
        assert_eq!(classify_by_name("https://example.org/get?format=bed"), None);
        assert_eq!(
            GenomicSourceFormat::from_name(" BEDGRAPH "),
            Some(GenomicSourceFormat::BedGraph)
        );
    }
}
