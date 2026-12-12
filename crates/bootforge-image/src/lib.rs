//! Image inspection (ISO9660, El Torito, UDF detection, hybrid MBR/GPT,
//! raw disk images) and the media profile registry. Classification is based
//! on structures found inside the image, never on the file extension.

pub mod classify;
pub mod inspect;
pub mod iso9660;
pub mod isofs;
pub mod profile;
pub mod strategy;
pub mod tree;
pub mod udf;

pub use classify::{classify, environments, Classification, Confidence, MediaClass};
pub use inspect::{
    inspect_image, Arch, Container, HybridKind, ImageReport, IsoInfo, OsFamily, TreeSummary,
    WimMeta, WindowsInfo,
};
pub use profile::{
    assess, recommend, Assessment, Compatibility, CreationMethod, MediaProfile, ProfileId,
    Recommendation, PROFILES,
};
pub use strategy::{
    select as select_strategy, strategy, Candidate, Implementation, Selection, Strategy,
    StrategyId, STRATEGIES,
};
