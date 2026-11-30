//! Finding reads by name in an indexed BAM or CRAM.
//!
//! BAM and CRAM are indexed by position, so a name is found by reading records and comparing
//! names. This module makes that as cheap as the format allows: CRAM is asked to decode only
//! the fields a hit needs (no bases, qualities or tags), the area is split into chunks searched
//! in parallel, and a search can stop at its first hit. A hit then leads to the read's other
//! alignments through its `SA` tag and mate fields, looked up by position with
//! [`alignment_at`], so a whole-file search rarely has to read to the end.
//!
//! The same code runs on the desktop for local files and inside `rgv-serve` for files on a
//! server, where only the hits cross the network.

use std::{
    collections::HashSet,
    path::{Path, PathBuf},
    sync::{
        Mutex, PoisonError,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
    thread,
};

use rust_htslib::{
    bam::{self, Read as _, record::Aux},
    htslib,
};

/// How a whole contig is cut up for parallel search. Small enough to spread one chromosome over
/// several threads, large enough that per-chunk index lookups are negligible.
const CHUNK_BASES: u64 = 8_000_000;

/// Records read between checks of `keep_going` and the stop flag.
const CHECK_EVERY: u32 = 4_096;

/// Most hits one search reports. A name can legitimately match a handful of alignments
/// (primary, mate, supplementary, secondary); thousands means the name was not specific.
pub const MAXIMUM_READ_SEARCH_HITS: usize = 1_000;

/// The part of a name compared: no leading `@`, nothing after the first whitespace (FASTQ
/// comments), and no Illumina `/1` or `/2` mate suffix.
#[must_use]
pub fn normalize_read_name(name: &[u8]) -> &[u8] {
    let name = name.strip_prefix(b"@").unwrap_or(name);
    let end = name
        .iter()
        .position(u8::is_ascii_whitespace)
        .unwrap_or(name.len());
    let name = &name[..end];
    match name {
        [rest @ .., b'/', b'1' | b'2'] if !rest.is_empty() => rest,
        _ => name,
    }
}

/// Where to look.
#[derive(Clone, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "wire", derive(serde::Serialize, serde::Deserialize))]
pub enum ReadSearchArea {
    /// Reads starting in `[start, end)` of a contig (0-based, half-open).
    Region {
        contig: String,
        start: u64,
        end: u64,
    },
    /// Every read in the file, unmapped reads included.
    WholeFile,
}

/// What to find.
#[derive(Clone, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "wire", derive(serde::Serialize, serde::Deserialize))]
pub struct ReadSearch {
    /// Names as given; each is compared through [`normalize_read_name`].
    pub names: Vec<String>,
    pub area: ReadSearchArea,
    /// Stop at the first hit. Its other alignments are reachable from it, so this is the
    /// usual choice for a whole-file search.
    pub first_hit_only: bool,
}

/// One alignment whose name matched.
#[derive(Clone, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "wire", derive(serde::Serialize, serde::Deserialize))]
pub struct ReadSearchHit {
    pub read_name: String,
    /// `None` for an unmapped read without a placement.
    pub contig: Option<String>,
    /// 0-based start and exclusive end on the reference.
    pub start: u64,
    pub end: u64,
    pub flags: u16,
    pub mapping_quality: u8,
    pub mate_contig: Option<String>,
    pub mate_start: Option<u64>,
    /// The raw `SA` tag, when present.
    pub supplementary: Option<String>,
}

impl ReadSearchHit {
    #[must_use]
    pub const fn is_unmapped(&self) -> bool {
        self.flags & 0x4 != 0
    }

    #[must_use]
    pub const fn is_reverse(&self) -> bool {
        self.flags & 0x10 != 0
    }

    /// "primary", "supplementary", "secondary" or "unmapped", plus the mate number of a pair.
    #[must_use]
    pub fn kind(&self) -> String {
        let kind = if self.is_unmapped() {
            "unmapped"
        } else if self.flags & 0x800 != 0 {
            "supplementary"
        } else if self.flags & 0x100 != 0 {
            "secondary"
        } else {
            "primary"
        };
        match (
            self.flags & 0x1 != 0,
            self.flags & 0x40 != 0,
            self.flags & 0x80 != 0,
        ) {
            (true, true, false) => format!("{kind}, read 1"),
            (true, false, true) => format!("{kind}, read 2"),
            _ => kind.to_owned(),
        }
    }
}

/// Progress through a search, in work units (bases of the searched area, plus a fixed share for
/// the unmapped reads of a whole-file search).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[cfg_attr(feature = "wire", derive(serde::Serialize, serde::Deserialize))]
pub struct ReadSearchProgress {
    pub done: u64,
    pub total: u64,
    pub records_read: u64,
}

/// Something a running search reports.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ReadSearchEvent {
    Hit(ReadSearchHit),
    Progress(ReadSearchProgress),
}

