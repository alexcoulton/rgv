//! Writes the alignment records of one region of a local SAM, BAM or CRAM to a new SAM or BAM.
//!
//! The records come from the source file, not from what a view holds, so the output is exact
//! (every field and tag as stored) and is not limited by display downsampling. The caller
//! decides which records to keep, so a view's filters can be honoured without this crate
//! knowing them.

use std::path::{Path, PathBuf};

use rust_htslib::bam::{self, Read as _};

/// The file format written.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum AlignmentExportFormat {
    Sam,
    Bam,
}

impl AlignmentExportFormat {
    /// The format an output path's extension names: `.sam` or `.bam`, in any case.
    #[must_use]
    pub fn of_path(path: &Path) -> Option<Self> {
        let extension = path.extension()?.to_str()?;
        if extension.eq_ignore_ascii_case("sam") {
            Some(Self::Sam)
        } else if extension.eq_ignore_ascii_case("bam") {
            Some(Self::Bam)
        } else {
            None
        }
    }
}

/// One region of one local alignment file, and where to write it.
#[derive(Clone, Debug)]
pub struct AlignmentRegionExport {
    pub source: PathBuf,
    /// The index, when it is not beside the source under its usual name.
    pub index: Option<PathBuf>,
    /// FASTA for a CRAM source.
    pub reference: Option<PathBuf>,
    /// The contig as the view names it; the file's own spelling (`1` or `chr1`) is found.
    pub contig: String,
    /// Zero-based, half-open.
    pub start: u64,
    pub end: u64,
    pub output: PathBuf,
    pub format: AlignmentExportFormat,
}

#[derive(Debug, thiserror::Error)]
pub enum AlignmentRegionExportError {
    #[error("only a local alignment file can be exported; {0} is not one")]
    NotLocal(String),
    #[error("{path}: {message}")]
    Open { path: String, message: String },
    #[error("{0} is not a contig of this file")]
    UnknownContig(String),
    #[error("reading {path} failed: {message}")]
    Read { path: String, message: String },
    #[error("writing {path} failed: {message}")]
    Write { path: String, message: String },
}

/// What `keep` is told about a record of the source.
#[derive(Clone, Copy, Debug)]
pub struct ExportCandidate<'a> {
    pub read_name: &'a [u8],
    pub flags: u16,
    /// Zero-based, half-open.
    pub start: u64,
    pub end: u64,
    pub mapping_quality: u8,
    /// For a BAM source, the BGZF virtual offset just after the record: its physical identity,
    /// which tells apart records that are otherwise the same.
    pub bam_offset_after: Option<u64>,
}

