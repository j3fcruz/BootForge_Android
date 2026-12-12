//! Linux storage adapter built on sysfs and /proc/self/mountinfo.

use crate::OpenedTarget;
use bootforge_core::{BlockDevice, ConnectionType, DeviceError, DeviceIdentity, FileDevice};
use std::collections::HashSet;
use std::ffi::CString;
use std::fs::{self, OpenOptions};
use std::os::unix::fs::{FileTypeExt, OpenOptionsExt};
use std::os::unix::io::AsRawFd;
use std::path::{Path, PathBuf};

const SKIP_PREFIXES: &[&str] = &["ram", "zram", "dm-", "md", "sr", "fd", "nbd", "loop"];
const SYSTEM_MOUNTS: &[&str] = &[
    "/",
    "/boot",
    "/boot/efi",
    "/efi",
    "/usr",
    "/var",
    "/home",
    "/etc",
    "/opt",
];

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MountEntry {
    pub mountpoint: String,
    pub source: String,
    pub fstype: String,
}

fn read_trim(p: &Path) -> Option<String> {
    fs::read_to_string(p)
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
}

fn unescape_octal(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'\\'
            && i + 3 < b.len()
            && b[i + 1..i + 4].iter().all(|c| (b'0'..=b'7').contains(c))
        {
            let v = (b[i + 1] - b'0') as u32 * 64
                + (b[i + 2] - b'0') as u32 * 8
                + (b[i + 3] - b'0') as u32;
            out.push(v as u8);
            i += 4;
        } else {
            out.push(b[i]);
            i += 1;
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

pub fn parse_mountinfo(text: &str) -> Vec<MountEntry> {
    text.lines()
        .filter_map(|l| {
            let (left, right) = l.split_once(" - ")?;
            let lf: Vec<&str> = left.split(' ').collect();
            let rf: Vec<&str> = right.split(' ').collect();
            if lf.len() < 5 || rf.len() < 2 {
                return None;
            }
            Some(MountEntry {
                mountpoint: unescape_octal(lf[4]),
                fstype: rf[0].to_string(),
                source: unescape_octal(rf[1]),
            })
        })
        .collect()
}

/// Resolve a `/dev/...` path to its kernel name (`/dev/mapper/vg-root` -> `dm-0`).
pub fn resolve_dev_name(src: &str) -> Option<String> {
    if !src.starts_with("/dev/") {
        return None;
    }
    fs::canonicalize(src)
        .ok()?
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
}

/// Physical disk(s) underneath a kernel block device name: follows
/// partition -> disk and device-mapper/md `slaves`.
pub fn base_disks(sys: &Path, name: &str, depth: u32) -> HashSet<String> {
    let mut out = HashSet::new();
    if depth == 0 {
        return out;
    }
    let cls = sys.join("class/block").join(name);
    if let Ok(rd) = fs::read_dir(cls.join("slaves")) {
        let slaves: Vec<String> = rd
            .flatten()
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .collect();
        if !slaves.is_empty() {
            for s in slaves {
                out.extend(base_disks(sys, &s, depth - 1));
            }
            return out;
        }
    }
    if cls.join("partition").exists() {
        if let Some(parent) = fs::canonicalize(&cls)
            .ok()
            .and_then(|p| p.parent().map(|p| p.to_path_buf()))
        {
            if let Some(n) = parent.file_name() {
                out.insert(n.to_string_lossy().into_owned());
                return out;
            }
        }
    }
    out.insert(name.to_string());
    out
}

fn connection_for(name: &str, canon: &str) -> ConnectionType {
    if name.starts_with("loop") {
        ConnectionType::Virtual
    } else if name.starts_with("nvme") {
        ConnectionType::Nvme
    } else if name.starts_with("mmcblk") {
        ConnectionType::Mmc
    } else if canon.contains("/usb") {
        ConnectionType::Usb
    } else if canon.contains("/ata") {
        ConnectionType::Sata
    } else {
        ConnectionType::Unknown
    }
}

fn hex16(p: &Path) -> Option<u16> {
    u16::from_str_radix(read_trim(p)?.as_str(), 16).ok()
}

/// Build the identity of one whole-disk block device from sysfs.
pub fn identity_for(
    sys: &Path,
    name: &str,
    system_disks: &HashSet<String>,
) -> Option<DeviceIdentity> {
    let b = sys.join("block").join(name);
    let sectors: u64 = read_trim(&b.join("size"))?.parse().ok()?;
    if sectors == 0 {
        return None;
    }
    let bs: u32 = read_trim(&b.join("queue/logical_block_size"))
        .and_then(|s| s.parse().ok())
        .unwrap_or(512);
    let canon = fs::canonicalize(&b).unwrap_or_else(|_| b.clone());
    let canon_s = canon.to_string_lossy().into_owned();
    let dev = b.join("device");
    let vendor = read_trim(&dev.join("vendor")).unwrap_or_default();
    let model = read_trim(&dev.join("model"))
        .or_else(|| read_trim(&dev.join("name")))
        .unwrap_or_else(|| name.to_string());
    let mut serial = read_trim(&dev.join("serial"));
    let (mut vid, mut pid) = (None, None);
    for anc in canon.ancestors() {
        if anc == sys || anc.as_os_str().is_empty() {
            break;
        }
        if anc.join("idVendor").exists() {
            vid = hex16(&anc.join("idVendor"));
            pid = hex16(&anc.join("idProduct"));
            if serial.is_none() {
                serial = read_trim(&anc.join("serial"));
            }
            break;
        }
    }
    Some(DeviceIdentity {
        path: format!("/dev/{name}"),
        vendor,
        model,
        serial,
        vendor_id: vid,
        product_id: pid,
        capacity_bytes: sectors * 512,
        logical_block_size: bs,
        connection: connection_for(name, &canon_s),
        removable: read_trim(&b.join("removable")).as_deref() == Some("1"),
        is_system: system_disks.contains(name),
    })
}

pub fn system_disks(
    sys: &Path,
    mounts: &[MountEntry],
    resolve: &dyn Fn(&str) -> Option<String>,
) -> HashSet<String> {
    let mut set = HashSet::new();
    for m in mounts {
        if SYSTEM_MOUNTS.contains(&m.mountpoint.as_str()) || m.mountpoint.starts_with("/boot") {
            if let Some(n) = resolve(&m.source) {
                set.extend(base_disks(sys, &n, 8));
            }
        }
    }
    set
}

pub fn mounts_on_disk(
    sys: &Path,
    mounts: &[MountEntry],
    disk: &str,
    resolve: &dyn Fn(&str) -> Option<String>,
) -> Vec<MountEntry> {
    mounts
        .iter()
        .filter(|m| resolve(&m.source).is_some_and(|n| base_disks(sys, &n, 8).contains(disk)))
        .cloned()
        .collect()
}

pub fn enumerate_in(
    sys: &Path,
    mountinfo: &str,
    resolve: &dyn Fn(&str) -> Option<String>,
) -> Result<Vec<DeviceIdentity>, DeviceError> {
    let mounts = parse_mountinfo(mountinfo);
    let sysdisks = system_disks(sys, &mounts, resolve);
    let mut out = Vec::new();
    for e in fs::read_dir(sys.join("block"))? {
        let name = e?.file_name().to_string_lossy().into_owned();
        if SKIP_PREFIXES.iter().any(|p| name.starts_with(p)) {
            continue;
        }
        if let Some(id) = identity_for(sys, &name, &sysdisks) {
            out.push(id);
        }
    }
    out.sort_by(|a, b| a.path.cmp(&b.path));
    Ok(out)
}

pub fn enumerate() -> Result<Vec<DeviceIdentity>, DeviceError> {
    let mi = fs::read_to_string("/proc/self/mountinfo")?;
    enumerate_in(Path::new("/sys"), &mi, &resolve_dev_name)
}

fn disk_name(identity: &DeviceIdentity) -> Result<&str, DeviceError> {
    identity
        .path
        .strip_prefix("/dev/")
        .filter(|n| !n.is_empty() && !n.contains('/') && !n.contains(".."))
        .ok_or_else(|| {
            DeviceError::Invalid(format!("not a /dev block device path: {}", identity.path))
        })
}

/// Unmount every filesystem on the disk. Plain `umount2(…, 0)`; never forced
/// or lazy, so a busy filesystem aborts the operation.
pub fn unmount_all(mounts: &[MountEntry]) -> Result<Vec<String>, DeviceError> {
    let mut sorted = mounts.to_vec();
    sorted.sort_by_key(|m| std::cmp::Reverse(m.mountpoint.len()));
    let mut done = vec![];
    for m in sorted {
        let c = CString::new(m.mountpoint.clone())
            .map_err(|_| DeviceError::Invalid("NUL in mountpoint".into()))?;
        // SAFETY: `c` is a valid NUL-terminated string that outlives the call.
        let rc = unsafe { libc::umount2(c.as_ptr(), 0) };
        if rc != 0 {
            let e = std::io::Error::last_os_error();
            return Err(match e.raw_os_error() {
                Some(libc::EPERM) => {
                    DeviceError::Permission(format!("cannot unmount {}: {e}", m.mountpoint))
                }
                _ => DeviceError::Io(std::io::Error::new(
                    e.kind(),
                    format!("cannot unmount {}: {e}", m.mountpoint),
                )),
            });
        }
        done.push(m.mountpoint);
    }
    Ok(done)
}

/// Linux block device with removal detection and cache-dropping flush so that
/// read-back verification reads the medium, not the page cache.
pub struct LinuxBlockDevice {
    inner: FileDevice,
    sys_block: PathBuf,
    pub cache_dropped: bool,
}

impl LinuxBlockDevice {
    fn present(&self) -> bool {
        self.sys_block.exists()
    }
    fn map<T>(&self, r: Result<T, DeviceError>) -> Result<T, DeviceError> {
        match r {
            Err(DeviceError::Io(_)) | Err(DeviceError::Media(_)) if !self.present() => {
                Err(DeviceError::Disconnected)
            }
            o => o,
        }
    }
}

impl BlockDevice for LinuxBlockDevice {
    fn capacity_bytes(&self) -> Result<u64, DeviceError> {
        self.inner.capacity_bytes()
    }
    fn logical_block_size(&self) -> Result<u32, DeviceError> {
        self.inner.logical_block_size()
    }
    fn read_blocks(&mut self, lba: u64, buffer: &mut [u8]) -> Result<usize, DeviceError> {
        let r = self.inner.read_blocks(lba, buffer);
        self.map(r)
    }
    fn write_blocks(&mut self, lba: u64, data: &[u8]) -> Result<usize, DeviceError> {
        let r = self.inner.write_blocks(lba, data);
        self.map(r)
    }
    fn flush(&mut self) -> Result<(), DeviceError> {
        let r = self.inner.flush(); // fsync: flushes dirty pages and the device write cache
        self.map(r)?;
        let fd = self.inner.file().as_raw_fd();
        // SAFETY: `fd` is a valid open descriptor owned by `inner`; both calls
        // only take integer arguments and do not touch process memory.
        let a = unsafe { libc::posix_fadvise(fd, 0, 0, libc::POSIX_FADV_DONTNEED) };
        const BLKFLSBUF: libc::c_ulong = 0x1261;
        let b = unsafe { libc::ioctl(fd, BLKFLSBUF as _, 0) };
        self.cache_dropped = a == 0 && b == 0;
        Ok(())
    }
    fn device_identity(&self) -> DeviceIdentity {
        self.inner.device_identity()
    }
}

/// Open a whole-disk block device exclusively (`O_EXCL` fails with EBUSY if
/// anything on it is mounted or otherwise claimed).
pub fn open_block_device(
    sys: &Path,
    identity: &DeviceIdentity,
) -> Result<LinuxBlockDevice, DeviceError> {
    let name = disk_name(identity)?;
    let sys_block = sys.join("block").join(name);
    if !sys_block.exists() {
        return Err(DeviceError::Disconnected);
    }
    let meta = fs::metadata(&identity.path)?;
    if !meta.file_type().is_block_device() {
        return Err(DeviceError::Invalid(format!(
            "{} is not a block device",
            identity.path
        )));
    }
    // Re-read identity from sysfs and make sure it is still the same disk.
    let now = identity_for(sys, name, &HashSet::new())
        .ok_or_else(|| DeviceError::Invalid("device no longer reports a capacity".into()))?;
    if now.capacity_bytes != identity.capacity_bytes
        || now.logical_block_size != identity.logical_block_size
        || now.serial != identity.serial
        || now.model != identity.model
    {
        return Err(DeviceError::Invalid(
            "device identity changed since it was selected".into(),
        ));
    }
    let file = OpenOptions::new()
        .read(true)
        .write(true)
        .custom_flags(libc::O_EXCL | libc::O_CLOEXEC)
        .open(&identity.path)
        .map_err(|e| match e.raw_os_error() {
            Some(libc::EBUSY) => DeviceError::Permission(format!(
                "{} is busy (mounted or in use); unmount it first",
                identity.path
            )),
            Some(libc::EACCES) | Some(libc::EPERM) => DeviceError::Permission(format!(
                "no permission to open {}: run as root or grant access to the device",
                identity.path
            )),
            _ => DeviceError::from(e),
        })?;
    let inner = FileDevice::new(
        file,
        identity.capacity_bytes,
        identity.logical_block_size,
        identity.clone(),
    )?;
    Ok(LinuxBlockDevice {
        inner,
        sys_block,
        cache_dropped: false,
    })
}

pub fn open_target(identity: &DeviceIdentity, unmount: bool) -> Result<OpenedTarget, DeviceError> {
    let sys = Path::new("/sys");
    let name = disk_name(identity)?.to_string();
    let mut notes = vec![];
    let mi = fs::read_to_string("/proc/self/mountinfo")?;
    let mounts = mounts_on_disk(sys, &parse_mountinfo(&mi), &name, &resolve_dev_name);
    if !mounts.is_empty() {
        if !unmount {
            return Err(DeviceError::Permission(format!(
                "{} has mounted filesystems ({}); unmount them or allow BootForge to unmount",
                identity.path,
                mounts
                    .iter()
                    .map(|m| m.mountpoint.as_str())
                    .collect::<Vec<_>>()
                    .join(", ")
            )));
        }
        let done = unmount_all(&mounts)?;
        notes.push(format!("unmounted: {}", done.join(", ")));
    }
    let dev = open_block_device(sys, identity)?;
    notes.push("opened exclusively (O_EXCL)".into());
    Ok(OpenedTarget {
        device: Box::new(dev),
        notes,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::symlink;

    fn w(p: PathBuf, s: &str) {
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        fs::write(p, s).unwrap();
    }

    /// Fake sysfs: sda (system SATA disk, sda1 mounted at /), sdb (USB stick
    /// with usb ids + serial), nvme0n1, loop0, dm-0 (LVM on sda2).
    fn fake_sys() -> (tempdir::Dir, PathBuf) {
        let d = tempdir::Dir::new();
        let sys = d.path().to_path_buf();
        let dev = sys.join("devices");
        let blk = sys.join("block");
        let cls = sys.join("class/block");
        fs::create_dir_all(&blk).unwrap();
        fs::create_dir_all(&cls).unwrap();

        let sda = dev.join("pci0/ata1/host0/target0:0:0/0:0:0:0/block/sda");
        w(sda.join("size"), "1000000\n");
        w(sda.join("removable"), "0\n");
        w(sda.join("queue/logical_block_size"), "512\n");
        w(sda.join("device/vendor"), "ATA     \n");
        w(sda.join("device/model"), "Samsung SSD\n");
        w(sda.join("device/serial"), "SATA123\n");
        w(sda.join("sda1/partition"), "1\n");
        w(sda.join("sda2/partition"), "2\n");
        symlink(&sda, blk.join("sda")).unwrap();
        symlink(sda.join("sda1"), cls.join("sda1")).unwrap();
        symlink(sda.join("sda2"), cls.join("sda2")).unwrap();
        symlink(&sda, cls.join("sda")).unwrap();

        let usb = dev.join("pci0/usb1/1-2");
        w(usb.join("idVendor"), "0781\n");
        w(usb.join("idProduct"), "5581\n");
        w(usb.join("serial"), "USBSER1\n");
        let sdb = usb.join("1-2:1.0/host4/target4:0:0/4:0:0:0/block/sdb");
        w(sdb.join("size"), "15628288\n");
        w(sdb.join("removable"), "1\n");
        w(sdb.join("queue/logical_block_size"), "512\n");
        w(sdb.join("device/vendor"), "SanDisk \n");
        w(sdb.join("device/model"), "Ultra\n");
        w(sdb.join("sdb1/partition"), "1\n");
        symlink(&sdb, blk.join("sdb")).unwrap();
        symlink(&sdb, cls.join("sdb")).unwrap();
        symlink(sdb.join("sdb1"), cls.join("sdb1")).unwrap();

        let nv = dev.join("pci0/nvme/nvme0/nvme0n1");
        w(nv.join("size"), "2000000\n");
        w(nv.join("removable"), "0\n");
        w(nv.join("device/model"), "WD Black\n");
        w(nv.join("device/serial"), "NV1\n");
        symlink(&nv, blk.join("nvme0n1")).unwrap();
        symlink(&nv, cls.join("nvme0n1")).unwrap();

        let lp = dev.join("virtual/block/loop0");
        w(lp.join("size"), "100\n");
        symlink(&lp, blk.join("loop0")).unwrap();

        let dm = dev.join("virtual/block/dm-0");
        w(dm.join("size"), "5000\n");
        fs::create_dir_all(dm.join("slaves")).unwrap();
        symlink(sda.join("sda2"), dm.join("slaves/sda2")).unwrap();
        symlink(&dm, cls.join("dm-0")).unwrap();
        (d, sys)
    }

    mod tempdir {
        use std::path::{Path, PathBuf};
        pub struct Dir(PathBuf);
        impl Dir {
            pub fn new() -> Self {
                let p = std::env::temp_dir().join(format!(
                    "bf-sys-{}-{:?}",
                    std::process::id(),
                    std::thread::current().id()
                ));
                let p = PathBuf::from(p.to_string_lossy().replace(['(', ')'], ""));
                let _ = std::fs::remove_dir_all(&p);
                std::fs::create_dir_all(&p).unwrap();
                Dir(p)
            }
            pub fn path(&self) -> &Path {
                &self.0
            }
        }
        impl Drop for Dir {
            fn drop(&mut self) {
                let _ = std::fs::remove_dir_all(&self.0);
            }
        }
    }

    #[test]
    fn mountinfo_parsing_and_octal_escapes() {
        let mi = "22 1 8:1 / / rw,relatime shared:1 - ext4 /dev/sda1 rw\n\
                  40 22 8:17 / /media/my\\040usb rw - vfat /dev/sdb1 rw\n\
                  garbage line\n";
        let m = parse_mountinfo(mi);
        assert_eq!(m.len(), 2);
        assert_eq!(
            m[0],
            MountEntry {
                mountpoint: "/".into(),
                source: "/dev/sda1".into(),
                fstype: "ext4".into()
            }
        );
        assert_eq!(m[1].mountpoint, "/media/my usb");
    }

    #[test]
    fn enumeration_marks_system_disk_and_reads_identity() {
        let (_d, sys) = fake_sys();
        let mi = "22 1 8:1 / / rw - ext4 /dev/mapper/vg-root rw\n40 22 8:17 / /media/usb rw - vfat /dev/sdb1 rw\n";
        let resolve = |s: &str| match s {
            "/dev/mapper/vg-root" => Some("dm-0".to_string()),
            "/dev/sdb1" => Some("sdb1".to_string()),
            _ => None,
        };
        let ids = enumerate_in(&sys, mi, &resolve).unwrap();
        let names: Vec<_> = ids.iter().map(|i| i.path.as_str()).collect();
        assert_eq!(
            names,
            ["/dev/nvme0n1", "/dev/sda", "/dev/sdb"],
            "loop/dm are skipped"
        );
        let sda = ids.iter().find(|i| i.path == "/dev/sda").unwrap();
        assert!(
            sda.is_system,
            "root on LVM over sda2 must flag sda as system"
        );
        assert_eq!(sda.connection, ConnectionType::Sata);
        assert!(!sda.removable);
        let sdb = ids.iter().find(|i| i.path == "/dev/sdb").unwrap();
        assert!(!sdb.is_system);
        assert_eq!(sdb.connection, ConnectionType::Usb);
        assert!(sdb.removable);
        assert_eq!(sdb.vendor, "SanDisk");
        assert_eq!(sdb.model, "Ultra");
        assert_eq!(sdb.serial.as_deref(), Some("USBSER1"));
        assert_eq!(
            (sdb.vendor_id, sdb.product_id),
            (Some(0x0781), Some(0x5581))
        );
        assert_eq!(sdb.capacity_bytes, 15_628_288 * 512);
        let nv = ids.iter().find(|i| i.path == "/dev/nvme0n1").unwrap();
        assert_eq!(nv.connection, ConnectionType::Nvme);
        assert!(!nv.is_system);
    }

    #[test]
    fn mounted_partitions_of_target_are_found() {
        let (_d, sys) = fake_sys();
        let mi =
            "40 22 8:17 / /media/usb rw - vfat /dev/sdb1 rw\n22 1 8:1 / / rw - ext4 /dev/sda1 rw\n";
        let resolve = |s: &str| Some(s.trim_start_matches("/dev/").to_string());
        let ms = mounts_on_disk(&sys, &parse_mountinfo(mi), "sdb", &resolve);
        assert_eq!(ms.len(), 1);
        assert_eq!(ms[0].mountpoint, "/media/usb");
        assert!(mounts_on_disk(&sys, &parse_mountinfo(mi), "nvme0n1", &resolve).is_empty());
    }

    #[test]
    fn path_validation() {
        let mut id = identity_for(&fake_sys().1, "sdb", &HashSet::new()).unwrap();
        for bad in [
            "/etc/passwd",
            "/dev/",
            "/dev/../etc/x",
            "/dev/disk/by-id/x",
            "sdb",
        ] {
            id.path = bad.into();
            assert!(disk_name(&id).is_err(), "{bad}");
        }
        id.path = "/dev/sdb".into();
        assert_eq!(disk_name(&id).unwrap(), "sdb");
    }

    #[test]
    fn real_enumeration_never_panics_and_flags_root_disk() {
        let ids = enumerate().unwrap();
        let mi = parse_mountinfo(&fs::read_to_string("/proc/self/mountinfo").unwrap());
        let root = mi.iter().find(|m| m.mountpoint == "/").unwrap();
        if let Some(n) = resolve_dev_name(&root.source) {
            for d in base_disks(Path::new("/sys"), &n, 8) {
                if let Some(id) = ids.iter().find(|i| i.path == format!("/dev/{d}")) {
                    assert!(id.is_system, "{} hosts / and must be flagged", id.path);
                }
            }
        }
    }
}
