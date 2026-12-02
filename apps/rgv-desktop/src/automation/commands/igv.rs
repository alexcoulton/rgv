//! Running a line of an IGV batch script.
//!
//! A statement ([`rgv_automation::igv_batch::IgvStatement`]) is turned here into the RGV
//! automation command it stands for, using what is open now: IGV's `sort` and `group` act on
//! every alignment track, `remove` names a track, `goto` takes a locus or a gene. The command
//! is then run by the same executor as any other, so a script does nothing an automation
//! batch could not. A failure is reported with the script's line.

use std::path::PathBuf;
use std::time::Instant;

use rgv_automation::igv_batch::IgvStatement;
use rgv_automation::{
    AutomationCommand, AutomationErrorCode, AutomationOptionScope, AutomationSnapshotFormat,
    AutomationViewportOperation,
};
use rgv_core::{AlignmentGroupMode, AlignmentSortMode, TrackId, TrackSource};

use crate::Viewer;
use crate::automation::runner::AutomationExecution;

/// What a statement comes to: a command to run, or something already done.
pub(crate) enum IgvResolved {
    Command(Box<AutomationCommand>),
    Done(String),
}

/// A file or URL as a script writes it.
pub(crate) fn igv_source(location: &str) -> TrackSource {
    if location.contains("://") {
        TrackSource::Remote {
            url: location.to_owned(),
        }
    } else {
        TrackSource::Local {
            path: location.to_owned(),
        }
    }
}

/// An option as IGV compares one: `READ_GROUP`, `readGroup` and `read_group` are the same.
fn igv_option(option: &str) -> String {
    option.replace('_', "").to_ascii_lowercase()
}

/// A SAM tag as a script writes one (`HP`), as its two bytes.
pub(crate) fn igv_tag(tag: &str) -> Result<[u8; 2], String> {
    match tag.as_bytes() {
        [first, second] if first.is_ascii_alphabetic() && second.is_ascii_alphanumeric() => {
            Ok([*first, *second])
        }
        _ => Err(format!(
            "{tag} is not a SAM tag: a tag is a letter followed by a letter or digit"
        )),
    }
}

/// IGV's `colorBy` options that RGV has a colouring for.
pub(crate) fn igv_color_mode(
    option: &str,
    tag: Option<&str>,
) -> Result<rgv_core::AlignmentColorMode, String> {
    use rgv_core::AlignmentColorMode as Mode;
    Ok(match igv_option(option).as_str() {
        "none" => Mode::None,
        "readstrand" | "strand" => Mode::Strand,
        "firstofpairstrand" => Mode::FirstOfPairStrand,
        "insertsize" => Mode::TemplateLength,
        "pairorientation" => Mode::PairOrientation,
        "unexpectedpair" => Mode::UnexpectedPair,
        "readorder" => Mode::ReadOrder,
        "sample" => Mode::Sample,
        "readgroup" => Mode::ReadGroup,
        "library" => Mode::Library,
        "movie" => Mode::Movie,
        "zmw" => Mode::Zmw,
        "split" => Mode::Split,
        "yctag" => Mode::RgbTag,
        "molecularannotation" => Mode::MolecularAnnotations,
        "bisulfite" => Mode::Bisulfite(rgv_core::BisulfiteContext::default()),
        "phase" | "haplotype" => Mode::Haplotype,
        "tag" => Mode::Tag(igv_tag(
            tag.ok_or("`colorBy TAG` needs the tag, as in `colorBy TAG HP`")?,
        )?),
        other => {
            return Err(format!(
                "`colorBy {other}` is not supported: RGV colours by NONE, READ_STRAND, \
                 FIRST_OF_PAIR_STRAND, INSERT_SIZE, PAIR_ORIENTATION, UNEXPECTED_PAIR, \
                 READ_ORDER, SAMPLE, READ_GROUP, LIBRARY, MOVIE, ZMW, SPLIT, YC_TAG, \
                 MOLECULAR_ANNOTATION, BISULFITE or TAG <tag>"
            ));
        }
    })
}

/// The index of a local file as a script names it: accepted when it is one of the places RGV
/// looks for that file's index anyway.
fn local_index_is_beside(file: &str, index: &str) -> bool {
    let beside = |suffix: &str| format!("{file}{suffix}") == index;
    let replaced = |suffix: &str| {
        std::path::Path::new(file)
            .with_extension(suffix)
            .to_string_lossy()
            == index
    };
    [".bai", ".csi", ".crai", ".tbi", ".idx", ".fai"]
        .into_iter()
        .any(beside)
        || ["bai", "crai"].into_iter().any(replaced)
}

