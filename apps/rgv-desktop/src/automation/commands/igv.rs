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

/// IGV's `sort` options that RGV has an order for.
pub(crate) fn igv_sort_mode(option: &str) -> Result<AlignmentSortMode, String> {
    Ok(match option.to_ascii_lowercase().as_str() {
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
    Ok(match option.to_ascii_lowercase().as_str() {
        "none" => AlignmentGroupMode::None,
        "strand" => AlignmentGroupMode::Strand,
        "readgroup" | "read_group" => AlignmentGroupMode::ReadGroup,
        "haplotype" | "phase" => AlignmentGroupMode::Haplotype,
        "chimeric" => AlignmentGroupMode::Chimeric,
        "supplementary" => AlignmentGroupMode::Supplementary,
        "pairorientation" | "pair_orientation" => AlignmentGroupMode::PairOrientation,
        "matechr" | "mate_chromosome" | "chromosome" => AlignmentGroupMode::MateContig,
        other => {
            return Err(format!(
                "`group {other}` is not supported: RGV groups by none, strand, readGroup, \
                 haplotype, chimeric, supplementary, pairOrientation or mateChr"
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
            IgvStatement::Genome { genome } => command(AutomationCommand::SetGenome {
                source: igv_source(genome),
                name: None,
            }),
            IgvStatement::Load {
                path,
                name,
                index,
                format,
            } => {
                if index.is_some() {
                    return Err("`load` with index= is not supported yet".to_owned());
                }
                if format.is_some() {
                    return Err("`load` with format= is not supported yet".to_owned());
                }
                let lower = path.to_ascii_lowercase();
                if lower.ends_with(".xml") {
                    return Err(
                        "loading an IGV session from a script is not supported yet; open it \
                         with File > Open session"
                            .to_owned(),
                    );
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
            IgvStatement::Sort { option, locus } => {
                if option.eq_ignore_ascii_case("base") {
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
                    mode: igv_sort_mode(option)?,
                    direction: rgv_core::AlignmentOrderDirection::default(),
                    tag: None,
                    anchor_position,
                })
            }
            IgvStatement::Group { option, tag } => {
                if tag.is_some() || option.eq_ignore_ascii_case("tag") {
                    return Err("`group` by a tag is not supported yet".to_owned());
                }
                command(AutomationCommand::Group {
                    track_ids: self.igv_alignment_track_ids()?,
                    mode: igv_group_mode(option)?,
                    direction: rgv_core::AlignmentOrderDirection::default(),
                    tag: None,
                    anchor_position: None,
                })
            }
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
        assert!(
            igv_sort_mode("sample")
                .unwrap_err()
                .contains("not supported")
        );
        assert_eq!(igv_group_mode("none"), Ok(AlignmentGroupMode::None));
        assert_eq!(
            igv_group_mode("mateChr"),
            Ok(AlignmentGroupMode::MateContig)
        );
        assert!(
            igv_group_mode("sample")
                .unwrap_err()
                .contains("not supported")
        );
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
