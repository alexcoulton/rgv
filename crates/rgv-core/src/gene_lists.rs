//! Gene lists: named lists of gene names and loci that open as panels.
//!
//! A list is what the user typed or imported, kept as text: a gene name is looked up in the
//! loaded annotation when the list is opened, so a list is not tied to a genome or an
//! annotation. Lists live in the user's settings, not in a session.
//!
//! Files are read as IGV reads them: `.gmt` (one list to a line: name, description, then
//! its genes, tab-separated), `.grp` (one gene to a line, with `#name=` and `#description=`),
//! and BED (each line a locus). Any other file is read as names or loci separated by
//! whitespace, with `#` comments.

use serde::{Deserialize, Serialize};

/// Most lists kept in the settings.
pub const MAXIMUM_GENE_LISTS: usize = 500;
/// Most entries one list holds.
pub const MAXIMUM_GENE_LIST_ENTRIES: usize = 10_000;
/// Longest name, description, group or entry, in bytes.
pub const MAXIMUM_GENE_LIST_TEXT_BYTES: usize = 256;

#[derive(Clone, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
pub struct GeneList {
    pub name: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub description: String,
    /// The `#group=` of a `.gmt` file; empty for the user's own lists.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub group: String,
    /// Gene names and loci, in order.
    pub entries: Vec<String>,
}

fn bounded(text: &str) -> String {
    let text = text.trim();
    let mut end = text.len().min(MAXIMUM_GENE_LIST_TEXT_BYTES);
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    text[..end].to_owned()
}

impl GeneList {
    /// A list of `entries` as typed: split on whitespace and commas, empty items dropped,
    /// repeats kept once, and no more than a list holds.
    #[must_use]
    pub fn from_text(name: &str, text: &str) -> Self {
        let mut list = Self {
            name: bounded(name),
            ..Self::default()
        };
        list.set_entries_from_text(text);
        list
    }

    pub fn set_entries_from_text(&mut self, text: &str) {
        let mut seen = std::collections::BTreeSet::new();
        self.entries = text
            .lines()
            .filter(|line| !line.trim_start().starts_with('#'))
            .flat_map(|line| line.split([' ', '\t', ',', ';']))
            .map(bounded)
            .filter(|entry| !entry.is_empty() && seen.insert(entry.to_lowercase()))
            .take(MAXIMUM_GENE_LIST_ENTRIES)
            .collect();
    }

    /// The entries one to a line, as the list editor shows them.
    #[must_use]
    pub fn entries_text(&self) -> String {
        self.entries.join("\n")
    }
}

/// How many pages of `page_size` a list of `entries` makes; at least one.
#[must_use]
pub fn gene_list_page_count(entries: usize, page_size: usize) -> usize {
    entries.div_ceil(page_size.max(1)).max(1)
}

/// Page `page` (from 0) of `entries`, `page_size` to a page; the last page when `page` is
/// beyond it.
#[must_use]
pub fn gene_list_page(entries: &[String], page: usize, page_size: usize) -> &[String] {
    let page_size = page_size.max(1);
    let page = page.min(gene_list_page_count(entries.len(), page_size) - 1);
    let start = (page * page_size).min(entries.len());
    &entries[start..(start + page_size).min(entries.len())]
}

fn header_value(line: &str) -> Option<&str> {
    line.split_once('=')
        .map(|(_, value)| value.trim())
        .filter(|value| !value.is_empty())
}

/// Reads the gene lists of a file named `file_name` holding `text`.
///
/// # Errors
/// Says why when the file holds no list.
pub fn parse_gene_lists(file_name: &str, text: &str) -> Result<Vec<GeneList>, String> {
    let lower = file_name.to_ascii_lowercase();
    let stem = file_name
        .rsplit(['/', '\\'])
        .next()
        .unwrap_or(file_name)
        .rsplit_once('.')
        .map_or(file_name, |(stem, _)| stem);
    let lists = if lower.ends_with(".gmt") {
        let mut group = String::new();
        let mut lists = Vec::new();
        for line in text.lines() {
            if let Some(header) = line.strip_prefix('#') {
                if header.starts_with("group") || header.starts_with("name") {
                    group = header_value(header).map(bounded).unwrap_or_default();
                }
                continue;
            }
            let mut fields = line.split('\t');
            let (Some(name), Some(description)) = (fields.next(), fields.next()) else {
                continue;
            };
            let mut list = GeneList::from_text(name, &fields.collect::<Vec<_>>().join("\n"));
            if list.name.is_empty() || list.entries.is_empty() {
                continue;
            }
            list.description = bounded(description.trim_start_matches('>'));
            list.group.clone_from(&group);
            lists.push(list);
        }
        lists
    } else if lower.ends_with(".bed") || lower.ends_with(".bed.txt") {
        let mut name = stem.to_owned();
        let mut loci = Vec::new();
        for line in text.lines() {
            if line.starts_with('#') || line.starts_with("browser") {
                continue;
            }
            if line.starts_with("track") {
                // `track name="My regions"` or `track name=regions`.
                if let Some(rest) = line.split_once("name=").map(|(_, rest)| rest) {
                    let value = rest.strip_prefix('"').map_or_else(
                        || rest.split_whitespace().next().unwrap_or(""),
                        |quoted| quoted.split('"').next().unwrap_or(""),
                    );
                    if !value.is_empty() {
                        value.clone_into(&mut name);
                    }
                }
                continue;
            }
            let fields = line.split_whitespace().collect::<Vec<_>>();
            // BED starts are zero-based; a locus is written one-based.
            if let [contig, start, end, ..] = fields.as_slice()
                && let (Ok(start), Ok(end)) = (start.parse::<u64>(), end.parse::<u64>())
                && start < end
            {
                loci.push(format!("{contig}:{}-{end}", start + 1));
            }
        }
        let list = GeneList::from_text(&name, &loci.join("\n"));
        if list.entries.is_empty() {
            Vec::new()
        } else {
            vec![list]
        }
    } else {
        // `.grp`, and any other text: names or loci, with optional `#name=` and
        // `#description=`.
        let mut name = stem.to_owned();
        let mut description = String::new();
        for line in text.lines() {
            if let Some(header) = line.strip_prefix('#') {
                if header.starts_with("name") {
                    if let Some(value) = header_value(header) {
                        value.clone_into(&mut name);
                    }
                } else if header.starts_with("description")
                    && let Some(value) = header_value(header)
                {
                    description = bounded(value);
                }
            }
        }
        let mut list = GeneList::from_text(&name, text);
        list.description = description;
        if list.entries.is_empty() {
            Vec::new()
        } else {
            vec![list]
        }
    };
    if lists.is_empty() {
        Err(format!("{file_name} holds no gene list"))
    } else {
        Ok(lists)
    }
}