/// IGV's `sort` options that RGV has an order for.
pub(crate) fn igv_sort_mode(option: &str) -> Result<AlignmentSortMode, String> {
    Ok(match igv_option(option).as_str() {
        // The tag itself is given beside the mode, and overrides it.
        "tag" => AlignmentSortMode::Start,
        "sample" => AlignmentSortMode::Sample,
        "library" => AlignmentSortMode::Library,
        "readorder" => AlignmentSortMode::ReadOrder,
        "matechr" | "matechromosome" => AlignmentSortMode::MateContig,
        "supplementary" => AlignmentSortMode::Supplementary,
        "position" | "start" => AlignmentSortMode::Start,
        "strand" => AlignmentSortMode::Strand,
        "firstofpairstrand" => AlignmentSortMode::FirstOfPairStrand,
        "quality" | "mappingquality" => AlignmentSortMode::MappingQuality,
        "readname" => AlignmentSortMode::ReadName,
        "readgroup" => AlignmentSortMode::ReadGroup,
        "haplotype" | "phase" => AlignmentSortMode::Haplotype,
        "alignedreadlength" => AlignmentSortMode::AlignedLength,
        "insertsize" => AlignmentSortMode::TemplateLength,
        "pairorientation" => AlignmentSortMode::PairOrientation,
        other => {
            return Err(format!(
                "`sort {other}` is not supported: RGV sorts by position, strand, \
                 firstOfPairStrand, quality, readName, readGroup, haplotype, \
                 alignedReadLength, insertSize or pairOrientation"
            ));
        }
    })
}

/// IGV's `group` options that RGV has a grouping for.
pub(crate) fn igv_group_mode(option: &str) -> Result<AlignmentGroupMode, String> {
    Ok(match igv_option(option).as_str() {
        "none" => AlignmentGroupMode::None,
        "strand" => AlignmentGroupMode::Strand,
        "readgroup" => AlignmentGroupMode::ReadGroup,
        "haplotype" | "phase" => AlignmentGroupMode::Haplotype,
        "chimeric" => AlignmentGroupMode::Chimeric,
        "supplementary" => AlignmentGroupMode::Supplementary,
        "pairorientation" => AlignmentGroupMode::PairOrientation,
        "matechr" | "matechromosome" | "chromosome" => AlignmentGroupMode::MateContig,
        "sample" => AlignmentGroupMode::Sample,
        "library" => AlignmentGroupMode::Library,
        "firstofpairstrand" => AlignmentGroupMode::FirstOfPairStrand,
        "readorder" => AlignmentGroupMode::ReadOrder,
        "movie" => AlignmentGroupMode::Movie,
        "zmw" => AlignmentGroupMode::Zmw,
        "linked" => AlignmentGroupMode::Linked,
        "mappingquality" => AlignmentGroupMode::MappingQuality,
        "duplicate" => AlignmentGroupMode::Duplicate,
        "referenceconcordance" => AlignmentGroupMode::ReferenceConcordance,
        "baseatpos" => AlignmentGroupMode::Base,
        "insertionatpos" => AlignmentGroupMode::Insertion,
        other => {
            return Err(format!(
                "`group {other}` is not supported: RGV groups by none, strand, readGroup, \
                 sample, library, haplotype, chimeric, supplementary, pairOrientation, \
                 mateChr, firstOfPairStrand, readOrder, movie, zmw, linked, mappingQuality, \
                 duplicate, referenceConcordance, base_at_pos, insertion_at_pos or tag <tag>"
            ));
        }
    })
}

/// The file name IGV gives a snapshot that is not named: the locus, made safe for a file.
pub(crate) fn igv_snapshot_name(locus: &str) -> String {
    let safe = locus
        .chars()
        .map(|character| {
            if character.is_ascii_alphanumeric() || character == '.' || character == '-' {
                character
            } else {
                '_'
            }
        })
        .collect::<String>();
    format!("{safe}.png")
}

impl Viewer {
    /// Runs one statement of an IGV script as the automation command it stands for.
    pub(crate) fn execute_igv_statement(
        &mut self,
        command_index: usize,
        line: u32,
        statement: IgvStatement,
        now: Instant,
    ) -> AutomationExecution {
        let located = |message: String| {
            if line == 0 {
                message
            } else {
                format!("IGV batch line {line}: {message}")
            }
        };
        match self.igv_statement_command(&statement) {
            Ok(IgvResolved::Done(message)) => AutomationExecution::Complete {
                message,
                data: serde_json::Value::Null,
            },
            Ok(IgvResolved::Command(command)) => {
                match self.execute_automation_command(command_index, *command, now) {
                    AutomationExecution::Failed { code, message } => AutomationExecution::Failed {
                        code,
                        message: located(message),
                    },
                    other => other,
                }
            }
            Err(message) => AutomationExecution::Failed {
                code: AutomationErrorCode::UnsupportedCommand,
                message: located(message),
            },
        }
    }

