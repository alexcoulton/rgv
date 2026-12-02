//! Writing a workspace as an IGV session, to hand to someone who uses IGV.
//!
//! The session is IGV's JSON form (the one `import_igv_json_with_report` reads): the genome
//! or reference, the loci of the panels, the regions of interest, and each track with its
//! file, name, height and the display settings IGV has a place for. Much of what RGV holds
//! has no place in an IGV session; the export says what was written as it stands, what was
//! approximated and what was left out, so nobody takes the IGV view for the whole of it.

use serde_json::{Map, Value, json};

use super::{SessionDocument, SessionLocus};
use crate::{
    QuantitativeScaleMode, QuantitativeScaleTransform, TrackConfig, TrackKind, TrackSource,
};

/// What an export wrote, approximated and left out.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct IgvExportReport {
    pub written: Vec<String>,
    pub approximated: Vec<String>,
    pub omitted: Vec<String>,
}

impl IgvExportReport {
    /// The report as lines of text, for a file beside the session or a message.
    #[must_use]
    pub fn to_text(&self) -> String {
        let mut text = String::new();
        for (heading, notes) in [
            ("Written", &self.written),
            ("Approximated", &self.approximated),
            ("Left out", &self.omitted),
        ] {
            if notes.is_empty() {
                continue;
            }
            text.push_str(heading);
            text.push('\n');
            for note in notes {
                text.push_str("  - ");
                text.push_str(note);
                text.push('\n');
            }
        }
        text
    }
}

/// An exported IGV session and the account of it.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct IgvSessionExport {
    pub json: String,
    pub report: IgvExportReport,
}

fn location(source: &TrackSource) -> &str {
    match source {
        TrackSource::Local { path } => path,
        TrackSource::Remote { url } => url,
    }
}

/// A file's format as IGV names it: its extension, without a compression suffix.
fn format_of(location: &str) -> Option<String> {
    let name = location
        .split(['?', '#'])
        .next()
        .unwrap_or(location)
        .rsplit(['/', '\\'])
        .next()?
        .to_ascii_lowercase();
    let name = name
        .strip_suffix(".gz")
        .or_else(|| name.strip_suffix(".bgz"))
        .unwrap_or(&name);
    let extension = name.rsplit_once('.')?.1;
    (!extension.is_empty()).then(|| extension.to_owned())
}

fn locus_text(locus: &SessionLocus) -> String {
    format!(
        "{}:{}-{}",
        locus.contig,
        locus.start.saturating_add(1),
        locus.end
    )
}

fn rgb(color: [u8; 3]) -> String {
    format!("rgb({},{},{})", color[0], color[1], color[2])
}

/// The IGV track type of an RGV track kind.
const fn igv_track_type(kind: TrackKind) -> &'static str {
    match kind {
        TrackKind::Quantitative => "wig",
        TrackKind::Variant => "variant",
        TrackKind::CopyNumber => "seg",
        TrackKind::Mutation => "mut",
        TrackKind::Interaction => "interact",
        TrackKind::Gwas => "gwas",
        _ => "annotation",
    }
}

