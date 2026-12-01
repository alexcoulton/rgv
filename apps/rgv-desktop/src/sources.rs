use crate::launch::LaunchOptions;
use anyhow::{Context as _, Result};
use rgv_core::{
    GenomeAssembly, GenomicSourceFormat, ReferenceDictionary, SessionAlignmentTrack,
    SessionDocument, TrackCollection, TrackConfig, TrackFormat, TrackId, TrackKind, TrackSource,
    UnresolvedSessionSource, classify_genomic_source,
};
use rgv_engine::{TrackSpec, TrackSpecKind};
use std::path::Path;

#[cfg(test)]
pub(super) use rgv_session::sources::{build_tdf_channel_expansion, tdf_channel_display_name};
pub(super) use rgv_session::sources::{
    primary_alignment_track, reference_open_options_with_soft_masking, remote_range_config,
    source_path, spawn_track_engine_without_aliases,
};

#[allow(clippy::too_many_lines)]
pub(super) fn build_track_specs(options: &LaunchOptions) -> (Vec<TrackSpec>, TrackCollection) {
    if let Some(session) = &options.loaded_session {
        return session_track_specs(session);
    }
    let mut specifications = Vec::new();
    let mut tracks = TrackCollection::default();
    let mut next_id = 1_u64;
    for (paths, specification_kind, track_kind, format) in [
        (&options.bed, TrackSpecKind::Bed, TrackKind::Feature, None),
        (
            &options.gff,
            TrackSpecKind::Gff3,
            TrackKind::GeneModel,
            None,
        ),
        (&options.gtf, TrackSpecKind::Gtf, TrackKind::GeneModel, None),
        (
            &options.gene_pred,
            TrackSpecKind::GenePred,
            TrackKind::GeneModel,
            None,
        ),
        (
            &options.ref_flat,
            TrackSpecKind::RefFlat,
            TrackKind::GeneModel,
            None,
        ),
        (
            &options.narrow_peak,
            TrackSpecKind::NarrowPeak,
            TrackKind::Feature,
            None,
        ),
        (
            &options.broad_peak,
            TrackSpecKind::BroadPeak,
            TrackKind::Feature,
            None,
        ),
        (&options.psl, TrackSpecKind::Psl, TrackKind::Feature, None),
        (&options.gwas, TrackSpecKind::Gwas, TrackKind::Gwas, None),
        (
            &options.vcf,
            TrackSpecKind::VcfOrBcf,
            TrackKind::Variant,
            None,
        ),
        (
            &options.bigwig,
            TrackSpecKind::BigWig,
            TrackKind::Quantitative,
            None,
        ),
        (
            &options.tdf,
            TrackSpecKind::Tdf,
            TrackKind::Quantitative,
            None,
        ),
        (
            &options.bedgraph,
            TrackSpecKind::BedGraph,
            TrackKind::Quantitative,
            None,
        ),
        (
            &options.wig,
            TrackSpecKind::Wig,
            TrackKind::Quantitative,
            None,
        ),
        (
            &options.bedpe,
            TrackSpecKind::BedPe,
            TrackKind::Interaction,
            None,
        ),
        (
            &options.interact,
            TrackSpecKind::Interact,
            TrackKind::Interaction,
            None,
        ),
        (
            &options.seg,
            TrackSpecKind::Seg,
            TrackKind::CopyNumber,
            None,
        ),
        (
            &options.maf,
            TrackSpecKind::MutationMaf,
            TrackKind::Mutation,
            None,
        ),
        (
            &options.bigbed,
            TrackSpecKind::BigBed,
            TrackKind::Feature,
            None,
        ),
        (
            &options.big_gene_pred,
            TrackSpecKind::BigGenePred,
            TrackKind::GeneModel,
            Some(TrackFormat::BigGenePred),
        ),
        (
            &options.big_narrow_peak,
            TrackSpecKind::BigNarrowPeak,
            TrackKind::Feature,
            Some(TrackFormat::BigNarrowPeak),
        ),
    ] {
        for path in paths {
            let id = TrackId::new(next_id);
            next_id = next_id.saturating_add(1);
            let name = path.file_name().map_or_else(
                || path.display().to_string(),
                |name| name.to_string_lossy().into_owned(),
            );
            specifications.push(TrackSpec {
                id,
                name: name.clone(),
                path: path.clone(),
                kind: specification_kind,
                index_url: None,
            });
            let mut config = TrackConfig::new(id, name, track_kind, track_source(path));
            config.format = format;
            tracks.push(config);
        }
    }
    if let Some(genome) = &options.loaded_genome {
        for annotation in &genome.default_annotations {
            let Some(kind) =
                track_spec_kind(annotation.kind, &annotation.source, annotation.format)
            else {
                continue;
            };
            let id = TrackId::new(next_id);
            next_id = next_id.saturating_add(1);
            specifications.push(TrackSpec {
                id,
                name: annotation.name.clone(),
                path: source_path(&annotation.source),
                kind,
                index_url: None,
            });
            let mut config = TrackConfig::new(
                id,
                annotation.name.clone(),
                annotation.kind,
                annotation.source.clone(),
            );
            config.format = annotation.format;
            tracks.push(config);
        }
    }
    (specifications, tracks)
}

