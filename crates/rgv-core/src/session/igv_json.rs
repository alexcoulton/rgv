//! Import of IGV's JSON sessions, the format IGV Desktop now saves and igv.js has always used.
//!
//! The result is the same [`IgvSessionImport`] the XML importer produces, with the same kind of
//! report: what was imported, what was approximated, and what RGV has no equivalent for.

use serde_json::{Map, Value};

use super::igv::{
    apply_igv_common_track_state, import_igv_locus, infer_track_kind, source_from_string,
};
use super::{
    IgvImportReportBuilder, IgvSessionImport, RegionOfInterest, SessionAlignmentTrack,
    SessionDocument, SessionError, SessionLocus, TrackConfig, TrackId, TrackKind, TrackSource,
};
use crate::{
    AlignmentFlagPredicate, FeatureDisplayMode, QuantitativeDisplayMode, QuantitativeScaleMode,
    QuantitativeScaleTransform, QuantitativeWindowFunction, VariantColorMode,
};

/// Fill of an imported region of interest, RGV's default region colour.
const IMPORTED_REGION_COLOR: [u8; 4] = [45, 92, 175, 48];

/// Whether `text` is an IGV JSON session rather than an RGV project or a genome description.
/// An RGV project always carries `schema_version`. An IGV genome description names its
/// sequence at the top level (`fastaURL`, `twoBitURL`). An IGV session has neither, and has
/// `tracks`, with or without `genome`, `reference` and `locus`.
#[must_use]
pub fn is_igv_json_session(text: &str) -> bool {
    serde_json::from_str::<Value>(text).is_ok_and(|value| {
        value.as_object().is_some_and(|object| {
            !["schema_version", "fastaURL", "twoBitURL"]
                .iter()
                .any(|key| object.contains_key(*key))
                && object.get("tracks").is_some_and(Value::is_array)
        })
    })
}

/// IGV writes numbers and booleans both natively and as strings (`"height": "70"`).
fn number(object: &Map<String, Value>, key: &str) -> Option<f64> {
    match object.get(key)? {
        Value::Number(value) => value.as_f64(),
        Value::String(value) => value.trim().parse().ok(),
        _ => None,
    }
    .filter(|value: &f64| value.is_finite())
}

fn boolean(object: &Map<String, Value>, key: &str) -> Option<bool> {
    match object.get(key)? {
        Value::Bool(value) => Some(*value),
        Value::String(value) => value.trim().parse().ok(),
        _ => None,
    }
}

fn text<'a>(object: &'a Map<String, Value>, key: &str) -> Option<&'a str> {
    object
        .get(key)?
        .as_str()
        .map(str::trim)
        .filter(|value| !value.is_empty())
}

/// `rgb(r,g,b)`, `r,g,b` or `#rrggbb`.
fn color(value: &str) -> Option<[u8; 3]> {
    let value = value.trim();
    if let Some(hex) = value.strip_prefix('#') {
        let packed = (hex.len() == 6)
            .then(|| u32::from_str_radix(hex, 16).ok())
            .flatten()?;
        return Some([(packed >> 16) as u8, (packed >> 8) as u8, packed as u8]);
    }
    let inner = value
        .strip_prefix("rgb(")
        .and_then(|rest| rest.strip_suffix(')'))
        .unwrap_or(value);
    let mut parts = inner.split(',').map(|part| part.trim().parse::<u8>());
    match (parts.next(), parts.next(), parts.next(), parts.next()) {
        (Some(Ok(red)), Some(Ok(green)), Some(Ok(blue)), None) => Some([red, green, blue]),
        _ => None,
    }
}

fn display_mode(value: &str) -> Option<FeatureDisplayMode> {
    match value.to_ascii_uppercase().as_str() {
        "COLLAPSED" => Some(FeatureDisplayMode::Collapsed),
        "SQUISHED" => Some(FeatureDisplayMode::Squished),
        "EXPANDED" | "FULL" => Some(FeatureDisplayMode::Expanded),
        _ => None,
    }
}

/// Track keys the importer reads; anything else on a track is reported once as ignored.
const READ_TRACK_KEYS: [&str; 24] = [
    "type",
    "format",
    "name",
    "id",
    "url",
    "path",
    "order",
    "height",
    "visible",
    "indexURL",
    "color",
    "altColor",
    "displayMode",
    "min",
    "max",
    "autoscale",
    "autoScale",
    "logScale",
    "graphType",
    "windowFunction",
    "showGenotypes",
    "siteColorMode",
    "duplicatesOption",
    "filename",
];

