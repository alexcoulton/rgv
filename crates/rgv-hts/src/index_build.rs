//! Building the index a local file lacks, so that it need not be read whole.
//!
//! This is the one thing users relied on `igvtools index` for. Everything is done by `HTSlib`,
//! as `samtools index`, `bcftools index`/`tabix` and `samtools faidx` do it.

use std::path::{Path, PathBuf};

use rust_htslib::{bam, bcf};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum IndexKind {
    /// `.bai` beside a BAM.
    Bai,
    /// `.crai` beside a CRAM.
    Crai,
    /// `.tbi` beside a block-compressed VCF.
    Tabix,
    /// `.csi` beside a BCF.
    Csi,
    /// `.fai` beside a FASTA (and `.gzi` for a block-compressed one).
    Fai,
}

fn index_kind(path: &Path) -> Option<IndexKind> {
    let name = path.file_name()?.to_string_lossy().to_ascii_lowercase();
    let has = |suffixes: &[&str]| suffixes.iter().any(|suffix| name.ends_with(suffix));
    if has(&[".bam"]) {
        Some(IndexKind::Bai)
    } else if has(&[".cram"]) {
        Some(IndexKind::Crai)
    } else if has(&[".vcf.gz", ".vcf.bgz"]) {
        Some(IndexKind::Tabix)
    } else if has(&[".bcf"]) {
        Some(IndexKind::Csi)
    } else if has(&[".fa", ".fasta", ".fna", ".fa.gz", ".fasta.gz", ".fna.gz"]) {
        Some(IndexKind::Fai)
    } else {
        None
    }
}

fn with_suffix(path: &Path, suffix: &str) -> PathBuf {
    let mut name = path.as_os_str().to_owned();
    name.push(suffix);
    PathBuf::from(name)
}

/// The index RGV would build for `path`, or `None` when `path` is not a kind of file it builds
/// an index for (BAM, CRAM, block-compressed VCF, BCF, FASTA).
pub fn buildable_index_path(path: &Path) -> Option<PathBuf> {
    Some(with_suffix(
        path,
        match index_kind(path)? {
            IndexKind::Bai => ".bai",
            IndexKind::Crai => ".crai",
            IndexKind::Tabix => ".tbi",
            IndexKind::Csi => ".csi",
            IndexKind::Fai => ".fai",
        },
    ))
}