pub(super) fn session_track_specs(session: &SessionDocument) -> (Vec<TrackSpec>, TrackCollection) {
    let mut specifications = Vec::new();
    let mut tracks = TrackCollection::default();
    for track in &session.tracks {
        let Some(kind) = track_spec_kind(track.kind, &track.source, track.format) else {
            continue;
        };
        specifications.push(TrackSpec {
            id: track.id,
            name: track.name.clone(),
            path: source_path(&track.source),
            kind,
            index_url: track.remote_index_url.clone(),
        });
        tracks.push(track.clone());
    }
    (specifications, tracks)
}

pub(super) fn inferred_automation_track_kind(
    source: &TrackSource,
    explicit: Option<TrackKind>,
) -> TrackKind {
    if let Some(kind) = explicit {
        return kind;
    }
    classify_genomic_source(&source.redacted_label())
        .map_or(TrackKind::Feature, rgv_core::ClassifiedGenomicSource::kind)
}

pub(super) fn opened_project_status(path: &Path, unresolved: &[UnresolvedSessionSource]) -> String {
    if unresolved.is_empty() {
        return format!("Opened project {}", path.display());
    }
    let sources = unresolved
        .iter()
        .map(|issue| format!("{}: {}", issue.label, issue.path.display()))
        .collect::<Vec<_>>()
        .join(" · ");
    format!(
        "Opened project {} with {} unresolved local source(s) · {sources}",
        path.display(),
        unresolved.len()
    )
}

pub(super) fn upsert_primary_alignment_config<'a>(
    alignment_tracks: &'a mut Vec<SessionAlignmentTrack>,
    auxiliary_tracks: &[TrackConfig],
    source: TrackSource,
    name: &str,
) -> &'a mut SessionAlignmentTrack {
    if alignment_tracks.is_empty() {
        let next_id = alignment_tracks
            .iter()
            .map(|track| track.id.get())
            .chain(auxiliary_tracks.iter().map(|track| track.id.get()))
            .max()
            .unwrap_or_default()
            .saturating_add(1);
        alignment_tracks.push(SessionAlignmentTrack::new(
            TrackId::new(next_id),
            name.to_owned(),
            source.clone(),
        ));
    }
    let primary = &mut alignment_tracks[0];
    name.clone_into(&mut primary.name);
    primary.source = source;
    primary
}

pub(super) fn source_display_name(source: Option<&TrackSource>, fallback: &str) -> String {
    source.map_or_else(
        || fallback.to_owned(),
        |source| {
            let label = source.redacted_label();
            Path::new(&label)
                .file_name()
                .map_or(label.clone(), |name| name.to_string_lossy().into_owned())
        },
    )
}

pub(super) fn load_assembly(
    name: &str,
    dictionary: ReferenceDictionary,
    cytoband_path: Option<&Path>,
) -> GenomeAssembly {
    load_assembly_reporting(name, dictionary, cytoband_path).0
}

// As `load_assembly`, also returning why the cytoband file could not be used. The assembly
// then falls back to the plain ideogram, which must be explained to the user rather than only
// written to the log.
pub(super) use rgv_session::sources::load_assembly_reporting;

