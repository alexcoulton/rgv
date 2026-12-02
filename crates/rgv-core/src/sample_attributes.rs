//! Sample information beyond the plain table: IGV's sectioned sample-information files, trio
//! files, and the colour an attribute value is drawn in.
//!
//! A sample-information file may hold three sections, each introduced by its own line:
//! `#sampleTable` (the table; also what a file with no section line holds), `#sampleMapping`
//! (track name, then the sample it shows) and `#colors` (attribute, value, colour). A colour
//! line for a text attribute names a value, or `*` for every value; one for a numeric
//! attribute gives a range as `min:max` (or `*`) and one colour, or two for a scale from the
//! first to the second.
//!
//! A `.trio` file is one family to a line: child, father, mother. It becomes a table with
//! `Family`, `Father`, `Mother` and `Relation` columns, which is what pedigree ordering reads.

use serde::{Deserialize, Serialize};

use crate::sample_metadata::{SampleMetadataError, SampleMetadataTable};

/// Most colour rules and track mappings one table holds.
pub const MAXIMUM_SAMPLE_ATTRIBUTE_RULES: usize = 10_000;

/// A colour the file gives an attribute's values.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct SampleAttributeColor {
    pub column: String,
    /// A value, `*` for any, or for a numeric attribute a `min:max` range.
    pub value: String,
    pub color: [u8; 3],
    /// The far end of a numeric scale that runs from `color`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub second_color: Option<[u8; 3]>,
}

/// Colours given to text values that no rule names: distinct, and readable beside each other.
const CATEGORY_COLORS: [[u8; 3]; 12] = [
    [66, 133, 244],
    [234, 88, 12],
    [22, 163, 74],
    [202, 138, 4],
    [147, 51, 234],
    [8, 145, 178],
    [219, 39, 119],
    [101, 163, 13],
    [220, 38, 38],
    [79, 70, 229],
    [120, 113, 108],
    [13, 148, 136],
];

fn parse_color(text: &str) -> Option<[u8; 3]> {
    let text = text.trim();
    if let Some(hex) = text.strip_prefix('#')
        && hex.len() == 6
    {
        let channel = |index: usize| u8::from_str_radix(&hex[index..index + 2], 16).ok();
        return Some([channel(0)?, channel(2)?, channel(4)?]);
    }
    let mut parts = text.split(',').map(|part| part.trim().parse::<u8>());
    match (parts.next(), parts.next(), parts.next(), parts.next()) {
        (Some(Ok(red)), Some(Ok(green)), Some(Ok(blue)), None) => Some([red, green, blue]),
        _ => None,
    }
}

fn mix(from: [u8; 3], to: [u8; 3], amount: f64) -> [u8; 3] {
    let amount = amount.clamp(0.0, 1.0);
    std::array::from_fn(|channel| {
        (f64::from(from[channel]) + (f64::from(to[channel]) - f64::from(from[channel])) * amount)
            .round() as u8
    })
}

/// A stable index for `value` among the category colours: the same value is the same colour
/// in every session.
fn category_index(value: &str) -> usize {
    // FNV-1a over the lowercased bytes.
    let hash = value
        .bytes()
        .map(|byte| byte.to_ascii_lowercase())
        .fold(0xcbf2_9ce4_8422_2325_u64, |hash, byte| {
            (hash ^ u64::from(byte)).wrapping_mul(0x0000_0100_0000_01b3)
        });
    (hash % CATEGORY_COLORS.len() as u64) as usize
}

impl SampleMetadataTable {
    /// Reads a sample table from a file's text: a `.trio` file, a sample-information file
    /// with sections, or a plain tab-separated table.
    ///
    /// # Errors
    /// As [`Self::from_tsv`].
    pub fn from_file_text(file_name: &str, text: &str) -> Result<Self, SampleMetadataError> {
        if file_name.to_ascii_lowercase().ends_with(".trio") {
            return Self::from_trio(text);
        }
        let sectioned = text.lines().any(|line| {
            matches!(
                line.trim().to_ascii_lowercase().as_str(),
                "#sampletable" | "#samplemapping" | "#colors"
            )
        });
        if sectioned {
            Self::from_sample_info(text)
        } else {
            Self::from_tsv(text)
        }
    }