/// How a search ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "wire", derive(serde::Serialize, serde::Deserialize))]
pub enum ReadSearchEnd {
    /// The whole area was read.
    Complete,
    /// Stopped at the first hit, as asked.
    StoppedAtFirstHit,
    /// [`MAXIMUM_READ_SEARCH_HITS`] reached.
    TooManyHits,
    Cancelled,
}

/// The file to search.
#[derive(Clone, Debug)]
pub struct ReadSearchSource {
    /// Local path or URL of the BAM or CRAM.
    pub path: PathBuf,
    pub index_path: Option<PathBuf>,
    /// FASTA for CRAM. Name-only decoding does not need it, but htslib may consult it.
    pub reference_path: Option<PathBuf>,
}

#[derive(Debug, thiserror::Error)]
pub enum ReadSearchError {
    #[error("no read name to search for")]
    NoNames,
    #[error("{path}: {message}")]
    Open { path: String, message: String },
    #[error("no contig named {0:?} in the file")]
    UnknownContig(String),
    #[error("reading {path}: {message}")]
    Read { path: String, message: String },
}

#[derive(Clone, Copy, Debug)]
enum Chunk {
    Region { tid: i32, start: u64, end: u64 },
    Unmapped,
}

impl Chunk {
    const fn weight(self, unmapped_weight: u64) -> u64 {
        match self {
            Self::Region { start, end, .. } => end - start,
            Self::Unmapped => unmapped_weight,
        }
    }
}

/// Searches `source` for `search`, on up to `threads` threads, reporting hits and progress to
/// `on_event` as they happen. `keep_going` returning false cancels the search.
///
/// # Errors
/// When there is no name to search for, the file cannot be opened, the contig is unknown, or a
/// record cannot be read.
pub fn search_reads(
    source: &ReadSearchSource,
    search: &ReadSearch,
    threads: usize,
    keep_going: &(dyn Fn() -> bool + Sync),
    on_event: &(dyn Fn(ReadSearchEvent) + Sync),
) -> Result<ReadSearchEnd, ReadSearchError> {
    search_in_chunks(source, search, threads, CHUNK_BASES, keep_going, on_event)
}

