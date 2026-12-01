//! Copies the records of a text feature file that overlap a region, as the file wrote them.
//!
//! The export is in the source's own format: the header and comment lines, then every record
//! line whose extent overlaps the region, byte for byte. Nothing is parsed beyond the columns
//! that hold a record's contig and extent, so attributes the viewer does not model survive.

use std::fs::File;
use std::io::{BufRead, BufReader, Write};
use std::path::Path;

use rgv_core::GenomicSourceFormat;

use super::TrackError;
use super::text_source::decompressed;

/// What a source-format export wrote.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct SourceFeatureExport {
    /// Record lines written.
    pub records: u64,
    /// Header and comment lines written.
    pub header_lines: u64,
}

/// Where a format keeps a record's contig, start and end, and whether its start is one-based.
#[derive(Clone, Copy)]
struct Columns {
    contig: usize,
    start: usize,
    end: usize,
    one_based: bool,
}

/// Whether a text feature format can be exported in its own lines.
#[must_use]
pub const fn source_feature_export_supported(format: GenomicSourceFormat) -> bool {
    matches!(
        format,
        GenomicSourceFormat::Bed
            | GenomicSourceFormat::NarrowPeak
            | GenomicSourceFormat::BroadPeak
            | GenomicSourceFormat::Gff3
            | GenomicSourceFormat::Gtf
            | GenomicSourceFormat::GenePred
            | GenomicSourceFormat::RefFlat
            | GenomicSourceFormat::Psl
    )
}

fn columns(format: GenomicSourceFormat, fields: &[&str]) -> Option<Columns> {
    let zero_based = |contig, start, end| Columns {
        contig,
        start,
        end,
        one_based: false,
    };
    Some(match format {
        GenomicSourceFormat::Bed
        | GenomicSourceFormat::NarrowPeak
        | GenomicSourceFormat::BroadPeak => zero_based(0, 1, 2),
        GenomicSourceFormat::Gff3 | GenomicSourceFormat::Gtf => Columns {
            contig: 0,
            start: 3,
            end: 4,
            one_based: true,
        },
        // genePred may carry a leading bin column: the strand column tells which.
        GenomicSourceFormat::GenePred => {
            if matches!(fields.get(2), Some(&"+" | &"-")) {
                zero_based(1, 3, 4)
            } else {
                zero_based(2, 4, 5)
            }
        }
        GenomicSourceFormat::RefFlat => zero_based(2, 4, 5),
        GenomicSourceFormat::Psl => zero_based(13, 15, 16),
        _ => return None,
    })
}

/// A contig name without a `chr` prefix and with the mitochondrion as `M`, so `1` matches
/// `chr1` and `MT` matches `chrM`.
fn contig_key(name: &str) -> String {
    let bare = if name.len() > 3 && name[..3].eq_ignore_ascii_case("chr") {
        &name[3..]
    } else {
        name
    };
    if bare.eq_ignore_ascii_case("MT") {
        "M".to_owned()
    } else {
        bare.to_owned()
    }
}

/// Copies from `reader` to `writer` the header lines and the record lines of `format` that
/// overlap the zero-based half-open `[start, end)` on `contig`.
pub fn export_source_feature_lines_from(
    reader: impl BufRead,
    format: GenomicSourceFormat,
    contig: &str,
    start: u64,
    end: u64,
    mut writer: impl Write,
) -> Result<SourceFeatureExport, TrackError> {
    if !source_feature_export_supported(format) {
        return Err(TrackError::Io(std::io::Error::other(
            "this track's format cannot be exported in its own lines; export features as BED",
        )));
    }
    let wanted = contig_key(contig);
    let mut export = SourceFeatureExport::default();
    for line in reader.lines() {
        let line = line?;
        if line.starts_with("##FASTA") {
            break;
        }
        let trimmed = line.trim_end();
        if trimmed.is_empty() {
            continue;
        }
        let fields = trimmed.split('\t').collect::<Vec<_>>();
        let located = columns(format, &fields).and_then(|columns| {
            let record_start = fields.get(columns.start)?.parse::<u64>().ok()?;
            let record_end = fields.get(columns.end)?.parse::<u64>().ok()?;
            Some((
                *fields.get(columns.contig)?,
                if columns.one_based {
                    record_start.saturating_sub(1)
                } else {
                    record_start
                },
                record_end,
            ))
        });
        match located {
            Some((record_contig, record_start, record_end)) => {
                // A zero-length record (an insertion point) is kept when it lies in the region.
                let overlaps = record_start < end && record_end.max(record_start + 1) > start;
                if overlaps && contig_key(record_contig) == wanted {
                    writeln!(writer, "{trimmed}")?;
                    export.records += 1;
                }
            }
            // Not a record: a comment, a `track` or `browser` line, or a format's own header
            // (the lines above a PSL table). Space-separated BED is not handled as records.
            None => {
                if export.records == 0
                    || trimmed.starts_with('#')
                    || trimmed.starts_with("track")
                    || trimmed.starts_with("browser")
                {
                    writeln!(writer, "{trimmed}")?;
                    export.header_lines += 1;
                }
            }
        }
    }
    writer.flush()?;
    Ok(export)
}

