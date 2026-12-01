//! UCSC `track` lines.
//!
//! BED, bedGraph, WIG, GFF and interaction files often begin with a line such as
//! `track name="H3K27ac" color=200,0,0 viewLimits=0:50 graphType=bar`. The data parsers skip
//! it; this module reads it, so a file opens the way its author described it.
//!
//! The hints are defaults for a track being added. They are read once, from a bounded prefix
//! of the file, and never override a setting already saved in a project.

use std::io::{BufRead, BufReader, Read};
use std::path::Path;

use rgv_core::{
    FeatureDisplayMode, QuantitativeDisplayMode, QuantitativeScaleMode, QuantitativeWindowFunction,
    TrackConfig, TrackKind,
};

/// Most of a file's start that is read looking for its `track` line.
const MAX_TRACK_HEADER_BYTES: u64 = 256 * 1024;
/// Most lines examined; a `track` line sits among the leading comment and `browser` lines.
const MAX_TRACK_HEADER_LINES: usize = 512;
/// Longest track name taken from a file.
const MAX_TRACK_NAME_CHARACTERS: usize = 200;

/// What a `track` line says about how its file should be shown. Every field is optional:
/// absent means the line did not say.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct TrackHeaderHints {
    pub name: Option<String>,
    pub color: Option<[u8; 3]>,
    pub alt_color: Option<[u8; 3]>,
    /// `viewLimits=low:high`.
    pub view_limits: Option<(f32, f32)>,
    /// `autoScale=on|off`.
    pub auto_scale: Option<bool>,
    pub graph_type: Option<QuantitativeDisplayMode>,
    pub windowing_function: Option<QuantitativeWindowFunction>,
    /// `visibility`, as the feature display mode it corresponds to. `hide` has no equivalent
    /// and is ignored: a track the user just opened is shown.
    pub display_mode: Option<FeatureDisplayMode>,
}

impl TrackHeaderHints {
    #[must_use]
    pub fn is_empty(&self) -> bool {
        *self == Self::default()
    }
}

/// Splits `key=value key="quoted value"` into pairs. A value may be quoted with `"` or `'`;
/// an unterminated quote runs to the end of the line.
fn key_values(text: &str) -> Vec<(&str, &str)> {
    let mut pairs = Vec::new();
    let mut rest = text.trim_start();
    while !rest.is_empty() {
        let Some(equals) = rest.find('=') else {
            break;
        };
        // A bare word before the next key (no `=`) is skipped.
        let key = rest[..equals]
            .rsplit(char::is_whitespace)
            .next()
            .unwrap_or("");
        let after = &rest[equals + 1..];
        let (value, remainder) = match after.chars().next() {
            Some(quote @ ('"' | '\'')) => {
                let body = &after[1..];
                match body.find(quote) {
                    Some(close) => (&body[..close], &body[close + 1..]),
                    None => (body, ""),
                }
            }
            _ => {
                let end = after.find(char::is_whitespace).unwrap_or(after.len());
                (&after[..end], &after[end..])
            }
        };
        if !key.is_empty() {
            pairs.push((key, value));
        }
        rest = remainder.trim_start();
    }
    pairs
}

/// Parses one line. `None` when it is not a `track` line.
#[must_use]
pub fn parse_track_line(line: &str) -> Option<TrackHeaderHints> {
    let body = line.trim().strip_prefix("track")?;
    if !body.is_empty() && !body.starts_with(char::is_whitespace) {
        return None;
    }
    let mut hints = TrackHeaderHints::default();
    for (key, value) in key_values(body) {
        match key.to_ascii_lowercase().as_str() {
            "name" => {
                let name = value.trim();
                if !name.is_empty() {
                    hints.name = Some(name.chars().take(MAX_TRACK_NAME_CHARACTERS).collect());
                }
            }
            "color" => hints.color = rgv_model::parse_feature_color(value),
            "altcolor" => hints.alt_color = rgv_model::parse_feature_color(value),
            "viewlimits" => {
                hints.view_limits = value.split_once(':').and_then(|(low, high)| {
                    let (low, high) = (
                        low.trim().parse::<f32>().ok()?,
                        high.trim().parse::<f32>().ok()?,
                    );
                    (low.is_finite() && high.is_finite() && low < high).then_some((low, high))
                });
            }
            "autoscale" => {
                hints.auto_scale = match value.to_ascii_lowercase().as_str() {
                    "on" | "true" | "yes" => Some(true),
                    "off" | "false" | "no" => Some(false),
                    _ => None,
                };
            }
            "graphtype" => {
                hints.graph_type = match value.to_ascii_lowercase().as_str() {
                    "bar" => Some(QuantitativeDisplayMode::Bar),
                    "points" | "point" => Some(QuantitativeDisplayMode::Point),
                    "line" => Some(QuantitativeDisplayMode::Line),
                    "heatmap" => Some(QuantitativeDisplayMode::Heatmap),
                    _ => None,
                };
            }
            "windowingfunction" => {
                hints.windowing_function = match value.to_ascii_lowercase().as_str() {
                    "mean" => Some(QuantitativeWindowFunction::Mean),
                    "maximum" | "max" => Some(QuantitativeWindowFunction::Maximum),
                    "minimum" | "min" => Some(QuantitativeWindowFunction::Minimum),
                    _ => None,
                };
            }
            "visibility" => {
                hints.display_mode = match value.to_ascii_lowercase().as_str() {
                    "1" | "dense" => Some(FeatureDisplayMode::Collapsed),
                    "4" | "squish" => Some(FeatureDisplayMode::Squished),
                    "2" | "full" | "3" | "pack" => Some(FeatureDisplayMode::Expanded),
                    _ => None,
                };
            }
            _ => {}
        }
    }
    Some(hints)
}

