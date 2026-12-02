//! IGV batch scripts, read into statements RGV can run.
//!
//! An IGV batch script is one command to a line (`load reads.bam`, `goto chr1:100-200`,
//! `snapshot`). Each line that RGV has an equivalent for becomes an [`IgvStatement`]; the
//! desktop turns a statement into one of its own typed automation commands when the line
//! runs, against the tracks that are open at that moment, so there is one execution engine
//! and a script addresses tracks as IGV scripts do (all of them, or by name).
//!
//! A command RGV has no equivalent for is an error that names the command and its line. It
//! is never skipped silently: a script that half-runs is worse than one that does not start.
//! A few IGV commands that only tune IGV itself (`setSleepInterval`, `maxPanelHeight`,
//! `toFront`, credentials) are accepted and do nothing.

use serde::{Deserialize, Serialize};

/// One line of an IGV batch script.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(tag = "statement", rename_all = "snake_case")]
pub enum IgvStatement {
    /// `new`: close every track.
    New,
    /// `genome <id, path or URL>`.
    Genome {
        /// A hosted genome's id (`hg38`), or the genome's FASTA, 2bit or genome description as
        /// a path or URL.
        genome: String,
    },
    /// `load <file>[,<file>…] [index=…] [name=…] [format=…]`: one statement to a file.
    Load {
        /// The file to load, as a path or URL.
        path: String,
        /// The name to give the track (`name=`).
        name: Option<String>,
        /// The file's index (`index=`): the index's URL for a file at a URL. A local file's
        /// index is found beside it, so one named anywhere else fails.
        index: Option<String>,
        /// The file's format (`format=`), for a file whose name does not say it: `bed`,
        /// `vcf`, `bedgraph`, `gff3`, ….
        format: Option<String>,
    },
    /// `goto <locus or name>…`.
    Goto {
        /// Loci (`chr1:100-200`), or a single gene or feature name.
        loci: Vec<String>,
    },
    /// `snapshotDirectory <directory>`.
    SnapshotDirectory {
        /// Where the script's following snapshots are written; made if it is missing.
        directory: String,
    },
    /// `snapshot [<file>]`.
    Snapshot {
        /// The `.png` or `.svg` file to write; named for the locus when absent.
        file: Option<String>,
    },
    /// `region <contig> <start> <end> [<description>]`, one-based inclusive as IGV writes it.
    Region {
        /// The contig the region is on.
        contig: String,
        /// The region's first base, counted from 1.
        start: u64,
        /// The region's last base, counted from 1.
        end: u64,
        /// The region's description, which becomes its name.
        name: Option<String>,
    },
    /// `sort <option> [<locus>] [reverse]` and `sort tag <tag> [<locus>] [reverse]`.
    Sort {
        /// IGV's sort option: `base`, `position`, `strand`, `quality`, `readGroup`, `tag`, ….
        option: String,
        /// The position the order is anchored at, as IGV writes a locus.
        locus: Option<String>,
        /// The SAM tag of `sort tag <tag>`, for example `HP`.
        #[serde(default)]
        tag: Option<String>,
        /// True when the line ends in `reverse`: the order is turned round.
        #[serde(default)]
        reverse: bool,
    },
    /// `group <option> [<tag or locus>]`.
    Group {
        /// IGV's group option: `none`, `strand`, `readGroup`, `supplementary`, `tag`, ….
        option: String,
        /// The SAM tag of `group tag <tag>`; for `base_at_pos` and `insertion_at_pos`, the
        /// position as IGV writes a locus.
        tag: Option<String>,
    },
    /// `colorBy <option> [<tag>]`: how reads are coloured, on every alignment track.
    ColorBy {
        /// IGV's colour option: `READ_STRAND`, `INSERT_SIZE`, `SAMPLE`, `TAG`, `NONE`, ….
        option: String,
        /// The SAM tag of `colorBy TAG <tag>`.
        tag: Option<String>,
    },
    /// `overlay <name> <track> <track>…`: draws signal tracks in one lane.
    Overlay {
        /// The name IGV gives the merged track; `separate <name>` undoes this overlay.
        name: String,
        /// The names of the signal tracks to draw together; at least two.
        tracks: Vec<String>,
    },
    /// `separate [<name>]`: gives overlaid signal tracks their own lanes again.
    Separate {
        /// The overlay's name, or the name of one of its tracks; every overlay when absent.
        track: Option<String>,
    },
    /// `viewaspairs [false]`.
    ViewAsPairs {
        /// Whether alignments are drawn as pairs.
        enabled: bool,
    },
    /// `zoomin` and `zoomout`.
    Zoom {
        /// True for `zoomin`, false for `zoomout`.
        zoom_in: bool,
    },
    /// `remove <track name>`.
    Remove {
        /// The name of the track to remove.
        track: String,
    },
    /// `saveSession <file>`.
    SaveSession {
        /// The RGV session file to write.
        path: String,
    },
    /// `setColor <colour> [<track>]` and `setAltColor`.
    SetColor {
        /// The colour, as red, green and blue.
        color: [u8; 3],
        /// True for `setAltColor`: the colour of negative values or reverse-strand features.
        alternate: bool,
        /// The track to colour; every signal and feature track when absent.
        track: Option<String>,
    },
    /// `setDataRange <min,max | auto> [<track>]`.
    SetDataRange {
        /// The range's minimum and maximum; absent for `auto`.
        range: Option<[f32; 2]>,
        /// The signal track to scale; every one when absent.
        track: Option<String>,
    },
    /// `setLogScale <true | false> [<track>]`.
    SetLogScale {
        /// Whether the signal is drawn on a logarithmic scale.
        enabled: bool,
        /// The signal track; every one when absent.
        track: Option<String>,
    },
    /// `collapse`, `squish` and `expand`, each with an optional track.
    DisplayMode {
        /// `collapsed`, `squished` or `expanded`.
        mode: String,
        /// The feature track; every one when absent.
        track: Option<String>,
    },
    /// `setTrackHeight <height> [<track>]`.
    SetTrackHeight {
        /// The height in points.
        height: u32,
        /// The track; every annotation track when absent.
        track: Option<String>,
    },
    /// `renameTrack <current name> <new name>`.
    RenameTrack {
        /// The track's current name.
        track: String,
        /// Its new name.
        name: String,
    },
    /// `sortByAttribute <attribute>`: orders the tracks by a column of the sample table.
    SortByAttribute {
        /// The sample-table column.
        attribute: String,
    },
    /// `showAttributes`: shows the sample attribute strip.
    ShowAttributes,
    /// `scrollToTop`.
    ScrollToTop,
    /// `echo`: answers and does nothing.
    Echo,
    /// A command that only tunes IGV itself; accepted and ignored.
    Ignored {
        /// The command as the script wrote it.
        command: String,
    },
    /// `exit`.
    Exit,
}

