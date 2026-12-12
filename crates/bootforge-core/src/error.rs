use std::fmt;

/// Coarse failure classification used by diagnostics and the UI.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ErrorClass {
    Disconnected,
    Timeout,
    WriteProtected,
    Permission,
    OutOfRange,
    Media,
    Protocol,
    Cancelled,
    Io,
    Invalid,
}

#[derive(Debug)]
pub enum DeviceError {
    Disconnected,
    Timeout(String),
    WriteProtected,
    Permission(String),
    OutOfRange {
        lba: u64,
        blocks: u64,
        capacity_blocks: u64,
    },
    Misaligned {
        len: usize,
        block_size: u32,
    },
    /// Medium/hardware error reported by the device (SCSI sense key etc.).
    Media(String),
    /// Transport-level protocol violation (bad CSW, phase error, ...).
    Protocol(String),
    Cancelled,
    Io(std::io::Error),
    Invalid(String),
}

impl DeviceError {
    pub fn class(&self) -> ErrorClass {
        match self {
            Self::Disconnected => ErrorClass::Disconnected,
            Self::Timeout(_) => ErrorClass::Timeout,
            Self::WriteProtected => ErrorClass::WriteProtected,
            Self::Permission(_) => ErrorClass::Permission,
            Self::OutOfRange { .. } | Self::Misaligned { .. } => ErrorClass::OutOfRange,
            Self::Media(_) => ErrorClass::Media,
            Self::Protocol(_) => ErrorClass::Protocol,
            Self::Cancelled => ErrorClass::Cancelled,
            Self::Io(_) => ErrorClass::Io,
            Self::Invalid(_) => ErrorClass::Invalid,
        }
    }
}

impl fmt::Display for DeviceError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Disconnected => write!(f, "device disconnected"),
            Self::Timeout(s) => write!(f, "transfer timeout: {s}"),
            Self::WriteProtected => write!(f, "device is write protected"),
            Self::Permission(s) => write!(f, "permission denied: {s}"),
            Self::OutOfRange { lba, blocks, capacity_blocks } => write!(
                f,
                "access beyond device capacity: lba {lba} + {blocks} blocks > {capacity_blocks} blocks"
            ),
            Self::Misaligned { len, block_size } => {
                write!(f, "buffer length {len} is not a multiple of block size {block_size}")
            }
            Self::Media(s) => write!(f, "media error: {s}"),
            Self::Protocol(s) => write!(f, "protocol error: {s}"),
            Self::Cancelled => write!(f, "operation cancelled"),
            Self::Io(e) => write!(f, "I/O error: {e}"),
            Self::Invalid(s) => write!(f, "invalid request: {s}"),
        }
    }
}

impl std::error::Error for DeviceError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Io(e) => Some(e),
            _ => None,
        }
    }
}

#[cfg(unix)]
fn map_os_error(code: i32, e: &std::io::Error) -> Option<DeviceError> {
    match code {
        19 | 6 => Some(DeviceError::Disconnected), // ENODEV, ENXIO
        30 => Some(DeviceError::WriteProtected),   // EROFS
        1 | 13 => Some(DeviceError::Permission(e.to_string())), // EPERM, EACCES
        110 => Some(DeviceError::Timeout(e.to_string())), // ETIMEDOUT
        _ => None,
    }
}
#[cfg(windows)]
fn map_os_error(code: i32, e: &std::io::Error) -> Option<DeviceError> {
    match code {
        19 => Some(DeviceError::WriteProtected), // ERROR_WRITE_PROTECT
        1167 | 1112 => Some(DeviceError::Disconnected), // DEVICE_NOT_CONNECTED, NO_MEDIA_IN_DRIVE
        5 => Some(DeviceError::Permission(e.to_string())), // ERROR_ACCESS_DENIED
        121 => Some(DeviceError::Timeout(e.to_string())), // ERROR_SEM_TIMEOUT
        _ => None,
    }
}
#[cfg(not(any(unix, windows)))]
fn map_os_error(_: i32, _: &std::io::Error) -> Option<DeviceError> {
    None
}

impl From<std::io::Error> for DeviceError {
    fn from(e: std::io::Error) -> Self {
        if let Some(m) = e.raw_os_error().and_then(|c| map_os_error(c, &e)) {
            return m;
        }
        match e.kind() {
            std::io::ErrorKind::PermissionDenied => Self::Permission(e.to_string()),
            std::io::ErrorKind::TimedOut => Self::Timeout(e.to_string()),
            _ => Self::Io(e),
        }
    }
}
