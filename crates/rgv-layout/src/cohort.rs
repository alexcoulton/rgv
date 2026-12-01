//! The sample rows of a cohort track (copy number, mutations): which samples are drawn and in
//! what order, by the attributes of the sample table.
//!
//! A track first orders its samples its own way (file order, or by value at a locus). The
//! cohort settings then filter them by attribute, sort them by attribute columns, and group
//! them by one column. Each step is stable, so the track's own order breaks every tie.

use rgv_core::{CohortSampleSettings, SampleMetadataTable};

/// One group of rows that share a value of the grouping column.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CohortGroup {
    /// The first row of the group.
    pub first_row: usize,
    /// The shared value; empty for samples without one.
    pub label: String,
}

/// The sample rows of a cohort track.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct CohortRows {
    /// Sample indices in row order. Samples the filter leaves out are absent.
    pub order: Vec<usize>,
    /// The groups, in row order; empty when the rows are not grouped.
    pub groups: Vec<CohortGroup>,
}

impl CohortRows {
    /// The group label of row `row`, when the rows are grouped.
    #[must_use]
    pub fn group_of(&self, row: usize) -> Option<&str> {
        let index = self
            .groups
            .partition_point(|group| group.first_row <= row)
            .checked_sub(1)?;
        Some(self.groups[index].label.as_str())
    }

    /// The row of each sample, by sample index; `None` for a sample that is not drawn.
    #[must_use]
    pub fn rows_by_sample(&self, sample_count: usize) -> Vec<Option<usize>> {
        let mut rows = vec![None; sample_count];
        for (row, &sample) in self.order.iter().enumerate() {
            if let Some(slot) = rows.get_mut(sample) {
                *slot = Some(row);
            }
        }
        rows
    }
}