pub(super) fn track_spec_kind(
    kind: TrackKind,
    source: &TrackSource,
    format: Option<TrackFormat>,
) -> Option<TrackSpecKind> {
    if let Some(format) = format {
        return match format {
            TrackFormat::BigGenePred => Some(TrackSpecKind::BigGenePred),
            TrackFormat::BigNarrowPeak => Some(TrackSpecKind::BigNarrowPeak),
            TrackFormat::TdfChannel { index } => Some(TrackSpecKind::TdfChannel { index }),
            TrackFormat::Source { format } => TrackSpecKind::for_format(format),
        };
    }
    let inferred = classify_genomic_source(&source.redacted_label()).map(|source| source.format);
    match kind {
        TrackKind::Feature => Some(match inferred {
            Some(GenomicSourceFormat::BigNarrowPeak) => TrackSpecKind::BigNarrowPeak,
            Some(GenomicSourceFormat::BigBed) => TrackSpecKind::BigBed,
            Some(GenomicSourceFormat::NarrowPeak) => TrackSpecKind::NarrowPeak,
            Some(GenomicSourceFormat::BroadPeak) => TrackSpecKind::BroadPeak,
            Some(GenomicSourceFormat::Psl) => TrackSpecKind::Psl,
            _ => TrackSpecKind::Bed,
        }),
        TrackKind::GeneModel => Some(match inferred {
            Some(GenomicSourceFormat::BigGenePred | GenomicSourceFormat::BigBed) => {
                TrackSpecKind::BigGenePred
            }
            Some(GenomicSourceFormat::Gtf) => TrackSpecKind::Gtf,
            Some(GenomicSourceFormat::GenePred) => TrackSpecKind::GenePred,
            Some(GenomicSourceFormat::RefFlat) => TrackSpecKind::RefFlat,
            _ => TrackSpecKind::Gff3,
        }),
        TrackKind::Variant => Some(TrackSpecKind::VcfOrBcf),
        TrackKind::Mutation => Some(TrackSpecKind::MutationMaf),
        TrackKind::Gwas => Some(TrackSpecKind::Gwas),
        TrackKind::Quantitative => Some(match inferred {
            Some(GenomicSourceFormat::BedGraph) => TrackSpecKind::BedGraph,
            Some(GenomicSourceFormat::Wig) => TrackSpecKind::Wig,
            Some(GenomicSourceFormat::Tdf) => TrackSpecKind::Tdf,
            _ => TrackSpecKind::BigWig,
        }),
        TrackKind::CopyNumber => Some(TrackSpecKind::Seg),
        TrackKind::Interaction => Some(if inferred == Some(GenomicSourceFormat::Interact) {
            TrackSpecKind::Interact
        } else {
            TrackSpecKind::BedPe
        }),
        TrackKind::Alignment | TrackKind::Reference => None,
    }
}

#[cfg(test)]
pub(super) fn inferred_desktop_track_kind(path: &Path) -> Result<(TrackSpecKind, TrackKind)> {
    inferred_desktop_track(path, None).map(|(kind, track_kind, _)| (kind, track_kind))
}

/// How much of a file is read to recognise it by content.
const FORMAT_SNIFF_BYTES: usize = 64 * 1024;

/// The reader and track kind for `path`.
///
/// A `hint` (the format chosen in the Open URL dialog) overrides everything. Otherwise the
/// name decides when it says what the file is; failing that, a `format=` parameter in a URL's
/// query, or the first bytes of a local file. A URL is not read to find out.
///
/// The third value is the format when the name alone does not give it, so that the track can
/// remember it: a saved project keeps neither the query nor the hint.
pub(super) fn inferred_desktop_track(
    path: &Path,
    hint: Option<GenomicSourceFormat>,
) -> Result<(TrackSpecKind, TrackKind, Option<GenomicSourceFormat>)> {
    let location = path.to_string_lossy();
    let named = rgv_core::classify_by_name(&location);
    let (format, remembered) = match (hint, named) {
        (Some(hint), Some(named)) if hint == named.format => (hint, None),
        (Some(hint), _) => (hint, Some(hint)),
        (None, Some(named)) => {
            anyhow::ensure!(
                named.is_supported(),
                "unsupported compressed track format {}",
                path.display()
            );
            (named.format, None)
        }
        (None, None) => {
            let remote = location.starts_with("http://") || location.starts_with("https://");
            let format = if remote {
                rgv_core::format_hint_in_query(&location)
            } else {
                rgv_hts::read_text_head(path, FORMAT_SNIFF_BYTES)
                    .ok()
                    .and_then(|head| rgv_core::sniff_genomic_source_format(&head))
            }
            .with_context(|| format!("unsupported track format {}", path.display()))?;
            (format, Some(format))
        }
    };
    // A local `.bb` says in its autoSql whether it holds gene models or peaks; no special
    // suffix or flag is needed to open it as what it is.
    let format = if format == GenomicSourceFormat::BigBed && hint.is_none() && path.is_file() {
        match rgv_hts::local_bigbed_declared_format(path) {
            rgv_hts::BigBedFeatureFormat::BigGenePred => GenomicSourceFormat::BigGenePred,
            rgv_hts::BigBedFeatureFormat::BigNarrowPeak => GenomicSourceFormat::BigNarrowPeak,
            rgv_hts::BigBedFeatureFormat::Bed => format,
        }
    } else {
        format
    };
    let specification = TrackSpecKind::for_format(format)
        .with_context(|| format!("unsupported track format {}", path.display()))?;
    Ok((specification, format.kind(), remembered))
}

