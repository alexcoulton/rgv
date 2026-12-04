//! The splicing comparison: several RNA-seq tracks over one gene, as coverage and junction
//! arcs on a shared axis with the introns squeezed. It is a kind of tab.
//!
//! * [`axis`] maps the gene's positions across the plot.
//! * [`counts`] gets each track's coverage and junction counts without keeping a read.
//! * [`scene`] turns counts and axis into shapes, which the window paints and the SVG export
//!   writes.

pub(crate) mod axis;
pub(crate) mod counts;
pub(crate) mod scene;
pub(crate) mod tab;