/// Adds `imported` to `lists`, replacing a list of the same name and group. Returns how many
/// were added or replaced and how many did not fit.
pub fn merge_gene_lists(lists: &mut Vec<GeneList>, imported: Vec<GeneList>) -> (usize, usize) {
    let (mut merged, mut omitted) = (0, 0);
    for list in imported {
        if let Some(existing) = lists
            .iter_mut()
            .find(|existing| existing.name == list.name && existing.group == list.group)
        {
            *existing = list;
            merged += 1;
        } else if lists.len() < MAXIMUM_GENE_LISTS {
            lists.push(list);
            merged += 1;
        } else {
            omitted += 1;
        }
    }
    (merged, omitted)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_gmt_file_is_one_list_to_a_line() {
        let lists = parse_gene_lists(
            "pathways.gmt",
            "#group=Hallmarks\nAPOPTOSIS\t>cell death\tTP53\tBAX\tBCL2\nEMPTY\tnothing\nMYC_TARGETS\tna\tMYC\tMAX\n",
        )
        .unwrap();
        assert_eq!(lists.len(), 2);
        assert_eq!(lists[0].name, "APOPTOSIS");
        assert_eq!(lists[0].description, "cell death");
        assert_eq!(lists[0].group, "Hallmarks");
        assert_eq!(lists[0].entries, ["TP53", "BAX", "BCL2"]);
        assert_eq!(lists[1].entries, ["MYC", "MAX"]);
    }

    #[test]
    fn a_grp_file_is_one_gene_to_a_line_named_by_its_header_or_its_file() {
        let named = parse_gene_lists(
            "/data/kinases.grp",
            "#name=Kinases\n#description=a few\nBRAF\nEGFR\n\nbraf\nKIT\n",
        )
        .unwrap();
        assert_eq!(named.len(), 1);
        assert_eq!(named[0].name, "Kinases");
        assert_eq!(named[0].description, "a few");
        // A repeat, whatever its case, is kept once.
        assert_eq!(named[0].entries, ["BRAF", "EGFR", "KIT"]);
        let unnamed = parse_gene_lists("/data/kinases.grp", "BRAF\n").unwrap();
        assert_eq!(unnamed[0].name, "kinases");
    }

    #[test]
    fn a_bed_file_is_a_list_of_loci_written_one_based() {
        let lists = parse_gene_lists(
            "targets.bed",
            "track name=\"My targets\"\nchr1\t99\t200\tfirst\nchr2\t0\t50\n# note\nchr3\t10\n",
        )
        .unwrap();
        assert_eq!(lists[0].name, "My targets");
        assert_eq!(lists[0].entries, ["chr1:100-200", "chr2:1-50"]);
    }

    #[test]
    fn plain_text_is_names_and_loci_and_an_empty_file_is_an_error() {
        let lists = parse_gene_lists("mine.txt", "BRAF, TP53 chr1:100-200\n# skip\nKRAS").unwrap();
        assert_eq!(lists[0].name, "mine");
        assert_eq!(lists[0].entries, ["BRAF", "TP53", "chr1:100-200", "KRAS"]);
        assert!(parse_gene_lists("empty.grp", "# nothing\n").is_err());
        assert!(parse_gene_lists("empty.gmt", "").is_err());
    }

    #[test]
    fn a_list_is_paged_and_the_last_page_holds_the_remainder() {
        let entries = (1..=10).map(|n| format!("G{n}")).collect::<Vec<_>>();
        assert_eq!(gene_list_page_count(10, 4), 3);
        assert_eq!(gene_list_page_count(0, 4), 1);
        assert_eq!(gene_list_page(&entries, 0, 4), &entries[0..4]);
        assert_eq!(gene_list_page(&entries, 2, 4), &entries[8..10]);
        // Beyond the end is the last page; a page size of nothing is one to a page.
        assert_eq!(gene_list_page(&entries, 9, 4), &entries[8..10]);
        assert_eq!(gene_list_page(&entries, 1, 0), &entries[1..2]);
        assert!(gene_list_page(&[], 0, 4).is_empty());
    }

    #[test]
    fn an_imported_list_replaces_its_namesake() {
        let mut lists = vec![GeneList::from_text("A", "X Y")];
        let (merged, omitted) = merge_gene_lists(
            &mut lists,
            vec![GeneList::from_text("A", "Z"), GeneList::from_text("B", "W")],
        );
        assert_eq!((merged, omitted), (2, 0));
        assert_eq!(lists.len(), 2);
        assert_eq!(lists[0].entries, ["Z"]);
    }
}
