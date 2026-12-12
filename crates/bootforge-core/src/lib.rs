//! Core types shared by every BootForge crate: errors, the `BlockDevice`
//! abstraction, device identity, cancellation/progress, simple in-memory and
//! file-backed devices, and the destructive-operation safety engine.

pub mod device;
pub mod error;
pub mod memdev;
pub mod progress;
pub mod safety;

pub use device::{BlockDevice, ConnectionType, DeviceIdentity};
pub use error::{DeviceError, ErrorClass};
pub use memdev::{FileDevice, MemDevice};
pub use progress::{CancelToken, Phase, Progress};
pub use safety::{ConfirmationToken, SafetyEngine, SafetyError, TargetPolicy};