/// A statement and the line it came from.
#[derive(Clone, Debug, PartialEq)]
pub struct IgvBatchLine {
    /// One-based line of the script.
    pub line: u32,
    pub statement: IgvStatement,
}

/// Why a script, or one line of it, cannot be run.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
#[error("IGV batch line {line}: `{command}` {message}")]
pub struct IgvBatchError {
    pub line: u32,
    pub command: String,
    pub message: String,
}

/// Commands that only tune IGV's own window, timing or credentials.
const IGNORED_COMMANDS: &[&str] = &[
    "setsleepinterval",
    "maxpanelheight",
    "tofront",
    "clearcredentials",
    "setcredentials",
    "setaccesstoken",
    "clearaccesstokens",
    "tweakdivider",
    "version",
];

/// IGV commands RGV knows of and does not run yet, with what to say about each.
const UNSUPPORTED_COMMANDS: &[(&str, &str)] = &[
    (
        "preference",
        "is not supported: IGV preferences have no RGV equivalent",
    ),
    ("setrowheight", "is not supported yet"),
    ("showdatarange", "is not supported yet"),
    ("setsequencestrand", "is not supported yet"),
    ("setsequenceshowtranslation", "is not supported yet"),
    ("scrolltotrack", "is not supported yet"),
    ("gototrack", "is not supported yet"),
    ("fittracks", "is not supported yet"),
    ("maxdepth", "is not supported yet"),
    ("samplingwindowsize", "is not supported yet"),
    ("samplingreadcount", "is not supported yet"),
    ("addframes", "is not supported yet"),
    (
        "uisnapshot",
        "is not supported: it captures IGV's own interface",
    ),
    ("toolsyaml", "is not supported: it is an IGV debugging aid"),
    ("currentgenomepath", "is not supported"),
    ("reset", "is not supported yet"),
    ("clear", "is not supported yet"),
];

