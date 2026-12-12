//! Windows storage adapter: `\\.\PhysicalDriveN` enumeration through
//! IOCTL_STORAGE_QUERY_PROPERTY, system-disk detection, volume lock/dismount,
//! raw sector reads/writes with write-through and explicit flush.
//!
//! NOTE: this module is type-checked on non-Windows hosts
//! (`--features windows-typecheck --cfg bf_typecheck_windows`) but could not be
//! executed in the build environment. See WINDOWS-STORAGE.md.

use crate::OpenedTarget;
use bootforge_core::device::check_access;
use bootforge_core::{BlockDevice, ConnectionType, DeviceError, DeviceIdentity};
use std::ffi::c_void;
use std::mem::size_of;
use std::ptr::{null, null_mut};
use windows_sys::Win32::Foundation::{
    CloseHandle, GENERIC_READ, GENERIC_WRITE, HANDLE, INVALID_HANDLE_VALUE,
};
use windows_sys::Win32::Storage::FileSystem::{
    CreateFileW, FindFirstVolumeW, FindNextVolumeW, FindVolumeClose, FlushFileBuffers, ReadFile,
    SetFilePointerEx, WriteFile, FILE_BEGIN, FILE_FLAG_WRITE_THROUGH, FILE_SHARE_READ,
    FILE_SHARE_WRITE, IOCTL_VOLUME_GET_VOLUME_DISK_EXTENTS, OPEN_EXISTING,
};
use windows_sys::Win32::System::Ioctl::{
    PropertyStandardQuery, StorageDeviceProperty, DISK_GEOMETRY_EX, FSCTL_ALLOW_EXTENDED_DASD_IO,
    FSCTL_DISMOUNT_VOLUME, FSCTL_LOCK_VOLUME, IOCTL_DISK_GET_DRIVE_GEOMETRY_EX,
    IOCTL_STORAGE_GET_DEVICE_NUMBER, IOCTL_STORAGE_QUERY_PROPERTY, STORAGE_DEVICE_DESCRIPTOR,
    STORAGE_DEVICE_NUMBER, STORAGE_PROPERTY_QUERY, VOLUME_DISK_EXTENTS,
};
use windows_sys::Win32::System::IO::DeviceIoControl;

const MAX_PHYSICAL_DRIVES: u32 = 64;

