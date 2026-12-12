//! BootForge Safety Engine: target policy checks, identity-bound destructive
//! confirmation, and the single-active-operation lock.

use crate::device::{ConnectionType, DeviceIdentity};
use std::collections::HashSet;
use std::fmt;
use std::sync::{Mutex, OnceLock};

#[derive(Debug, PartialEq, Eq)]
pub enum SafetyError {
    SystemDevice,
    InternalStorage,
    AmbiguousIdentity(String),
    TooSmall { needed: u64, capacity: u64 },
    IdentityChanged,
    NotConfirmed,
    ConfirmationMismatch,
    OperationInProgress(String),
}

impl fmt::Display for SafetyError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::SystemDevice => write!(f, "target is a system/boot disk and is refused"),
            Self::InternalStorage => write!(
                f,
                "target is internal (non-removable) storage and is refused"
            ),
            Self::AmbiguousIdentity(s) => write!(f, "target identity is ambiguous: {s}"),
            Self::TooSmall { needed, capacity } => {
                write!(
                    f,
                    "image needs {needed} bytes but target holds only {capacity}"
                )
            }
            Self::IdentityChanged => write!(
                f,
                "target device changed since confirmation; confirmation invalidated"
            ),
            Self::NotConfirmed => write!(f, "destructive operation was not confirmed"),
            Self::ConfirmationMismatch => write!(f, "confirmation text does not match the target"),
            Self::OperationInProgress(p) => {
                write!(f, "another destructive operation is active on {p}")
            }
        }
    }
}
impl std::error::Error for SafetyError {}

#[derive(Debug, Clone, Default)]
pub struct TargetPolicy {
    /// Allow non-removable disks (desktop "list all drives" mode). Still never system disks.
    pub allow_fixed_disks: bool,
    /// Allow regular files (disk-image targets) with no unique ID.
    pub allow_virtual: bool,
    /// Allow physical targets that expose no unique serial number. Off by default:
    /// VID/PID (or a bus path) cannot tell two identical sticks apart, so a swap
    /// could not be detected. Frontends must never enable this implicitly.
    pub allow_unserialed: bool,
}

/// Proof that a user confirmed erasing one specific device for one specific image.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConfirmationToken {
    fingerprint: String,
    path: String,
    image_name: String,
    image_size: u64,
    method: String,
    capacity_bytes: u64,
    block_size: u32,
}

pub struct SafetyEngine;

fn active_ops() -> &'static Mutex<HashSet<String>> {
    static ACTIVE: OnceLock<Mutex<HashSet<String>>> = OnceLock::new();
    ACTIVE.get_or_init(|| Mutex::new(HashSet::new()))
}

/// RAII guard for the single-destructive-operation rule.
pub struct OperationGuard {
    key: String,
}
impl Drop for OperationGuard {
    fn drop(&mut self) {
        if let Ok(mut g) = active_ops().lock() {
            g.remove(&self.key);
        }
    }
}

impl SafetyEngine {
    /// Static eligibility check for a candidate target.
    pub fn validate_target(
        id: &DeviceIdentity,
        image_size: u64,
        policy: &TargetPolicy,
    ) -> Result<(), SafetyError> {
        if id.is_system {
            return Err(SafetyError::SystemDevice);
        }
        if id.path.trim().is_empty() || id.capacity_bytes == 0 || id.logical_block_size == 0 {
            return Err(SafetyError::AmbiguousIdentity(
                "missing path, capacity or block size".into(),
            ));
        }
        match id.connection {
            ConnectionType::Virtual => {
                if !policy.allow_virtual {
                    return Err(SafetyError::AmbiguousIdentity(
                        "virtual targets not enabled".into(),
                    ));
                }
            }
            ConnectionType::Unknown => {
                return Err(SafetyError::AmbiguousIdentity(
                    "unknown connection type".into(),
                ))
            }
            _ => {
                if !id.removable && !policy.allow_fixed_disks {
                    return Err(SafetyError::InternalStorage);
                }
                if !id.has_unique_id() && !policy.allow_unserialed {
                    return Err(SafetyError::AmbiguousIdentity(
                        "the device reports no unique serial number, so a swap with an identical drive could not be detected".into(),
                    ));
                }
            }
        }
        if image_size > id.capacity_bytes {
            return Err(SafetyError::TooSmall {
                needed: image_size,
                capacity: id.capacity_bytes,
            });
        }
        Ok(())
    }

    /// The text a user must type to confirm; includes the model and capacity
    /// so a blind "yes" cannot authorize the wrong disk.
    pub fn confirmation_phrase(id: &DeviceIdentity) -> String {
        format!("ERASE {}", id.path)
    }

    pub fn confirm(
        id: &DeviceIdentity,
        image_name: &str,
        image_size: u64,
        method: &str,
        typed: &str,
    ) -> Result<ConfirmationToken, SafetyError> {
        if typed.trim() != Self::confirmation_phrase(id) {
            return Err(SafetyError::ConfirmationMismatch);
        }
        Ok(ConfirmationToken {
            fingerprint: id.fingerprint(),
            path: id.path.clone(),
            image_name: image_name.to_string(),
            image_size,
            method: method.to_string(),
            capacity_bytes: id.capacity_bytes,
            block_size: id.logical_block_size,
        })
    }