/// Writes every record of `request`'s region that `keep` accepts, in file order, under the
/// source's own header. The output appears under its final name only when complete. Returns
/// how many records were written.
pub fn export_alignment_region(
    request: &AlignmentRegionExport,
    mut keep: impl FnMut(ExportCandidate<'_>) -> bool,
) -> Result<u64, AlignmentRegionExportError> {
    let source = request.source.display().to_string();
    if crate::local::has_url_scheme(&source) {
        return Err(AlignmentRegionExportError::NotLocal(source));
    }
    let open_failed = |message: String| AlignmentRegionExportError::Open {
        path: source.clone(),
        message,
    };
    let read_failed = |message: String| AlignmentRegionExportError::Read {
        path: source.clone(),
        message,
    };
    crate::htslib_guard::ensure_readable_file(&request.source)
        .map_err(|error| open_failed(error.to_string()))?;
    // A BAM is BGZF (gzip magic) and not CRAM; only then does the reader have a BGZF offset.
    let is_bam = {
        use std::io::Read as _;
        let mut magic = [0_u8; 2];
        std::fs::File::open(&request.source)
            .and_then(|mut file| file.read_exact(&mut magic))
            .is_ok()
            && magic == [0x1f, 0x8b]
            && !request
                .source
                .extension()
                .is_some_and(|extension| extension.eq_ignore_ascii_case("gz"))
    };

    // An indexed source is read by region; anything else (a SAM, a BAM without an index) is
    // scanned, which is exact too and only slower.
    let mut indexed = match &request.index {
        Some(index) => bam::IndexedReader::from_path_and_index(&request.source, index).ok(),
        None => bam::IndexedReader::from_path(&request.source).ok(),
    };
    let mut scanned = if indexed.is_none() {
        Some(
            bam::Reader::from_path(&request.source)
                .map_err(|error| open_failed(error.to_string()))?,
        )
    } else {
        None
    };
    let header_view = match (&indexed, &scanned) {
        (Some(reader), _) => reader.header().clone(),
        (None, Some(reader)) => reader.header().clone(),
        (None, None) => unreachable!("one reader is open"),
    };
    if header_view.inner_ptr().is_null() {
        return Err(open_failed("the file has no readable header".to_owned()));
    }
    if let Some(reference) = &request.reference
        && !crate::local::has_url_scheme(&reference.to_string_lossy())
    {
        let set = match (&mut indexed, &mut scanned) {
            (Some(reader), _) => reader.set_reference(reference),
            (None, Some(reader)) => reader.set_reference(reference),
            (None, None) => Ok(()),
        };
        set.map_err(|error| open_failed(error.to_string()))?;
    }
    let tid = rgv_core::contig_spellings(&request.contig)
        .iter()
        .find_map(|spelling| header_view.tid(spelling.as_bytes()))
        .ok_or_else(|| AlignmentRegionExportError::UnknownContig(request.contig.clone()))?;

    let write_failed = |message: String| AlignmentRegionExportError::Write {
        path: request.output.display().to_string(),
        message,
    };
    let directory = request
        .output
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    let temporary = tempfile::Builder::new()
        .prefix(".rgv-export-")
        .tempfile_in(directory)
        .map_err(|error| write_failed(error.to_string()))?;
    let header = bam::Header::from_template(&header_view);
    let format = match request.format {
        AlignmentExportFormat::Sam => bam::Format::Sam,
        AlignmentExportFormat::Bam => bam::Format::Bam,
    };
    let mut written = 0_u64;
    {
        let mut writer = bam::Writer::from_path(temporary.path(), &header, format)
            .map_err(|error| write_failed(error.to_string()))?;
        let (start, end) = (
            i64::try_from(request.start).unwrap_or(i64::MAX),
            i64::try_from(request.end).unwrap_or(i64::MAX),
        );
        let mut record = bam::Record::new();
        let mut write = |record: &bam::Record,
                         offset_after: Option<u64>|
         -> Result<(), AlignmentRegionExportError> {
            let position = record.pos();
            // An unmapped read placed at its mate's position spans one base.
            let record_end = record.cigar().end_pos().max(position + 1);
            if record.tid() != tid as i32 || position >= end || record_end <= start {
                return Ok(());
            }
            let Ok(position) = u64::try_from(position) else {
                return Ok(());
            };
            if keep(ExportCandidate {
                read_name: record.qname(),
                flags: record.flags(),
                start: position,
                end: u64::try_from(record_end).unwrap_or(position),
                mapping_quality: record.mapq(),
                bam_offset_after: offset_after,
            }) {
                writer
                    .write(record)
                    .map_err(|error| write_failed(error.to_string()))?;
                written += 1;
            }
            Ok(())
        };
        if let Some(reader) = &mut indexed {
            reader
                .fetch((tid, start, end))
                .map_err(|error| read_failed(error.to_string()))?;
            while let Some(result) = reader.read(&mut record) {
                result.map_err(|error| read_failed(error.to_string()))?;
                let offset = is_bam.then(|| u64::try_from(reader.tell()).ok()).flatten();
                write(&record, offset)?;
            }
        } else if let Some(reader) = &mut scanned {
            while let Some(result) = reader.read(&mut record) {
                result.map_err(|error| read_failed(error.to_string()))?;
                let offset = is_bam.then(|| u64::try_from(reader.tell()).ok()).flatten();
                write(&record, offset)?;
            }
        }
    }
    // A temporary file is private to its owner; an export is an ordinary file.
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        std::fs::set_permissions(temporary.path(), std::fs::Permissions::from_mode(0o644))
            .map_err(|error| write_failed(error.to_string()))?;
    }
    temporary
        .persist(&request.output)
        .map_err(|error| write_failed(error.to_string()))?;
    Ok(written)
}

#[cfg(test)]
mod tests {
    use super::*;
    use rust_htslib::bam::record::{Aux, Cigar, CigarString};

    fn write_source(path: &Path, format: bam::Format) {
        let mut header = bam::Header::new();
        let mut line = bam::header::HeaderRecord::new(b"HD");
        line.push_tag(b"VN", "1.6").push_tag(b"SO", "coordinate");
        header.push_record(&line);
        for name in ["chr1", "chr2"] {
            let mut line = bam::header::HeaderRecord::new(b"SQ");
            line.push_tag(b"SN", name).push_tag(b"LN", 10_000);
            header.push_record(&line);
        }
        let mut line = bam::header::HeaderRecord::new(b"RG");
        line.push_tag(b"ID", "g1").push_tag(b"SM", "sample");
        header.push_record(&line);
        let mut writer = bam::Writer::from_path(path, &header, format).unwrap();
        for (name, tid, position, flags) in [
            ("before", 0, 100, 0_u16),
            ("spans_start", 0, 480, 0),
            ("inside", 0, 600, 16),
            ("duplicate", 0, 650, 1024),
            ("after", 0, 900, 0),
            ("other_contig", 1, 600, 0),
        ] {
            let mut record = bam::Record::new();
            record.set(
                name.as_bytes(),
                Some(&CigarString(vec![Cigar::Match(50)])),
                &[b'A'; 50],
                &[30; 50],
            );
            record.set_tid(tid);
            record.set_pos(position);
            record.set_mapq(60);
            record.set_flags(flags);
            record.set_mtid(-1);
            record.set_mpos(-1);
            record.push_aux(b"RG", Aux::String("g1")).unwrap();
            record.push_aux(b"XY", Aux::I32(-7)).unwrap();
            writer.write(&record).unwrap();
        }
    }

