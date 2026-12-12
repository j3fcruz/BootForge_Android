use crate::error::DeviceError;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConnectionType {
    Usb,
    Sata,
    Nvme,
    Mmc,
    Virtual,
    Unknown,
}

/// Stable description of a physical target. Everything that can distinguish
/// two devices is captured so a confirmation can be bound to it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeviceIdentity {
    /// OS handle / path (`/dev/sdb`, `\\.\PhysicalDrive2`, `usb:1-2`), for display.
    pub path: String,
    pub vendor: String,
    pub model: String,
    pub serial: Option<String>,
    pub vendor_id: Option<u16>,
    pub product_id: Option<u16>,
    pub capacity_bytes: u64,
    pub logical_block_size: u32,
    pub connection: ConnectionType,
    pub removable: bool,
    /// True for system/boot/internal disks; always rejected as targets.
    pub is_system: bool,
}

impl DeviceIdentity {
    /// Canonical fingerprint used to detect device swaps. Excludes the OS
    /// path because that can change across re-enumeration.
    pub fn fingerprint(&self) -> String {
        format!(
            "{:04x}:{:04x}|{}|{}|{}|{}|{}|{}",
            self.vendor_id.unwrap_or(0),
            self.product_id.unwrap_or(0),
            self.vendor.trim(),
            self.model.trim(),
            self.serial.as_deref().unwrap_or(""),
            self.capacity_bytes,
            self.logical_block_size,
            self.connection as u8
        )
    }

    pub fn has_unique_id(&self) -> bool {
        self.serial.as_deref().is_some_and(|s| !s.trim().is_empty())
    }
}

/// Block-addressed storage. All buffers must be whole multiples of
/// `logical_block_size`; implementations bounds-check against capacity.
pub trait BlockDevice {
    fn capacity_bytes(&self) -> Result<u64, DeviceError>;
    fn logical_block_size(&self) -> Result<u32, DeviceError>;
    fn read_blocks(&mut self, lba: u64, buffer: &mut [u8]) -> Result<usize, DeviceError>;
    fn write_blocks(&mut self, lba: u64, data: &[u8]) -> Result<usize, DeviceError>;
    fn flush(&mut self) -> Result<(), DeviceError>;
    fn device_identity(&self) -> DeviceIdentity;

    fn capacity_blocks(&self) -> Result<u64, DeviceError> {
        Ok(self.capacity_bytes()? / self.logical_block_size()? as u64)
    }
}

/// Shared bounds/alignment check used by every implementation.
pub fn check_access(
    lba: u64,
    len: usize,
    block_size: u32,
    capacity_bytes: u64,
) -> Result<u64, DeviceError> {
    if block_size == 0 || !len.is_multiple_of(block_size as usize) {
        return Err(DeviceError::Misaligned { len, block_size });
    }
    let blocks = (len / block_size as usize) as u64;
    let cap_blocks = capacity_bytes / block_size as u64;
    match lba.checked_add(blocks) {
        Some(end) if end <= cap_blocks => Ok(blocks),
        _ => Err(DeviceError::OutOfRange {
            lba,
            blocks,
            capacity_blocks: cap_blocks,
        }),
    }
}

impl<T: BlockDevice + ?Sized> BlockDevice for Box<T> {
    fn capacity_bytes(&self) -> Result<u64, DeviceError> {
        (**self).capacity_bytes()
    }
    fn logical_block_size(&self) -> Result<u32, DeviceError> {
        (**self).logical_block_size()
    }
    fn read_blocks(&mut self, lba: u64, buffer: &mut [u8]) -> Result<usize, DeviceError> {
        (**self).read_blocks(lba, buffer)
    }
    fn write_blocks(&mut self, lba: u64, data: &[u8]) -> Result<usize, DeviceError> {
        (**self).write_blocks(lba, data)
    }
    fn flush(&mut self) -> Result<(), DeviceError> {
        (**self).flush()
    }
    fn device_identity(&self) -> DeviceIdentity {
        (**self).device_identity()
    }
}