/// What a dropped (or picked) file is opened as.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum DroppedFileKind {
    Alignment,
    Reference,
    GenomeConfiguration,
    /// A `.json` document whose content decides: see [`classify_dropped_json`].
    Json,
    IgvSession,
    /// Anything else is offered to the track loader, which reports unsupported formats.
    Track,
}

/// Classifies by the same extension table every other open path uses
/// ([`classify_genomic_source`]), so compressed and less common spellings behave identically
/// whether a file is dropped, picked or passed on the command line.
pub(super) fn classify_dropped_file(path: &Path) -> DroppedFileKind {
    let extension = path
        .extension()
        .map(|value| value.to_string_lossy().to_ascii_lowercase())
        .unwrap_or_default();
    match extension.as_str() {
        "rgvgenome" => return DroppedFileKind::GenomeConfiguration,
        "json" => return DroppedFileKind::Json,
        "xml" => return DroppedFileKind::IgvSession,
        _ => {}
    }
    match classify_genomic_source(&path.to_string_lossy()).map(|classified| classified.format) {
        Some(GenomicSourceFormat::Bam | GenomicSourceFormat::Cram | GenomicSourceFormat::Sam) => {
            DroppedFileKind::Alignment
        }
        Some(GenomicSourceFormat::Fasta) => DroppedFileKind::Reference,
        _ => DroppedFileKind::Track,
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum DroppedJsonKind {
    IgvGenome,
    GenomeConfiguration,
    /// A session IGV wrote as JSON (IGV Desktop's current format, and igv.js's).
    IgvSession,
    Session,
}

/// Decides what a dropped JSON document is from one parse of its text. Anything that is not
/// recognisably a genome is a project session; the session loader reports invalid documents.
pub(super) fn classify_dropped_json(text: &str) -> DroppedJsonKind {
    let Ok(serde_json::Value::Object(object)) = serde_json::from_str::<serde_json::Value>(text)
    else {
        return DroppedJsonKind::Session;
    };
    let has_text = |key: &str| {
        object
            .get(key)
            .and_then(serde_json::Value::as_str)
            .is_some_and(|value| !value.trim().is_empty())
    };
    if has_text("fastaURL") || has_text("twoBitURL") {
        DroppedJsonKind::IgvGenome
    } else if rgv_core::is_igv_json_session(text) {
        DroppedJsonKind::IgvSession
    } else if object.contains_key("reference") && !object.contains_key("locus") {
        DroppedJsonKind::GenomeConfiguration
    } else {
        DroppedJsonKind::Session
    }
}

pub(super) fn track_source(path: &std::path::Path) -> TrackSource {
    let value = path.display().to_string();
    if value.starts_with("http://")
        || value.starts_with("https://")
        || rgv_core::is_served_location(&value)
    {
        TrackSource::Remote { url: value }
    } else {
        TrackSource::Local { path: value }
    }
}

/// The files to open from a multiple selection: index files are dropped (a data file finds its
/// own index beside it) and a file chosen twice is opened once. Order is kept.
pub(crate) fn data_files_to_open(paths: Vec<std::path::PathBuf>) -> Vec<std::path::PathBuf> {
    const INDEX_EXTENSIONS: [&str; 7] = ["bai", "csi", "tbi", "crai", "fai", "gzi", "idx"];
    let mut opened = Vec::new();
    for path in paths {
        let is_index = path.extension().is_some_and(|extension| {
            INDEX_EXTENSIONS
                .iter()
                .any(|index| extension.eq_ignore_ascii_case(index))
        });
        if !is_index && !opened.contains(&path) {
            opened.push(path);
        }
    }
    opened
}
