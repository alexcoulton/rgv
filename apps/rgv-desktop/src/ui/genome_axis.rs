//! The whole-genome axis: where each chromosome falls across a view of the genome, for the
//! ruler's chromosome names and the boundaries drawn through the tracks.

use rgv_core::{GenomeProjection, Viewport};

/// One chromosome's extent across a view, in points from the view's left edge and clipped to
/// the view.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct ChromosomeMark {
    /// The chromosome's place in the projection.
    pub(crate) index: usize,
    pub(crate) name: String,
    pub(crate) left: f32,
    pub(crate) right: f32,
    /// Whether the chromosome's first base is in view: where a boundary is drawn.
    pub(crate) starts_in_view: bool,
}

/// The chromosomes a `width`-point view of the genome axis shows, left to right.
pub(crate) fn chromosome_marks(
    projection: &GenomeProjection,
    viewport: Viewport,
    width: f32,
) -> Vec<ChromosomeMark> {
    let interval = viewport.interval();
    // The view may be laid out at another width than it is drawn at here.
    let scale = f64::from(width) / viewport.pixel_width().max(1.0);
    let x_of = |position: u64| (viewport.pixel_at_genomic(position) * scale) as f32;
    projection
        .contigs()
        .iter()
        .enumerate()
        .filter(|(_, contig)| contig.offset < interval.end() && interval.start() < contig.end())
        .map(|(index, contig)| ChromosomeMark {
            index,
            name: contig.name.clone(),
            left: x_of(contig.offset).max(0.0),
            right: x_of(contig.end()).min(width),
            starts_in_view: contig.offset >= interval.start() && contig.offset > 0,
        })
        .collect()
}

/// A chromosome's name as the axis writes it when room is short: without its `chr`.
pub(crate) fn short_chromosome_name(name: &str) -> &str {
    name.strip_prefix("chr")
        .filter(|rest| !rest.is_empty())
        .unwrap_or(name)
}

#[cfg(test)]
mod tests {
    use super::*;
    use rgv_core::{GenomicInterval, ReferenceDictionary, WHOLE_GENOME_CONTIG_ID};

    fn projection() -> GenomeProjection {
        let dictionary = ReferenceDictionary::from_contigs(
            [("chr1", 300_u64), ("chr2", 200), ("chrX", 100)]
                .map(|(name, length)| (name.to_owned(), length)),
        );
        GenomeProjection::of(&dictionary, &[]).unwrap()
    }

    #[test]
    fn each_chromosome_has_its_share_of_the_view() {
        let whole = Viewport::new(
            GenomicInterval::new(WHOLE_GENOME_CONTIG_ID, 0, 600).unwrap(),
            1_200.0,
        )
        .unwrap();
        let marks = chromosome_marks(&projection(), whole, 1_200.0);
        assert_eq!(
            marks
                .iter()
                .map(|mark| (
                    mark.name.as_str(),
                    mark.left,
                    mark.right,
                    mark.starts_in_view
                ))
                .collect::<Vec<_>>(),
            [
                ("chr1", 0.0, 600.0, false),
                ("chr2", 600.0, 1_000.0, true),
                ("chrX", 1_000.0, 1_200.0, true),
            ]
        );
        // Zoomed to the join of chr1 and chr2, only those two show, clipped to the view.
        let join = Viewport::new(
            GenomicInterval::new(WHOLE_GENOME_CONTIG_ID, 250, 350).unwrap(),
            1_000.0,
        )
        .unwrap();
        let marks = chromosome_marks(&projection(), join, 1_000.0);
        assert_eq!(marks.len(), 2);
        assert_eq!((marks[0].left, marks[0].right), (0.0, 500.0));
        assert_eq!((marks[1].left, marks[1].right), (500.0, 1_000.0));
        assert!(marks[1].starts_in_view && !marks[0].starts_in_view);
    }

    #[test]
    fn a_name_is_shortened_by_dropping_chr() {
        assert_eq!(short_chromosome_name("chr12"), "12");
        assert_eq!(short_chromosome_name("X"), "X");
        assert_eq!(short_chromosome_name("chr"), "chr");
    }
}