fn search_in_chunks(
    source: &ReadSearchSource,
    search: &ReadSearch,
    threads: usize,
    chunk_bases: u64,
    keep_going: &(dyn Fn() -> bool + Sync),
    on_event: &(dyn Fn(ReadSearchEvent) + Sync),
) -> Result<ReadSearchEnd, ReadSearchError> {
    let names = search
        .names
        .iter()
        .map(|name| normalize_read_name(name.trim().as_bytes()).to_vec())
        .filter(|name| !name.is_empty())
        .collect::<HashSet<_>>();
    if names.is_empty() {
        return Err(ReadSearchError::NoNames);
    }
    let reader = open(source)?;
    let header = reader.header().clone();
    let contig_names = contig_names(&header);
    let contig_name = |tid: i32| -> Option<String> {
        usize::try_from(tid)
            .ok()
            .and_then(|tid| contig_names.get(tid))
            .cloned()
    };
    let chunks = match &search.area {
        ReadSearchArea::Region { contig, start, end } => {
            let tid = header
                .tid(contig.as_bytes())
                .ok_or_else(|| ReadSearchError::UnknownContig(contig.clone()))?;
            let length = header.target_len(tid).unwrap_or(u64::MAX);
            split(
                i32::try_from(tid).unwrap_or(i32::MAX),
                *start,
                (*end).min(length),
                chunk_bases,
            )
        }
        ReadSearchArea::WholeFile => {
            let mut chunks = (0..header.target_count())
                .flat_map(|tid| {
                    let length = header.target_len(tid).unwrap_or(0);
                    split(
                        i32::try_from(tid).unwrap_or(i32::MAX),
                        0,
                        length,
                        chunk_bases,
                    )
                })
                .collect::<Vec<_>>();
            chunks.push(Chunk::Unmapped);
            chunks
        }
    };
    drop(reader);
    let cram = is_cram(&source.path);
    // Unmapped reads are a single sequential chunk; count them as one ordinary chunk of work.
    let unmapped_weight = chunk_bases;
    let total = chunks
        .iter()
        .map(|chunk| chunk.weight(unmapped_weight))
        .sum::<u64>();
    let next_chunk = AtomicU64::new(0);
    let done = AtomicU64::new(0);
    let records_read = AtomicU64::new(0);
    let hits = AtomicU64::new(0);
    let stop = AtomicBool::new(false);
    let end = Mutex::new(ReadSearchEnd::Complete);
    let first_error = Mutex::new(None::<ReadSearchError>);
    let report = Mutex::new(());
    let finish = |reason: ReadSearchEnd| {
        let mut end = end.lock().unwrap_or_else(PoisonError::into_inner);
        if *end == ReadSearchEnd::Complete {
            *end = reason;
        }
        stop.store(true, Ordering::Relaxed);
    };
    let worker = || {
        let mut reader = match open(source) {
            Ok(reader) => reader,
            Err(error) => {
                first_error
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .get_or_insert(error);
                stop.store(true, Ordering::Relaxed);
                return;
            }
        };
        let mut record = bam::Record::new();
        // CRAM is scanned without tags; a hit's `SA` tag is read again from a second reader.
        let mut tag_reader = None::<bam::IndexedReader>;
        loop {
            if stop.load(Ordering::Relaxed) {
                return;
            }
            let index = next_chunk.fetch_add(1, Ordering::Relaxed);
            let Some(chunk) = usize::try_from(index)
                .ok()
                .and_then(|index| chunks.get(index))
            else {
                return;
            };
            let fetched = match *chunk {
                Chunk::Region { tid, start, end } => reader.fetch(bam::FetchDefinition::Region(
                    tid,
                    i64::try_from(start).unwrap_or(i64::MAX),
                    i64::try_from(end).unwrap_or(i64::MAX),
                )),
                Chunk::Unmapped => reader.fetch(bam::FetchDefinition::Unmapped),
            };
            if let Err(error) = fetched {
                // A contig without any reads has nothing to fetch; htslib reports that as a
                // failed fetch for some index kinds.
                if !matches!(error, rust_htslib::errors::Error::Fetch) {
                    first_error
                        .lock()
                        .unwrap_or_else(PoisonError::into_inner)
                        .get_or_insert(ReadSearchError::Read {
                            path: source.path.display().to_string(),
                            message: error.to_string(),
                        });
                    stop.store(true, Ordering::Relaxed);
                    return;
                }
            }
            let mut since_check = 0_u32;
            let mut reported = 0_u64;
            while let Some(result) = reader.read(&mut record) {
                if let Err(error) = result {
                    first_error
                        .lock()
                        .unwrap_or_else(PoisonError::into_inner)
                        .get_or_insert(ReadSearchError::Read {
                            path: source.path.display().to_string(),
                            message: error.to_string(),
                        });
                    stop.store(true, Ordering::Relaxed);
                    return;
                }
                since_check += 1;
                if since_check == CHECK_EVERY {
                    records_read.fetch_add(u64::from(since_check), Ordering::Relaxed);
                    since_check = 0;
                    if stop.load(Ordering::Relaxed) {
                        return;
                    }
                    if !keep_going() {
                        finish(ReadSearchEnd::Cancelled);
                        return;
                    }
                    // Progress inside a long chunk, by position reached.
                    if let Chunk::Region { start, end, .. } = *chunk {
                        let reached = u64::try_from(record.pos())
                            .unwrap_or(start)
                            .clamp(start, end);
                        let advance = (reached - start).saturating_sub(reported);
                        reported += advance;
                        let done = done.fetch_add(advance, Ordering::Relaxed) + advance;
                        on_event(ReadSearchEvent::Progress(ReadSearchProgress {
                            done,
                            total,
                            records_read: records_read.load(Ordering::Relaxed),
                        }));
                    }
                }
                // A region fetch returns reads overlapping it; each read belongs to the chunk
                // where it starts, so reads crossing a chunk boundary are reported once.
                if let Chunk::Region { start, end, .. } = *chunk {
                    let position = u64::try_from(record.pos()).unwrap_or(0);
                    if position < start {
                        continue;
                    }
                    if position >= end {
                        break;
                    }
                }
                if !names.contains(normalize_read_name(record.qname())) {
                    continue;
                }
                let mut hit = hit_from(&record, &contig_name, !cram);
                // Tags of a CRAM hit are re-read only with the CRAM's reference: without one,
                // htslib would fetch reference sequence from the internet (EBI) to rebuild MD
                // and NM. Names and positions alone need no reference.
                if cram && !hit.is_unmapped() && source.reference_path.is_some() {
                    if tag_reader.is_none() {
                        tag_reader = open_with_fields(source, true).ok();
                    }
                    if let Some(reader) = tag_reader.as_mut()
                        && let Ok(Some(full)) = find_at(
                            reader,
                            normalize_read_name(record.qname()),
                            record.tid(),
                            record.pos(),
                            Some(record.flags()),
                            &contig_name,
                        )
                    {
                        hit = full;
                    }
                }
                {
                    let _ordered = report.lock().unwrap_or_else(PoisonError::into_inner);
                    on_event(ReadSearchEvent::Hit(hit));
                }
                let count = hits.fetch_add(1, Ordering::Relaxed) + 1;
                if search.first_hit_only {
                    finish(ReadSearchEnd::StoppedAtFirstHit);
                    return;
                }
                if count >= MAXIMUM_READ_SEARCH_HITS as u64 {
                    finish(ReadSearchEnd::TooManyHits);
                    return;
                }
            }
            records_read.fetch_add(u64::from(since_check), Ordering::Relaxed);
            let advance = chunk.weight(unmapped_weight).saturating_sub(reported);
            let done = done.fetch_add(advance, Ordering::Relaxed) + advance;
            on_event(ReadSearchEvent::Progress(ReadSearchProgress {
                done,
                total,
                records_read: records_read.load(Ordering::Relaxed),
            }));
        }
    };
    let threads = threads.clamp(1, chunks.len().max(1));
    thread::scope(|scope| {
        for _ in 1..threads {
            scope.spawn(worker);
        }
        worker();
    });
    if let Some(error) = first_error
        .into_inner()
        .unwrap_or_else(PoisonError::into_inner)
    {
        return Err(error);
    }
    let end = end.into_inner().unwrap_or_else(PoisonError::into_inner);
    if end == ReadSearchEnd::Complete && !keep_going() {
        return Ok(ReadSearchEnd::Cancelled);
    }
    Ok(end)
}