/// The hints of the first `track` line among the leading lines of `reader`. Reading stops at
/// the first data line, or at the line and byte limits.
pub fn track_header_hints_from(reader: impl Read) -> TrackHeaderHints {
    let reader = BufReader::new(reader.take(MAX_TRACK_HEADER_BYTES));
    for line in reader.lines().take(MAX_TRACK_HEADER_LINES) {
        let Ok(line) = line else {
            break;
        };
        let trimmed = line.trim();
        if let Some(hints) = parse_track_line(trimmed) {
            return hints;
        }
        if !(trimmed.is_empty() || trimmed.starts_with('#') || trimmed.starts_with("browser")) {
            break;
        }
    }
    TrackHeaderHints::default()
}

/// The `track` line hints of a local text track, plain or gzip/bgzip compressed. A file that
/// cannot be read, a remote location and a binary format all give no hints: opening the track
/// itself reports any real problem.
#[must_use]
pub fn read_track_header_hints(path: &Path) -> TrackHeaderHints {
    let Ok(mut file) = std::fs::File::open(path) else {
        return TrackHeaderHints::default();
    };
    let mut magic = [0_u8; 2];
    let compressed = file.read_exact(&mut magic).is_ok() && magic == [0x1f, 0x8b];
    let Ok(file) = std::fs::File::open(path) else {
        return TrackHeaderHints::default();
    };
    if compressed {
        track_header_hints_from(flate2::read::MultiGzDecoder::new(file))
    } else {
        track_header_hints_from(file)
    }
}