    /// Reads a sample-information file with `#sampleTable`, `#sampleMapping` and `#colors`
    /// sections. A row shorter than the header is filled with empty values, and a longer one
    /// is cut to it, as IGV reads them.
    ///
    /// # Errors
    /// As [`Self::from_tsv`], for the table section.
    pub fn from_sample_info(text: &str) -> Result<Self, SampleMetadataError> {
        #[derive(Clone, Copy, PartialEq)]
        enum Section {
            Table,
            Mapping,
            Colors,
        }
        let mut section = Section::Table;
        let mut width = None;
        let mut table = String::new();
        let mut track_samples = Vec::new();
        let mut colors = Vec::new();
        for line in text.lines() {
            let line = line.trim_end_matches('\r');
            if line.starts_with('#') {
                section = match line.trim().to_ascii_lowercase().as_str() {
                    "#sampletable" => Section::Table,
                    "#samplemapping" => Section::Mapping,
                    "#colors" => Section::Colors,
                    _ => section,
                };
                continue;
            }
            if line.trim().is_empty() {
                continue;
            }
            let fields = line.split('\t').collect::<Vec<_>>();
            match section {
                Section::Table => {
                    let width = *width.get_or_insert(fields.len());
                    let row = (0..width)
                        .map(|index| fields.get(index).map_or("", |field| field.trim()))
                        .collect::<Vec<_>>();
                    table.push_str(&row.join("\t"));
                    table.push('\n');
                }
                Section::Mapping => {
                    if let [track, sample, ..] = fields.as_slice()
                        && !track.trim().is_empty()
                        && !sample.trim().is_empty()
                        && track_samples.len() < MAXIMUM_SAMPLE_ATTRIBUTE_RULES
                    {
                        track_samples.push((track.trim().to_owned(), sample.trim().to_owned()));
                    }
                }
                Section::Colors => {
                    if let [column, value, color, rest @ ..] = fields.as_slice()
                        && let Some(color) = parse_color(color)
                        && colors.len() < MAXIMUM_SAMPLE_ATTRIBUTE_RULES
                    {
                        colors.push(SampleAttributeColor {
                            column: column.trim().to_owned(),
                            value: value.trim().to_owned(),
                            color,
                            second_color: rest.first().and_then(|second| parse_color(second)),
                        });
                    }
                }
            }
        }
        let mut parsed = Self::from_tsv(&table)?;
        parsed.track_samples = track_samples;
        parsed.colors = colors;
        Ok(parsed)
    }

    /// Reads a trio file: one family to a line, as child, father, mother.
    ///
    /// # Errors
    /// When no line holds a family, or a sample is in two families.
    pub fn from_trio(text: &str) -> Result<Self, SampleMetadataError> {
        let mut table = String::from("Sample\tFamily\tFather\tMother\tRelation\n");
        let mut family = 0_usize;
        for line in text.lines() {
            if line.starts_with('#') {
                continue;
            }
            let members = line.split_whitespace().collect::<Vec<_>>();
            let [child, father, mother] = members.as_slice() else {
                continue;
            };
            family += 1;
            table.push_str(&format!("{child}\t{family}\t{father}\t{mother}\tchild\n"));
            table.push_str(&format!("{father}\t{family}\t\t\tfather\n"));
            table.push_str(&format!("{mother}\t{family}\t\t\tmother\n"));
        }
        if family == 0 {
            return Err(SampleMetadataError::MissingHeader);
        }
        Self::from_tsv(&table)
    }

    /// The least and greatest value of a column whose values are all numbers. `None` for a
    /// column with any other value, or none.
    #[must_use]
    pub fn numeric_range(&self, column_index: usize) -> Option<(f64, f64)> {
        let mut range: Option<(f64, f64)> = None;
        for value in self
            .rows
            .iter()
            .filter_map(|row| row.values.get(column_index))
            .filter(|value| !value.is_empty())
        {
            let number = value.trim().parse::<f64>().ok().filter(|n| n.is_finite())?;
            range = Some(range.map_or((number, number), |(low, high)| {
                (low.min(number), high.max(number))
            }));
        }
        range
    }

    /// The colour `value` of column `column_index` is drawn in: the file's own rule for it
    /// when there is one; otherwise a scale for a numeric column and a stable colour to a
    /// value for any other. `None` for an empty value, which is drawn as nothing.
    #[must_use]
    pub fn attribute_color(&self, column_index: usize, value: &str) -> Option<[u8; 3]> {
        let value = value.trim();
        if value.is_empty() {
            return None;
        }
        let column = self.columns.get(column_index)?;
        let range = self.numeric_range(column_index);
        let rules = self
            .colors
            .iter()
            .filter(|rule| rule.column.eq_ignore_ascii_case(column));
        if let (Some((low, high)), Ok(number)) = (range, value.parse::<f64>()) {
            // A numeric column: a rule gives the scale's range and colours.
            let rule = rules.clone().next();
            let (low, high) = rule
                .and_then(|rule| rule.value.split_once(':'))
                .and_then(|(low, high)| Some((low.trim().parse().ok()?, high.trim().parse().ok()?)))
                .unwrap_or((low, high));
            let amount = if high > low {
                (number - low) / (high - low)
            } else {
                1.0
            };
            return Some(match rule {
                Some(SampleAttributeColor {
                    color,
                    second_color: Some(second),
                    ..
                }) => mix(*color, *second, amount),
                Some(rule) => mix([255, 255, 255], rule.color, 0.15 + 0.85 * amount),
                None => mix([255, 255, 255], [37, 99, 235], 0.15 + 0.85 * amount),
            });
        }
        let mut any = None;
        for rule in rules {
            if rule.value.eq_ignore_ascii_case(value) {
                return Some(rule.color);
            }
            if rule.value == "*" {
                any = Some(rule.color);
            }
        }
        Some(any.unwrap_or(CATEGORY_COLORS[category_index(value)]))
    }