impl SessionDocument {
    /// Imports an IGV session in either of its formats: XML (first non-blank character `<`) or
    /// JSON.
    pub fn import_igv_any_with_report(text: &str) -> Result<IgvSessionImport, SessionError> {
        if text.trim_start().starts_with('<') {
            Self::import_igv_with_report(text)
        } else {
            Self::import_igv_json_with_report(text)
        }
    }

    #[allow(clippy::too_many_lines)]
    pub fn import_igv_json_with_report(json: &str) -> Result<IgvSessionImport, SessionError> {
        let value: Value =
            serde_json::from_str(json).map_err(|error| SessionError::Igv(error.to_string()))?;
        let session = value
            .as_object()
            .ok_or_else(|| SessionError::Igv("an IGV JSON session is a JSON object".to_owned()))?;
        let mut report = IgvImportReportBuilder::default();

        // igv.js allows several loci, as a string of them or as an array.
        let locus_text = match session.get("locus") {
            Some(Value::String(locus)) => Some(locus.clone()),
            Some(Value::Array(loci)) => Some(
                loci.iter()
                    .filter_map(Value::as_str)
                    .collect::<Vec<_>>()
                    .join(" "),
            ),
            _ => None,
        };
        let further_loci = super::igv::additional_igv_loci(locus_text.as_deref());
        let (locus, locus_resolution) = import_igv_locus(locus_text.as_deref(), &mut report);
        let mut document = Self::new(locus);
        super::igv::add_igv_locus_panels(&mut document, further_loci, &mut report);

        if let Some(genome) = text(session, "genome") {
            if infer_track_kind(genome) == TrackKind::Reference {
                document.reference = Some(source_from_string(genome.to_owned()));
                report.imported("genome FASTA -> RGV reference source");
            } else {
                document.genome_name = Some(genome.to_owned());
                report.approximated(
                    "genome identifier was retained as an assembly label; RGV resolves hosted genomes by that identifier",
                );
            }
        }
        if let Some(reference) = session.get("reference").and_then(Value::as_object) {
            let sequence = ["fastaURL", "twoBitURL"]
                .iter()
                .find_map(|key| text(reference, key));
            match sequence {
                Some(location) => {
                    document.reference = Some(source_from_string(location.to_owned()));
                    document.remote_reference_index_url = text(reference, "indexURL")
                        .filter(|index| {
                            (location.starts_with("http://") || location.starts_with("https://"))
                                && (index.starts_with("http://") || index.starts_with("https://"))
                        })
                        .map(str::to_owned);
                    report.imported("reference sequence -> RGV reference source");
                }
                None => {
                    report.ignored("reference has no fastaURL or twoBitURL and was not imported")
                }
            }
            if let Some(name) = text(reference, "name").or_else(|| text(reference, "id")) {
                document.genome_name = Some(name.to_owned());
            }
            if let Some(cytobands) = text(reference, "cytobandURL") {
                document.cytobands = Some(source_from_string(cytobands.to_owned()));
                report.imported("reference.cytobandURL -> RGV cytobands");
            }
            for key in reference.keys() {
                if !matches!(
                    key.as_str(),
                    "fastaURL" | "twoBitURL" | "indexURL" | "name" | "id" | "cytobandURL"
                ) {
                    report.ignored(format!("reference.{key} has no RGV project equivalent"));
                }
            }
        }

        if let Some(groups) = session.get("roi").and_then(Value::as_array) {
            let mut imported = 0_usize;
            for feature in groups
                .iter()
                .filter_map(|group| group.get("features")?.as_array())
                .flatten()
                .filter_map(Value::as_object)
            {
                let (Some(contig), Some(start), Some(end)) = (
                    text(feature, "chr"),
                    number(feature, "start"),
                    number(feature, "end"),
                ) else {
                    report.ignored("a region of interest without chr, start and end was ignored");
                    continue;
                };
                if !(start >= 0.0 && end > start) {
                    report.ignored("a region of interest with an empty interval was ignored");
                    continue;
                }
                imported += 1;
                document.regions_of_interest.push(RegionOfInterest {
                    id: imported as u64,
                    name: text(feature, "description")
                        .or_else(|| text(feature, "name"))
                        .map_or_else(|| format!("Region {imported}"), str::to_owned),
                    locus: SessionLocus {
                        contig: contig.to_owned(),
                        start: start as u64,
                        end: end as u64,
                    },
                    color: IMPORTED_REGION_COLOR,
                });
            }
            if imported > 0 {
                report.imported(format!("{imported} region(s) of interest"));
            }
        }

        let mut tracks = session
            .get("tracks")
            .and_then(Value::as_array)
            .map(|tracks| {
                tracks
                    .iter()
                    .filter_map(Value::as_object)
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default();
        // IGV's `order` is the drawing order; tracks without one keep their position.
        tracks.sort_by(|left, right| {
            let order = |track: &Map<String, Value>| number(track, "order").unwrap_or(0.0);
            order(left).total_cmp(&order(right))
        });
        let mut next_id = 1_u64;
        let mut seen_signal_sources = Vec::<String>::new();
        let mut imported_tracks = 0_usize;
        for track in tracks {
            let kind_name = text(track, "type").unwrap_or_default();
            if kind_name.eq_ignore_ascii_case("sequence") {
                // RGV always shows the reference; there is nothing to import.
                continue;
            }
            let Some(location) = text(track, "url").or_else(|| text(track, "path")) else {
                report.ignored(format!(
                    "a {} track without a url or path was ignored",
                    if kind_name.is_empty() {
                        "session"
                    } else {
                        kind_name
                    }
                ));
                continue;
            };
            for key in track.keys() {
                if !READ_TRACK_KEYS.contains(&key.as_str()) {
                    report.ignored(format!(
                        "tracks[].{key} has no exact RGV project equivalent"
                    ));
                }
            }
            let source = source_from_string(location.to_owned());
            if let TrackSource::Remote { url } = &source
                && !(url.starts_with("http://") || url.starts_with("https://"))
            {
                report.approximated(
                    "a track uses a remote scheme RGV cannot open yet; it was kept as a remote source",
                );
            }
            // The location decides the kind where its extension is known; otherwise `format`.
            let mut kind = infer_track_kind(location);
            if crate::classify_genomic_source(location).is_none()
                && let Some(format) = text(track, "format")
            {
                kind = infer_track_kind(&format!("track.{format}"));
            }
            let name = text(track, "name").map(str::to_owned).unwrap_or_else(|| {
                location
                    .rsplit(['/', '\\'])
                    .next()
                    .unwrap_or(location)
                    .to_owned()
            });
            let height = number(track, "height")
                .map(|height| height as f32)
                .filter(|height| *height > 0.0);
            let visible = boolean(track, "visible");

            if kind == TrackKind::Reference {
                if document.reference.is_none() {
                    document.reference = Some(source);
                }
                continue;
            }
            if kind == TrackKind::Alignment {
                let mut alignment =
                    SessionAlignmentTrack::new(TrackId::new(next_id), name.clone(), source);
                next_id = next_id.saturating_add(1);
                if let Some(index) = text(track, "indexURL") {
                    // RGV reads an explicit index over HTTP(S) for a remote alignment. Any
                    // other pairing falls back to the index beside the file.
                    let usable = matches!(alignment.source, TrackSource::Remote { .. })
                        && (index.starts_with("http://") || index.starts_with("https://"))
                        && url::Url::parse(index).is_ok_and(|url| url.host_str().is_some());
                    if usable {
                        alignment.remote_index_url = Some(index.to_owned());
                        report.imported("tracks[].indexURL -> RGV remote index URL");
                    } else {
                        report.approximated(
                            "tracks[].indexURL could not be used; RGV looks for the index beside the file",
                        );
                    }
                }
                // IGV's default (FILTER) is RGV's default for a new track.
                match text(track, "duplicatesOption")
                    .map(str::to_ascii_uppercase)
                    .as_deref()
                {
                    Some("SHOW") => {
                        alignment
                            .filters
                            .alignment_view_filter
                            .set_flag_hidden(AlignmentFlagPredicate::Duplicate, false);
                        report.imported("tracks[].duplicatesOption SHOW -> duplicates shown");
                    }
                    Some("TEXTURE") => {
                        alignment
                            .filters
                            .alignment_view_filter
                            .set_flag_hidden(AlignmentFlagPredicate::Duplicate, false);
                        report.approximated(
                            "tracks[].duplicatesOption TEXTURE -> duplicates shown without the texture",
                        );
                    }
                    _ => {}
                }
                apply_igv_common_track_state(
                    &mut alignment.name,
                    &mut alignment.visible,
                    &mut alignment.height,
                    None,
                    visible,
                    height,
                    &mut report,
                );
                document.alignment_tracks.push(alignment);
                imported_tracks += 1;
                continue;
            }
            // A multi-channel signal file appears once per channel in IGV. RGV opens the file's
            // default channel, so it is imported once.
            if kind == TrackKind::Quantitative {
                if seen_signal_sources.iter().any(|seen| seen == location) {
                    report.approximated(
                        "several tracks of one multi-channel signal file were imported as one track",
                    );
                    continue;
                }
                seen_signal_sources.push(location.to_owned());
            }
            let mut config = TrackConfig::new(TrackId::new(next_id), name, kind, source);
            next_id = next_id.saturating_add(1);
            apply_igv_common_track_state(
                &mut config.name,
                &mut config.visible,
                &mut config.height,
                None,
                visible,
                height,
                &mut report,
            );
            let primary = text(track, "color").and_then(color);
            let alternate = text(track, "altColor").and_then(color);
            let mode = text(track, "displayMode").and_then(display_mode);
            match kind {
                TrackKind::Quantitative => {
                    let settings = &mut config.quantitative;
                    if let Some([red, green, blue]) = primary {
                        settings.positive_color = [red, green, blue, 255];
                        report.imported("tracks[].color -> RGV signal colour");
                    }
                    if let Some([red, green, blue]) = alternate {
                        settings.negative_color = [red, green, blue, 255];
                    }
                    let autoscale =
                        boolean(track, "autoscale").or_else(|| boolean(track, "autoScale"));
                    if let (Some(minimum), Some(maximum)) =
                        (number(track, "min"), number(track, "max"))
                        && minimum < maximum
                    {
                        settings.fixed_minimum = minimum as f32;
                        settings.fixed_maximum = maximum as f32;
                        if autoscale != Some(true) {
                            settings.scale_mode = QuantitativeScaleMode::Fixed;
                            report.imported("tracks[].min/max -> RGV fixed data range");
                        }
                    }
                    if boolean(track, "logScale") == Some(true) {
                        settings.scale_transform = QuantitativeScaleTransform::SignedLog10;
                        report.imported("tracks[].logScale -> RGV log scale");
                    }
                    if let Some(graph) = text(track, "graphType") {
                        match graph.to_ascii_uppercase().as_str() {
                            "BAR_CHART" | "BAR" => {
                                settings.display_mode = QuantitativeDisplayMode::Bar
                            }
                            "LINE_PLOT" | "LINE" => {
                                settings.display_mode = QuantitativeDisplayMode::Line
                            }
                            "POINTS" | "SCATTER_PLOT" => {
                                settings.display_mode = QuantitativeDisplayMode::Point;
                            }
                            "HEATMAP" => settings.display_mode = QuantitativeDisplayMode::Heatmap,
                            _ => report.ignored(format!(
                                "tracks[].graphType {graph} has no RGV equivalent"
                            )),
                        }
                    }
                    if let Some(function) = text(track, "windowFunction") {
                        match function.to_ascii_lowercase().as_str() {
                            "mean" => settings.window_function = QuantitativeWindowFunction::Mean,
                            "max" => settings.window_function = QuantitativeWindowFunction::Maximum,
                            "min" => settings.window_function = QuantitativeWindowFunction::Minimum,
                            "none" => settings.window_function = QuantitativeWindowFunction::Raw,
                            _ => report.approximated(format!(
                                "tracks[].windowFunction {function} is not available; mean is used"
                            )),
                        }
                    }
                }
                TrackKind::Variant => {
                    if let Some(mode) = mode {
                        config.variant.display_mode = mode;
                        report.imported("tracks[].displayMode -> RGV display mode");
                    }
                    if let Some(show) = boolean(track, "showGenotypes") {
                        config.variant.show_genotypes = show;
                    }
                    match text(track, "siteColorMode")
                        .map(str::to_ascii_uppercase)
                        .as_deref()
                    {
                        Some("ALLELE_FREQUENCY") => {
                            config.variant.color_mode =
                                VariantColorMode::AlleleFrequency { bars: true };
                            report.imported("tracks[].siteColorMode -> RGV site colours");
                        }
                        Some("ALLELE_FRACTION") => {
                            config.variant.color_mode =
                                VariantColorMode::AlleleFraction { bars: true };
                            report.imported("tracks[].siteColorMode -> RGV site colours");
                        }
                        Some("NONE") | None => {}
                        Some(other) => report.ignored(format!(
                            "tracks[].siteColorMode {other} has no RGV equivalent"
                        )),
                    }
                }
                TrackKind::Feature | TrackKind::GeneModel => {
                    if let Some(mode) = mode {
                        config.feature.display_mode = mode;
                        report.imported("tracks[].displayMode -> RGV display mode");
                    }
                    if primary.is_some() {
                        config.feature.color = primary;
                        config.feature.negative_strand_color = alternate;
                        report.imported("tracks[].color -> RGV track colour");
                    }
                }
                _ => {}
            }
            document.tracks.push(config);
            imported_tracks += 1;
        }
        report.imported(format!(
            "{imported_tracks} track{} -> RGV data sources",
            if imported_tracks == 1 { "" } else { "s" }
        ));
        for key in session.keys() {
            if !matches!(
                key.as_str(),
                "genome" | "reference" | "locus" | "roi" | "tracks" | "version"
            ) {
                report.ignored(format!("{key} has no RGV project equivalent"));
            }
        }

        document.normalize_presentation();
        document.validate()?;
        Ok(IgvSessionImport {
            document,
            report: report.finish(),
            locus_resolution,
        })
    }
}
