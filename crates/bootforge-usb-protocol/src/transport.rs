use std::fmt;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TransportError {
    /// Endpoint halted (USB STALL).
    Stall,
    Timeout,
    Disconnected,
    Other(String),
}
impl fmt::Display for TransportError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Stall => write!(f, "endpoint stalled"),
            Self::Timeout => write!(f, "transfer timed out"),
            Self::Disconnected => write!(f, "device disconnected"),
            Self::Other(s) => write!(f, "{s}"),
        }
    }
}
impl std::error::Error for TransportError {}

/// Platform USB access for one mass-storage interface (bulk IN + bulk OUT +
/// control endpoint).
///
/// Transfer semantics (the BOT layer relies on them):
/// * `bulk_out` sends the whole slice, splitting into packets/chunks as the
///   platform needs, and returns the number of bytes sent (`< data.len()`
///   is an error condition for the caller).
/// * `bulk_in` receives until `buf` is full **or** a short packet ends the
///   transfer, and returns the number of bytes received.
pub trait BulkTransport {
    fn bulk_out(&mut self, data: &[u8], timeout_ms: u32) -> Result<usize, TransportError>;
    fn bulk_in(&mut self, buf: &mut [u8], timeout_ms: u32) -> Result<usize, TransportError>;
    /// CLEAR_FEATURE(ENDPOINT_HALT) on the bulk IN or OUT endpoint.
    fn clear_halt(&mut self, endpoint_in: bool) -> Result<(), TransportError>;
    /// Bulk-Only Mass Storage Reset (class request 0xFF).
    fn bot_reset(&mut self) -> Result<(), TransportError>;
    /// GET MAX LUN (class request 0xFE). Devices that stall it have one LUN.
    fn get_max_lun(&mut self) -> Result<u8, TransportError> {
        Ok(0)
    }
}