/// A track name as a script gives it: the rest of the line, with IGV's `%20` for a space.
/// `None` when the line names no track, which means every track the command applies to.
fn track_name(arguments: &[String]) -> Option<String> {
    let name = arguments.join(" ").replace("%20", " ");
    (!name.trim().is_empty()).then(|| name.trim().to_owned())
}

/// A colour as IGV scripts write one: `255,0,0`, `FF0000` or `#FF0000`.
#[must_use]
pub fn parse_igv_color(text: &str) -> Option<[u8; 3]> {
    let text = text.trim();
    let hex = text.strip_prefix('#').unwrap_or(text);
    if hex.len() == 6 && hex.bytes().all(|byte| byte.is_ascii_hexdigit()) && !text.contains(',') {
        let channel = |index: usize| u8::from_str_radix(&hex[index..index + 2], 16).ok();
        return Some([channel(0)?, channel(2)?, channel(4)?]);
    }
    let mut parts = text.split(',').map(|part| part.trim().parse::<u8>());
    match (parts.next(), parts.next(), parts.next(), parts.next()) {
        (Some(Ok(red)), Some(Ok(green)), Some(Ok(blue)), None) => Some([red, green, blue]),
        _ => None,
    }
}

/// Splits a line on whitespace, keeping a `"quoted part"` (as a path with spaces is written)
/// together and without its quotes.
fn tokens(line: &str) -> Vec<String> {
    let mut tokens = Vec::new();
    let mut current = String::new();
    let mut quoted = false;
    let mut any = false;
    for character in line.chars() {
        match character {
            '"' => {
                quoted = !quoted;
                any = true;
            }
            character if character.is_whitespace() && !quoted => {
                if any {
                    tokens.push(std::mem::take(&mut current));
                    any = false;
                }
            }
            character => {
                current.push(character);
                any = true;
            }
        }
    }
    if any {
        tokens.push(current);
    }
    tokens
}