/// The full record of the alignment named `name` starting at `start` on `contig` with `flags`,
/// including its `SA` tag. Used to follow a hit to its other alignments without another scan.
///
/// # Errors
/// When the file cannot be opened or read, or the contig is unknown.
pub fn alignment_at(
    source: &ReadSearchSource,
    name: &str,
    contig: &str,
    start: u64,
    flags: Option<u16>,
) -> Result<Option<ReadSearchHit>, ReadSearchError> {
    let mut reader = open_with_fields(source, true)?;
    let header = reader.header().clone();
    let tid = header
        .tid(contig.as_bytes())
        .ok_or_else(|| ReadSearchError::UnknownContig(contig.to_owned()))?;
    let contig_names = contig_names(&header);
    let contig_name = |tid: i32| -> Option<String> {
        usize::try_from(tid)
            .ok()
            .and_then(|tid| contig_names.get(tid))
            .cloned()
    };
    find_at(
        &mut reader,
        normalize_read_name(name.trim().as_bytes()),
        i32::try_from(tid).unwrap_or(i32::MAX),
        i64::try_from(start).unwrap_or(i64::MAX),
        flags,
        &contig_name,
    )
    .map_err(|error| ReadSearchError::Read {
        path: source.path.display().to_string(),
        message: error.to_string(),
    })
}