/// The rows of `samples`, starting from the track's own `base_order`, under `cohort`.
///
/// Without a sample table, or with columns the table does not have, the corresponding step is
/// skipped: a track never loses its samples because the table is missing.
#[must_use]
pub fn cohort_sample_rows(
    samples: &[String],
    base_order: Vec<usize>,
    cohort: &CohortSampleSettings,
    metadata: Option<&SampleMetadataTable>,
) -> CohortRows {
    let Some(metadata) = metadata else {
        return CohortRows {
            order: base_order,
            groups: Vec::new(),
        };
    };
    let attribute = |sample_index: usize, column_index: usize| -> Option<&str> {
        metadata
            .row(samples.get(sample_index)?)?
            .values
            .get(column_index)
            .map(String::as_str)
            .filter(|value| !value.is_empty())
    };
    let mut order = base_order;

    let clauses = cohort
        .filters
        .iter()
        .filter_map(|clause| Some((metadata.column_index(&clause.column)?, clause)))
        .collect::<Vec<_>>();
    if !clauses.is_empty() {
        order.retain(|&sample_index| {
            let passes =
                |(column_index, clause): &(usize, &rgv_core::VariantSampleAttributeFilter)| {
                    clause
                        .operator
                        .matches(attribute(sample_index, *column_index), &clause.value)
                };
            if cohort.filter_match_any {
                clauses.iter().any(passes)
            } else {
                clauses.iter().all(passes)
            }
        });
    }

    let sort_columns = cohort
        .sort_columns
        .iter()
        .filter_map(|column| metadata.column_index(column))
        .collect::<Vec<_>>();
    if !sort_columns.is_empty() {
        order.sort_by(|&left, &right| {
            sort_columns
                .iter()
                .map(|&column| {
                    crate::variant_layout::compare_optional_attribute(
                        attribute(left, column),
                        attribute(right, column),
                        cohort.sort_descending,
                    )
                })
                .find(|ordering| ordering.is_ne())
                .unwrap_or(std::cmp::Ordering::Equal)
        });
    }

    let mut groups = Vec::new();
    if let Some(column) = cohort
        .group_column
        .as_deref()
        .and_then(|column| metadata.column_index(column))
    {
        // Groups in the order of their values, samples without a value last.
        order.sort_by(|&left, &right| {
            crate::variant_layout::compare_optional_attribute(
                attribute(left, column),
                attribute(right, column),
                false,
            )
        });
        for (row, &sample_index) in order.iter().enumerate() {
            let label = attribute(sample_index, column).unwrap_or_default();
            if groups
                .last()
                .is_none_or(|group: &CohortGroup| group.label != label)
            {
                groups.push(CohortGroup {
                    first_row: row,
                    label: label.to_owned(),
                });
            }
        }
    }
    CohortRows { order, groups }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rgv_core::{VariantSampleAttributeFilter, VariantSampleAttributeOperator};

    fn table() -> SampleMetadataTable {
        SampleMetadataTable::from_tsv(
            "sample\ttissue\tage\n\
             S1\tliver\t60\n\
             S2\tbrain\t9\n\
             S3\tliver\t35\n\
             S4\t\t50\n",
        )
        .unwrap()
    }

    fn samples() -> Vec<String> {
        ["S1", "S2", "S3", "S4", "S5"]
            .into_iter()
            .map(str::to_owned)
            .collect()
    }

    #[test]
    fn samples_are_filtered_sorted_and_grouped_by_attribute() {
        let table = table();
        let samples = samples();
        let rows = |cohort: &CohortSampleSettings| {
            cohort_sample_rows(&samples, (0..samples.len()).collect(), cohort, Some(&table))
        };
        // Sorted by age as a number (9 before 35), samples without a value last.
        let by_age = rows(&CohortSampleSettings {
            sort_columns: vec!["age".to_owned()],
            ..CohortSampleSettings::default()
        });
        assert_eq!(by_age.order, [1, 2, 3, 0, 4]);
        assert!(by_age.groups.is_empty());

        // Grouped by tissue, each group keeping the age order.
        let grouped = rows(&CohortSampleSettings {
            sort_columns: vec!["age".to_owned()],
            group_column: Some("tissue".to_owned()),
            ..CohortSampleSettings::default()
        });
        assert_eq!(grouped.order, [1, 2, 0, 3, 4]);
        assert_eq!(
            grouped
                .groups
                .iter()
                .map(|group| (group.first_row, group.label.as_str()))
                .collect::<Vec<_>>(),
            [(0, "brain"), (1, "liver"), (3, "")]
        );
        assert_eq!(grouped.group_of(2), Some("liver"));
        assert_eq!(
            grouped.rows_by_sample(5),
            [Some(2), Some(0), Some(1), Some(3), Some(4)]
        );

        // Filtered to liver: the others are not drawn at all.
        let liver = rows(&CohortSampleSettings {
            filters: vec![VariantSampleAttributeFilter {
                column: "tissue".to_owned(),
                value: "liver".to_owned(),
                operator: VariantSampleAttributeOperator::Equals,
            }],
            ..CohortSampleSettings::default()
        });
        assert_eq!(liver.order, [0, 2]);
        assert_eq!(liver.rows_by_sample(5)[1], None);
    }

    #[test]
    fn a_missing_table_or_column_leaves_the_track_order_alone() {
        let samples = samples();
        let cohort = CohortSampleSettings {
            sort_columns: vec!["age".to_owned()],
            group_column: Some("tissue".to_owned()),
            ..CohortSampleSettings::default()
        };
        assert_eq!(
            cohort_sample_rows(&samples, vec![4, 3, 2, 1, 0], &cohort, None).order,
            [4, 3, 2, 1, 0]
        );
        let unknown = CohortSampleSettings {
            sort_columns: vec!["weight".to_owned()],
            group_column: Some("batch".to_owned()),
            ..CohortSampleSettings::default()
        };
        let rows = cohort_sample_rows(&samples, vec![4, 3, 2, 1, 0], &unknown, Some(&table()));
        assert_eq!(rows.order, [4, 3, 2, 1, 0]);
        assert!(rows.groups.is_empty());
    }
}