/// [`export_source_feature_lines_from`] for a local file, plain or gzip-compressed.
pub fn export_source_feature_lines(
    path: impl AsRef<Path>,
    format: GenomicSourceFormat,
    contig: &str,
    start: u64,
    end: u64,
    writer: impl Write,
) -> Result<SourceFeatureExport, TrackError> {
    let reader = decompressed(BufReader::new(File::open(path)?))?;
    export_source_feature_lines_from(reader, format, contig, start, end, writer)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn export(
        text: &str,
        format: GenomicSourceFormat,
        contig: &str,
        start: u64,
        end: u64,
    ) -> String {
        let mut out = Vec::new();
        export_source_feature_lines_from(text.as_bytes(), format, contig, start, end, &mut out)
            .unwrap();
        String::from_utf8(out).unwrap()
    }

    #[test]
    fn bed_lines_overlapping_the_region_are_copied_unchanged_under_the_header() {
        let text = "track name=x\n#note\nchr1\t100\t200\ta\t5\t+\textra\n\
                    chr1\t300\t400\tb\nchr2\t100\t200\tc\n1\t150\t160\td\n";
        assert_eq!(
            export(text, GenomicSourceFormat::Bed, "chr1", 150, 300),
            "track name=x\n#note\nchr1\t100\t200\ta\t5\t+\textra\n1\t150\t160\td\n"
        );
        // Half-open: a record ending where the region starts is outside it.
        assert_eq!(
            export(text, GenomicSourceFormat::Bed, "chr1", 200, 300),
            "track name=x\n#note\n"
        );
    }

    #[test]
    fn gff_coordinates_are_one_based_and_the_fasta_section_is_left_out() {
        let text = "##gff-version 3\nchr1\ts\tgene\t101\t200\t.\t+\t.\tID=g1;Note=kept as is\n\
                    chr1\ts\tgene\t201\t300\t.\t-\t.\tID=g2\n##FASTA\n>chr1\nACGT\n";
        // Zero-based [100, 200) is one-based 101 to 200: the first gene only.
        assert_eq!(
            export(text, GenomicSourceFormat::Gff3, "1", 100, 200),
            "##gff-version 3\nchr1\ts\tgene\t101\t200\t.\t+\t.\tID=g1;Note=kept as is\n"
        );
    }

    #[test]
    fn gene_pred_with_or_without_a_bin_column_and_binary_formats_are_refused() {
        let plain = "tx1\tchr1\t+\t100\t200\t120\t180\t1\t100,\t200,\n";
        let binned = "585\ttx1\tchr1\t+\t100\t200\t120\t180\t1\t100,\t200,\n";
        for text in [plain, binned] {
            assert_eq!(
                export(text, GenomicSourceFormat::GenePred, "chr1", 0, 150),
                text
            );
            assert_eq!(
                export(text, GenomicSourceFormat::GenePred, "chr1", 200, 300),
                ""
            );
        }
        let mut out = Vec::new();
        assert!(
            export_source_feature_lines_from(
                &b""[..],
                GenomicSourceFormat::BigBed,
                "chr1",
                0,
                1,
                &mut out
            )
            .is_err()
        );
    }
}