/// The alignment named `wanted` starting exactly at `tid:position`, read with every field.
fn find_at(
    reader: &mut bam::IndexedReader,
    wanted: &[u8],
    tid: i32,
    position: i64,
    flags: Option<u16>,
    contig_name: &dyn Fn(i32) -> Option<String>,
) -> Result<Option<ReadSearchHit>, rust_htslib::errors::Error> {
    reader.fetch(bam::FetchDefinition::Region(
        tid,
        position,
        position.saturating_add(1),
    ))?;
    let mut record = bam::Record::new();
    while let Some(result) = reader.read(&mut record) {
        result?;
        if record.pos() != position {
            continue;
        }
        if normalize_read_name(record.qname()) == wanted
            && flags.is_none_or(|flags| flags == record.flags())
        {
            return Ok(Some(hit_from(&record, contig_name, true)));
        }
    }
    Ok(None)
}

/// One entry of an `SA` tag: `contig,position,strand,CIGAR,mapping quality,edit distance;`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SupplementaryEntry {
    pub contig: String,
    /// 0-based.
    pub start: u64,
    pub reverse: bool,
    pub cigar: String,
    pub mapping_quality: u8,
}

/// The well-formed entries of an `SA` tag; malformed ones are skipped.
#[must_use]
pub fn parse_supplementary_tag(tag: &str) -> Vec<SupplementaryEntry> {
    tag.split(';')
        .filter_map(|entry| {
            let mut fields = entry.split(',');
            let contig = fields.next()?.trim();
            let position = fields.next()?.parse::<u64>().ok()?.checked_sub(1)?;
            let reverse = match fields.next()? {
                "+" => false,
                "-" => true,
                _ => return None,
            };
            let cigar = fields.next()?.to_owned();
            let mapping_quality = fields.next()?.parse().ok()?;
            (!contig.is_empty()).then(|| SupplementaryEntry {
                contig: contig.to_owned(),
                start: position,
                reverse,
                cigar,
                mapping_quality,
            })
        })
        .collect()
}

fn contig_names(header: &bam::HeaderView) -> Vec<String> {
    (0..header.target_count())
        .map(|tid| String::from_utf8_lossy(header.tid2name(tid)).into_owned())
        .collect()
}

fn split(tid: i32, start: u64, end: u64, chunk_bases: u64) -> Vec<Chunk> {
    let mut chunks = Vec::new();
    let mut position = start;
    while position < end {
        let chunk_end = position.saturating_add(chunk_bases.max(1)).min(end);
        chunks.push(Chunk::Region {
            tid,
            start: position,
            end: chunk_end,
        });
        position = chunk_end;
    }
    chunks
}

