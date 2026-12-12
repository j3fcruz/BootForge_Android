//! In-memory and file-backed `BlockDevice`s. These are genuine implementations
//! (a disk-image file is a legitimate target) and are also used by tests.

use crate::device::{check_access, BlockDevice, ConnectionType, DeviceIdentity};
use crate::error::DeviceError;
use std::fs::File;
use std::io::{Read, Seek, SeekFrom, Write};

/// RAM-backed device with optional fault injection for tests.
pub struct MemDevice {
    pub data: Vec<u8>,
    block_size: u32,
    pub write_protected: bool,
    /// Fail every write whose end block exceeds this LBA (simulates removal).
    pub fail_writes_after_lba: Option<u64>,
    pub flushed: bool,
    pub identity: DeviceIdentity,
}

impl MemDevice {
    pub fn new(capacity_bytes: usize, block_size: u32) -> Self {
        assert!(capacity_bytes.is_multiple_of(block_size as usize));
        Self {
            data: vec![0; capacity_bytes],
            block_size,
            write_protected: false,
            fail_writes_after_lba: None,
            flushed: false,
            identity: DeviceIdentity {
                path: "mem:0".into(),
                vendor: "BootForge".into(),
                model: "MemDevice".into(),
                serial: Some("MEM0001".into()),
                vendor_id: None,
                product_id: None,
                capacity_bytes: capacity_bytes as u64,
                logical_block_size: block_size,
                connection: ConnectionType::Virtual,
                removable: true,
                is_system: false,
            },
        }
    }
}

impl BlockDevice for MemDevice {
    fn capacity_bytes(&self) -> Result<u64, DeviceError> {
        Ok(self.data.len() as u64)
    }
    fn logical_block_size(&self) -> Result<u32, DeviceError> {
        Ok(self.block_size)
    }
    fn read_blocks(&mut self, lba: u64, buffer: &mut [u8]) -> Result<usize, DeviceError> {
        check_access(lba, buffer.len(), self.block_size, self.data.len() as u64)?;
        let off = (lba * self.block_size as u64) as usize;
        buffer.copy_from_slice(&self.data[off..off + buffer.len()]);
        Ok(buffer.len())
    }
    fn write_blocks(&mut self, lba: u64, data: &[u8]) -> Result<usize, DeviceError> {
        if self.write_protected {
            return Err(DeviceError::WriteProtected);
        }
        let blocks = check_access(lba, data.len(), self.block_size, self.data.len() as u64)?;
        if let Some(limit) = self.fail_writes_after_lba {
            if lba + blocks > limit {
                return Err(DeviceError::Disconnected);
            }
        }
        let off = (lba * self.block_size as u64) as usize;
        self.data[off..off + data.len()].copy_from_slice(data);
        self.flushed = false;
        Ok(data.len())
    }
    fn flush(&mut self) -> Result<(), DeviceError> {
        self.flushed = true;
        Ok(())
    }
    fn device_identity(&self) -> DeviceIdentity {
        self.identity.clone()
    }
}

/// A `BlockDevice` over an open file or raw block-device node.
pub struct FileDevice {
    file: File,
    capacity: u64,
    block_size: u32,
    identity: DeviceIdentity,
}

impl FileDevice {
    pub fn new(
        file: File,
        capacity: u64,
        block_size: u32,
        identity: DeviceIdentity,
    ) -> Result<Self, DeviceError> {
        if block_size == 0 || !block_size.is_power_of_two() {
            return Err(DeviceError::Invalid(format!("bad block size {block_size}")));
        }
        Ok(Self {
            file,
            capacity,
            block_size,
            identity,
        })
    }

    /// Open a regular file as a disk image target (must already exist and be
    /// at least `len` bytes, or be extended to `len` when `create_len` is set).
    pub fn open_image(
        path: &std::path::Path,
        create_len: Option<u64>,
    ) -> Result<Self, DeviceError> {
        let file = std::fs::OpenOptions::new()
            .read(true)
            .write(true)
            .create(create_len.is_some())
            .open(path)?;
        if let Some(l) = create_len {
            file.set_len(l)?;
        }
        let capacity = file.metadata()?.len() / 512 * 512;
        let identity = DeviceIdentity {
            path: path.display().to_string(),
            vendor: "File".into(),
            model: "Disk image".into(),
            serial: None,
            vendor_id: None,
            product_id: None,
            capacity_bytes: capacity,
            logical_block_size: 512,
            connection: ConnectionType::Virtual,
            removable: true,
            is_system: false,
        };
        Self::new(file, capacity, 512, identity)
    }
}

impl FileDevice {
    pub fn file(&self) -> &File {
        &self.file
    }
}

impl BlockDevice for FileDevice {
    fn capacity_bytes(&self) -> Result<u64, DeviceError> {
        Ok(self.capacity)
    }
    fn logical_block_size(&self) -> Result<u32, DeviceError> {
        Ok(self.block_size)
    }
    fn read_blocks(&mut self, lba: u64, buffer: &mut [u8]) -> Result<usize, DeviceError> {
        check_access(lba, buffer.len(), self.block_size, self.capacity)?;
        self.file
            .seek(SeekFrom::Start(lba * self.block_size as u64))?;
        self.file.read_exact(buffer)?;
        Ok(buffer.len())
    }
    fn write_blocks(&mut self, lba: u64, data: &[u8]) -> Result<usize, DeviceError> {
        check_access(lba, data.len(), self.block_size, self.capacity)?;
        self.file
            .seek(SeekFrom::Start(lba * self.block_size as u64))?;
        self.file.write_all(data)?;
        Ok(data.len())
    }
    fn flush(&mut self) -> Result<(), DeviceError> {
        self.file.flush()?;
        self.file.sync_all()?;
        Ok(())
    }
    fn device_identity(&self) -> DeviceIdentity {
        self.identity.clone()
    }
}
