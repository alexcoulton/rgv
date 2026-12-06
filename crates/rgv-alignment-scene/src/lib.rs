//! Immutable semantic authority for alignment evidence and presentation.
//!
//! This crate is deliberately headless. It owns source-stable handles, factorised contracts,
//! completeness certificates, canonical chunks, and immutable scene data. It does not perform
//! source I/O, create GPU resources, or know about desktop widgets.

mod acquisition;
mod allele_summary;
mod chunk;
mod consensus;
mod contract;
mod coverage;
mod cpu_projector;
mod cpu_summary_projector;
mod depth_pyramid;
mod evidence;
mod fiberseq;
mod name_set;
pub use name_set::{intern_name_set, name_set};
mod filter_summary;
mod fingerprint;
mod hover;
mod identity;
mod interaction;
mod junction_annotation;
mod junction_summary;
mod modification_summary;
mod page_identity;
mod pair_summary;
mod panel_scene;
mod panel_summary;
mod payload;
mod presentation_scene;
mod presentation_store;
#[cfg(test)]
mod property_tests;
mod read_key;
mod resource;
mod revision;
mod row_atlas;
mod row_oracle;
mod sampling;
mod scene_camera;
mod scene_snapshot;
mod semantic_page;
mod store;
mod summary;
mod summary_page;
mod summary_root;
mod tile;
mod view_filter;

