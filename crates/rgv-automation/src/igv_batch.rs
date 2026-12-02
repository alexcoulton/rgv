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
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(tag = "statement", rename_all = "snake_case")]
pub enum IgvStatement {
    /// `new`: close every track.
    New,
    /// `genome <path or URL>`.
    Genome {
        /// The genome's FASTA, 2bit or genome description, as a path or URL.
        genome: String,
    },
    /// `load <file>[,<file>…] [index=…] [name=…] [format=…]`: one statement to a file.
    Load {
        /// The file to load, as a path or URL.
        path: String,
        /// The name to give the track (`name=`).
        name: Option<String>,
        /// The file's index (`index=`). Not supported yet: a statement with one fails.
        index: Option<String>,
        /// The file's format (`format=`). Not supported yet: a statement with one fails.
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
    /// `sort <option> [<locus>]`.
    Sort {
        /// IGV's sort option: `base`, `position`, `strand`, `quality`, `readGroup`, ….
        option: String,
        /// The position the order is anchored at, as IGV writes a locus.
        locus: Option<String>,
    },
    /// `group <option> [<tag>]`.
    Group {
        /// IGV's group option: `none`, `strand`, `readGroup`, `supplementary`, ….
        option: String,
        /// The tag of `group tag <tag>`. Not supported yet: a statement with one fails.
        tag: Option<String>,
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
#[derive(Clone, Debug, PartialEq, Eq)]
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
    ("collapse", "is not supported yet"),
    ("expand", "is not supported yet"),
    ("squish", "is not supported yet"),
    ("colorby", "is not supported yet"),
    ("setcolor", "is not supported yet"),
    ("setaltcolor", "is not supported yet"),
    ("setdatarange", "is not supported yet"),
    ("setlogscale", "is not supported yet"),
    ("settrackheight", "is not supported yet"),
    ("setrowheight", "is not supported yet"),
    ("overlay", "is not supported yet"),
    ("separate", "is not supported yet"),
    ("sortbyattribute", "is not supported yet"),
    ("showattributes", "is not supported yet"),
    ("showdatarange", "is not supported yet"),
    ("setsequencestrand", "is not supported yet"),
    ("setsequenceshowtranslation", "is not supported yet"),
    ("scrolltotrack", "is not supported yet"),
    ("gototrack", "is not supported yet"),
    ("scrolltotop", "is not supported yet"),
    ("fittracks", "is not supported yet"),
    ("renametrack", "is not supported yet"),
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
        "sort" => IgvStatement::Sort {
            option: arguments
                .first()
                .cloned()
                .unwrap_or_else(|| "base".to_owned()),
            locus: arguments.get(1).cloned(),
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
        commands.push(crate::AutomationCommand::Igv {
            line: line.line,
            statement: line.statement,
        });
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
                locus: None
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
        assert!(igv_batch_commands("new\nsquish\n").is_err());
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
        assert_eq!(parse_igv_line("collapse", 4).unwrap_err().line, 4);
    }
}