    /// The sample the file's mapping section gives the track named `track_name`.
    #[must_use]
    pub fn sample_of_track(&self, track_name: &str) -> Option<&str> {
        self.track_samples
            .iter()
            .find(|(track, _)| track == track_name)
            .map(|(_, sample)| sample.as_str())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const INFO: &str = "#sampleTable\nArray\tSubtype\tAge\textra\n\
        s1\tClassical\t40\n\
        s2\tNeural\t60\tx\ty\n\
        s3\t\t80\n\
        #sampleMapping\n\
        tumour.bam\ts1\n\
        #colors\n\
        Subtype\tClassical\t255,0,0\n\
        Subtype\t*\t#808080\n\
        Age\t0:100\t0,0,0\t200,100,0\n\
        bad\tline\n";

    #[test]
    fn a_sectioned_file_gives_the_table_the_mapping_and_the_colours() {
        let table = SampleMetadataTable::from_file_text("info.txt", INFO).unwrap();
        assert_eq!(table.key_column, "Array");
        assert_eq!(table.columns, ["Subtype", "Age", "extra"]);
        // A short row is filled out and a long one cut to the header.
        assert_eq!(table.row("s1").unwrap().values, ["Classical", "40", ""]);
        assert_eq!(table.row("s2").unwrap().values, ["Neural", "60", "x"]);
        assert_eq!(table.sample_of_track("tumour.bam"), Some("s1"));
        assert_eq!(table.sample_of_track("other.bam"), None);
        assert_eq!(table.colors.len(), 3);
    }

    #[test]
    fn values_take_the_files_colours_then_stable_ones() {
        let table = SampleMetadataTable::from_file_text("info.txt", INFO).unwrap();
        let subtype = table.column_index("Subtype").unwrap();
        assert_eq!(
            table.attribute_color(subtype, "Classical"),
            Some([255, 0, 0])
        );
        assert_eq!(
            table.attribute_color(subtype, "classical"),
            Some([255, 0, 0])
        );
        // No rule of its own: the `*` rule.
        assert_eq!(
            table.attribute_color(subtype, "Neural"),
            Some([128, 128, 128])
        );
        assert_eq!(table.attribute_color(subtype, ""), None);
        // A numeric column with a two-colour rule runs between them over the rule's range.
        let age = table.column_index("Age").unwrap();
        assert_eq!(table.numeric_range(age), Some((40.0, 80.0)));
        assert_eq!(table.attribute_color(age, "0"), Some([0, 0, 0]));
        assert_eq!(table.attribute_color(age, "100"), Some([200, 100, 0]));
        assert_eq!(table.attribute_color(age, "50"), Some([100, 50, 0]));
        // Without rules: a value keeps one colour, and a numeric column is a scale.
        let plain = SampleMetadataTable::from_tsv("s\tkind\tn\na\tx\t1\nb\ty\t3\n").unwrap();
        assert_eq!(plain.attribute_color(0, "x"), plain.attribute_color(0, "X"));
        assert!(plain.attribute_color(0, "x").is_some());
        let (light, dark) = (
            plain.attribute_color(1, "1").unwrap(),
            plain.attribute_color(1, "3").unwrap(),
        );
        assert!(light[0] > dark[0]);
        assert_eq!(plain.numeric_range(0), None);
    }

    #[test]
    fn a_trio_file_is_a_table_of_families() {
        let table = SampleMetadataTable::from_file_text(
            "families.trio",
            "kid1 dad1 mum1\n# note\nkid2\tdad2\tmum2\nnot a trio line here\n",
        )
        .unwrap();
        assert_eq!(table.columns, ["Family", "Father", "Mother", "Relation"]);
        assert_eq!(
            table.row("kid2").unwrap().values,
            ["2", "dad2", "mum2", "child"]
        );
        assert_eq!(table.row("mum1").unwrap().values, ["1", "", "", "mother"]);
        // The father and mother columns are what pedigree ordering reads.
        let samples = ["mum1", "kid1", "dad1"].map(str::to_owned);
        assert_eq!(table.pedigree_sample_order(&samples), Some(vec![1, 2, 0]));
        assert!(SampleMetadataTable::from_file_text("empty.trio", "one two\n").is_err());
    }

    #[test]
    fn a_plain_table_is_still_read_as_one() {
        let table = SampleMetadataTable::from_file_text("plain.tsv", "s\ta\nx\t1\n").unwrap();
        assert!(table.colors.is_empty() && table.track_samples.is_empty());
        assert_eq!(table.row("x").unwrap().values, ["1"]);
    }
}