/// Reads one script line. `Ok(vec![])` for a blank line or a comment; several statements
/// for a `load` of several files.
///
/// # Errors
/// When the command is unknown, unsupported or missing an argument.
pub fn parse_igv_line(text: &str, line: u32) -> Result<Vec<IgvStatement>, IgvBatchError> {
    let trimmed = text.trim();
    if trimmed.is_empty() || trimmed.starts_with('#') || trimmed.starts_with("//") {
        return Ok(Vec::new());
    }
    let tokens = tokens(trimmed);
    let Some((command, arguments)) = tokens.split_first() else {
        return Ok(Vec::new());
    };
    let fail = |message: &str| IgvBatchError {
        line,
        command: command.clone(),
        message: message.to_owned(),
    };
    let first = || {
        arguments
            .first()
            .cloned()
            .ok_or_else(|| fail("needs an argument"))
    };
    let lower = command.to_ascii_lowercase();
    let statement = match lower.as_str() {
        "new" => IgvStatement::New,
        "genome" => IgvStatement::Genome { genome: first()? },
        "load" | "loadfile" => {
            // `key=value` arguments apply to every file of the line.
            let option = |key: &str| {
                arguments.iter().skip(1).find_map(|argument| {
                    argument
                        .split_once('=')
                        .filter(|(name, _)| name.eq_ignore_ascii_case(key))
                        .map(|(_, value)| value.to_owned())
                })
            };
            let files = first()?;
            let statements = files
                .split(',')
                .map(str::trim)
                .filter(|file| !file.is_empty())
                .map(|file| IgvStatement::Load {
                    path: file.to_owned(),
                    name: option("name"),
                    index: option("index"),
                    format: option("format"),
                })
                .collect::<Vec<_>>();
            if statements.is_empty() {
                return Err(fail("names no file"));
            }
            return Ok(statements);
        }
        "goto" | "gotoimmediate" => {
            if arguments.is_empty() {
                return Err(fail("needs a locus"));
            }
            IgvStatement::Goto {
                loci: arguments.to_vec(),
            }
        }
        "snapshotdirectory" => IgvStatement::SnapshotDirectory {
            directory: first()?,
        },
        "snapshot" => IgvStatement::Snapshot {
            file: arguments.first().cloned(),
        },
        "region" => {
            let [contig, start, end, rest @ ..] = arguments else {
                return Err(fail("needs a contig, a start and an end"));
            };
            let number = |text: &String| {
                text.replace(',', "")
                    .parse::<u64>()
                    .map_err(|_| fail("needs whole-number coordinates"))
            };
            let (start, end) = (number(start)?, number(end)?);
            if start == 0 || end < start {
                return Err(fail("needs a start of at least 1 and an end not before it"));
            }
            IgvStatement::Region {
                contig: contig.clone(),
                start,
                end,
                name: (!rest.is_empty()).then(|| rest.join(" ")),
            }
        }
        "sort" => {
            let option = arguments
                .first()
                .cloned()
                .unwrap_or_else(|| "base".to_owned());
            let mut rest = arguments.iter().skip(1).cloned().collect::<Vec<_>>();
            let tag = if option.eq_ignore_ascii_case("tag") {
                if rest.is_empty() {
                    return Err(fail("by tag needs the tag, as in `sort tag HP`"));
                }
                Some(rest.remove(0))
            } else {
                None
            };
            // `reverse` is IGV's reserved word for turning the order round; the locus
            // before it is optional.
            let reverse = rest
                .last()
                .is_some_and(|last| last.eq_ignore_ascii_case("reverse"));
            if reverse {
                rest.pop();
            }
            IgvStatement::Sort {
                option,
                locus: rest.first().cloned(),
                tag,
                reverse,
            }
        }
        "colorby" => IgvStatement::ColorBy {
            option: first()?,
            tag: arguments.get(1).cloned(),
        },
        "overlay" => {
            if arguments.len() < 3 {
                return Err(fail(
                    "needs a name and at least two tracks: overlay <name> <track> <track>",
                ));
            }
            IgvStatement::Overlay {
                name: arguments[0].clone(),
                tracks: arguments[1..].to_vec(),
            }
        }
        "separate" => IgvStatement::Separate {
            track: track_name(&arguments),
        },
        "group" => IgvStatement::Group {
            option: arguments
                .first()
                .cloned()
                .unwrap_or_else(|| "none".to_owned()),
            tag: arguments.get(1).cloned(),
        },
        "viewaspairs" => IgvStatement::ViewAsPairs {
            enabled: !arguments
                .first()
                .is_some_and(|argument| argument.eq_ignore_ascii_case("false")),
        },
        "zoomin" => IgvStatement::Zoom { zoom_in: true },
        "zoomout" => IgvStatement::Zoom { zoom_in: false },
        "remove" => IgvStatement::Remove {
            track: arguments.join(" "),
        },
        "savesession" => IgvStatement::SaveSession { path: first()? },
        "setcolor" | "setaltcolor" => IgvStatement::SetColor {
            color: parse_igv_color(&first()?).ok_or_else(|| {
                fail("needs a colour as red,green,blue or six hexadecimal digits")
            })?,
            alternate: lower == "setaltcolor",
            track: track_name(arguments.get(1..).unwrap_or_default()),
        },
        "setdatarange" => {
            let text = first()?;
            let range =
                if text.eq_ignore_ascii_case("auto") || text.eq_ignore_ascii_case("autoscale") {
                    None
                } else {
                    // `min,max`, or IGV's `min,baseline,max`, of which the ends are the range.
                    let numbers = text
                        .split(',')
                        .map(|number| number.trim().parse::<f32>())
                        .collect::<Result<Vec<_>, _>>()
                        .map_err(|_| fail("needs auto or min,max"))?;
                    match numbers.as_slice() {
                        [minimum, maximum] | [minimum, _, maximum]
                            if minimum.is_finite() && maximum.is_finite() && minimum < maximum =>
                        {
                            Some([*minimum, *maximum])
                        }
                        _ => return Err(fail("needs auto or min,max with min below max")),
                    }
                };
            IgvStatement::SetDataRange {
                range,
                track: track_name(arguments.get(1..).unwrap_or_default()),
            }
        }
        "setlogscale" => IgvStatement::SetLogScale {
            enabled: !first()?.eq_ignore_ascii_case("false"),
            track: track_name(arguments.get(1..).unwrap_or_default()),
        },
        "collapse" | "squish" | "expand" => IgvStatement::DisplayMode {
            mode: match lower.as_str() {
                "collapse" => "collapsed",
                "squish" => "squished",
                _ => "expanded",
            }
            .to_owned(),
            track: track_name(arguments),
        },
        "settrackheight" => {
            // IGV takes the height and the track in either order.
            let (height, rest) = match arguments {
                [height, rest @ ..] if height.parse::<u32>().is_ok() => (height, rest.to_vec()),
                [rest @ .., height] if height.parse::<u32>().is_ok() => (height, rest.to_vec()),
                _ => return Err(fail("needs a height in points")),
            };
            IgvStatement::SetTrackHeight {
                height: height
                    .parse()
                    .map_err(|_| fail("needs a height in points"))?,
                track: track_name(&rest),
            }
        }
        "renametrack" => {
            let [track, name] = arguments else {
                return Err(fail("needs the current name and the new name"));
            };
            IgvStatement::RenameTrack {
                track: track.replace("%20", " "),
                name: name.replace("%20", " "),
            }
        }
        "sortbyattribute" => IgvStatement::SortByAttribute {
            attribute: first()?,
        },
        "showattributes" => IgvStatement::ShowAttributes,
        "scrolltotop" => IgvStatement::ScrollToTop,
        "echo" => IgvStatement::Echo,
        "exit" => IgvStatement::Exit,
        ignored if IGNORED_COMMANDS.contains(&ignored) => IgvStatement::Ignored {
            command: command.clone(),
        },
        other => {
            return Err(
                match UNSUPPORTED_COMMANDS.iter().find(|(name, _)| *name == other) {
                    Some((_, message)) => fail(message),
                    None => fail("is not an IGV batch command RGV knows"),
                },
            );
        }
    };
    if matches!(&statement, IgvStatement::Remove { track } if track.is_empty()) {
        return Err(fail("needs a track name"));
    }
    Ok(vec![statement])
}