fn annotation_track(track: &TrackConfig, report: &mut IgvExportReport) -> Value {
    let mut object = Map::new();
    let location = location(&track.source);
    object.insert("type".to_owned(), json!(igv_track_type(track.kind)));
    object.insert("name".to_owned(), json!(track.name));
    object.insert("url".to_owned(), json!(location));
    if let Some(format) = format_of(location) {
        object.insert("format".to_owned(), json!(format));
    }
    if let Some(index) = &track.remote_index_url {
        object.insert("indexURL".to_owned(), json!(index));
    }
    object.insert("height".to_owned(), json!(track.height.round() as i64));
    if !track.visible {
        report.approximated.push(format!(
            "{} is hidden in RGV; IGV has no hidden tracks",
            track.name
        ));
    }
    match track.kind {
        TrackKind::Quantitative => {
            let settings = &track.quantitative;
            let [red, green, blue, _] = settings.positive_color;
            object.insert("color".to_owned(), json!(rgb([red, green, blue])));
            let [red, green, blue, _] = settings.negative_color;
            object.insert("altColor".to_owned(), json!(rgb([red, green, blue])));
            match settings.scale_mode {
                QuantitativeScaleMode::Fixed => {
                    object.insert("autoscale".to_owned(), json!(false));
                    object.insert("min".to_owned(), json!(settings.fixed_minimum));
                    object.insert("max".to_owned(), json!(settings.fixed_maximum));
                }
                QuantitativeScaleMode::Automatic => {
                    object.insert("autoscale".to_owned(), json!(true));
                }
                QuantitativeScaleMode::Shared => {
                    object.insert("autoscale".to_owned(), json!(true));
                    report.approximated.push(format!(
                        "{} shares its scale with other tracks; written as autoscaled",
                        track.name
                    ));
                }
            }
            if settings.scale_transform == QuantitativeScaleTransform::SignedLog10 {
                object.insert("logScale".to_owned(), json!(true));
            }
        }
        TrackKind::Feature | TrackKind::GeneModel => {
            if let Some(color) = track.feature.color {
                object.insert("color".to_owned(), json!(rgb(color)));
            }
            if let Some(color) = track.feature.negative_strand_color {
                object.insert("altColor".to_owned(), json!(rgb(color)));
            }
            object.insert(
                "displayMode".to_owned(),
                json!(match track.feature.display_mode {
                    crate::FeatureDisplayMode::Collapsed => "COLLAPSED",
                    crate::FeatureDisplayMode::Squished => "SQUISHED",
                    crate::FeatureDisplayMode::Expanded => "EXPANDED",
                }),
            );
        }
        _ => {}
    }
    Value::Object(object)
}

