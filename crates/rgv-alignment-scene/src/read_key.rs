//! One value per read that reads are coloured, grouped and sorted by.
//!
//! Every such choice that is "a label read off the record" goes through [`read_key_label`], so
//! colouring by sample, grouping by sample and sorting by sample cannot disagree about what a
//! read's sample is.

use std::sync::Arc;

use rgv_model::{AlignmentHeaderMetadata, AlignmentRecordView, AuxValue, PackedRecordError};

use crate::EvidenceSelection;

/// The sample and library each read group of a source belongs to, from its header's `@RG`
/// lines (`SM` and `LB`).
#[derive(Debug, Default)]
pub struct ReadGroupLabels {
    /// Sorted by read-group ID.
    groups: Vec<ReadGroupLabel>,
    /// The header's reference sequence names, by contig index.
    contig_names: Vec<Arc<str>>,
}

/// One read group's ID, sample and library.
#[derive(Debug)]
struct ReadGroupLabel {
    id: Box<[u8]>,
    sample: Option<Arc<str>>,
    library: Option<Arc<str>>,
    /// Where the group, its sample and its library come in the header's order of distinct
    /// values: which colour of the palette each is given.
    group_rank: usize,
    sample_rank: Option<usize>,
    library_rank: Option<usize>,
}

/// Which of a read group's labels a palette colour is asked for.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ReadGroupPaletteKey {
    Group,
    Sample,
    Library,
}

impl ReadGroupLabels {
    #[must_use]
    pub fn from_header(header: &AlignmentHeaderMetadata) -> Self {
        // IGV gives each new value the next colour of its palette, and tells values apart
        // without regard to letter case; the header's order stands in for the order it meets
        // them in.
        fn rank(seen: &mut Vec<String>, value: Option<&str>) -> Option<usize> {
            let value = value?.to_lowercase();
            Some(
                seen.iter()
                    .position(|known| *known == value)
                    .unwrap_or_else(|| {
                        seen.push(value);
                        seen.len() - 1
                    }),
            )
        }
        let (mut samples, mut libraries) = (Vec::new(), Vec::new());
        let mut groups = header
            .read_groups
            .iter()
            .enumerate()
            .map(|(group_rank, group)| ReadGroupLabel {
                id: group.id.clone().into_boxed_slice(),
                sample: group.sample.as_deref().map(Arc::from),
                library: group.library.as_deref().map(Arc::from),
                group_rank,
                sample_rank: rank(&mut samples, group.sample.as_deref()),
                library_rank: rank(&mut libraries, group.library.as_deref()),
            })
            .collect::<Vec<_>>();
        groups.sort_by(|left, right| left.id.cmp(&right.id));
        Self {
            groups,
            contig_names: header
                .reference_sequences
                .iter()
                .map(|sequence| Arc::from(sequence.name.as_str()))
                .collect(),
        }
    }

    /// The header's name for `contig`.
    #[must_use]
    pub fn contig_name(&self, contig: rgv_core::ContigId) -> Option<&str> {
        self.contig_names
            .get(usize::try_from(contig.get()).ok()?)
            .map(AsRef::as_ref)
    }

    fn group(&self, id: &[u8]) -> Option<&ReadGroupLabel> {
        self.groups
            .binary_search_by(|group| group.id.as_ref().cmp(id))
            .ok()
            .map(|index| &self.groups[index])
    }

    /// The sample (`SM`) of the read group `id`.
    /// Where read group `id`, its sample or its library comes among the header's distinct
    /// values of that kind, from 0: the palette colour it is given.
    #[must_use]
    pub fn palette_rank(&self, id: &[u8], key: ReadGroupPaletteKey) -> Option<usize> {
        let group = self.group(id)?;
        match key {
            ReadGroupPaletteKey::Group => Some(group.group_rank),
            ReadGroupPaletteKey::Sample => group.sample_rank,
            ReadGroupPaletteKey::Library => group.library_rank,
        }
    }

    #[must_use]
    pub fn sample(&self, id: &[u8]) -> Option<&str> {
        self.group(id)?.sample.as_deref()
    }

    /// The library (`LB`) of the read group `id`.
    #[must_use]
    pub fn library(&self, id: &[u8]) -> Option<&str> {
        self.group(id)?.library.as_deref()
    }
}

/// What a read is keyed by.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum ReadKey {
    /// The value of an auxiliary tag.
    Tag([u8; 2]),
    /// The sample of the read's read group.
    Sample,
    /// The library of the read's read group.
    Library,
    /// PacBio movie: the read name up to its first `/`.
    Movie,
    /// PacBio ZMW: the read name up to its second `/` (movie and hole number).
    Zmw,
    ReadName,
    MappingQuality,
    /// Whether the read is flagged as a duplicate.
    Duplicate,
    /// Whether the read is a supplementary alignment.
    Supplementary,
    /// First or second of its pair. Labelled here, though no colour, group or sort mode asks
    /// for it by this key yet: those order by pair evidence directly.
    #[allow(dead_code)]
    ReadOrder,
    /// Whether the read has an `SA` tag: one part of a split alignment.
    Split,
}

impl ReadKey {
    /// The auxiliary tag the key reads, which the loaded payload must hold.
    pub(crate) const fn required_tag(self) -> Option<[u8; 2]> {
        match self {
            Self::Tag(tag) => Some(tag),
            Self::Sample | Self::Library => Some(*b"RG"),
            Self::Split => Some(*b"SA"),
            _ => None,
        }
    }
}