    /// Runs an IGV batch script in this window. Nothing runs unless every line can; the
    /// results are written beside the script as `<script>.report.json`.
    pub(crate) fn run_igv_batch_script(&mut self, path: &std::path::Path) {
        if self.automation.is_some() {
            self.report_error("Another automation run is in progress; wait for it to finish");
            return;
        }
        let batch = std::fs::read_to_string(path)
            .map_err(|error| error.to_string())
            .and_then(|text| {
                rgv_automation::igv_batch::igv_batch_commands(&text)
                    .map_err(|error| error.to_string())
            });
        match batch {
            Ok(batch) => {
                let lines = batch.commands.len();
                self.automation = Some(
                    crate::automation::runner::AutomationRunner::new_with_telemetry(
                        batch,
                        path.with_extension("report.json"),
                        None,
                        rgv_automation::AutomationEnvironmentTelemetry::default(),
                    ),
                );
                self.session.data_status = format!("Running {} ({lines} steps)…", path.display());
                self.mark_display_dirty("IGV batch script started");
                self.window.request_redraw();
            }
            Err(error) => {
                self.report_error(format!("{}: {error}", path.display()));
            }
        }
    }

    /// The annotation tracks a track command applies to: the one named, when it is of one of
    /// `kinds`, or every track of those kinds. `what` names the kinds in a message.
    fn igv_annotation_tracks(
        &self,
        track: Option<&str>,
        kinds: &[rgv_core::TrackKind],
        what: &str,
    ) -> Result<Vec<(TrackId, rgv_core::TrackKind)>, String> {
        let tracks = self.session.tracks.tracks();
        match track {
            Some(name) => {
                let found = tracks
                    .iter()
                    .find(|candidate| candidate.name == name)
                    .ok_or_else(|| format!("no annotation track is named {name}"))?;
                if kinds.contains(&found.kind) {
                    Ok(vec![(found.id, found.kind)])
                } else {
                    Err(format!("{name} is not {what}"))
                }
            }
            None => {
                let all = tracks
                    .iter()
                    .filter(|candidate| kinds.contains(&candidate.kind))
                    .map(|candidate| (candidate.id, candidate.kind))
                    .collect::<Vec<_>>();
                if all.is_empty() {
                    Err(format!("there is no {what} to act on"))
                } else {
                    Ok(all)
                }
            }
        }
    }