    fn names(path: &Path) -> Vec<String> {
        let mut reader = bam::Reader::from_path(path).unwrap();
        reader
            .records()
            .map(|record| String::from_utf8(record.unwrap().qname().to_vec()).unwrap())
            .collect()
    }

    fn request(source: &Path, output: &Path) -> AlignmentRegionExport {
        AlignmentRegionExport {
            source: source.to_owned(),
            index: None,
            reference: None,
            // The view's spelling; the file says `chr1`.
            contig: "1".to_owned(),
            start: 500,
            end: 700,
            output: output.to_owned(),
            format: AlignmentExportFormat::of_path(output).unwrap(),
        }
    }

    #[test]
    fn a_region_is_exported_exactly_from_an_indexed_bam_and_a_scanned_sam() {
        let directory = tempfile::tempdir().unwrap();
        let bam_path = directory.path().join("source.bam");
        write_source(&bam_path, bam::Format::Bam);
        bam::index::build(&bam_path, None, bam::index::Type::Bai, 1).unwrap();
        let sam_path = directory.path().join("source.sam");
        write_source(&sam_path, bam::Format::Sam);

        for source in [&bam_path, &sam_path] {
            for output in ["out.bam", "out.sam"] {
                let output = directory.path().join(output);
                let written = export_alignment_region(&request(source, &output), |_| true).unwrap();
                assert_eq!(written, 3, "{}", source.display());
                assert_eq!(names(&output), ["spans_start", "inside", "duplicate"]);
                // The header and every tag are the source's.
                let mut reader = bam::Reader::from_path(&output).unwrap();
                let text = String::from_utf8(reader.header().as_bytes().to_vec()).unwrap();
                assert!(text.contains("@RG\tID:g1\tSM:sample"), "{text}");
                let record = reader.records().next().unwrap().unwrap();
                // The width an integer tag is stored in follows the source's format.
                assert!(matches!(
                    record.aux(b"XY").unwrap(),
                    Aux::I8(-7) | Aux::I32(-7)
                ));
            }
        }
    }

    #[test]
    fn the_caller_chooses_which_records_are_kept() {
        let directory = tempfile::tempdir().unwrap();
        let source = directory.path().join("source.sam");
        write_source(&source, bam::Format::Sam);
        let output = directory.path().join("kept.sam");
        let mut seen = Vec::new();
        let written = export_alignment_region(&request(&source, &output), |candidate| {
            seen.push((
                String::from_utf8(candidate.read_name.to_vec()).unwrap(),
                candidate.flags,
                candidate.start,
                candidate.end,
                candidate.bam_offset_after,
            ));
            candidate.flags & 1024 == 0
        })
        .unwrap();
        assert_eq!(written, 2);
        assert_eq!(names(&output), ["spans_start", "inside"]);
        // A SAM has no BGZF offsets.
        assert_eq!(seen[1], ("inside".to_owned(), 16, 600, 650, None));
    }

    #[test]
    fn a_bam_source_reports_each_records_physical_position() {
        let directory = tempfile::tempdir().unwrap();
        let source = directory.path().join("source.bam");
        write_source(&source, bam::Format::Bam);
        bam::index::build(&source, None, bam::index::Type::Bai, 1).unwrap();
        let output = directory.path().join("out.sam");
        let mut offsets = Vec::new();
        export_alignment_region(&request(&source, &output), |candidate| {
            offsets.push(candidate.bam_offset_after.unwrap());
            true
        })
        .unwrap();
        assert_eq!(offsets.len(), 3);
        assert!(
            offsets.windows(2).all(|pair| pair[0] < pair[1]),
            "{offsets:?}"
        );
    }

    #[test]
    fn a_refused_export_leaves_no_file() {
        let directory = tempfile::tempdir().unwrap();
        let source = directory.path().join("source.sam");
        write_source(&source, bam::Format::Sam);
        let output = directory.path().join("out.bam");
        let mut bad = request(&source, &output);
        bad.contig = "chr9".to_owned();
        assert!(matches!(
            export_alignment_region(&bad, |_| true),
            Err(AlignmentRegionExportError::UnknownContig(_))
        ));
        bad.source = PathBuf::from("https://example.org/a.bam");
        assert!(matches!(
            export_alignment_region(&bad, |_| true),
            Err(AlignmentRegionExportError::NotLocal(_))
        ));
        assert!(!output.exists());
        assert_eq!(AlignmentExportFormat::of_path(Path::new("a.CRAM")), None);
    }
}