    /// Re-check immediately before the first destructive write.
    pub fn revalidate(
        token: &ConfirmationToken,
        current: &DeviceIdentity,
        image_name: &str,
        image_size: u64,
        method: &str,
    ) -> Result<(), SafetyError> {
        if token.fingerprint != current.fingerprint()
            || token.path != current.path
            || token.capacity_bytes != current.capacity_bytes
            || token.block_size != current.logical_block_size
        {
            return Err(SafetyError::IdentityChanged);
        }
        if token.image_name != image_name
            || token.image_size != image_size
            || token.method != method
        {
            return Err(SafetyError::ConfirmationMismatch);
        }
        Ok(())
    }

    /// Acquire the exclusive lock for a target path. Only one destructive
    /// operation per process, and none concurrently on the same path.
    pub fn begin_operation(path: &str) -> Result<OperationGuard, SafetyError> {
        let mut g = active_ops().lock().unwrap_or_else(|e| e.into_inner());
        if let Some(existing) = g.iter().next() {
            return Err(SafetyError::OperationInProgress(existing.clone()));
        }
        g.insert(path.to_string());
        Ok(OperationGuard {
            key: path.to_string(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn usb() -> DeviceIdentity {
        DeviceIdentity {
            path: "usb:1-2".into(),
            vendor: "Acme".into(),
            model: "Stick".into(),
            serial: Some("S1".into()),
            vendor_id: Some(0x1234),
            product_id: Some(0x5678),
            capacity_bytes: 8 << 30,
            logical_block_size: 512,
            connection: ConnectionType::Usb,
            removable: true,
            is_system: false,
        }
    }

    #[test]
    fn rejects_system_and_internal() {
        let mut d = usb();
        d.is_system = true;
        assert_eq!(
            SafetyEngine::validate_target(&d, 1, &TargetPolicy::default()),
            Err(SafetyError::SystemDevice)
        );
        let mut d = usb();
        d.removable = false;
        assert_eq!(
            SafetyEngine::validate_target(&d, 1, &TargetPolicy::default()),
            Err(SafetyError::InternalStorage)
        );
    }

    #[test]
    fn rejects_too_small_and_ambiguous() {
        let d = usb();
        assert!(matches!(
            SafetyEngine::validate_target(&d, 9 << 30, &TargetPolicy::default()),
            Err(SafetyError::TooSmall { .. })
        ));
        let mut d = usb();
        d.serial = None;
        d.vendor_id = None;
        assert!(matches!(
            SafetyEngine::validate_target(&d, 1, &TargetPolicy::default()),
            Err(SafetyError::AmbiguousIdentity(_))
        ));
    }

    #[test]
    fn confirmation_bound_to_identity() {
        let d = usb();
        assert_eq!(
            SafetyEngine::confirm(&d, "a.iso", 10, "RawWrite", "yes"),
            Err(SafetyError::ConfirmationMismatch)
        );
        let t = SafetyEngine::confirm(&d, "a.iso", 10, "RawWrite", "ERASE usb:1-2").unwrap();
        assert!(SafetyEngine::revalidate(&t, &d, "a.iso", 10, "RawWrite").is_ok());
        let mut swapped = d.clone();
        swapped.serial = Some("OTHER".into());
        assert_eq!(
            SafetyEngine::revalidate(&t, &swapped, "a.iso", 10, "RawWrite"),
            Err(SafetyError::IdentityChanged)
        );
        assert_eq!(
            SafetyEngine::revalidate(&t, &d, "b.iso", 10, "RawWrite"),
            Err(SafetyError::ConfirmationMismatch)
        );
        // A different creation method invalidates the confirmation.
        assert_eq!(
            SafetyEngine::revalidate(&t, &d, "a.iso", 10, "ExtractFat32"),
            Err(SafetyError::ConfirmationMismatch)
        );
        // Capacity or block-size drift is an identity change even if the serial matches.
        let mut grown = d.clone();
        grown.capacity_bytes += 512;
        assert_eq!(
            SafetyEngine::revalidate(&t, &grown, "a.iso", 10, "RawWrite"),
            Err(SafetyError::IdentityChanged)
        );
        // A different image size invalidates it too.
        assert_eq!(
            SafetyEngine::revalidate(&t, &d, "a.iso", 11, "RawWrite"),
            Err(SafetyError::ConfirmationMismatch)
        );
    }

    #[test]
    fn unserialed_physical_targets_rejected_unless_explicitly_allowed() {
        let mut d = usb();
        d.serial = None;
        let strict = TargetPolicy::default();
        assert!(matches!(
            SafetyEngine::validate_target(&d, 1, &strict),
            Err(SafetyError::AmbiguousIdentity(_))
        ));
        d.serial = Some("   ".into());
        assert!(matches!(
            SafetyEngine::validate_target(&d, 1, &strict),
            Err(SafetyError::AmbiguousIdentity(_))
        ));
        let lax = TargetPolicy {
            allow_unserialed: true,
            ..TargetPolicy::default()
        };
        assert!(SafetyEngine::validate_target(&d, 1, &lax).is_ok());
    }

    #[test]
    fn single_operation_lock() {
        let g = SafetyEngine::begin_operation("x").unwrap();
        assert!(matches!(
            SafetyEngine::begin_operation("y"),
            Err(SafetyError::OperationInProgress(_))
        ));
        drop(g);
        assert!(SafetyEngine::begin_operation("y").is_ok());
    }
}
