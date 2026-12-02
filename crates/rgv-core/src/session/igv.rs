use super::{
    Event, IgvImportReportBuilder, IgvLocusResolution, IgvSessionImport, Reader,
    SessionAlignmentTrack, SessionDocument, SessionError, SessionLocus, TrackConfig, TrackId,
    TrackKind, TrackSource, classify_genomic_source,
};
use crate::{Locus, LocusRange};

impl SessionDocument {
    pub fn import_igv(xml: &str) -> Result<Self, SessionError> {
        Ok(Self::import_igv_with_report(xml)?.document)
    }

    #[allow(clippy::too_many_lines)]
    pub fn import_igv_with_report(xml: &str) -> Result<IgvSessionImport, SessionError> {
        #[derive(Default)]
        struct Resource {
            path: String,
            name: Option<String>,
            index: Option<String>,
        }

        #[derive(Default)]
        struct TrackState {
            id: Option<String>,
            name: Option<String>,
            visible: Option<bool>,
            height: Option<f32>,
            display: IgvTrackDisplay,
        }

        let mut reader = Reader::from_str(xml);
        reader.config_mut().trim_text(true);
        let mut locus = None;
        let mut genome = None;
        let mut resources = Vec::new();
        let mut track_states: Vec<TrackState> = Vec::new();
        let mut regions = Vec::new();
        let mut report = IgvImportReportBuilder::default();
        loop {
            match reader.read_event() {
                Ok(Event::Start(event) | Event::Empty(event)) => {
                    let element = String::from_utf8_lossy(event.name().as_ref()).into_owned();
                    let mut attributes = Vec::new();
                    for attribute in event.attributes().with_checks(false) {
                        let attribute =
                            attribute.map_err(|error| SessionError::Igv(error.to_string()))?;
                        let key = String::from_utf8_lossy(attribute.key.as_ref()).into_owned();
                        let value = attribute
                            .decoded_and_normalized_value(
                                quick_xml::XmlVersion::Implicit1_0,
                                reader.decoder(),
                            )
                            .map_err(|error| SessionError::Igv(error.to_string()))?
                            .into_owned();
                        attributes.push((key, value));
                    }
                    match element.as_str() {
                        "Session" | "Global" => {
                            for (key, value) in attributes {
                                match key.as_str() {
                                    "locus" => locus = Some(value),
                                    "genome" => genome = Some(value),
                                    "version" => report.imported(
                                        "Session.version accepted as IGV compatibility metadata",
                                    ),
                                    _ => report.ignored(format!(
                                        "{element}.{key} has no RGV project equivalent"
                                    )),
                                }
                            }
                        }
                        "Resources" => {
                            for (key, _) in attributes {
                                report.ignored(format!(
                                    "Resources.{key} has no RGV project equivalent"
                                ));
                            }
                        }
                        "Resource" => {
                            let mut resource = Resource::default();
                            for (key, value) in attributes {
                                match key.as_str() {
                                    "path" => resource.path = value,
                                    "name" | "label" if resource.name.is_none() => {
                                        resource.name = Some(value);
                                    }
                                    "index" => resource.index = Some(value),
                                    "url" => report.ignored(
                                        "Resource.url feature-link metadata is not imported",
                                    ),
                                    _ => report.ignored(format!(
                                        "Resource.{key} has no RGV project equivalent"
                                    )),
                                }
                            }
                            if resource.path.is_empty() {
                                report.ignored("Resource without a path was ignored");
                            } else {
                                resources.push(resource);
                            }
                        }
                        "Panel" => {
                            report.approximated(
                                "IGV panel placement was flattened into RGV's ordered track stack",
                            );
                            for (key, _) in attributes {
                                report.ignored(format!(
                                    "Panel.{key} is not preserved after panel flattening"
                                ));
                            }
                        }
                        "Track" => {
                            let mut state = TrackState::default();
                            for (key, value) in attributes {
                                match key.as_str() {
                                    "id" => state.id = Some(value),
                                    "name" | "displayName" if state.name.is_none() => {
                                        state.name = Some(value);
                                    }
                                    "visible" => match value.parse::<bool>() {
                                        Ok(value) => state.visible = Some(value),
                                        Err(_) => report.ignored(
                                            "Track.visible had an invalid Boolean value",
                                        ),
                                    },
                                    "height" => match value.parse::<f32>() {
                                        Ok(value) if value.is_finite() && value > 0.0 => {
                                            state.height = Some(value);
                                        }
                                        _ => report
                                            .ignored("Track.height had an invalid numeric value"),
                                    },
                                    "expand" => report.approximated(
                                        "Track.expand was not mapped because IGV and RGV density modes differ",
                                    ),
                                    "color" => state.display.color = parse_igv_color(&value),
                                    "altColor" => {
                                        state.display.alt_color = parse_igv_color(&value);
                                    }
                                    "displayMode" => {
                                        state.display.display_mode = parse_igv_display_mode(&value);
                                    }
                                    "autoScale" | "autoscale" => {
                                        state.display.auto_scale = value.parse().ok();
                                    }
                                    "windowFunction" => {
                                        state.display.window_function = Some(value);
                                    }
                                    "renderer" | "graphType" => {
                                        state.display.renderer = Some(value);
                                    }
                                    "siteColorMode" => {
                                        state.display.site_color_mode = Some(value);
                                    }
                                    _ => report.ignored(format!(
                                        "Track.{key} has no exact RGV project equivalent"
                                    )),
                                }
                            }
                            track_states.push(state);
                        }
                        // Both describe the Track element they sit inside, which is the one most
                        // recently opened.
                        "DataRange" => {
                            let (mut minimum, mut maximum) = (None, None);
                            for (key, value) in attributes {
                                match key.as_str() {
                                    "minimum" => minimum = value.parse::<f32>().ok(),
                                    "maximum" => maximum = value.parse::<f32>().ok(),
                                    "type" => {
                                        if let Some(state) = track_states.last_mut() {
                                            state.display.log_scale =
                                                value.eq_ignore_ascii_case("LOG");
                                        }
                                    }
                                    _ => report.ignored(format!(
                                        "DataRange.{key} has no RGV project equivalent"
                                    )),
                                }
                            }
                            if let (Some(state), Some(minimum), Some(maximum)) =
                                (track_states.last_mut(), minimum, maximum)
                                && minimum.is_finite()
                                && maximum.is_finite()
                                && minimum < maximum
                            {
                                state.display.data_range = Some((minimum, maximum));
                            }
                        }
                        "RenderOptions" => {
                            for (key, value) in attributes {
                                let Some(state) = track_states.last_mut() else {
                                    break;
                                };
                                match key.as_str() {
                                    "colorOption" => state.display.color_option = Some(value),
                                    "groupByOption" => state.display.group_by = Some(value),
                                    "viewPairs" => state.display.view_pairs = value.parse().ok(),
                                    "duplicatesOption" => {
                                        state.display.duplicates_option = Some(value);
                                    }
                                    _ => report.ignored(format!(
                                        "RenderOptions.{key} has no exact RGV project equivalent"
                                    )),
                                }
                            }
                        }
                        "Regions" => {}
                        "Region" => {
                            let (mut contig, mut start, mut end, mut description) =
                                (None, None, None, None);
                            for (key, value) in attributes {
                                match key.as_str() {
                                    "chromosome" => contig = Some(value),
                                    "start" => start = value.parse::<u64>().ok(),
                                    "end" => end = value.parse::<u64>().ok(),
                                    "description" => description = Some(value),
                                    _ => {}
                                }
                            }
                            match (contig, start, end) {
                                (Some(contig), Some(start), Some(end)) if start < end => {
                                    regions.push((contig, start, end, description));
                                }
                                _ => report.ignored(
                                    "a Region without a chromosome and a non-empty interval was ignored",
                                ),
                            }
                        }
                        _ => {
                            report.ignored(format!("IGV element <{element}> was ignored"));
                            for (key, _) in attributes {
                                report.ignored(format!(
                                    "{element}.{key} was ignored with its containing element"
                                ));
                            }
                        }
                    }
                }
                Ok(Event::Eof) => break,
                Ok(_) => {}
                Err(error) => return Err(SessionError::Igv(error.to_string())),
            }
        }
        // A locus RGV cannot place exactly must not fail the whole import:
        // the sources and track state are still worth opening.
        let further_loci = additional_igv_loci(locus.as_deref());
        let (locus, locus_resolution) = import_igv_locus(locus.as_deref(), &mut report);
        let mut document = Self::new(locus);
        add_igv_locus_panels(&mut document, further_loci, &mut report);
        for (index, (contig, start, end, description)) in regions.into_iter().enumerate() {
            document.regions_of_interest.push(super::RegionOfInterest {
                id: index as u64 + 1,
                name: description
                    .filter(|description| !description.trim().is_empty())
                    .unwrap_or_else(|| format!("Region {}", index + 1)),
                locus: SessionLocus { contig, start, end },
                color: IMPORTED_REGION_COLOR,
            });
        }
        if !document.regions_of_interest.is_empty() {
            report.imported(format!(
                "{} region(s) of interest",
                document.regions_of_interest.len()
            ));
        }
        if let Some(genome) = genome {
            if infer_track_kind(&genome) == TrackKind::Reference {
                document.reference = Some(source_from_string(genome));
                report.imported("Session.genome FASTA -> RGV reference source");
            } else {
                document.genome_name = Some(genome);
                report.approximated(
                    "Session.genome identifier was retained as an assembly label; RGV did not infer a reference file",
                );
            }
        }
        let mut next_id = 1_u64;
        let resource_count = resources.len();
        for resource in resources {
            let source = source_from_string(resource.path.clone());
            if let TrackSource::Remote { url } = &source
                && !(url.starts_with("http://") || url.starts_with("https://"))
            {
                report.approximated(
                    "Resource.path uses a remote scheme RGV cannot open yet; it was kept as a remote source instead of a local path",
                );
            }
            let kind = infer_track_kind(&resource.path);
            let default_name = resource
                .path
                .rsplit(['/', '\\'])
                .next()
                .unwrap_or(&resource.path)
                .to_owned();
            let name = resource.name.unwrap_or(default_name);
            // An explicit index is used where RGV can: over HTTP(S), for a remote source.
            let index = resource.index.filter(|index| {
                let usable = matches!(source, TrackSource::Remote { .. })
                    && (index.starts_with("http://") || index.starts_with("https://"));
                if usable {
                    report.imported("Resource.index -> RGV remote index URL");
                } else {
                    report.approximated(
                        "Resource.index could not be used; RGV looks for the index beside the file",
                    );
                }
                usable
            });
            if kind == TrackKind::Alignment {
                let mut track = SessionAlignmentTrack::new(TrackId::new(next_id), name, source);
                track.remote_index_url = index;
                document.alignment_tracks.push(track);
                next_id = next_id.saturating_add(1);
            } else if kind == TrackKind::Reference && document.reference.is_none() {
                document.reference = Some(source);
            } else {
                let mut track = TrackConfig::new(TrackId::new(next_id), name, kind, source);
                track.remote_index_url = index.filter(|_| kind == TrackKind::Variant);
                document.tracks.push(track);
                next_id = next_id.saturating_add(1);
            }
        }
        report.imported(format!(
            "{} Resource.path entr{} -> RGV data sources",
            resource_count,
            if resource_count == 1 { "y" } else { "ies" }
        ));
        for state in track_states {
            let Some(id) = state.id.as_deref() else {
                report.ignored("Track without an id could not be associated with a Resource");
                continue;
            };
            let derived_alignment = [
                ("_coverage", true),
                ("_junctions", false),
                ("_splice_junctions", false),
            ]
            .into_iter()
            .find_map(|(suffix, coverage)| id.strip_suffix(suffix).map(|base| (base, coverage)));
            if let Some((base, coverage)) = derived_alignment
                && let Some(track) = document
                    .alignment_tracks
                    .iter_mut()
                    .find(|track| track_source_location(&track.source) == base)
            {
                if let Some(visible) = state.visible {
                    if coverage {
                        track.filters.show_coverage = visible;
                    } else {
                        track.filters.show_junctions = visible;
                    }
                }
                report.approximated(if coverage {
                    "IGV coverage subtrack visibility -> RGV alignment coverage visibility"
                } else {
                    "IGV junction subtrack visibility -> RGV alignment junction visibility"
                });
                if state.name.is_some() || state.height.is_some() {
                    report.ignored(
                        "Derived IGV coverage/junction name and height were not applied independently",
                    );
                }
                state.display.report_unused(&[], &mut report);
                continue;
            }
            if let Some(track) = document
                .alignment_tracks
                .iter_mut()
                .find(|track| track_source_location(&track.source) == id)
            {
                state
                    .display
                    .apply_to_alignment(&mut track.filters, &mut report);
                apply_igv_common_track_state(
                    &mut track.name,
                    &mut track.visible,
                    &mut track.height,
                    state.name,
                    state.visible,
                    state.height,
                    &mut report,
                );
                continue;
            }
            if let Some(track) = document
                .tracks
                .iter_mut()
                .find(|track| track_source_location(&track.source) == id)
            {
                state.display.apply_to_track(track, &mut report);
                apply_igv_common_track_state(
                    &mut track.name,
                    &mut track.visible,
                    &mut track.height,
                    state.name,
                    state.visible,
                    state.height,
                    &mut report,
                );
                continue;
            }
            state.display.report_unused(&[], &mut report);
            report.ignored("Track configuration did not match a Resource and was ignored");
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

/// Fill of an imported region of interest, RGV's default region colour.
pub(super) const IMPORTED_REGION_COLOR: [u8; 4] = [45, 92, 175, 48];

/// `r,g,b`, `rgb(r,g,b)` or `#rrggbb`, as IGV writes colours.
pub(super) fn parse_igv_color(value: &str) -> Option<[u8; 3]> {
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

pub(super) fn parse_igv_display_mode(value: &str) -> Option<crate::FeatureDisplayMode> {
    match value.to_ascii_uppercase().as_str() {
        "COLLAPSED" => Some(crate::FeatureDisplayMode::Collapsed),
        "SQUISHED" => Some(crate::FeatureDisplayMode::Squished),
        "EXPANDED" | "FULL" => Some(crate::FeatureDisplayMode::Expanded),
        _ => None,
    }
}

/// The display settings of one IGV track that RGV has an equivalent for, as read from a `Track`
/// element and the `DataRange` and `RenderOptions` inside it.
#[derive(Default)]
struct IgvTrackDisplay {
    color: Option<[u8; 3]>,
    alt_color: Option<[u8; 3]>,
    display_mode: Option<crate::FeatureDisplayMode>,
    auto_scale: Option<bool>,
    window_function: Option<String>,
    renderer: Option<String>,
    data_range: Option<(f32, f32)>,
    log_scale: bool,
    site_color_mode: Option<String>,
    color_option: Option<String>,
    group_by: Option<String>,
    view_pairs: Option<bool>,
    duplicates_option: Option<String>,
}

impl IgvTrackDisplay {
    /// Reports every setting that was read but that the track's kind has no use for, so
    /// nothing in the session is dropped without a note. `used` names those that were applied.
    fn report_unused(&self, used: &[&str], report: &mut IgvImportReportBuilder) {
        for (name, present) in [
            ("Track.color", self.color.is_some()),
            ("Track.altColor", self.alt_color.is_some()),
            ("Track.displayMode", self.display_mode.is_some()),
            ("Track.autoScale", self.auto_scale.is_some()),
            ("Track.windowFunction", self.window_function.is_some()),
            ("Track.renderer", self.renderer.is_some()),
            ("DataRange.minimum", self.data_range.is_some()),
            ("DataRange.maximum", self.data_range.is_some()),
            ("Track.siteColorMode", self.site_color_mode.is_some()),
            ("RenderOptions.colorOption", self.color_option.is_some()),
            ("RenderOptions.groupByOption", self.group_by.is_some()),
            ("RenderOptions.viewPairs", self.view_pairs.is_some()),
            (
                "RenderOptions.duplicatesOption",
                self.duplicates_option.is_some(),
            ),
        ] {
            if present && !used.contains(&name) {
                report.ignored(format!("{name} does not apply to this kind of RGV track"));
            }
        }
    }

    fn apply_to_alignment(
        &self,
        filters: &mut super::SessionFilters,
        report: &mut IgvImportReportBuilder,
    ) {
        use crate::{AlignmentColorMode as Color, AlignmentGroupMode as Group};
        if let Some(pairs) = self.view_pairs {
            filters.view_as_pairs = pairs;
            report.imported("RenderOptions.viewPairs -> RGV view as pairs");
        }
        if let Some(option) = &self.color_option {
            let mode = match option.to_ascii_uppercase().as_str() {
                "NONE" => Some(Color::None),
                "READ_STRAND" => Some(Color::Strand),
                "FIRST_OF_PAIR_STRAND" => Some(Color::FirstOfPairStrand),
                "INSERT_SIZE" => Some(Color::TemplateLength),
                "PAIR_ORIENTATION" => Some(Color::PairOrientation),
                "UNEXPECTED_PAIR" | "INSERT_SIZE_AND_ORIENTATION" => Some(Color::UnexpectedPair),
                "READ_GROUP" => Some(Color::ReadGroup),
                "SAMPLE" => Some(Color::Sample),
                "LIBRARY" => Some(Color::Library),
                "READ_ORDER" => Some(Color::ReadOrder),
                "MOVIE" => Some(Color::Movie),
                "ZMW" => Some(Color::Zmw),
                "SPLIT" => Some(Color::Split),
                "YC_TAG" => Some(Color::RgbTag),
                "READ_NAME" => Some(Color::ReadName),
                _ => None,
            };
            match mode {
                Some(mode) => {
                    filters.alignment_color_mode = mode;
                    report.imported("RenderOptions.colorOption -> RGV alignment colour mode");
                }
                None => report.ignored(format!(
                    "RenderOptions.colorOption {option} was not mapped to an RGV colour mode"
                )),
            }
        }
        if let Some(option) = &self.group_by {
            let mode = match option.to_ascii_uppercase().as_str() {
                "NONE" => Some(Group::None),
                "STRAND" => Some(Group::Strand),
                "FIRST_OF_PAIR_STRAND" => Some(Group::FirstOfPairStrand),
                "READ_GROUP" => Some(Group::ReadGroup),
                "PAIR_ORIENTATION" => Some(Group::PairOrientation),
                "MATE_CHROMOSOME" => Some(Group::MateContig),
                "CHIMERIC" => Some(Group::Chimeric),
                "SUPPLEMENTARY" => Some(Group::Supplementary),
                "READ_ORDER" => Some(Group::ReadOrder),
                "PHASE" => Some(Group::Haplotype),
                "SAMPLE" => Some(Group::Sample),
                "LIBRARY" => Some(Group::Library),
                "MOVIE" => Some(Group::Movie),
                "ZMW" => Some(Group::Zmw),
                "MAPPING_QUALITY" => Some(Group::MappingQuality),
                "DUPLICATE" => Some(Group::Duplicate),
                _ => None,
            };
            match mode {
                Some(mode) => {
                    filters.alignment_group_mode = mode;
                    report.imported("RenderOptions.groupByOption -> RGV alignment grouping");
                }
                None => report.ignored(format!(
                    "RenderOptions.groupByOption {option} was not mapped to an RGV grouping"
                )),
            }
        }
        if self.duplicates_option.as_deref().is_some_and(|option| {
            option.eq_ignore_ascii_case("SHOW") || option.eq_ignore_ascii_case("TEXTURE")
        }) {
            filters
                .alignment_view_filter
                .set_flag_hidden(crate::AlignmentFlagPredicate::Duplicate, false);
            report.imported("RenderOptions.duplicatesOption -> duplicates shown");
        }
        self.report_unused(
            &[
                "RenderOptions.colorOption",
                "RenderOptions.groupByOption",
                "RenderOptions.viewPairs",
                "RenderOptions.duplicatesOption",
            ],
            report,
        );
    }

    fn apply_to_track(&self, track: &mut TrackConfig, report: &mut IgvImportReportBuilder) {
        use crate::{QuantitativeDisplayMode as Mode, QuantitativeWindowFunction as Window};
        match track.kind {
            TrackKind::Quantitative => {
                let settings = &mut track.quantitative;
                if let Some([red, green, blue]) = self.color {
                    settings.positive_color = [red, green, blue, 255];
                    report.imported("Track.color -> RGV signal colour");
                }
                if let Some([red, green, blue]) = self.alt_color {
                    settings.negative_color = [red, green, blue, 255];
                }
                if let Some((minimum, maximum)) = self.data_range {
                    settings.fixed_minimum = minimum;
                    settings.fixed_maximum = maximum;
                    if self.auto_scale != Some(true) {
                        settings.scale_mode = crate::QuantitativeScaleMode::Fixed;
                        report.imported("DataRange minimum/maximum -> RGV fixed data range");
                    }
                }
                if self.log_scale {
                    settings.scale_transform = crate::QuantitativeScaleTransform::SignedLog10;
                    report.imported("DataRange type LOG -> RGV log scale");
                }
                if let Some(renderer) = &self.renderer {
                    match renderer.to_ascii_uppercase().as_str() {
                        "BAR_CHART" | "BAR" => settings.display_mode = Mode::Bar,
                        "LINE_PLOT" | "LINE" => settings.display_mode = Mode::Line,
                        "SCATTER_PLOT" | "POINTS" => settings.display_mode = Mode::Point,
                        "HEATMAP" => settings.display_mode = Mode::Heatmap,
                        _ => report
                            .ignored(format!("Track.renderer {renderer} has no RGV equivalent")),
                    }
                }
                if let Some(function) = &self.window_function {
                    match function.to_ascii_lowercase().as_str() {
                        "mean" => settings.window_function = Window::Mean,
                        "max" => settings.window_function = Window::Maximum,
                        "min" => settings.window_function = Window::Minimum,
                        "none" => settings.window_function = Window::Raw,
                        _ => report.approximated(format!(
                            "Track.windowFunction {function} is not available; mean is used"
                        )),
                    }
                }
            }
            TrackKind::Variant => {
                if let Some(mode) = self.display_mode {
                    track.variant.display_mode = mode;
                    report.imported("Track.displayMode -> RGV display mode");
                }
                match self
                    .site_color_mode
                    .as_deref()
                    .map(str::to_ascii_uppercase)
                    .as_deref()
                {
                    Some("ALLELE_FREQUENCY") => {
                        track.variant.color_mode =
                            crate::VariantColorMode::AlleleFrequency { bars: true };
                    }
                    Some("ALLELE_FRACTION") => {
                        track.variant.color_mode =
                            crate::VariantColorMode::AlleleFraction { bars: true };
                    }
                    _ => {}
                }
            }
            TrackKind::Feature | TrackKind::GeneModel => {
                if let Some(mode) = self.display_mode {
                    track.feature.display_mode = mode;
                    report.imported("Track.displayMode -> RGV display mode");
                }
                if self.color.is_some() {
                    track.feature.color = self.color;
                    track.feature.negative_strand_color = self.alt_color;
                    report.imported("Track.color -> RGV track colour");
                }
            }
            _ => {}
        }
        let used: &[&str] = match track.kind {
            TrackKind::Quantitative => &[
                "Track.color",
                "Track.altColor",
                "Track.autoScale",
                "Track.windowFunction",
                "Track.renderer",
                "DataRange.minimum",
                "DataRange.maximum",
            ],
            TrackKind::Variant => &["Track.displayMode", "Track.siteColorMode"],
            TrackKind::Feature | TrackKind::GeneModel => {
                &["Track.color", "Track.altColor", "Track.displayMode"]
            }
            _ => &[],
        };
        self.report_unused(used, report);
    }
}

/// The loci after the first of a multi-locus `Session.locus`, for those that are plain
/// intervals. IGV separates the loci of a multi-locus view with whitespace.
pub(super) fn additional_igv_loci(raw: Option<&str>) -> Vec<SessionLocus> {
    let Some(raw) = raw else {
        return Vec::new();
    };
    let tokens = raw.split_whitespace().collect::<Vec<_>>();
    // `chr1 100 200` is one locus, not three.
    if matches!(tokens.len(), 2 | 3)
        && tokens[1..]
            .iter()
            .all(|token| crate::locus::is_coordinate(token))
    {
        return Vec::new();
    }
    tokens
        .iter()
        .skip(1)
        .filter_map(|token| match Locus::parse(token).ok()? {
            Locus {
                contig,
                range: LocusRange::Interval { start, end },
            } => Some(SessionLocus { contig, start, end }),
            _ => None,
        })
        .collect()
}

/// Opens each further locus of a multi-locus IGV view as an RGV panel, up to the panel limit.
pub(super) fn add_igv_locus_panels(
    document: &mut SessionDocument,
    loci: Vec<SessionLocus>,
    report: &mut IgvImportReportBuilder,
) {
    if loci.is_empty() {
        return;
    }
    let total = loci.len() + 1;
    for locus in loci {
        if document.panels.len() >= super::MAXIMUM_VIEW_PANELS {
            report.approximated(format!(
                "the session shows {total} loci; RGV opened the first {}",
                super::MAXIMUM_VIEW_PANELS
            ));
            return;
        }
        let id = crate::PanelId::new(document.panels.len() as u64 + 1);
        document
            .panels
            .push(super::SessionViewPanel::new(id, locus));
    }
    report.imported(format!("{} loci -> RGV panels", document.panels.len()));
}

fn track_source_location(source: &TrackSource) -> &str {
    match source {
        TrackSource::Local { path } => path,
        TrackSource::Remote { url } => url,
    }
}

pub(super) fn apply_igv_common_track_state(
    target_name: &mut String,
    target_visible: &mut bool,
    target_height: &mut f32,
    name: Option<String>,
    visible: Option<bool>,
    height: Option<f32>,
    report: &mut IgvImportReportBuilder,
) {
    if let Some(name) = name {
        if name.trim().is_empty() {
            report.ignored("Track.name was blank and the Resource name was retained");
        } else {
            *target_name = name;
            report.imported("Track.name -> RGV track name");
        }
    }
    if let Some(visible) = visible {
        *target_visible = visible;
        report.imported("Track.visible -> RGV track visibility");
    }
    if let Some(height) = height {
        let bounded = height.clamp(26.0, 4_096.0);
        *target_height = bounded;
        if (bounded - height).abs() > f32::EPSILON {
            report.approximated("Track.height was clamped to RGV's safe track-height range");
        } else {
            report.imported("Track.height -> RGV track height");
        }
    }
}

/// Bases shown on each side of a single-position IGV locus.
const IGV_POSITION_FLANK: u64 = 20;

/// Translates `Session.locus` into a session locus plus an account of how
/// faithful that locus is. Never fails: an unplaceable locus yields a
/// placeholder and a report notice.
pub(super) fn import_igv_locus(
    raw: Option<&str>,
    report: &mut IgvImportReportBuilder,
) -> (SessionLocus, IgvLocusResolution) {
    let unresolved = |requested: &str| {
        (
            SessionLocus {
                contig: "All".to_owned(),
                start: 0,
                end: 1,
            },
            IgvLocusResolution::Unresolved {
                requested: requested.to_owned(),
            },
        )
    };
    let Some(raw) = raw.map(str::trim).filter(|raw| !raw.is_empty()) else {
        report.approximated("IGV session has no locus; RGV opens its default locus");
        return unresolved("");
    };
    // IGV separates the loci of a multi-locus view with whitespace. A single
    // `chr1 100 200` is one locus and is recognised by the canonical parser.
    let tokens = raw.split_whitespace().collect::<Vec<_>>();
    let coordinate_form = matches!(tokens.len(), 2 | 3)
        && tokens[1..]
            .iter()
            .all(|token| crate::locus::is_coordinate(token));
    let several = tokens.len() > 1 && !coordinate_form;
    let candidate = Locus::parse(if several { tokens[0] } else { raw });
    let Ok(locus) = candidate else {
        report.ignored("Session.locus was not a valid locus; RGV opens its default locus");
        return unresolved(raw);
    };
    if several {
        report.approximated(
            "Session.locus listed several loci; the first is the active panel, and the others that are plain intervals open as further panels",
        );
    }
    match locus.range {
        LocusRange::Interval { start, end } => {
            report.imported("Session.locus -> active RGV locus");
            (
                SessionLocus {
                    contig: locus.contig,
                    start,
                    end,
                },
                IgvLocusResolution::Interval,
            )
        }
        LocusRange::Position(position) => {
            report.imported("Session.locus position -> active RGV locus window");
            (
                SessionLocus {
                    contig: locus.contig,
                    start: position.saturating_sub(IGV_POSITION_FLANK),
                    end: position
                        .saturating_add(1)
                        .saturating_add(IGV_POSITION_FLANK),
                },
                IgvLocusResolution::Interval,
            )
        }
        LocusRange::WholeContig if locus.contig.eq_ignore_ascii_case("all") => {
            // RGV has a whole-genome view of its own: the session opens on it once the genome
            // is known, or on the default locus for a genome with a single chromosome.
            (
                SessionLocus {
                    contig: crate::WHOLE_GENOME_CONTIG.to_owned(),
                    start: 0,
                    end: 1,
                },
                IgvLocusResolution::Named {
                    name: crate::WHOLE_GENOME_CONTIG.to_owned(),
                },
            )
        }
        LocusRange::WholeContig => {
            report.approximated(
                "Session.locus named a whole contig or a feature without coordinates; RGV resolves it after the reference is known",
            );
            (
                SessionLocus {
                    contig: locus.contig.clone(),
                    start: 0,
                    end: 1,
                },
                IgvLocusResolution::Named { name: locus.contig },
            )
        }
    }
}

/// `http(s)` and the cloud/FTP schemes are remote; `file://` URLs become
/// local paths. Anything else, including Windows drive paths, is local.
pub(super) fn source_from_string(value: String) -> TrackSource {
    let Some((scheme, _)) = value.split_once("://") else {
        return TrackSource::Local { path: value };
    };
    match scheme.to_ascii_lowercase().as_str() {
        "file" => {
            let path = url::Url::parse(&value)
                .ok()
                .and_then(|url| url.to_file_path().ok())
                .map_or_else(
                    || value["file://".len()..].to_owned(),
                    |path| path.display().to_string(),
                );
            TrackSource::Local { path }
        }
        "http" | "https" | "s3" | "gs" | "ftp" | "ftps" | "az" | "abfs" | "abfss" | "drs" => {
            TrackSource::Remote { url: value }
        }
        _ => TrackSource::Local { path: value },
    }
}

pub(super) fn infer_track_kind(path: &str) -> TrackKind {
    classify_genomic_source(path).map_or(TrackKind::Feature, crate::ClassifiedGenomicSource::kind)
}