    /// Sets one option on each of `tracks`, and says how many it was set on.
    fn igv_set_track_option(
        &mut self,
        tracks: &[(TrackId, rgv_core::TrackKind)],
        option: impl Fn(rgv_core::TrackKind) -> (&'static str, serde_json::Value),
        done: &str,
    ) -> Result<IgvResolved, String> {
        for (track_id, kind) in tracks {
            let (key, value) = option(*kind);
            self.apply_automation_option(
                &AutomationOptionScope::Track {
                    track_id: *track_id,
                },
                key,
                &value,
            )
            .map_err(|error| error.to_string())?;
        }
        Ok(IgvResolved::Done(format!(
            "{done} on {} track{}",
            tracks.len(),
            if tracks.len() == 1 { "" } else { "s" }
        )))
    }

    /// `load` with `index=` or `format=`: opened through the same action as any other load,
    /// with the index's location and the format the script gave.
    fn igv_load_with_index_or_format(
        &mut self,
        path: &str,
        name: Option<String>,
        index: Option<&str>,
        format: Option<&str>,
    ) -> Result<IgvResolved, String> {
        use rgv_session::action::{Action, TrackLoad, TrackLoadKind};
        let source = igv_source(path);
        let is_remote = matches!(source, TrackSource::Remote { .. });
        if !is_remote && !std::path::Path::new(path).is_file() {
            return Err(format!("the file {path} was not found"));
        }
        let format = match format {
            Some(name) => Some(
                rgv_core::GenomicSourceFormat::from_name(name)
                    .ok_or_else(|| format!("format={name} is not a format RGV reads"))?,
            ),
            None => None,
        };
        let remote_index_url = match index {
            Some(index) if is_remote => Some(index.to_owned()),
            Some(index) => {
                // A local file's index is looked for beside it.
                if !local_index_is_beside(path, index) {
                    return Err(format!(
                        "index={index} is not supported for a local file: RGV looks for the \
                         index beside {path}"
                    ));
                }
                if !std::path::Path::new(index).is_file() {
                    return Err(format!("the index {index} was not found"));
                }
                None
            }
            None => None,
        };
        let kind = format.map_or_else(
            || crate::sources::inferred_automation_track_kind(&source, None),
            rgv_core::GenomicSourceFormat::kind,
        );
        let kind = match kind {
            rgv_core::TrackKind::Alignment => TrackLoadKind::Alignment { remote_index_url },
            rgv_core::TrackKind::Reference => TrackLoadKind::Reference { remote_index_url },
            _ => TrackLoadKind::IndexedAnnotation {
                remote_index_url,
                format,
            },
        };
        self.apply_action(Action::LoadTracks {
            loads: vec![TrackLoad { source, kind, name }],
        })
        .map_err(|error| error.to_string())?;
        self.bump_workspace_revision();
        Ok(IgvResolved::Done(format!("Loading {path}")))
    }

    /// The signal track a script names.
    fn igv_signal_track(&self, name: &str) -> Result<TrackId, String> {
        let name = name.replace("%20", " ");
        let track = self
            .session
            .tracks
            .tracks()
            .iter()
            .find(|candidate| candidate.name == name)
            .ok_or_else(|| format!("no track is named {name}"))?;
        if track.kind == rgv_core::TrackKind::Quantitative {
            Ok(track.id)
        } else {
            Err(format!(
                "{name} is not a signal track, so it cannot be overlaid"
            ))
        }
    }

    /// `overlay <name> <track>…`: the signal tracks share one lane and one scale.
    fn igv_overlay(&mut self, name: &str, tracks: &[String]) -> Result<IgvResolved, String> {
        let selected = tracks
            .iter()
            .map(|track| self.igv_signal_track(track))
            .collect::<Result<std::collections::BTreeSet<_>, _>>()?;
        if selected.len() < 2 {
            return Err("`overlay` needs at least two different signal tracks".to_owned());
        }
        self.apply_metadata_quantitative_action(&selected, crate::QuantitativeBulkAction::Overlay);
        let group = self
            .session
            .tracks
            .tracks()
            .iter()
            .find(|track| selected.contains(&track.id))
            .and_then(|track| track.quantitative.overlay_group)
            .ok_or("the tracks could not be overlaid")?;
        // RGV does not make a merged track, so the name is kept only for `separate`.
        self.igv_overlay_names.insert(name.to_owned(), group);
        Ok(IgvResolved::Done(format!(
            "Overlaid {} signal tracks",
            selected.len()
        )))
    }

    /// `separate [<name>]`: the overlay of that name, the overlay a named track is in, or
    /// every overlay.
    fn igv_separate(&mut self, name: Option<&str>) -> Result<IgvResolved, String> {
        let tracks = self.session.tracks.tracks();
        let group = match name {
            Some(name) => Some(
                self.igv_overlay_names
                    .get(name)
                    .copied()
                    .or_else(|| {
                        tracks
                            .iter()
                            .find(|track| track.name == name)
                            .and_then(|track| track.quantitative.overlay_group)
                    })
                    .ok_or_else(|| format!("no overlay is named {name}"))?,
            ),
            None => None,
        };
        let selected = tracks
            .iter()
            .filter(|track| match group {
                Some(group) => track.quantitative.overlay_group == Some(group),
                None => track.quantitative.overlay_group.is_some(),
            })
            .map(|track| track.id)
            .collect::<std::collections::BTreeSet<_>>();
        if selected.is_empty() {
            return Err("no signal tracks are overlaid".to_owned());
        }
        self.apply_metadata_quantitative_action(&selected, crate::QuantitativeBulkAction::Separate);
        match name {
            Some(name) => {
                self.igv_overlay_names.remove(name);
            }
            None => self.igv_overlay_names.clear(),
        }
        Ok(IgvResolved::Done(format!(
            "Separated {} signal tracks",
            selected.len()
        )))
    }

    fn igv_alignment_track_ids(&self) -> Result<Vec<TrackId>, String> {
        let ids = self
            .session
            .alignment_tracks
            .iter()
            .map(|track| track.config.id)
            .collect::<Vec<_>>();
        if ids.is_empty() {
            Err("there is no alignment track to act on".to_owned())
        } else {
            Ok(ids)
        }
    }

    /// The command a statement stands for, given what is open now.
    pub(crate) fn igv_statement_command(
        &mut self,
        statement: &IgvStatement,
    ) -> Result<IgvResolved, String> {
        let command = |command: AutomationCommand| Ok(IgvResolved::Command(Box::new(command)));
        match statement {
            IgvStatement::New => command(AutomationCommand::NewWorkspace),
            IgvStatement::Genome { genome } => {
                let path = std::path::Path::new(genome);
                let lower = genome.to_ascii_lowercase();
                let is_sequence = [".fa", ".fasta", ".fna", ".fa.gz", ".fasta.gz", ".2bit"]
                    .iter()
                    .any(|extension| lower.ends_with(extension));
                if path.is_file() && is_sequence {
                    return command(AutomationCommand::SetGenome {
                        source: igv_source(genome),
                        name: None,
                    });
                }
                if path.is_file() {
                    // A genome description (`.json`, `.genome`): opened as a drop opens it.
                    self.handle_dropped_file(path);
                    return Ok(IgvResolved::Done(format!("Opening the genome {genome}")));
                }
                let is_url = genome.contains("://");
                if !is_url && (genome.contains(['/', '\\']) || is_sequence) {
                    return Err(format!("the genome {genome} was not found"));
                }
                // A hosted genome's id (`hg38`) or a URL: fetched in the background; the
                // script's next line waits for it (see `igv_batch_commands`).
                self.start_genome_load(genome.clone());
                Ok(IgvResolved::Done(format!("Loading the genome {genome}")))
            }
            IgvStatement::Load {
                path,
                name,
                index,
                format,
            } => {
                let lower = path.to_ascii_lowercase();
                if index.is_some() || format.is_some() {
                    return self.igv_load_with_index_or_format(
                        path,
                        name.clone(),
                        index.as_deref(),
                        format.as_deref(),
                    );
                }
                if lower.ends_with(".xml") {
                    // An IGV session: opened as a drop of the file opens it. The script's
                    // next line waits for it (see `igv_batch_commands`).
                    let session = std::path::Path::new(path);
                    if !session.is_file() {
                        return Err(format!("the IGV session {path} was not found"));
                    }
                    self.handle_dropped_file(session);
                    return Ok(IgvResolved::Done(format!("Opening the IGV session {path}")));
                }
                command(AutomationCommand::LoadTrack {
                    source: igv_source(path),
                    kind: None,
                    name: name.clone(),
                })
            }
            IgvStatement::Goto { loci } => {
                if self.locus_expression_is_coordinates(&loci.join(" ")) {
                    return command(AutomationCommand::Goto { loci: loci.clone() });
                }
                match loci.as_slice() {
                    [name] => command(AutomationCommand::GotoGene {
                        query: name.clone(),
                        panel_id: None,
                        flank_bases: 0,
                    }),
                    _ => Err(
                        "`goto` with several names is not supported: give loci, or one name"
                            .to_owned(),
                    ),
                }
            }
            IgvStatement::SnapshotDirectory { directory } => {
                let directory = PathBuf::from(directory);
                std::fs::create_dir_all(&directory).map_err(|error| {
                    format!(
                        "the snapshot directory {} cannot be made: {error}",
                        directory.display()
                    )
                })?;
                let message = format!("Snapshots go to {}", directory.display());
                self.igv_snapshot_directory = Some(directory);
                Ok(IgvResolved::Done(message))
            }
            IgvStatement::Snapshot { file } => {
                let name = file.clone().unwrap_or_else(|| {
                    let panel = self.session.panels.active();
                    let interval = panel.viewport.interval();
                    igv_snapshot_name(&format!(
                        "{}:{}-{}",
                        panel.contig_name,
                        interval.start() + 1,
                        interval.end()
                    ))
                });
                let format = match name.rsplit_once('.').map(|(_, extension)| extension) {
                    Some(extension) if extension.eq_ignore_ascii_case("svg") => {
                        AutomationSnapshotFormat::Svg
                    }
                    Some(extension) if extension.eq_ignore_ascii_case("png") => {
                        AutomationSnapshotFormat::Png
                    }
                    Some(extension) => {
                        return Err(format!(
                            "a .{extension} snapshot is not supported: use .png or .svg"
                        ));
                    }
                    None => AutomationSnapshotFormat::Png,
                };
                let name = if name.contains('.') {
                    name
                } else {
                    format!("{name}.png")
                };
                let path = match &self.igv_snapshot_directory {
                    Some(directory) if !PathBuf::from(&name).is_absolute() => directory.join(name),
                    _ => PathBuf::from(name),
                };
                command(AutomationCommand::Snapshot {
                    path: path.to_string_lossy().into_owned(),
                    scope: rgv_automation::AutomationSnapshotScope::default(),
                    format,
                    scale: rgv_automation::default_snapshot_scale(),
                })
            }
            IgvStatement::Region {
                contig,
                start,
                end,
                name,
            } => command(AutomationCommand::SetOption {
                scope: AutomationOptionScope::Workspace,
                key: "add_region".to_owned(),
                value: serde_json::json!({
                    "locus": format!("{contig}:{start}-{end}"),
                    "name": name,
                }),
            }),
            IgvStatement::Sort {
                option,
                locus,
                tag,
                reverse,
            } => {
                if option.eq_ignore_ascii_case("base") && !reverse {
                    // IGV's default: by the base at the centre of the view.
                    self.sort_alignments_by_base_at_view_center();
                    return Ok(IgvResolved::Done(
                        "Sorted by the base at the centre of the view".to_owned(),
                    ));
                }
                // `sort position chr1:12345` anchors the order at that base.
                let anchor_position = match locus {
                    Some(locus) => Some(
                        rgv_core::Locus::parse(locus)
                            .ok()
                            .and_then(|locus| match locus.range {
                                rgv_core::LocusRange::Position(position) => Some(position),
                                rgv_core::LocusRange::Interval { start, .. } => Some(start),
                                rgv_core::LocusRange::WholeContig => None,
                            })
                            .ok_or_else(|| format!("`sort` cannot read the locus {locus}"))?,
                    ),
                    None => None,
                };
                command(AutomationCommand::Sort {
                    track_ids: self.igv_alignment_track_ids()?,
                    mode: if option.eq_ignore_ascii_case("base") {
                        AlignmentSortMode::Base
                    } else {
                        igv_sort_mode(option)?
                    },
                    direction: if *reverse {
                        rgv_core::AlignmentOrderDirection::Reverse
                    } else {
                        rgv_core::AlignmentOrderDirection::Natural
                    },
                    tag: match tag {
                        Some(tag) => {
                            igv_tag(tag)?;
                            Some(tag.clone())
                        }
                        None => None,
                    },
                    anchor_position,
                })
            }
            IgvStatement::Group { option, tag } => {
                let by_tag = option.eq_ignore_ascii_case("tag");
                let mode = if by_tag {
                    AlignmentGroupMode::None
                } else {
                    igv_group_mode(option)?
                };
                // The second word is a tag for `group tag`, and a position for the options
                // that group by what a read has at one base.
                let (tag, anchor_position) = if by_tag {
                    let tag = tag
                        .as_ref()
                        .ok_or("`group tag` needs the tag, as in `group tag HP`")?;
                    igv_tag(tag)?;
                    (Some(tag.clone()), None)
                } else if matches!(
                    mode,
                    AlignmentGroupMode::Base | AlignmentGroupMode::Insertion
                ) {
                    let position = match tag {
                        Some(locus) => Some(
                            rgv_core::Locus::parse(locus)
                                .ok()
                                .and_then(|locus| match locus.range {
                                    rgv_core::LocusRange::Position(position) => Some(position),
                                    rgv_core::LocusRange::Interval { start, .. } => Some(start),
                                    rgv_core::LocusRange::WholeContig => None,
                                })
                                .ok_or_else(|| format!("`group` cannot read the locus {locus}"))?,
                        ),
                        None => None,
                    };
                    (None, position)
                } else {
                    (None, None)
                };
                command(AutomationCommand::Group {
                    track_ids: self.igv_alignment_track_ids()?,
                    mode,
                    direction: rgv_core::AlignmentOrderDirection::default(),
                    tag,
                    anchor_position,
                })
            }
            IgvStatement::ColorBy { option, tag } => command(AutomationCommand::Configure {
                setting: rgv_automation::AutomationSetting::AlignmentColorMode {
                    track_ids: self.igv_alignment_track_ids()?,
                    value: igv_color_mode(option, tag.as_deref())?,
                },
            }),
            IgvStatement::Overlay { name, tracks } => self.igv_overlay(name, tracks),
            IgvStatement::Separate { track } => self.igv_separate(track.as_deref()),
            // A workspace option here, as it is one switch for the alignments in IGV.
            IgvStatement::ViewAsPairs { enabled } => command(AutomationCommand::SetOption {
                scope: AutomationOptionScope::Workspace,
                key: "view_as_pairs".to_owned(),
                value: serde_json::json!(enabled),
            }),
            IgvStatement::Zoom { zoom_in } => command(AutomationCommand::ChangeViewport {
                panel_id: self.session.panels.active().id,
                operation: AutomationViewportOperation::Zoom {
                    factor: if *zoom_in { 0.5 } else { 2.0 },
                    anchor_position: None,
                },
            }),
            IgvStatement::Remove { track } => {
                let track_id = self
                    .session
                    .alignment_tracks
                    .iter()
                    .map(|candidate| (candidate.config.id, &candidate.config.name))
                    .chain(
                        self.session
                            .tracks
                            .tracks()
                            .iter()
                            .map(|candidate| (candidate.id, &candidate.name)),
                    )
                    .find(|(_, name)| *name == track)
                    .map(|(id, _)| id)
                    .ok_or_else(|| format!("no track is named {track}"))?;
                command(AutomationCommand::RemoveTrack { track_id })
            }
            IgvStatement::SaveSession { path } => {
                command(AutomationCommand::Save { path: path.clone() })
            }
            IgvStatement::SetColor {
                color,
                alternate,
                track,
            } => {
                use rgv_core::TrackKind;
                let tracks = self.igv_annotation_tracks(
                    track.as_deref(),
                    &[
                        TrackKind::Quantitative,
                        TrackKind::Feature,
                        TrackKind::GeneModel,
                    ],
                    "a signal or feature track",
                )?;
                let (color, alternate) = (*color, *alternate);
                self.igv_set_track_option(
                    &tracks,
                    |kind| {
                        let key = match (kind, alternate) {
                            (TrackKind::Quantitative, false) => "quantitative_positive_color",
                            (TrackKind::Quantitative, true) => "quantitative_negative_color",
                            (_, false) => "feature_color",
                            (_, true) => "feature_negative_strand_color",
                        };
                        (key, serde_json::json!(color))
                    },
                    if alternate {
                        "Set the alternate colour"
                    } else {
                        "Set the colour"
                    },
                )
            }
            IgvStatement::SetDataRange { range, track } => {
                let tracks = self.igv_annotation_tracks(
                    track.as_deref(),
                    &[rgv_core::TrackKind::Quantitative],
                    "a signal track",
                )?;
                let range = *range;
                self.igv_set_track_option(
                    &tracks,
                    |_| match range {
                        Some(range) => ("quantitative_fixed_range", serde_json::json!(range)),
                        None => ("quantitative_scale_mode", serde_json::json!("automatic")),
                    },
                    "Set the data range",
                )
            }
            IgvStatement::SetLogScale { enabled, track } => {
                let tracks = self.igv_annotation_tracks(
                    track.as_deref(),
                    &[rgv_core::TrackKind::Quantitative],
                    "a signal track",
                )?;
                let enabled = *enabled;
                self.igv_set_track_option(
                    &tracks,
                    |_| ("quantitative_log_scale", serde_json::json!(enabled)),
                    "Set the scale",
                )
            }
            IgvStatement::DisplayMode { mode, track } => {
                // Reads here are packed by the read pane's own density control; the command
                // is taken for the feature tracks it also applies to in IGV.
                let tracks = self.igv_annotation_tracks(
                    track.as_deref(),
                    &[rgv_core::TrackKind::Feature, rgv_core::TrackKind::GeneModel],
                    "a feature track (alignment tracks are packed by the read pane's density)",
                )?;
                let mode = mode.clone();
                self.igv_set_track_option(
                    &tracks,
                    |_| ("feature_display_mode", serde_json::json!(mode)),
                    "Set the display mode",
                )
            }
            IgvStatement::SetTrackHeight { height, track } => {
                use rgv_core::TrackKind;
                let tracks = self.igv_annotation_tracks(
                    track.as_deref(),
                    &[
                        TrackKind::Quantitative,
                        TrackKind::Feature,
                        TrackKind::GeneModel,
                        TrackKind::Variant,
                        TrackKind::CopyNumber,
                        TrackKind::Mutation,
                        TrackKind::Interaction,
                        TrackKind::Gwas,
                    ],
                    "an annotation track",
                )?;
                let height = *height;
                self.igv_set_track_option(
                    &tracks,
                    |_| ("height", serde_json::json!(height)),
                    "Set the height",
                )
            }
            IgvStatement::RenameTrack { track, name } => {
                let track_id = self
                    .session
                    .alignment_tracks
                    .iter()
                    .map(|candidate| (candidate.config.id, &candidate.config.name))
                    .chain(
                        self.session
                            .tracks
                            .tracks()
                            .iter()
                            .map(|candidate| (candidate.id, &candidate.name)),
                    )
                    .find(|(_, candidate)| *candidate == track)
                    .map(|(id, _)| id)
                    .ok_or_else(|| format!("no track is named {track}"))?;
                command(AutomationCommand::SetOption {
                    scope: AutomationOptionScope::Track { track_id },
                    key: "name".to_owned(),
                    value: serde_json::json!(name),
                })
            }
            IgvStatement::SortByAttribute { attribute } => command(AutomationCommand::SetOption {
                scope: AutomationOptionScope::Workspace,
                key: "sort_tracks_by_attribute".to_owned(),
                value: serde_json::json!(attribute),
            }),
            IgvStatement::ShowAttributes => command(AutomationCommand::SetOption {
                scope: AutomationOptionScope::Workspace,
                key: "sample_strip".to_owned(),
                value: serde_json::json!(true),
            }),
            IgvStatement::ScrollToTop => command(AutomationCommand::SetOption {
                scope: AutomationOptionScope::Panel {
                    panel_id: self.session.panels.active().id,
                },
                key: "annotation_scroll_points".to_owned(),
                value: serde_json::json!(0.0),
            }),
            IgvStatement::Echo => Ok(IgvResolved::Done("echo".to_owned())),
            IgvStatement::Ignored { command: name } => Ok(IgvResolved::Done(format!(
                "`{name}` tunes IGV itself and does nothing here"
            ))),
            IgvStatement::Exit => command(AutomationCommand::Exit),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn igv_sort_and_group_options_map_to_rgvs_or_say_what_is_supported() {
        assert_eq!(igv_sort_mode("position"), Ok(AlignmentSortMode::Start));
        assert_eq!(
            igv_sort_mode("QUALITY"),
            Ok(AlignmentSortMode::MappingQuality)
        );
        assert_eq!(
            igv_sort_mode("insertSize"),
            Ok(AlignmentSortMode::TemplateLength)
        );
        assert_eq!(igv_sort_mode("sample"), Ok(AlignmentSortMode::Sample));
        assert!(
            igv_sort_mode("nucleotide")
                .unwrap_err()
                .contains("not supported")
        );
        assert_eq!(igv_group_mode("none"), Ok(AlignmentGroupMode::None));
        assert_eq!(
            igv_group_mode("mateChr"),
            Ok(AlignmentGroupMode::MateContig)
        );
        // IGV writes its options several ways.
        for option in ["READ_GROUP", "readGroup", "read_group"] {
            assert_eq!(igv_group_mode(option), Ok(AlignmentGroupMode::ReadGroup));
        }
        assert_eq!(igv_group_mode("sample"), Ok(AlignmentGroupMode::Sample));
        assert!(
            igv_group_mode("cluster")
                .unwrap_err()
                .contains("not supported")
        );
    }

    #[test]
    fn igv_colour_options_and_tags_are_read() {
        use rgv_core::AlignmentColorMode as Mode;
        assert_eq!(igv_color_mode("READ_STRAND", None), Ok(Mode::Strand));
        assert_eq!(
            igv_color_mode("insert_size", None),
            Ok(Mode::TemplateLength)
        );
        assert_eq!(igv_color_mode("TAG", Some("HP")), Ok(Mode::Tag(*b"HP")));
        assert!(igv_color_mode("TAG", None).is_err());
        assert!(igv_color_mode("TAG", Some("haplotype")).is_err());
        assert!(
            igv_color_mode("BASE_MODIFICATION", None)
                .unwrap_err()
                .contains("not supported")
        );
    }

    #[test]
    fn a_local_index_is_accepted_only_beside_its_file() {
        assert!(local_index_is_beside("/d/a.bam", "/d/a.bam.bai"));
        assert!(local_index_is_beside("/d/a.bam", "/d/a.bai"));
        assert!(local_index_is_beside("/d/a.vcf.gz", "/d/a.vcf.gz.tbi"));
        assert!(!local_index_is_beside("/d/a.bam", "/elsewhere/a.bam.bai"));
    }

    #[test]
    fn a_source_is_remote_when_it_is_a_url_and_a_snapshot_is_named_for_its_locus() {
        assert_eq!(
            igv_source("https://example.org/a.bam"),
            TrackSource::Remote {
                url: "https://example.org/a.bam".to_owned()
            }
        );
        assert_eq!(
            igv_source("/data/a.bam"),
            TrackSource::Local {
                path: "/data/a.bam".to_owned()
            }
        );
        assert_eq!(igv_snapshot_name("chr1:100-200"), "chr1_100-200.png");
    }
}
