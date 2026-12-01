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

/// Most records one export through a source query writes.
pub const MAXIMUM_QUERIED_EXPORT_RECORDS: usize = 2_000_000;

/// Writes the records of a region of any alignment source RGV can open (a URL, or a file on a
/// server reached over `ssh`, as well as a local file) to a SAM or BAM.
///
/// Unlike [`export_alignment_region`] the records are read through RGV's own source layer with
/// every field and tag retained, and written out again, so they are the same alignments with
/// the same values but not the source's bytes: integer tags and arrays take the narrowest type
/// that holds them, and the header is rebuilt from the reference sequences and read groups
/// (other header lines, such as `@PG`, are not carried). `keep` is not given a file position.
pub fn export_alignment_region_by_query(
    location: &str,
    open: &crate::AlignmentOpenOptions,
    request: &AlignmentRegionExport,
    mut keep: impl FnMut(ExportCandidate<'_>) -> bool,
) -> Result<u64, AlignmentRegionExportError> {
    let open_failed = |message: String| AlignmentRegionExportError::Open {
        path: location.to_owned(),
        message,
    };
    let read_failed = |message: String| AlignmentRegionExportError::Read {
        path: location.to_owned(),
        message,
    };
    let write_failed = |message: String| AlignmentRegionExportError::Write {
        path: request.output.display().to_string(),
        message,
    };
    let mut source = crate::ProductionAlignmentSource::open(location, open)
        .map_err(|error| open_failed(error.to_string()))?;
    let metadata = std::sync::Arc::clone(source.header_metadata());
    if metadata.reference_sequences_omitted > 0 || metadata.read_groups_omitted > 0 {
        return Err(open_failed(
            "the header is too large to rebuild for an export".to_owned(),
        ));
    }
    let spellings = rgv_core::contig_spellings(&request.contig);
    let contig = metadata
        .reference_sequences
        .iter()
        .position(|sequence| spellings.contains(&sequence.name))
        .and_then(|index| u32::try_from(index).ok())
        .ok_or_else(|| AlignmentRegionExportError::UnknownContig(request.contig.clone()))?;
    let interval =
        rgv_core::GenomicInterval::new(rgv_core::ContigId::new(contig), request.start, request.end)
            .map_err(|error| read_failed(error.to_string()))?;
    // The query's callback answers "keep going?".
    let cancellation: crate::RemoteCancellation = std::sync::Arc::new(|| true);
    let query = source
        .query_with_cancellation(
            interval,
            crate::QueryOptions {
                detail: crate::QueryDetail::Full,
                max_records: std::num::NonZeroUsize::new(MAXIMUM_QUERIED_EXPORT_RECORDS)
                    .expect("non-zero"),
                include_secondary: true,
                include_supplementary: true,
                collect_alleles: false,
                collect_modifications: false,
                ..crate::QueryOptions::default()
            },
            &cancellation,
        )
        .map_err(|error| read_failed(error.to_string()))?;
    if query.stats.cancelled {
        return Err(read_failed("the read was interrupted".to_owned()));
    }
    if query.stats.truncated {
        return Err(read_failed(format!(
            "the region holds more than {MAXIMUM_QUERIED_EXPORT_RECORDS} reads; export a smaller region"
        )));
    }

    let mut header = bam::Header::new();
    let mut line = bam::header::HeaderRecord::new(b"HD");
    line.push_tag(b"VN", "1.6").push_tag(b"SO", "coordinate");
    header.push_record(&line);
    for sequence in &metadata.reference_sequences {
        let mut line = bam::header::HeaderRecord::new(b"SQ");
        line.push_tag(b"SN", &sequence.name)
            .push_tag(b"LN", sequence.length);
        if let Some(md5) = &sequence.md5 {
            line.push_tag(b"M5", md5);
        }
        header.push_record(&line);
    }
    for group in &metadata.read_groups {
        let mut line = bam::header::HeaderRecord::new(b"RG");
        line.push_tag(b"ID", String::from_utf8_lossy(&group.id));
        for (tag, value) in [
            (b"SM", &group.sample),
            (b"LB", &group.library),
            (b"PL", &group.platform),
        ] {
            if let Some(value) = value {
                line.push_tag(tag, value);
            }
        }
        header.push_record(&line);
    }

    let directory = request
        .output
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    let temporary = tempfile::Builder::new()
        .prefix(".rgv-export-")
        .tempfile_in(directory)
        .map_err(|error| write_failed(error.to_string()))?;
    let format = match request.format {
        AlignmentExportFormat::Sam => bam::Format::Sam,
        AlignmentExportFormat::Bam => bam::Format::Bam,
    };
    let mut written = 0_u64;
    {
        let mut writer = bam::Writer::from_path(temporary.path(), &header, format)
            .map_err(|error| write_failed(error.to_string()))?;
        for view in query.batch.records() {
            let record = view
                .materialize()
                .map_err(|error| read_failed(error.to_string()))?;
            if !keep(ExportCandidate {
                read_name: &record.read_name,
                flags: record.flags.bits(),
                start: record.start,
                end: record.end,
                mapping_quality: record.mapping_quality.unwrap_or(255),
                bam_offset_after: None,
            }) {
                continue;
            }
            let out = htslib_record(&record).map_err(write_failed)?;
            writer
                .write(&out)
                .map_err(|error| write_failed(error.to_string()))?;
            written += 1;
        }
    }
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

/// One of RGV's records as an `HTSlib` record, every field and tag carried.
fn htslib_record(record: &crate::AlignmentRecord) -> Result<bam::Record, String> {
    use crate::{AuxValue, CigarOpKind, SequenceData};
    use bam::record::{Aux, AuxArray, Cigar, CigarString};
    let cigar = CigarString(
        record
            .cigar
            .iter()
            .map(|operation| match operation.kind {
                CigarOpKind::Match => Cigar::Match(operation.len),
                CigarOpKind::Insertion => Cigar::Ins(operation.len),
                CigarOpKind::Deletion => Cigar::Del(operation.len),
                CigarOpKind::ReferenceSkip => Cigar::RefSkip(operation.len),
                CigarOpKind::SoftClip => Cigar::SoftClip(operation.len),
                CigarOpKind::HardClip => Cigar::HardClip(operation.len),
                CigarOpKind::Padding => Cigar::Pad(operation.len),
                CigarOpKind::SequenceMatch => Cigar::Equal(operation.len),
                CigarOpKind::SequenceMismatch => Cigar::Diff(operation.len),
            })
            .collect(),
    );
    let (bases, qualities) = match &record.sequence {
        SequenceData::Present { bases, qualities } => (
            bases.as_slice(),
            // 0xFF marks absent qualities in BAM.
            qualities
                .clone()
                .unwrap_or_else(|| vec![u8::MAX; bases.len()]),
        ),
        _ => (&[][..], Vec::new()),
    };
    let mut out = bam::Record::new();
    out.set(&record.read_name, Some(&cigar), bases, &qualities);
    let position = |value: u64| i64::try_from(value).map_err(|_| "position out of range");
    out.set_tid(i32::try_from(record.contig.get()).map_err(|_| "contig out of range")?);
    out.set_pos(position(record.start)?);
    out.set_mapq(record.mapping_quality.unwrap_or(255));
    out.set_flags(record.flags.bits());
    out.set_mtid(match record.mate_contig {
        Some(contig) => i32::try_from(contig.get()).map_err(|_| "contig out of range")?,
        None => -1,
    });
    out.set_mpos(match record.mate_start {
        Some(start) => position(start)?,
        None => -1,
    });
    out.set_insert_size(record.template_length);
    for field in &record.auxiliary_fields {
        let pushed = match &field.value {
            AuxValue::Character(value) => out.push_aux(&field.tag, Aux::Char(*value)),
            AuxValue::Signed(value) => match i32::try_from(*value) {
                Ok(value) => out.push_aux(&field.tag, Aux::I32(value)),
                Err(_) => return Err("an integer tag is out of range".to_owned()),
            },
            AuxValue::Unsigned(value) => match u32::try_from(*value) {
                Ok(value) => out.push_aux(&field.tag, Aux::U32(value)),
                Err(_) => return Err("an integer tag is out of range".to_owned()),
            },
            AuxValue::Float(value) => out.push_aux(&field.tag, Aux::Float(*value)),
            AuxValue::Double(value) => out.push_aux(&field.tag, Aux::Double(*value)),
            AuxValue::String(value) => out.push_aux(&field.tag, Aux::String(value)),
            AuxValue::HexByteArray(value) => out.push_aux(&field.tag, Aux::HexByteArray(value)),
            // Arrays take the narrowest element type that holds every value, so byte arrays
            // such as `ML` stay byte arrays.
            AuxValue::UnsignedArray(values) => {
                if let Ok(bytes) = values
                    .iter()
                    .map(|v| u8::try_from(*v))
                    .collect::<Result<Vec<_>, _>>()
                {
                    out.push_aux(&field.tag, Aux::ArrayU8(AuxArray::from(&bytes)))
                } else if let Ok(words) = values
                    .iter()
                    .map(|v| u16::try_from(*v))
                    .collect::<Result<Vec<_>, _>>()
                {
                    out.push_aux(&field.tag, Aux::ArrayU16(AuxArray::from(&words)))
                } else {
                    let wide = values
                        .iter()
                        .map(|v| u32::try_from(*v))
                        .collect::<Result<Vec<_>, _>>()
                        .map_err(|_| "an array tag is out of range")?;
                    out.push_aux(&field.tag, Aux::ArrayU32(AuxArray::from(&wide)))
                }
            }
            AuxValue::SignedArray(values) => {
                if let Ok(bytes) = values
                    .iter()
                    .map(|v| i8::try_from(*v))
                    .collect::<Result<Vec<_>, _>>()
                {
                    out.push_aux(&field.tag, Aux::ArrayI8(AuxArray::from(&bytes)))
                } else if let Ok(words) = values
                    .iter()
                    .map(|v| i16::try_from(*v))
                    .collect::<Result<Vec<_>, _>>()
                {
                    out.push_aux(&field.tag, Aux::ArrayI16(AuxArray::from(&words)))
                } else {
                    let wide = values
                        .iter()
                        .map(|v| i32::try_from(*v))
                        .collect::<Result<Vec<_>, _>>()
                        .map_err(|_| "an array tag is out of range")?;
                    out.push_aux(&field.tag, Aux::ArrayI32(AuxArray::from(&wide)))
                }
            }
            AuxValue::FloatArray(values) => {
                out.push_aux(&field.tag, Aux::ArrayFloat(AuxArray::from(values)))
            }
        };
        pushed.map_err(|error| error.to_string())?;
    }
    Ok(out)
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
    fn an_export_through_the_source_layer_carries_every_field_and_tag() {
        let directory = tempfile::tempdir().unwrap();
        let source = directory.path().join("source.bam");
        write_source(&source, bam::Format::Bam);
        bam::index::build(&source, None, bam::index::Type::Bai, 1).unwrap();
        let output = directory.path().join("out.bam");
        let written = export_alignment_region_by_query(
            source.to_str().unwrap(),
            &crate::AlignmentOpenOptions::default(),
            &request(&source, &output),
            |candidate| candidate.flags & 1024 == 0,
        )
        .unwrap();
        assert_eq!(written, 2);
        assert_eq!(names(&output), ["spans_start", "inside"]);
        let mut reader = bam::Reader::from_path(&output).unwrap();
        let text = String::from_utf8(reader.header().as_bytes().to_vec()).unwrap();
        assert!(text.contains("@SQ\tSN:chr1\tLN:10000"), "{text}");
        assert!(text.contains("@RG\tID:g1\tSM:sample"), "{text}");
        let mut source_reader = bam::Reader::from_path(&source).unwrap();
        let original = source_reader
            .records()
            .map(Result::unwrap)
            .find(|record| record.qname() == b"inside")
            .unwrap();
        let exported = reader
            .records()
            .map(Result::unwrap)
            .find(|record| record.qname() == b"inside")
            .unwrap();
        assert_eq!(
            (
                exported.tid(),
                exported.pos(),
                exported.flags(),
                exported.mapq()
            ),
            (
                original.tid(),
                original.pos(),
                original.flags(),
                original.mapq()
            )
        );
        assert_eq!(exported.cigar().to_string(), original.cigar().to_string());
        assert_eq!(exported.seq().as_bytes(), original.seq().as_bytes());
        assert_eq!(exported.qual(), original.qual());
        assert_eq!(exported.aux(b"RG").unwrap(), Aux::String("g1"));
        assert_eq!(exported.aux(b"XY").unwrap(), Aux::I32(-7));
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