/// Builds the index `path` lacks and returns where it was written.
///
/// An index that already exists is never replaced. A BAM, CRAM, VCF or BCF index is written
/// under a temporary name and moved into place when complete, so an interrupted build leaves
/// no partial index beside the data. This reads the whole file: call it off the UI thread.
pub fn build_missing_index(path: &Path) -> Result<PathBuf, String> {
    let kind = index_kind(path).ok_or_else(|| {
        format!(
            "{} is not a BAM, CRAM, bgzipped VCF, BCF or FASTA file",
            path.display()
        )
    })?;
    if !path.is_file() {
        return Err(format!("{} is not a file", path.display()));
    }
    let index = buildable_index_path(path).expect("the kind was recognised");
    let existing = match kind {
        IndexKind::Bai => vec![
            index.clone(),
            with_suffix(path, ".csi"),
            path.with_extension("bai"),
        ],
        IndexKind::Tabix => vec![index.clone(), with_suffix(path, ".csi")],
        IndexKind::Crai | IndexKind::Csi | IndexKind::Fai => vec![index.clone()],
    };
    if let Some(existing) = existing.iter().find(|candidate| candidate.exists()) {
        return Err(format!("{} already exists", existing.display()));
    }
    if kind == IndexKind::Fai {
        // `fai_build` chooses its own output names (`.fai`, and `.gzi` when compressed).
        rust_htslib::faidx::build(path).map_err(|error| {
            let _ = std::fs::remove_file(&index);
            format!("could not index {}: {error}", path.display())
        })?;
        return Ok(index);
    }
    let partial = with_suffix(&index, &format!(".rgv-partial-{}", std::process::id()));
    let built = match kind {
        IndexKind::Bai | IndexKind::Crai => {
            bam::index::build(path, Some(partial.as_path()), bam::index::Type::Bai, 1)
                .map_err(|error| error.to_string())
        }
        IndexKind::Tabix => {
            bcf::index::build(path, Some(partial.as_path()), 1, bcf::index::Type::Tbx)
                .map_err(|error| error.msg)
        }
        IndexKind::Csi => {
            bcf::index::build(path, Some(partial.as_path()), 1, bcf::index::Type::Csi(14))
                .map_err(|error| error.msg)
        }
        IndexKind::Fai => unreachable!(),
    };
    let moved =
        built.and_then(|()| std::fs::rename(&partial, &index).map_err(|error| error.to_string()));
    if let Err(error) = moved {
        let _ = std::fs::remove_file(&partial);
        return Err(format!(
            "could not index {} (is it sorted by position?): {error}",
            path.display()
        ));
    }
    Ok(index)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn write_bam(path: &Path, positions: &[i64]) {
        let mut header = bam::Header::new();
        let mut contig = bam::header::HeaderRecord::new(b"SQ");
        contig.push_tag(b"SN", "chr1");
        contig.push_tag(b"LN", 10_000);
        header.push_record(&contig);
        let mut writer = bam::Writer::from_path(path, &header, bam::Format::Bam).unwrap();
        for (index, position) in positions.iter().enumerate() {
            let mut record = bam::Record::new();
            record.set(
                format!("read{index}").as_bytes(),
                Some(&bam::record::CigarString(vec![bam::record::Cigar::Match(
                    4,
                )])),
                b"ACGT",
                &[30; 4],
            );
            record.set_tid(0);
            record.set_pos(*position);
            record.set_mapq(60);
            writer.write(&record).unwrap();
        }
    }

    #[test]
    fn a_missing_bam_index_is_built_and_an_existing_one_is_kept() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("reads.bam");
        write_bam(&path, &[10, 200, 3_000]);
        assert!(crate::local_bam_lacks_index(&path));
        assert_eq!(
            buildable_index_path(&path),
            Some(directory.path().join("reads.bam.bai"))
        );

        let index = build_missing_index(&path).unwrap();
        assert_eq!(index, directory.path().join("reads.bam.bai"));
        assert!(!crate::local_bam_lacks_index(&path));
        // Usable: an indexed reader fetches through it.
        let mut reader = bam::IndexedReader::from_path(&path).unwrap();
        use bam::Read as _;
        reader.fetch(("chr1", 100, 400)).unwrap();
        assert_eq!(reader.records().count(), 1);
        // Nothing but the data and its index is left behind.
        assert_eq!(std::fs::read_dir(directory.path()).unwrap().count(), 2);

        let before = std::fs::read(&index).unwrap();
        let again = build_missing_index(&path).unwrap_err();
        assert!(again.contains("already exists"), "{again}");
        assert_eq!(std::fs::read(&index).unwrap(), before);
    }

    /// STAR gives every uniquely mapped read a mapping quality of 255, which SAM also uses for
    /// "not available". A minimum compares it as that number, as samtools and IGV do: it never
    /// removes such a read, and a minimum of zero removes nothing at all.
    #[test]
    fn a_minimum_mapping_quality_keeps_reads_whose_quality_is_255() {
        use crate::{
            AlignmentFilter, AlignmentOpenOptions, AlignmentSource as _, LocalAlignmentSource,
            QueryOptions,
        };
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("star.bam");
        let mut header = bam::Header::new();
        let mut contig = bam::header::HeaderRecord::new(b"SQ");
        contig.push_tag(b"SN", "chr1");
        contig.push_tag(b"LN", 10_000);
        header.push_record(&contig);
        {
            let mut writer = bam::Writer::from_path(&path, &header, bam::Format::Bam).unwrap();
            for (index, quality) in [255_u8, 3, 60, 255].into_iter().enumerate() {
                let mut record = bam::Record::new();
                record.set(
                    format!("read{index}").as_bytes(),
                    Some(&bam::record::CigarString(vec![bam::record::Cigar::Match(
                        4,
                    )])),
                    b"ACGT",
                    &[30; 4],
                );
                record.set_tid(0);
                record.set_pos(100 + index as i64);
                record.set_mapq(quality);
                // A new record is marked unmapped until told otherwise.
                record.set_flags(0);
                writer.write(&record).unwrap();
            }
        }
        build_missing_index(&path).unwrap();
        let eligible = |minimum: Option<u8>| {
            let mut source =
                LocalAlignmentSource::open(&path, &AlignmentOpenOptions::default()).unwrap();
            source
                .query(
                    rgv_core::GenomicInterval::new(rgv_core::ContigId::new(0), 0, 1_000).unwrap(),
                    QueryOptions {
                        filter: AlignmentFilter {
                            minimum_mapping_quality: minimum,
                            ..AlignmentFilter::default()
                        },
                        ..QueryOptions::default()
                    },
                    &|| true,
                )
                .unwrap()
                .stats
                .records_eligible
        };
        assert_eq!(eligible(None), 4);
        assert_eq!(eligible(Some(0)), 4, "a minimum of zero removes nothing");
        assert_eq!(eligible(Some(10)), 3, "the read of quality 3 goes");
        assert_eq!(eligible(Some(61)), 2, "only the reads of quality 255 stay");
    }

    #[test]
    fn a_file_that_cannot_be_indexed_leaves_nothing_behind() {
        let directory = tempfile::tempdir().unwrap();
        // Not sorted by position: `HTSlib` refuses to index it.
        let path = directory.path().join("unsorted.bam");
        write_bam(&path, &[3_000, 10]);
        let error = build_missing_index(&path).unwrap_err();
        assert!(error.contains("could not index"), "{error}");
        assert_eq!(std::fs::read_dir(directory.path()).unwrap().count(), 1);

        for name in ["notes.txt", "regions.bed", "calls.vcf"] {
            let other = directory.path().join(name);
            std::fs::write(&other, "x\n").unwrap();
            assert_eq!(buildable_index_path(&other), None, "{name}");
            assert!(build_missing_index(&other).is_err(), "{name}");
        }
        assert!(build_missing_index(&directory.path().join("absent.bam")).is_err());
    }

    #[test]
    fn variant_and_fasta_indexes_are_built() {
        use bcf::Read as _;
        let directory = tempfile::tempdir().unwrap();
        let mut header = bcf::Header::new();
        header.push_record(b"##contig=<ID=chr1,length=10000>");
        for (name, format, uncompressed) in [
            ("calls.vcf.gz", bcf::Format::Vcf, false),
            ("calls.bcf", bcf::Format::Bcf, false),
        ] {
            let path = directory.path().join(name);
            {
                let mut writer =
                    bcf::Writer::from_path(&path, &header, uncompressed, format).unwrap();
                for position in [10, 500, 4_000] {
                    let mut record = writer.empty_record();
                    record.set_rid(Some(0));
                    record.set_pos(position);
                    record.set_alleles(&[b"A", b"T"]).unwrap();
                    writer.write(&record).unwrap();
                }
            }
            let index = build_missing_index(&path).unwrap();
            assert!(index.is_file(), "{name}");
            let mut reader = bcf::IndexedReader::from_path(&path).unwrap();
            reader.fetch(0, 400, Some(600)).unwrap();
            assert_eq!(reader.records().count(), 1, "{name}");
        }

        let fasta = directory.path().join("genome.fa");
        std::fs::write(&fasta, ">chr1\nACGTACGT\nACGT\n>chr2\nTTTT\n").unwrap();
        let index = build_missing_index(&fasta).unwrap();
        assert_eq!(index, directory.path().join("genome.fa.fai"));
        let text = std::fs::read_to_string(index).unwrap();
        assert!(text.starts_with("chr1\t12\t"), "{text}");
    }
}