fn hit_from(
    record: &bam::Record,
    contig_name: &dyn Fn(i32) -> Option<String>,
    with_tags: bool,
) -> ReadSearchHit {
    let unmapped = record.flags() & 0x4 != 0;
    let start = u64::try_from(record.pos()).unwrap_or(0);
    let end = if unmapped {
        start.saturating_add(1)
    } else {
        u64::try_from(record.cigar().end_pos())
            .unwrap_or(start)
            .max(start.saturating_add(1))
    };
    let supplementary = with_tags
        .then(|| match record.aux(b"SA") {
            Ok(Aux::String(value)) => Some(value.to_owned()),
            _ => None,
        })
        .flatten();
    ReadSearchHit {
        read_name: String::from_utf8_lossy(record.qname()).into_owned(),
        contig: contig_name(record.tid()),
        start,
        end,
        flags: record.flags(),
        mapping_quality: record.mapq(),
        mate_contig: (record.flags() & 0x8 == 0)
            .then(|| contig_name(record.mtid()))
            .flatten(),
        mate_start: (record.flags() & 0x1 != 0 && record.flags() & 0x8 == 0)
            .then(|| u64::try_from(record.mpos()).ok())
            .flatten(),
        supplementary,
    }
}

fn is_cram(path: &Path) -> bool {
    path.to_string_lossy()
        .split(['?', '#'])
        .next()
        .is_some_and(|path| {
            Path::new(path)
                .extension()
                .is_some_and(|extension| extension.eq_ignore_ascii_case("cram"))
        })
}

fn open(source: &ReadSearchSource) -> Result<bam::IndexedReader, ReadSearchError> {
    open_with_fields(source, false)
}

fn open_with_fields(
    source: &ReadSearchSource,
    with_tags: bool,
) -> Result<bam::IndexedReader, ReadSearchError> {
    let failed = |message: String| ReadSearchError::Open {
        path: source.path.display().to_string(),
        message,
    };
    let is_cram = is_cram(&source.path);
    if !is_cram && !crate::local::has_url_scheme(&source.path.to_string_lossy()) {
        crate::htslib_guard::ensure_bam_index_matches_header(
            &source.path,
            source.index_path.as_deref(),
        )
        .map_err(|error| failed(error.to_string()))?;
    }
    let mut reader = match &source.index_path {
        Some(index) => bam::IndexedReader::from_path_and_index(&source.path, index),
        None => bam::IndexedReader::from_path(&source.path),
    }
    .map_err(|error| failed(error.to_string()))?;
    if reader.header().inner_ptr().is_null() {
        return Err(failed("the file has no readable header".to_owned()));
    }
    if is_cram {
        if let Some(reference) = &source.reference_path {
            reader
                .set_reference(reference)
                .map_err(|error| failed(error.to_string()))?;
        }
        // A scan decodes only what a hit needs: no bases, qualities or tags. A hit's tags are
        // re-read with every field decoded; asking htslib for tags without bases (it rebuilds MD
        // and NM from the bases) crashed it, so that combination is never requested.
        if !with_tags {
            let fields = htslib::sam_fields_SAM_QNAME
                | htslib::sam_fields_SAM_FLAG
                | htslib::sam_fields_SAM_RNAME
                | htslib::sam_fields_SAM_POS
                | htslib::sam_fields_SAM_MAPQ
                | htslib::sam_fields_SAM_CIGAR
                | htslib::sam_fields_SAM_RNEXT
                | htslib::sam_fields_SAM_PNEXT;
            reader
                .set_cram_options(htslib::hts_fmt_option_CRAM_OPT_REQUIRED_FIELDS, fields)
                .map_err(|error| failed(error.to_string()))?;
        }
    }
    Ok(reader)
}

#[cfg(test)]
#[path = "read_search_tests.rs"]
mod tests;
