//! Native desktop storage adapters: enumeration, mount handling, exclusive
//! open, flush and removal detection for Linux, and the Windows equivalent
//! (physical drive access, volume lock/dismount).

#[cfg(target_os = "linux")]
pub mod linux;
#[cfg(any(windows, bf_typecheck_windows))]
pub mod windows;

use bootforge_core::{BlockDevice, DeviceError, DeviceIdentity};

/// Prepared target: the opened device plus anything that must stay alive for
/// the duration of the write (e.g. locked Windows volumes).
pub struct OpenedTarget {
    pub device: Box<dyn BlockDevice>,
    pub notes: Vec<String>,
}

/// List candidate physical disks on this platform.
pub fn enumerate() -> Result<Vec<DeviceIdentity>, DeviceError> {
    #[cfg(target_os = "linux")]
    {
        return linux::enumerate();
    }
    #[cfg(windows)]
    {
        return windows::enumerate();
    }
    #[allow(unreachable_code)]
    Err(DeviceError::Invalid(
        "this platform has no native storage adapter".into(),
    ))
}

/// Unmount/lock everything on the disk and open it for exclusive raw access.
/// Fails (never falls back) if the disk cannot be made exclusive.
pub fn open_target(identity: &DeviceIdentity, unmount: bool) -> Result<OpenedTarget, DeviceError> {
    #[cfg(target_os = "linux")]
    {
        return linux::open_target(identity, unmount);
    }
    #[cfg(windows)]
    {
        let _ = unmount;
        return windows::open_target(identity);
    }
    #[allow(unreachable_code)]
    {
        let _ = (identity, unmount);
        Err(DeviceError::Invalid(
            "this platform has no native storage adapter".into(),
        ))
    }
}
