//! USB Mass Storage Bulk-Only Transport (BOT) and the SCSI subset needed to
//! write boot media. The transport (`BulkTransport`) is supplied by the
//! platform: Android UsbDeviceConnection through JNI, or any other host
//! stack. UAS is NOT implemented.

pub mod bot;
pub mod device;
#[cfg(any(test, feature = "mock"))]
pub mod mock;
pub mod scsi;
pub mod transport;

pub use device::{BotConfig, ScsiBlockDevice, UsbInfo};
pub use transport::{BulkTransport, TransportError};