struct Handle(HANDLE);
impl Drop for Handle {
    fn drop(&mut self) {
        // SAFETY: the handle was returned by CreateFileW and is closed exactly once.
        unsafe { CloseHandle(self.0) };
    }
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

fn last_error() -> DeviceError {
    DeviceError::from(std::io::Error::last_os_error())
}

fn open_path(path: &str, write: bool) -> Result<Handle, DeviceError> {
    let access = GENERIC_READ | if write { GENERIC_WRITE } else { 0 };
    let w = wide(path);
    // SAFETY: `w` is a NUL-terminated UTF-16 string that outlives the call; all
    // other arguments are plain values or null as permitted by CreateFileW.
    let h = unsafe {
        CreateFileW(
            w.as_ptr(),
            access,
            FILE_SHARE_READ | FILE_SHARE_WRITE,
            null(),
            OPEN_EXISTING,
            FILE_FLAG_WRITE_THROUGH,
            null_mut(),
        )
    };
    if h == INVALID_HANDLE_VALUE {
        Err(last_error())
    } else {
        Ok(Handle(h))
    }
}

/// Run DeviceIoControl with raw buffers; returns bytes written to `out`.
fn ioctl(
    h: HANDLE,
    code: u32,
    input: *const c_void,
    in_len: u32,
    out: *mut c_void,
    out_len: u32,
) -> Result<u32, DeviceError> {
    let mut ret = 0u32;
    // SAFETY: callers pass pointers to live buffers of at least the stated
    // lengths; `ret` is a valid out pointer; no overlapped I/O is used.
    let ok = unsafe { DeviceIoControl(h, code, input, in_len, out, out_len, &mut ret, null_mut()) };
    if ok == 0 {
        Err(last_error())
    } else {
        Ok(ret)
    }
}

fn cstr_at(buf: &[u8], off: u32) -> Option<String> {
    let o = off as usize;
    if o == 0 || o >= buf.len() {
        return None;
    }
    let end = buf[o..].iter().position(|&b| b == 0).map(|p| o + p)?;
    let s = String::from_utf8_lossy(&buf[o..end]).trim().to_string();
    (!s.is_empty()).then_some(s)
}

fn bus_to_connection(bus: i32) -> ConnectionType {
    match bus {
        7 => ConnectionType::Usb,           // BusTypeUsb
        11 | 3 | 2 => ConnectionType::Sata, // BusTypeSata / Ata / Atapi
        17 => ConnectionType::Nvme,         // BusTypeNvme
        12 | 13 => ConnectionType::Mmc,     // BusTypeSd / Mmc
        14 | 15 => ConnectionType::Virtual, // BusTypeVirtual / FileBackedVirtual
        _ => ConnectionType::Unknown,
    }
}

struct Descriptor {
    vendor: String,
    model: String,
    serial: Option<String>,
    removable: bool,
    connection: ConnectionType,
}

fn query_descriptor(h: &Handle) -> Result<Descriptor, DeviceError> {
    let q = STORAGE_PROPERTY_QUERY {
        PropertyId: StorageDeviceProperty,
        QueryType: PropertyStandardQuery,
        AdditionalParameters: [0],
    };
    // u64 backing keeps the buffer 8-byte aligned for STORAGE_DEVICE_DESCRIPTOR.
    let mut backing = vec![0u64; 128];
    let n = ioctl(
        h.0,
        IOCTL_STORAGE_QUERY_PROPERTY,
        &q as *const _ as *const c_void,
        size_of::<STORAGE_PROPERTY_QUERY>() as u32,
        backing.as_mut_ptr() as *mut c_void,
        (backing.len() * 8) as u32,
    )? as usize;
    // SAFETY: the buffer is 8-byte aligned, zero-initialised and larger than the
    // descriptor header; the driver filled `n` bytes. Only header fields are read.
    let d = unsafe { &*(backing.as_ptr() as *const STORAGE_DEVICE_DESCRIPTOR) };
    let bytes = unsafe {
        std::slice::from_raw_parts(backing.as_ptr() as *const u8, n.min(backing.len() * 8))
    };
    Ok(Descriptor {
        vendor: cstr_at(bytes, d.VendorIdOffset).unwrap_or_default(),
        model: cstr_at(bytes, d.ProductIdOffset).unwrap_or_else(|| "Unknown".into()),
        serial: cstr_at(bytes, d.SerialNumberOffset),
        removable: d.RemovableMedia != 0,
        connection: bus_to_connection(d.BusType as i32),
    })
}

fn geometry(h: &Handle) -> Result<(u64, u32), DeviceError> {
    let mut backing = vec![0u64; 16];
    ioctl(
        h.0,
        IOCTL_DISK_GET_DRIVE_GEOMETRY_EX,
        null(),
        0,
        backing.as_mut_ptr() as *mut c_void,
        (backing.len() * 8) as u32,
    )?;
    // SAFETY: aligned zero-initialised buffer filled by the driver; header fields only.
    let g = unsafe { &*(backing.as_ptr() as *const DISK_GEOMETRY_EX) };
    Ok((g.DiskSize as u64, g.Geometry.BytesPerSector))
}

fn device_number(path: &str) -> Result<u32, DeviceError> {
    let h = open_path(path, false)?;
    let mut n = STORAGE_DEVICE_NUMBER {
        DeviceType: 0,
        DeviceNumber: 0,
        PartitionNumber: 0,
    };
    ioctl(
        h.0,
        IOCTL_STORAGE_GET_DEVICE_NUMBER,
        null(),
        0,
        &mut n as *mut _ as *mut c_void,
        size_of::<STORAGE_DEVICE_NUMBER>() as u32,
    )?;
    Ok(n.DeviceNumber)
}

fn system_disk_number() -> Option<u32> {
    let drive = std::env::var("SystemDrive").unwrap_or_else(|_| "C:".into());
    device_number(&format!(r"\\.\{drive}")).ok()
}

pub fn enumerate() -> Result<Vec<DeviceIdentity>, DeviceError> {
    let sys = system_disk_number();
    let mut out = Vec::new();
    for n in 0..MAX_PHYSICAL_DRIVES {
        let path = format!(r"\\.\PhysicalDrive{n}");
        let Ok(h) = open_path(&path, false) else {
            continue;
        };
        let (Ok(desc), Ok((size, bs))) = (query_descriptor(&h), geometry(&h)) else {
            continue;
        };
        if size == 0 || bs == 0 {
            continue;
        }
        out.push(DeviceIdentity {
            path,
            vendor: desc.vendor,
            model: desc.model,
            serial: desc.serial,
            vendor_id: None,
            product_id: None,
            capacity_bytes: size,
            logical_block_size: bs,
            connection: desc.connection,
            removable: desc.removable,
            is_system: sys == Some(n),
        });
    }
    Ok(out)
}

fn drive_number(path: &str) -> Result<u32, DeviceError> {
    path.strip_prefix(r"\\.\PhysicalDrive")
        .and_then(|s| s.parse().ok())
        .ok_or_else(|| DeviceError::Invalid(format!("not a physical drive path: {path}")))
}

/// Lock and dismount every volume that has an extent on `disk`. All volumes
/// must lock successfully or the whole operation is refused.
fn lock_volumes(disk: u32) -> Result<Vec<Handle>, DeviceError> {
    let mut name = [0u16; 261];
    // SAFETY: `name` is a writable buffer of the stated length.
    let find = unsafe { FindFirstVolumeW(name.as_mut_ptr(), name.len() as u32) };
    if find == INVALID_HANDLE_VALUE {
        return Ok(vec![]);
    }
    let mut locked = Vec::new();
    let result = loop {
        let len = name.iter().position(|&c| c == 0).unwrap_or(0);
        let mut vol = String::from_utf16_lossy(&name[..len]);
        while vol.ends_with('\\') {
            vol.pop(); // CreateFile on a volume needs the name without trailing backslash
        }
        match open_path(&vol, true) {
            Ok(h) => {
                let mut backing = vec![0u64; 64];
                let r = ioctl(
                    h.0,
                    IOCTL_VOLUME_GET_VOLUME_DISK_EXTENTS,
                    null(),
                    0,
                    backing.as_mut_ptr() as *mut c_void,
                    (backing.len() * 8) as u32,
                );
                if r.is_ok() {
                    // SAFETY: aligned zero-initialised buffer filled by the driver; the
                    // extent count bounds the extents actually present in it.
                    let ext = unsafe { &*(backing.as_ptr() as *const VOLUME_DISK_EXTENTS) };
                    let count = (ext.NumberOfDiskExtents as usize).min(30);
                    let first = ext.Extents.as_ptr();
                    let on_disk = (0..count).any(|i| unsafe { (*first.add(i)).DiskNumber } == disk);
                    if on_disk {
                        if let Err(e) = ioctl(h.0, FSCTL_LOCK_VOLUME, null(), 0, null_mut(), 0) {
                            break Err(DeviceError::Permission(format!(
                                "cannot lock volume {vol}: {e} (close programs using the drive)"
                            )));
                        }
                        if let Err(e) = ioctl(h.0, FSCTL_DISMOUNT_VOLUME, null(), 0, null_mut(), 0)
                        {
                            break Err(DeviceError::Permission(format!(
                                "cannot dismount volume {vol}: {e}"
                            )));
                        }
                        locked.push(h);
                    }
                }
            }
            Err(DeviceError::Permission(m)) => {
                break Err(DeviceError::Permission(format!(
                    "cannot open volume {vol} to check ownership: {m}"
                )))
            }
            Err(_) => {} // volume without media / not ready: cannot belong to this disk
        }
        // SAFETY: `find` is a live volume search handle; `name` is writable.
        let more = unsafe { FindNextVolumeW(find, name.as_mut_ptr(), name.len() as u32) };
        if more == 0 {
            break Ok(());
        }
    };
    // SAFETY: closes the search handle exactly once.
    unsafe { FindVolumeClose(find) };
    result.map(|_| locked)
}

pub struct WindowsBlockDevice {
    h: Handle,
    _locked: Vec<Handle>,
    capacity: u64,
    block_size: u32,
    identity: DeviceIdentity,
}

impl BlockDevice for WindowsBlockDevice {
    fn capacity_bytes(&self) -> Result<u64, DeviceError> {
        Ok(self.capacity)
    }
    fn logical_block_size(&self) -> Result<u32, DeviceError> {
        Ok(self.block_size)
    }
    fn read_blocks(&mut self, lba: u64, buffer: &mut [u8]) -> Result<usize, DeviceError> {
        check_access(lba, buffer.len(), self.block_size, self.capacity)?;
        seek(&self.h, lba * self.block_size as u64)?;
        let mut got = 0u32;
        // SAFETY: `buffer` is valid for `len` bytes (<= u32::MAX enforced by the caller's chunking).
        let ok = unsafe {
            ReadFile(
                self.h.0,
                buffer.as_mut_ptr(),
                buffer.len() as u32,
                &mut got,
                null_mut(),
            )
        };
        if ok == 0 {
            return Err(last_error());
        }
        Ok(got as usize)
    }
    fn write_blocks(&mut self, lba: u64, data: &[u8]) -> Result<usize, DeviceError> {
        check_access(lba, data.len(), self.block_size, self.capacity)?;
        seek(&self.h, lba * self.block_size as u64)?;
        let mut put = 0u32;
        // SAFETY: `data` is valid for `len` bytes.
        let ok = unsafe {
            WriteFile(
                self.h.0,
                data.as_ptr(),
                data.len() as u32,
                &mut put,
                null_mut(),
            )
        };
        if ok == 0 {
            return Err(last_error());
        }
        Ok(put as usize)
    }
    fn flush(&mut self) -> Result<(), DeviceError> {
        // SAFETY: valid open handle.
        if unsafe { FlushFileBuffers(self.h.0) } == 0 {
            return Err(last_error());
        }
        Ok(())
    }
    fn device_identity(&self) -> DeviceIdentity {
        self.identity.clone()
    }
}

fn seek(h: &Handle, pos: u64) -> Result<(), DeviceError> {
    // SAFETY: valid handle; the new-position out pointer may be null.
    if unsafe { SetFilePointerEx(h.0, pos as i64, null_mut(), FILE_BEGIN) } == 0 {
        Err(last_error())
    } else {
        Ok(())
    }
}

pub fn open_target(identity: &DeviceIdentity) -> Result<OpenedTarget, DeviceError> {
    let n = drive_number(&identity.path)?;
    let probe = open_path(&identity.path, false)?;
    let (size, bs) = geometry(&probe)?;
    let desc = query_descriptor(&probe)?;
    if size != identity.capacity_bytes
        || bs != identity.logical_block_size
        || desc.serial != identity.serial
        || desc.model != identity.model
    {
        return Err(DeviceError::Invalid(
            "device identity changed since it was selected".into(),
        ));
    }
    if system_disk_number() == Some(n) {
        return Err(DeviceError::Invalid(
            "refusing to open the system disk".into(),
        ));
    }
    drop(probe);
    let locked = lock_volumes(n)?;
    let h = open_path(&identity.path, true)?;
    // Allow I/O to the full extent of the disk even where Windows would otherwise block it.
    let _ = ioctl(h.0, FSCTL_ALLOW_EXTENDED_DASD_IO, null(), 0, null_mut(), 0);
    let notes = vec![format!(
        "locked and dismounted {} volume(s) on PhysicalDrive{n}",
        locked.len()
    )];
    Ok(OpenedTarget {
        device: Box::new(WindowsBlockDevice {
            h,
            _locked: locked,
            capacity: size,
            block_size: bs,
            identity: identity.clone(),
        }),
        notes,
    })
}