impl SessionDocument {
    /// The workspace as an IGV JSON session, with an account of what it could not carry.
    #[must_use]
    pub fn export_igv_json(&self) -> IgvSessionExport {
        let mut report = IgvExportReport::default();
        let mut session = Map::new();
        session.insert("version".to_owned(), json!("2"));

        // The genome: its reference files where the workspace names them, else its name.
        match &self.reference {
            Some(reference) => {
                let mut object = Map::new();
                if let Some(name) = &self.genome_name {
                    object.insert("name".to_owned(), json!(name));
                }
                object.insert("fastaURL".to_owned(), json!(location(reference)));
                if let Some(index) = &self.remote_reference_index_url {
                    object.insert("indexURL".to_owned(), json!(index));
                }
                if let Some(cytobands) = &self.cytobands {
                    object.insert("cytobandURL".to_owned(), json!(location(cytobands)));
                }
                session.insert("reference".to_owned(), Value::Object(object));
                report.written.push("the reference sequence".to_owned());
            }
            None => match &self.genome_name {
                Some(name) => {
                    session.insert("genome".to_owned(), json!(name));
                    report.approximated.push(format!(
                        "the genome is written by its name, {name}; IGV must know a genome of \
                         that name"
                    ));
                }
                None => report
                    .omitted
                    .push("the genome: the workspace names no reference".to_owned()),
            },
        }

        // The loci: every panel's, in order.
        let loci = if self.panels.is_empty() {
            vec![locus_text(&self.locus)]
        } else {
            self.panels
                .iter()
                .map(|panel| locus_text(&panel.locus))
                .collect()
        };
        if self
            .panels
            .iter()
            .any(|panel| crate::is_whole_genome_contig(&panel.locus.contig))
        {
            session.insert("locus".to_owned(), json!(crate::WHOLE_GENOME_CONTIG));
            report
                .approximated
                .push("a panel on the whole-genome view; the session opens on IGV's".to_owned());
        } else if let [only] = loci.as_slice() {
            session.insert("locus".to_owned(), json!(only));
        } else {
            report
                .written
                .push(format!("{} loci, as IGV's multi-locus view", loci.len()));
            session.insert("locus".to_owned(), json!(loci));
        }

        if !self.regions_of_interest.is_empty() {
            let features = self
                .regions_of_interest
                .iter()
                .map(|region| {
                    json!({
                        "chr": region.locus.contig,
                        "start": region.locus.start,
                        "end": region.locus.end,
                        "name": region.name,
                    })
                })
                .collect::<Vec<_>>();
            report
                .written
                .push(format!("{} region(s) of interest", features.len()));
            session.insert(
                "roi".to_owned(),
                json!([{ "name": "RGV regions of interest", "features": features }]),
            );
            report.approximated.push(
                "the regions' colours: IGV colours a set of regions, not each one".to_owned(),
            );
        }

        let mut tracks = Vec::new();
        for track in &self.alignment_tracks {
            let location = location(&track.source);
            let mut object = Map::new();
            object.insert("type".to_owned(), json!("alignment"));
            object.insert("name".to_owned(), json!(track.name));
            object.insert("url".to_owned(), json!(location));
            if let Some(format) = format_of(location) {
                object.insert("format".to_owned(), json!(format));
            }
            if let Some(index) = &track.remote_index_url {
                object.insert("indexURL".to_owned(), json!(index));
            }
            tracks.push(Value::Object(object));
        }
        if !self.alignment_tracks.is_empty() {
            report.written.push(format!(
                "{} alignment track(s): file, index and name",
                self.alignment_tracks.len()
            ));
            report.omitted.push(
                "alignment display settings (colouring, grouping, sorting, filters, read \
                 density): they are RGV's own"
                    .to_owned(),
            );
        }
        for track in &self.tracks {
            if track.built_in.is_some() {
                report.omitted.push(format!(
                    "{}: a built-in RGV track; IGV shows its own genes for the genome",
                    track.name
                ));
                continue;
            }
            tracks.push(annotation_track(track, &mut report));
        }
        let written = self
            .tracks
            .iter()
            .filter(|track| track.built_in.is_none())
            .count();
        if written > 0 {
            report.written.push(format!(
                "{written} annotation track(s): file, name, height, colours and scale"
            ));
            report.omitted.push(
                "per-track settings IGV has no place for (cohort ordering and filters, \
                 window functions, label fields, visibility windows, interaction styles)"
                    .to_owned(),
            );
        }
        session.insert("tracks".to_owned(), Value::Array(tracks));

        if self.sample_metadata.is_some() {
            report
                .omitted
                .push("the sample table: load it in IGV from its own file".to_owned());
        }
        if !self.review_items.is_empty() {
            report
                .omitted
                .push(format!("{} review item(s)", self.review_items.len()));
        }
        if self.panels.iter().any(|panel| panel.name.is_some()) {
            report.omitted.push("the names of panels".to_owned());
        }

        IgvSessionExport {
            json: serde_json::to_string_pretty(&Value::Object(session))
                .unwrap_or_else(|_| "{}".to_owned()),
            report,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{PanelId, RegionOfInterest, SessionViewPanel, TrackId};

    fn locus(contig: &str, start: u64, end: u64) -> SessionLocus {
        SessionLocus {
            contig: contig.to_owned(),
            start,
            end,
        }
    }

    fn workspace() -> SessionDocument {
        let mut document = SessionDocument::new(locus("chr1", 99, 200));
        document.reference = Some(TrackSource::Local {
            path: "/ref/genome.fa".to_owned(),
        });
        document.genome_name = Some("test".to_owned());
        document.panels = vec![
            SessionViewPanel::new(PanelId::new(1), locus("chr1", 99, 200)),
            SessionViewPanel::new(PanelId::new(2), locus("chr2", 0, 1_000)),
        ];
        document.regions_of_interest.push(RegionOfInterest {
            id: 1,
            name: "hotspot".to_owned(),
            locus: locus("chr1", 120, 150),
            color: [1, 2, 3, 4],
        });
        let mut signal = TrackConfig::new(
            TrackId::new(2),
            "coverage".to_owned(),
            TrackKind::Quantitative,
            TrackSource::Remote {
                url: "https://example.org/data/coverage.bw".to_owned(),
            },
        );
        signal.quantitative.scale_mode = QuantitativeScaleMode::Fixed;
        signal.quantitative.fixed_minimum = 0.0;
        signal.quantitative.fixed_maximum = 50.0;
        signal.quantitative.positive_color = [200, 10, 20, 255];
        signal.height = 80.0;
        let mut genes = TrackConfig::new(
            TrackId::new(3),
            "genes".to_owned(),
            TrackKind::Feature,
            TrackSource::Local {
                path: "/data/genes.bed.gz".to_owned(),
            },
        );
        genes.feature.color = Some([0, 128, 0]);
        document.tracks = vec![signal, genes];
        document
    }

    #[test]
    fn the_session_carries_reference_loci_regions_and_tracks() {
        let export = workspace().export_igv_json();
        let session: Value = serde_json::from_str(&export.json).unwrap();
        assert_eq!(session["reference"]["fastaURL"], "/ref/genome.fa");
        assert_eq!(session["locus"], json!(["chr1:100-200", "chr2:1-1000"]));
        assert_eq!(session["roi"][0]["features"][0]["chr"], "chr1");
        assert_eq!(session["roi"][0]["features"][0]["start"], 120);
        let tracks = session["tracks"].as_array().unwrap();
        assert_eq!(tracks.len(), 2);
        assert_eq!(tracks[0]["type"], "wig");
        assert_eq!(tracks[0]["format"], "bw");
        assert_eq!(tracks[0]["autoscale"], false);
        assert_eq!(tracks[0]["max"], 50.0);
        assert_eq!(tracks[0]["color"], "rgb(200,10,20)");
        assert_eq!(tracks[0]["height"], 80);
        assert_eq!(tracks[1]["type"], "annotation");
        // The compression suffix is not the format.
        assert_eq!(tracks[1]["format"], "bed");
        assert_eq!(tracks[1]["color"], "rgb(0,128,0)");
        assert!(
            export
                .report
                .written
                .iter()
                .any(|note| note.contains("2 loci"))
        );
        assert!(!export.report.omitted.is_empty());
    }

    #[test]
    fn what_was_exported_reads_back_as_the_same_tracks_loci_and_regions() {
        let original = workspace();
        let export = original.export_igv_json();
        let imported = SessionDocument::import_igv_json_with_report(&export.json)
            .unwrap()
            .document;
        assert_eq!(imported.locus, original.locus);
        assert_eq!(imported.panels.len(), 2);
        assert_eq!(imported.panels[1].locus, original.panels[1].locus);
        assert_eq!(imported.regions_of_interest.len(), 1);
        assert_eq!(imported.regions_of_interest[0].name, "hotspot");
        assert_eq!(
            imported.regions_of_interest[0].locus,
            locus("chr1", 120, 150)
        );
        let names = imported
            .tracks
            .iter()
            .map(|track| (track.name.as_str(), track.kind))
            .collect::<Vec<_>>();
        assert_eq!(
            names,
            [
                ("coverage", TrackKind::Quantitative),
                ("genes", TrackKind::Feature)
            ]
        );
        let signal = &imported.tracks[0].quantitative;
        assert_eq!(signal.scale_mode, QuantitativeScaleMode::Fixed);
        assert_eq!((signal.fixed_minimum, signal.fixed_maximum), (0.0, 50.0));
        assert_eq!(imported.reference, original.reference);
    }

    #[test]
    fn the_report_reads_as_text_and_a_bare_workspace_says_what_is_missing() {
        let bare = SessionDocument::new(locus("chr1", 0, 10)).export_igv_json();
        let session: Value = serde_json::from_str(&bare.json).unwrap();
        assert_eq!(session["locus"], "chr1:1-10");
        assert!(
            bare.report
                .omitted
                .iter()
                .any(|note| note.contains("genome"))
        );
        let text = workspace().export_igv_json().report.to_text();
        assert!(text.contains("Written\n  - "));
        assert!(text.contains("Left out\n  - "));
    }
}