/// Applies `hints` to a track that is being added. Only the settings of the track's own kind
/// are touched.
pub fn apply_track_header_hints(config: &mut TrackConfig, hints: &TrackHeaderHints) {
    if let Some(name) = &hints.name {
        config.name.clone_from(name);
    }
    match config.kind {
        TrackKind::Quantitative => {
            let settings = &mut config.quantitative;
            if let Some([red, green, blue]) = hints.color {
                settings.positive_color = [red, green, blue, 255];
            }
            if let Some([red, green, blue]) = hints.alt_color {
                settings.negative_color = [red, green, blue, 255];
            }
            if let Some((low, high)) = hints.view_limits {
                settings.fixed_minimum = low;
                settings.fixed_maximum = high;
                settings.scale_mode = QuantitativeScaleMode::Fixed;
            }
            // `autoScale=on` wins over `viewLimits`, as in the UCSC browser.
            if hints.auto_scale == Some(true) {
                settings.scale_mode = QuantitativeScaleMode::Automatic;
            }
            if let Some(mode) = hints.graph_type {
                settings.display_mode = mode;
            }
            if let Some(function) = hints.windowing_function {
                settings.window_function = function;
            }
        }
        TrackKind::Feature | TrackKind::GeneModel => {
            let settings = &mut config.feature;
            if hints.color.is_some() {
                settings.color = hints.color;
                settings.negative_strand_color = hints.alt_color;
            }
            if let Some(mode) = hints.display_mode {
                settings.display_mode = mode;
            }
        }
        // Other kinds take the name only.
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rgv_core::{TrackId, TrackSource};

    fn config(kind: TrackKind) -> TrackConfig {
        TrackConfig::new(
            TrackId::new(1),
            "file.bed".to_owned(),
            kind,
            TrackSource::Local {
                path: "file.bed".to_owned(),
            },
        )
    }

    #[test]
    fn a_track_line_is_parsed_with_quoted_and_bare_values() {
        let hints = parse_track_line(
            "track type=bedGraph name=\"H3K27ac ChIP\" description='signal, rep 1' \
             color=200,0,0 altColor=0,0,200 viewLimits=0:50 autoScale=off graphType=points \
             windowingFunction=maximum visibility=dense",
        )
        .unwrap();
        assert_eq!(hints.name.as_deref(), Some("H3K27ac ChIP"));
        assert_eq!(hints.color, Some([200, 0, 0]));
        assert_eq!(hints.alt_color, Some([0, 0, 200]));
        assert_eq!(hints.view_limits, Some((0.0, 50.0)));
        assert_eq!(hints.auto_scale, Some(false));
        assert_eq!(hints.graph_type, Some(QuantitativeDisplayMode::Point));
        assert_eq!(
            hints.windowing_function,
            Some(QuantitativeWindowFunction::Maximum)
        );
        assert_eq!(hints.display_mode, Some(FeatureDisplayMode::Collapsed));

        // Not track lines, and a track line that says nothing usable.
        assert_eq!(parse_track_line("tracking\t1\t2"), None);
        assert_eq!(parse_track_line("chr1\t10\t20"), None);
        assert!(parse_track_line("track").unwrap().is_empty());
        let odd =
            parse_track_line("track name= color=nonsense viewLimits=9:1 graphType=pie").unwrap();
        assert!(odd.is_empty(), "{odd:?}");
        // An unterminated quote runs to the end of the line instead of losing the value.
        assert_eq!(
            parse_track_line("track name=\"open ended")
                .unwrap()
                .name
                .as_deref(),
            Some("open ended")
        );
    }

    #[test]
    fn hints_are_read_from_plain_and_gzipped_files_and_stop_at_the_first_data_line() {
        let text = "# comment\nbrowser position chr1:1-100\ntrack name=peaks color=10,20,30\n\
                    chr1\t10\t20\ntrack name=ignored\n";
        assert_eq!(
            track_header_hints_from(text.as_bytes()).name.as_deref(),
            Some("peaks")
        );
        // A track line after data belongs to a later section and is not read.
        assert!(track_header_hints_from("chr1\t10\t20\ntrack name=late\n".as_bytes()).is_empty());

        let directory = tempfile::tempdir().unwrap();
        let plain = directory.path().join("peaks.bed");
        std::fs::write(&plain, text).unwrap();
        assert_eq!(read_track_header_hints(&plain).color, Some([10, 20, 30]));

        let gzipped = directory.path().join("peaks.bed.gz");
        let mut encoder = flate2::write::GzEncoder::new(
            std::fs::File::create(&gzipped).unwrap(),
            flate2::Compression::default(),
        );
        std::io::Write::write_all(&mut encoder, text.as_bytes()).unwrap();
        encoder.finish().unwrap();
        assert_eq!(
            read_track_header_hints(&gzipped).name.as_deref(),
            Some("peaks")
        );

        // Missing and binary files give no hints rather than an error.
        assert!(read_track_header_hints(&directory.path().join("absent.bed")).is_empty());
        let binary = directory.path().join("signal.bw");
        std::fs::write(&binary, [0x26, 0xFC, 0x8F, 0x88, 0, 1, 2, 3]).unwrap();
        assert!(read_track_header_hints(&binary).is_empty());
    }

    #[test]
    fn hints_set_only_the_settings_of_the_track_kind() {
        let hints = parse_track_line(
            "track name=signal color=200,0,0 altColor=0,0,200 viewLimits=-5:5 graphType=line \
             visibility=squish",
        )
        .unwrap();

        let mut signal = config(TrackKind::Quantitative);
        apply_track_header_hints(&mut signal, &hints);
        assert_eq!(signal.name, "signal");
        assert_eq!(signal.quantitative.positive_color, [200, 0, 0, 255]);
        assert_eq!(signal.quantitative.negative_color, [0, 0, 200, 255]);
        assert_eq!(signal.quantitative.scale_mode, QuantitativeScaleMode::Fixed);
        assert_eq!(
            (
                signal.quantitative.fixed_minimum,
                signal.quantitative.fixed_maximum
            ),
            (-5.0, 5.0)
        );
        assert_eq!(
            signal.quantitative.display_mode,
            QuantitativeDisplayMode::Line
        );
        assert_eq!(signal.feature, config(TrackKind::Quantitative).feature);

        let mut features = config(TrackKind::Feature);
        apply_track_header_hints(&mut features, &hints);
        assert_eq!(features.feature.color, Some([200, 0, 0]));
        assert_eq!(features.feature.negative_strand_color, Some([0, 0, 200]));
        assert_eq!(features.feature.display_mode, FeatureDisplayMode::Squished);
        assert_eq!(
            features.quantitative,
            config(TrackKind::Feature).quantitative
        );

        // autoScale=on wins over viewLimits; a variant track takes the name alone.
        let mut scaled = config(TrackKind::Quantitative);
        apply_track_header_hints(
            &mut scaled,
            &parse_track_line("track viewLimits=0:9 autoScale=on").unwrap(),
        );
        assert_eq!(
            scaled.quantitative.scale_mode,
            QuantitativeScaleMode::Automatic
        );
        let mut variants = config(TrackKind::Variant);
        apply_track_header_hints(&mut variants, &hints);
        assert_eq!(variants.name, "signal");
        assert_eq!(variants.variant, config(TrackKind::Variant).variant);
    }
}