/// Reads a whole script. Nothing is returned unless every line can be run.
///
/// # Errors
/// The first line that cannot be run, by number and command.
pub fn parse_igv_batch(text: &str) -> Result<Vec<IgvBatchLine>, IgvBatchError> {
    let mut lines = Vec::new();
    for (index, text) in text.lines().enumerate() {
        let line = u32::try_from(index + 1).unwrap_or(u32::MAX);
        lines.extend(
            parse_igv_line(text, line)?
                .into_iter()
                .map(|statement| IgvBatchLine { line, statement }),
        );
    }
    Ok(lines)
}

/// How long a script's `snapshot` waits for the view to finish loading before it gives up.
pub const IGV_SNAPSHOT_SETTLE_TIMEOUT_MILLIS: u64 = 120_000;

/// A whole script as an automation batch: one `igv` command to a statement. A `snapshot` or
/// `saveSession` is preceded by a wait for the view to settle, since an IGV script expects
/// what it captures to be what it asked for.
///
/// # Errors
/// As [`parse_igv_batch`].
pub fn igv_batch_commands(text: &str) -> Result<crate::AutomationBatch, IgvBatchError> {
    let mut commands = Vec::new();
    for line in parse_igv_batch(text)? {
        if matches!(
            line.statement,
            IgvStatement::Snapshot { .. } | IgvStatement::SaveSession { .. }
        ) {
            commands.push(crate::AutomationCommand::WaitUntilSettled {
                timeout_millis: IGV_SNAPSHOT_SETTLE_TIMEOUT_MILLIS,
            });
        }
        // An IGV session, a genome and a file with a named index or format open in the
        // background; what follows waits for them.
        let opens_session = match &line.statement {
            IgvStatement::Load {
                path,
                index,
                format,
                ..
            } => path.to_ascii_lowercase().ends_with(".xml") || index.is_some() || format.is_some(),
            IgvStatement::Genome { .. } => true,
            _ => false,
        };
        commands.push(crate::AutomationCommand::Igv {
            line: line.line,
            statement: line.statement,
        });
        if opens_session {
            commands.push(crate::AutomationCommand::WaitUntilSettled {
                timeout_millis: IGV_SNAPSHOT_SETTLE_TIMEOUT_MILLIS,
            });
        }
    }
    Ok(crate::AutomationBatch {
        schema_version: crate::AUTOMATION_SCHEMA_VERSION,
        commands,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn one(text: &str) -> IgvStatement {
        let mut statements = parse_igv_line(text, 1).expect(text);
        assert_eq!(statements.len(), 1, "{text}");
        statements.remove(0)
    }

    #[test]
    fn a_typical_script_is_read_line_by_line() {
        let script = "new\n# a comment\n\ngenome /data/hg38.fa\nload a.bam,b.bam name=Tumour\n\
                      snapshotDirectory /tmp/shots\ngoto chr1:100-200 chr2:5\nsort position\n\
                      snapshot first.png\nexit\n";
        let lines = parse_igv_batch(script).unwrap();
        let numbered = lines.iter().map(|line| line.line).collect::<Vec<_>>();
        // The two files of one `load` line are two statements of that line.
        assert_eq!(numbered, [1, 4, 5, 5, 6, 7, 8, 9, 10]);
        assert_eq!(
            lines[2].statement,
            IgvStatement::Load {
                path: "a.bam".to_owned(),
                name: Some("Tumour".to_owned()),
                index: None,
                format: None,
            }
        );
        assert_eq!(
            lines[5].statement,
            IgvStatement::Goto {
                loci: vec!["chr1:100-200".to_owned(), "chr2:5".to_owned()]
            }
        );
        assert_eq!(lines[8].statement, IgvStatement::Exit);
    }

    #[test]
    fn commands_are_read_without_regard_to_case_and_with_their_arguments() {
        assert_eq!(
            one("LOAD \"/my data/reads.bam\" index=/idx/reads.bai format=bam"),
            IgvStatement::Load {
                path: "/my data/reads.bam".to_owned(),
                name: None,
                index: Some("/idx/reads.bai".to_owned()),
                format: Some("bam".to_owned()),
            }
        );
        assert_eq!(
            one("region chr1 1,000 2,000 my favourite"),
            IgvStatement::Region {
                contig: "chr1".to_owned(),
                start: 1_000,
                end: 2_000,
                name: Some("my favourite".to_owned()),
            }
        );
        assert_eq!(one("snapshot"), IgvStatement::Snapshot { file: None });
        assert_eq!(
            one("viewaspairs"),
            IgvStatement::ViewAsPairs { enabled: true }
        );
        assert_eq!(
            one("viewAsPairs false"),
            IgvStatement::ViewAsPairs { enabled: false }
        );
        assert_eq!(one("zoomIn"), IgvStatement::Zoom { zoom_in: true });
        assert_eq!(
            one("sort"),
            IgvStatement::Sort {
                option: "base".to_owned(),
                locus: None,
                tag: None,
                reverse: false
            }
        );
        assert_eq!(
            one("sort tag HP chr1:500 reverse"),
            IgvStatement::Sort {
                option: "tag".to_owned(),
                locus: Some("chr1:500".to_owned()),
                tag: Some("HP".to_owned()),
                reverse: true
            }
        );
        assert_eq!(
            one("sort position reverse"),
            IgvStatement::Sort {
                option: "position".to_owned(),
                locus: None,
                tag: None,
                reverse: true
            }
        );
        assert!(parse_igv_line("sort tag", 1).is_err());
        assert_eq!(
            one("colorBy TAG HP"),
            IgvStatement::ColorBy {
                option: "TAG".to_owned(),
                tag: Some("HP".to_owned())
            }
        );
        assert_eq!(
            one("overlay Merged a.bedgraph b.bedgraph"),
            IgvStatement::Overlay {
                name: "Merged".to_owned(),
                tracks: vec!["a.bedgraph".to_owned(), "b.bedgraph".to_owned()]
            }
        );
        assert!(parse_igv_line("overlay Merged a.bedgraph", 1).is_err());
        assert_eq!(
            one("separate Merged"),
            IgvStatement::Separate {
                track: Some("Merged".to_owned())
            }
        );
        assert_eq!(
            one("group TAG HP"),
            IgvStatement::Group {
                option: "TAG".to_owned(),
                tag: Some("HP".to_owned())
            }
        );
        assert_eq!(
            one("setSleepInterval 500"),
            IgvStatement::Ignored {
                command: "setSleepInterval".to_owned()
            }
        );
    }

    #[test]
    fn a_script_becomes_a_valid_batch_of_igv_commands() {
        let batch = igv_batch_commands("new\ngoto chr1:1-100\nsnapshot\n").unwrap();
        // The snapshot waits for the view first.
        assert_eq!(
            batch
                .commands
                .iter()
                .map(crate::AutomationCommand::name)
                .collect::<Vec<_>>(),
            ["igv", "igv", "wait_until_settled", "igv"]
        );
        assert!(batch.validate().is_ok());
        // The batch survives its own wire form.
        let json = serde_json::to_string(&batch).unwrap();
        assert_eq!(crate::AutomationBatch::from_json(&json).unwrap(), batch);
        assert!(igv_batch_commands("new\noverlay\n").is_err());
    }

    #[test]
    fn track_commands_take_a_value_and_an_optional_track() {
        assert_eq!(
            one("setColor 255,0,0 my signal"),
            IgvStatement::SetColor {
                color: [255, 0, 0],
                alternate: false,
                track: Some("my signal".to_owned()),
            }
        );
        assert_eq!(
            one("setAltColor #0000ff"),
            IgvStatement::SetColor {
                color: [0, 0, 255],
                alternate: true,
                track: None,
            }
        );
        assert_eq!(
            one("setDataRange 0,5.5 coverage.bw"),
            IgvStatement::SetDataRange {
                range: Some([0.0, 5.5]),
                track: Some("coverage.bw".to_owned()),
            }
        );
        // IGV's min,baseline,max gives its ends; auto has no range.
        assert_eq!(
            one("setDataRange -1,0,1"),
            IgvStatement::SetDataRange {
                range: Some([-1.0, 1.0]),
                track: None
            }
        );
        assert_eq!(
            one("setDataRange auto"),
            IgvStatement::SetDataRange {
                range: None,
                track: None
            }
        );
        assert!(parse_igv_line("setDataRange 5,1", 1).is_err());
        assert_eq!(
            one("squish genes.bed"),
            IgvStatement::DisplayMode {
                mode: "squished".to_owned(),
                track: Some("genes.bed".to_owned()),
            }
        );
        // The height and the track in either order.
        let expected = IgvStatement::SetTrackHeight {
            height: 200,
            track: Some("genes.bed".to_owned()),
        };
        assert_eq!(one("setTrackHeight 200 genes.bed"), expected);
        assert_eq!(one("setTrackHeight genes.bed 200"), expected);
        assert_eq!(
            one("renameTrack old%20name new"),
            IgvStatement::RenameTrack {
                track: "old name".to_owned(),
                name: "new".to_owned(),
            }
        );
        assert_eq!(parse_igv_color("ff8000"), Some([255, 128, 0]));
        assert_eq!(parse_igv_color("1,2,3"), Some([1, 2, 3]));
        assert_eq!(parse_igv_color("red"), None);
        assert!(parse_igv_line("setColor red", 1).is_err());
    }

    #[test]
    fn what_cannot_be_run_is_named_with_its_line() {
        let error = parse_igv_batch("new\nload a.bam\npreference SAM.SHOW_SOFT_CLIPPED true\n")
            .unwrap_err();
        assert_eq!((error.line, error.command.as_str()), (3, "preference"));
        assert!(error.to_string().contains("line 3"));
        assert!(error.to_string().contains("`preference`"));
        // Unknown, missing-argument and malformed lines likewise.
        assert_eq!(
            parse_igv_batch("frobnicate\n").unwrap_err().command,
            "frobnicate"
        );
        assert!(
            parse_igv_line("goto", 7)
                .unwrap_err()
                .message
                .contains("locus")
        );
        assert!(parse_igv_line("region chr1 5", 2).is_err());
        assert!(parse_igv_line("region chr1 9 3", 2).is_err());
        assert!(parse_igv_line("load", 2).is_err());
        assert!(parse_igv_line("remove", 2).is_err());
        assert_eq!(parse_igv_line("overlay", 4).unwrap_err().line, 4);
    }
}