fn tag_text(value: AuxValue) -> Option<String> {
    Some(match value {
        AuxValue::Character(value) => char::from(value).to_string(),
        AuxValue::Signed(value) => value.to_string(),
        AuxValue::Unsigned(value) => value.to_string(),
        AuxValue::Float(value) => value.to_string(),
        AuxValue::Double(value) => value.to_string(),
        AuxValue::String(value) | AuxValue::HexByteArray(value) => value,
        AuxValue::SignedArray(_) | AuxValue::UnsignedArray(_) | AuxValue::FloatArray(_) => {
            return None;
        }
    })
}

/// The read name up to its `parts`-th `/`, for names of that many parts or more.
fn name_prefix(name: &[u8], parts: usize) -> Option<String> {
    let mut seen = 0;
    for (index, byte) in name.iter().enumerate() {
        if *byte == b'/' {
            seen += 1;
            if seen == parts {
                return Some(String::from_utf8_lossy(&name[..index]).into_owned());
            }
        }
    }
    None
}

/// The label of record `index` of `selection` under `key`, or `None` when the read has none
/// (no such tag, a read group the header does not describe, a read name of another form).
/// Numbers are right-aligned so that labels sort in numeric order.
pub(crate) fn read_key_label(
    selection: &EvidenceSelection,
    index: usize,
    record: AlignmentRecordView<'_>,
    key: ReadKey,
) -> Result<Option<String>, PackedRecordError> {
    let tag = |tag: [u8; 2]| -> Result<Option<String>, PackedRecordError> {
        Ok(selection
            .auxiliary_field(index, tag)?
            .and_then(|field| tag_text(field.value)))
    };
    let flags = record.flags();
    Ok(match key {
        ReadKey::Tag(name) => tag(name)?,
        ReadKey::Sample => tag(*b"RG")?.and_then(|group: String| {
            selection
                .read_groups()
                .sample(group.as_bytes())
                .map(str::to_owned)
        }),
        ReadKey::Library => tag(*b"RG")?.and_then(|group: String| {
            selection
                .read_groups()
                .library(group.as_bytes())
                .map(str::to_owned)
        }),
        ReadKey::Movie => name_prefix(record.read_name(), 1),
        ReadKey::Zmw => name_prefix(record.read_name(), 2),
        ReadKey::ReadName => (!record.read_name().is_empty())
            .then(|| String::from_utf8_lossy(record.read_name()).into_owned()),
        ReadKey::MappingQuality => record
            .mapping_quality()
            .map(|quality| format!("MAPQ {quality:>3}")),
        ReadKey::Duplicate => Some(
            if flags.is_duplicate() {
                "Duplicate"
            } else {
                "Not duplicate"
            }
            .to_owned(),
        ),
        ReadKey::Supplementary => Some(
            if flags.is_supplementary() {
                "Supplementary"
            } else {
                "Primary/secondary"
            }
            .to_owned(),
        ),
        ReadKey::ReadOrder => match (flags.is_first_in_template(), flags.is_last_in_template()) {
            (true, false) => Some("First of pair".to_owned()),
            (false, true) => Some("Second of pair".to_owned()),
            _ => None,
        },
        ReadKey::Split => Some(
            if selection.auxiliary_field(index, *b"SA")?.is_some() {
                "Split"
            } else {
                "Not split"
            }
            .to_owned(),
        ),
    })
}

#[cfg(test)]
mod tests {
    use rgv_model::AlignmentReadGroup;

    use super::*;

    fn group(id: &[u8], sample: Option<&str>, library: Option<&str>) -> AlignmentReadGroup {
        AlignmentReadGroup {
            id: id.to_vec(),
            sample: sample.map(str::to_owned),
            library: library.map(str::to_owned),
            platform: None,
            maximum_homopolymer_length: None,
            ultima_tag_orientation: None,
        }
    }

    #[test]
    fn read_groups_resolve_to_their_sample_and_library() {
        let header = AlignmentHeaderMetadata {
            read_groups: vec![
                group(b"run2", Some("NA12878"), Some("libB")),
                group(b"run1", Some("NA12878"), None),
            ],
            ..AlignmentHeaderMetadata::default()
        };
        let labels = ReadGroupLabels::from_header(&header);
        assert_eq!(labels.sample(b"run1"), Some("NA12878"));
        assert_eq!(labels.sample(b"run2"), Some("NA12878"));
        assert_eq!(labels.library(b"run2"), Some("libB"));
        assert_eq!(labels.library(b"run1"), None);
        assert_eq!(labels.sample(b"unknown"), None);
        assert_eq!(ReadGroupLabels::default().sample(b"run1"), None);
    }

    #[test]
    fn pacbio_names_give_their_movie_and_zmw() {
        let name = b"m64011_190830_220126/101320295/ccs";
        assert_eq!(
            name_prefix(name, 1).as_deref(),
            Some("m64011_190830_220126")
        );
        assert_eq!(
            name_prefix(name, 2).as_deref(),
            Some("m64011_190830_220126/101320295")
        );
        // An Illumina name has neither; a two-part name has a movie only.
        assert_eq!(name_prefix(b"A00123:45:HXXX:1:1101:1000:2000", 1), None);
        assert_eq!(name_prefix(b"movie/7", 2), None);
        assert_eq!(name_prefix(b"movie/7", 1).as_deref(), Some("movie"));
    }

    #[test]
    fn keys_name_the_tag_they_read() {
        assert_eq!(ReadKey::Tag(*b"HP").required_tag(), Some(*b"HP"));
        assert_eq!(ReadKey::Sample.required_tag(), Some(*b"RG"));
        assert_eq!(ReadKey::Library.required_tag(), Some(*b"RG"));
        assert_eq!(ReadKey::Split.required_tag(), Some(*b"SA"));
        assert_eq!(ReadKey::Movie.required_tag(), None);
        assert_eq!(ReadKey::Duplicate.required_tag(), None);
    }
}