pub use acquisition::{EvidenceAcquisition, EvidenceAcquisitionError};
pub use allele_summary::{
    ExactAlleleSummaryError, ExactAlleleSummaryKey, ExactAlleleSummaryTile, InsertedSequences,
    LoadAlleleTally, TalliedAlleleTile, inserted_bases_after,
};
pub use chunk::{CanonicalRecordChunk, ChunkError, ChunkHandles, SourceChunkId};
pub use consensus::{ConsensusSites, QuickConsensus, alternate_fraction_passes};
pub use contract::{
    AdmissionPolicy, AlignmentPageFamily, AlignmentReadLabelMode, AlignmentStyleContract,
    AlleleSummaryContract, AlleleSummaryDetail, AlleleTallySpec, CapabilityRequirement,
    DepthSummaryContract, DrawnReadsRule, FilterSummaryContract, GeometryLod,
    JunctionSummaryContract, LayoutContract, MAXIMUM_HIDDEN_MODIFICATION_CODES,
    ModificationSummaryContract, PairSummaryContract, PayloadContract, PayloadScope,
    PresentationContract, REGION_BASES_PER_PIXEL, REGION_DEPTH_BIN_BASES, RecordContract,
    SummaryContract,
};
pub use coverage::{
    CertifiedCoverageSet, CompleteCoverage, CoverageError, FilteredRecordProvenance,
};
pub use cpu_projector::{
    ARROWHEAD_LENGTH_FRACTION, ARROWHEAD_MAXIMUM_BASES, ARROWHEAD_MINIMUM_LENGTH, AlignmentCamera,
    AlignmentHit, BOUNDARY_MARK_FULL_POINTS_PER_BASE, BOUNDARY_MARK_HAIRLINE_POINTS_PER_BASE,
    BOUNDARY_MARK_HAIRLINE_WIDTH, BoundaryMarkDetail, CLIP_GHOST_END_GAP,
    CLIP_GHOST_MINIMUM_POINTS_PER_BASE, CpuAlignmentFrame, CpuAlignmentLabelFrame,
    CpuAlignmentProjector, CpuArrowhead, CpuClipRect, CpuFrameCoverage, CpuInsertionMark,
    CpuInteractionError, CpuPrimitiveShape, CpuProjectedPrimitive, CpuProjectionError,
    EVENT_LABEL_MINIMUM_POINTS_PER_BASE, HALF_CELL_MINIMUM_READ_HEIGHT,
    INSERTION_BAR_BASE_FRACTION, INSERTION_BAR_MAXIMUM_WIDTH, INSERTION_BAR_MINIMUM_WIDTH,
    INSERTION_LABEL_MAXIMUM_BASES, INSERTION_LABEL_MINIMUM_HEIGHT,
    INSERTION_SERIF_MAXIMUM_THICKNESS, INSERTION_SERIF_MINIMUM_THICKNESS,
    INSERTION_SERIF_THICKNESS_FRACTION, INSERTION_SERIF_WIDTH, OUTLINE_MINIMUM_READ_HEIGHT,
    OUTLINE_THICKNESS, arrowhead_covers, arrowhead_length, boundary_mark_detail, clip_edge_covers,
    clip_edge_extent, clip_ghost_end_extent, clip_ghost_visible, directional_extent,
    half_cell_extent, insertion_bar_width, insertion_label_text, insertion_mark_covers,
    insertion_serif_thickness, is_insertion_label, outline_edge_rectangle, point_marker_extent,
};
pub use cpu_summary_projector::{
    CoverageAlleleInterpretation, CpuAlleleProjectionOptions, CpuAlleleToken,
    CpuBisulfiteStrandToken, CpuDepthProjectionOptions, CpuJunctionProjectionOptions,
    CpuJunctionScaleMeasurement, CpuJunctionStrandToken, CpuModificationProjectionOptions,
    CpuSummaryCamera, CpuSummaryFrame, CpuSummaryPrimitiveShape, CpuSummaryProjectedComponent,
    CpuSummaryProjectedPrimitive, CpuSummaryProjectionError, CpuSummaryProjectionOptions,
    CpuSummaryProjector, MODIFICATION_LANE_BIN_LEVELS, modification_lane_bin_bases,
    modification_lane_bins, modification_lane_code,
};
pub use depth_pyramid::{
    DEPTH_PYRAMID_MAXIMUM_DERIVATION_DEPTH, DEPTH_PYRAMID_MINIMUM_RESIDENT_BYTES,
    DEPTH_PYRAMID_PRODUCTION_UNIT_BASES, DEPTH_PYRAMID_SUMMARY_SHARE_DIVISOR, DepthLaneAuthority,
    DepthPyramidColumn, DepthPyramidError, DepthPyramidLane, DepthPyramidPlan, DepthPyramidSegment,
    DepthPyramidStore, DepthPyramidTile, DepthPyramidView,
};
pub use evidence::{
    EvidenceBuildError, EvidenceChunk, EvidenceChunkError, EvidenceChunkFootprint, EvidencePins,
    EvidenceRecordRef, EvidenceRoot, EvidenceRootBuilder, EvidenceSelection,
    EvidenceSelectionError, EvidenceViewFilter,
};
pub use filter_summary::{ExactFilterSummaryError, ExactFilterSummaryKey, ExactFilterSummaryTile};
pub use fingerprint::ContractFingerprint;
pub use hover::{
    AlignmentHoverProbe, AlignmentHoverTarget, HOVER_MINIMUM_TARGET_WIDTH, hover_box,
    hover_captured_scene, hover_outline, is_hover_event,
};
pub use identity::AlignmentHandle;
pub use interaction::{AlignmentInteractionState, AlignmentInteractionToken, MARK_COLORS};
pub use junction_annotation::{
    JunctionAnnotationEvent, JunctionAnnotationIndex, JunctionAnnotationIndexError,
    JunctionAnnotationInput, JunctionAnnotationPins, JunctionAnnotationStatus,
};
pub use junction_summary::{
    ExactJunctionSummaryError, ExactJunctionSummaryKey, ExactJunctionSummaryTile,
};
pub use modification_summary::{
    ExactModificationSummaryError, ExactModificationSummaryKey, ExactModificationSummaryTile,
};
pub use page_identity::{AlignmentPageContentToken, AlignmentPageIdentity};
pub use pair_summary::{
    ExactPairSummaryError, ExactPairSummaryKey, ExactPairSummaryTile, PairCandidateEvent,
    summarize_pair_candidates,
};
pub use panel_scene::{
    AlignmentCoherenceGroupFrame, AlignmentCoherenceGroupId, AlignmentCoherenceGroupKind,
    AlignmentCoherenceGroupSpec, AlignmentCoverageLaneOptions, AlignmentDerivedLaneCapture,
    AlignmentDerivedLaneKind, AlignmentDerivedLaneOptions, AlignmentModificationLaneOptions,
    AlignmentPanelLaneCapture, AlignmentPanelLaneFrame, AlignmentPanelLanePublication,
    AlignmentPanelSceneAdmission, AlignmentPanelSceneError, AlignmentPanelSceneFrame,
    AlignmentPanelSceneStore, AlignmentSashimiLaneOptions, AlignmentSashimiScalePolicy,
};
pub use panel_summary::{
    AlignmentPanelDerivedLaneFrame, AlignmentPanelDerivedLaneReadiness,
    AlignmentPanelDerivedLaneSummary, AlignmentPanelDerivedLaneUnavailable,
    AlignmentPanelSummaryFrame, AlignmentPanelSummaryProjector,
};
pub use payload::{PayloadSidecar, PayloadSidecarError};
pub use presentation_scene::{
    AlignmentExportError, AlignmentExportRecord, AlignmentPresentationScene,
    AlignmentPresentationSceneError, AlignmentTraversalDirection,
};
pub use presentation_store::{
    AlignmentPresentationOwner, AlignmentPresentationOwnerDemand, AlignmentPresentationStore,
    AlignmentPresentationStoreError, AlignmentReadPageReuseStats, AlignmentReadPageWarm,
    AlignmentSceneCandidate, PresentationCacheDemotion, PresentationCacheDiscard,
    PresentationStorePressure,
};
pub use read_key::ReadGroupLabels;
pub use resource::{
    AlignmentCacheResidencyClass, AlignmentCacheResidencyInventory, AlignmentMemoryPolicy,
    AllocationBundleAccountingOperation, AllocationBundleActual, AllocationBundleCommit,
    AllocationBundleDemand, AllocationBundleError, AllocationBundleLease,
    AllocationBundleReservation, AllocationBundleSlot, AllocationBundleSpec, AllocationClass,
    AllocationId, AllocationLease, AllocationLedger, AllocationOwner, AllocationOwnerShares,
    AllocationOwnerUsage, AllocationRecordSnapshot, AllocationReservation,
    AllocationRetirementClaim, AllocationRetirementClaimBuilder, AllocationRetirementClaimSet,
    AllocationRetirementToken, LedgerError, LedgerInventory, LedgerOperationCounters,
    LedgerProgress, LedgerProgressEpoch, LedgerProgressSubscription, LedgerRetainedBreakdown,
    LedgerSnapshot, PinnedAllocationLease, PreparedAllocationBundleSettlement, ReservationKind,
    TransientResourceClass, TransientResourceReservation, TransientResourceSnapshot,
};
pub use revision::{
    AlignmentSourceRevision, AnnotationRevision, EvidenceRevision, ReferenceRevision,
    RevisionFingerprint, RowAtlasRevision, RowCoordinateSpaceRevision, SceneRevision,
    SourceFingerprint, SummaryRevision,
};
pub use rgv_model::MolecularAnnotationKind;
pub use row_atlas::{
    AlignmentRowActivityBin, AlignmentRowActivityCursor, AlignmentRowActivityProfile,
    AlignmentRowActivityUpdateStats, AlignmentRowAtlas, AlignmentRowAtlasConstructionWork,
    AlignmentRowAtlasError, AlignmentRowAtlasPins, AlignmentRowConnector, RowAtlasRecord,
    RowAtlasRecordHit, RowExtent, SamplingShortfall,
};
pub use row_oracle::{AlignmentRowGroup, AlignmentRowGroupKey, RowOracleError};
pub use sampling::{DrawnReadsThinner, LIGHT_TAGS_OF_READS_LET_GO, ReadSampling};
pub use scene_camera::{AlignmentSceneCamera, AlignmentSceneCameraError, AlignmentSceneRowDemand};
pub use scene_snapshot::{
    AlignmentSceneAlleleSite, AlignmentScenePileupSite, AlignmentSceneSnapshot,
    AlignmentSceneSnapshotError, AlignmentSemanticRetirementStats,
    build_alignment_semantic_retirement_claim_set,
};
pub use semantic_page::{
    AlignmentBodyColorToken, AlignmentComponent, AlignmentGeometryToken, AlignmentLabelKind,
    AlignmentOperation, AlignmentPageKey, AlignmentSemanticLabel, AlignmentSemanticPage,
    AlignmentSemanticPrimitive, AlignmentStyleToken, ArrowheadCellToken, BisulfiteObservationToken,
    BisulfiteSiteToken, CanonicalRowBlock, CellHalf, ClipEdgeToken, ClipGhostEnd,
    ModificationState, OutlineEdge, SBX_DISCORDANT_INSERTION, SBX_FULLY_DISCORDANT_INSERTION,
    SbxInsertionToken, SemanticPageError, SemanticPageHit, SpecialistMode,
    SpecialistUnavailableReason, UltimaIndelToken, UltimaQualitySourceToken,
    UltimaUnavailableToken,
};
pub use store::{
    BoundedCacheTrim, EvidenceCandidate, EvidenceStore, EvidenceStoreError, ExactSummaryCandidate,
    RowAtlasCandidate, StorePressure,
};
pub use summary::{ExactDepthSummaryError, ExactDepthSummaryKey, ExactDepthSummaryTile};
pub use summary_page::{
    AnnotatedJunctionSemantic, SummaryAlleleReferenceContext, SummaryPageFamily, SummaryPageKey,
    SummarySemanticComponent, SummarySemanticPage, SummarySemanticPageError,
    SummarySemanticPrimitive,
};
pub use summary_root::{
    ExactAlleleSiteEvidence, ExactPileupSiteEvidence, ExactSummaryPins, ExactSummaryQueryError,
    ExactSummaryRoot, ExactSummaryRootError,
};
pub use tile::{CanonicalGenomicTile, CanonicalTileError};
pub use view_filter::{
    AlignmentFilterEvaluation, AlignmentFilterEvaluationError, AlignmentFilterPredicate,
    AlignmentFilterScope, AlignmentViewFilterContract, alignment_filter_reference_horizon,
    evaluate_alignment_filter,
};
