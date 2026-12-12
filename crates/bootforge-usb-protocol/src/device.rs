//! BOT command engine with error recovery, and `ScsiBlockDevice`, which
//! exposes a USB mass-storage LUN as a `BlockDevice`.

use crate::bot::{Cbw, Csw, CswStatus, CBW_LEN, CSW_LEN};
use crate::scsi::{self, InquiryData, Sense};
use crate::transport::{BulkTransport, TransportError};
use bootforge_core::device::check_access;
use bootforge_core::{BlockDevice, ConnectionType, DeviceError, DeviceIdentity};
use std::time::Duration;

#[derive(Debug, Clone)]
pub struct BotConfig {
    pub cbw_timeout_ms: u32,
    pub data_timeout_ms: u32,
    pub csw_timeout_ms: u32,
    /// Retries for transient UNIT ATTENTION / NOT READY (becoming ready).
    pub max_retries: u32,
    pub retry_delay: Duration,
    /// Extra attempts for an I/O command after a transfer timeout (READ/WRITE
    /// are idempotent, so repeating them is safe after reset recovery).
    pub timeout_retries: u32,
    /// Upper bound for the data stage of one SCSI command.
    pub max_transfer_bytes: usize,
}
impl Default for BotConfig {
    fn default() -> Self {
        Self {
            cbw_timeout_ms: 5_000,
            data_timeout_ms: 30_000,
            csw_timeout_ms: 10_000,
            max_retries: 6,
            retry_delay: Duration::from_millis(500),
            timeout_retries: 1,
            max_transfer_bytes: 1 << 20,
        }
    }
}

/// Identity facts known to the USB host layer (not obtainable via SCSI).
#[derive(Debug, Clone, Default)]
pub struct UsbInfo {
    pub path: String,
    pub vendor_id: u16,
    pub product_id: u16,
    pub serial: Option<String>,
}

enum Dir<'a> {
    None,
    In(&'a mut [u8]),
    Out(&'a [u8]),
}
impl Dir<'_> {
    fn reborrow(&mut self) -> Dir<'_> {
        match self {
            Dir::None => Dir::None,
            Dir::In(b) => Dir::In(b),
            Dir::Out(b) => Dir::Out(b),
        }
    }
}

struct Outcome {
    status: CswStatus,
    transferred: usize,
}

struct Session<T> {
    t: T,
    cfg: BotConfig,
    tag: u32,
    dead: bool,
    log: Vec<String>,
}

const LOG_CAP: usize = 2000;

impl<T: BulkTransport> Session<T> {
    fn log(&mut self, s: impl Into<String>) {
        if self.log.len() < LOG_CAP {
            self.log.push(s.into());
        }
    }

    /// BOT reset recovery: class reset, then clear both bulk halts.
    fn reset_recovery(&mut self) {
        self.log("BOT reset recovery");
        if let Err(TransportError::Disconnected) = self.t.bot_reset() {
            self.dead = true;
        }
        for ep_in in [true, false] {
            if let Err(TransportError::Disconnected) = self.t.clear_halt(ep_in) {
                self.dead = true;
            }
        }
    }

    fn fail(&mut self, e: TransportError, stage: &str) -> DeviceError {
        self.log(format!("transport failure in {stage}: {e}"));
        match e {
            TransportError::Disconnected => {
                self.dead = true;
                DeviceError::Disconnected
            }
            TransportError::Timeout => {
                self.reset_recovery();
                DeviceError::Timeout(format!("{stage} stage"))
            }
            TransportError::Stall => {
                self.reset_recovery();
                DeviceError::Protocol(format!("unexpected stall in {stage} stage"))
            }
            TransportError::Other(s) => DeviceError::Protocol(format!("{stage}: {s}")),
        }
    }

    fn clear(&mut self, ep_in: bool, stage: &str) -> Result<(), DeviceError> {
        self.t.clear_halt(ep_in).map_err(|e| self.fail(e, stage))
    }

    fn read_csw(&mut self) -> Result<Vec<u8>, DeviceError> {
        let mut buf = [0u8; CSW_LEN];
        for attempt in 0..2 {
            match self.t.bulk_in(&mut buf, self.cfg.csw_timeout_ms) {
                Ok(n) => return Ok(buf[..n.min(CSW_LEN)].to_vec()),
                // Spec 6.7.2: on a stalled CSW, clear the halt and try once more.
                Err(TransportError::Stall) if attempt == 0 => {
                    self.clear(true, "CSW stall clear")?
                }
                Err(e) => return Err(self.fail(e, "CSW")),
            }
        }
        unreachable!()
    }

    fn command(&mut self, cdb: &[u8], mut dir: Dir<'_>) -> Result<Outcome, DeviceError> {
        if self.dead {
            return Err(DeviceError::Disconnected);
        }
        self.tag = self.tag.wrapping_add(1);
        let tag = self.tag;
        let (data_len, dir_in) = match &dir {
            Dir::None => (0usize, false),
            Dir::In(b) => (b.len(), true),
            Dir::Out(b) => (b.len(), false),
        };
        let cbw = Cbw {
            tag,
            data_len: data_len as u32,
            dir_in,
            lun: 0,
            cdb: cdb.to_vec(),
        }
        .to_bytes()
        .map_err(|e| DeviceError::Invalid(e.to_string()))?;

        match self.t.bulk_out(&cbw, self.cfg.cbw_timeout_ms) {
            Ok(n) if n == CBW_LEN => {}
            Ok(n) => {
                self.reset_recovery();
                return Err(DeviceError::Protocol(format!(
                    "short CBW transfer ({n} bytes)"
                )));
            }
            Err(e) => return Err(self.fail(e, "CBW")),
        }

        let mut transferred = 0usize;
        match dir.reborrow() {
            Dir::None => {}
            Dir::In(buf) => match self.t.bulk_in(buf, self.cfg.data_timeout_ms) {
                Ok(n) => transferred = n,
                Err(TransportError::Stall) => self.clear(true, "data-in stall clear")?,
                Err(e) => return Err(self.fail(e, "data-in")),
            },
            Dir::Out(data) => match self.t.bulk_out(data, self.cfg.data_timeout_ms) {
                Ok(n) => transferred = n,
                Err(TransportError::Stall) => self.clear(false, "data-out stall clear")?,
                Err(e) => return Err(self.fail(e, "data-out")),
            },
        }

        let raw = self.read_csw()?;
        let csw = match Csw::parse(&raw, tag, data_len as u32) {
            Ok(c) => c,
            Err(e) => {
                self.log(format!("invalid CSW: {e}"));
                self.reset_recovery();
                return Err(DeviceError::Protocol(format!("invalid CSW: {e}")));
            }
        };
        match csw.status {
            CswStatus::PhaseError => {
                self.reset_recovery();
                Err(DeviceError::Protocol(
                    "device reported a BOT phase error".into(),
                ))
            }
            CswStatus::Failed => Ok(Outcome {
                status: CswStatus::Failed,
                transferred,
            }),
            CswStatus::Passed => {
                match dir {
                    Dir::In(_) if transferred as u32 + csw.residue != data_len as u32 => {
                        return Err(DeviceError::Protocol(format!(
                            "data-in length {transferred} inconsistent with residue {}",
                            csw.residue
                        )));
                    }
                    Dir::Out(_) if transferred != data_len || csw.residue != 0 => {
                        return Err(DeviceError::Protocol(format!(
                            "device accepted {transferred} of {data_len} bytes (residue {})",
                            csw.residue
                        )));
                    }
                    _ => {}
                }
                Ok(Outcome {
                    status: CswStatus::Passed,
                    transferred,
                })
            }
        }
    }

    fn fetch_sense(&mut self) -> Result<Sense, DeviceError> {
        let mut buf = [0u8; scsi::SENSE_LEN as usize];
        let out = self.command(&scsi::request_sense(), Dir::In(&mut buf))?;
        if out.status != CswStatus::Passed {
            self.reset_recovery();
            return Err(DeviceError::Protocol("REQUEST SENSE failed".into()));
        }
        Sense::parse(&buf[..out.transferred.min(buf.len())])
            .ok_or_else(|| DeviceError::Protocol("unparseable sense data".into()))
    }

    /// Run one SCSI command with sense handling and bounded retries.
    fn run(&mut self, cdb: &[u8], mut dir: Dir<'_>) -> Result<usize, DeviceError> {
        let mut sense_retries = 0;
        let mut timeout_retries = 0;
        loop {
            let out = match self.command(cdb, dir.reborrow()) {
                Ok(o) => o,
                Err(DeviceError::Timeout(s))
                    if timeout_retries < self.cfg.timeout_retries && !self.dead =>
                {
                    timeout_retries += 1;
                    self.log(format!(
                        "retrying opcode {:#04x} after timeout ({s})",
                        cdb[0]
                    ));
                    continue;
                }
                Err(e) => return Err(e),
            };
            if out.status == CswStatus::Passed {
                return Ok(out.transferred);
            }
            let sense = self.fetch_sense()?;
            self.log(format!(
                "opcode {:#04x} CHECK CONDITION: {:?}",
                cdb[0], sense
            ));
            if sense_retries < self.cfg.max_retries
                && (sense.is_unit_attention() || sense.is_becoming_ready())
            {
                sense_retries += 1;
                std::thread::sleep(self.cfg.retry_delay);
                continue;
            }
            return Err(sense.into_error());
        }
    }
}

/// A USB mass-storage logical unit presented as a `BlockDevice`.
pub struct ScsiBlockDevice<T: BulkTransport> {
    s: Session<T>,
    blocks: u64,
    block_size: u32,
    max_blocks_per_cmd: u64,
    use16: bool,
    sync_supported: bool,
    write_protected: Option<bool>,
    inquiry: InquiryData,
    identity: DeviceIdentity,
}

const VALID_BLOCK_SIZES: [u32; 4] = [512, 1024, 2048, 4096];

impl<T: BulkTransport> ScsiBlockDevice<T> {
    pub fn open(transport: T, info: UsbInfo, cfg: BotConfig) -> Result<Self, DeviceError> {
        let mut s = Session {
            t: transport,
            cfg,
            tag: 0x4254_0000,
            dead: false,
            log: vec![],
        };
        match s.t.get_max_lun() {
            Ok(0) => {}
            Ok(n) => s.log(format!(
                "device reports {} LUNs; using LUN 0 only",
                n as u32 + 1
            )),
            Err(e) => s.log(format!(
                "GET MAX LUN not available ({e}); assuming a single LUN"
            )),
        }

        let mut inq = [0u8; scsi::INQUIRY_LEN as usize];
        let n = s.run(&scsi::inquiry(), Dir::In(&mut inq))?;
        let inquiry = InquiryData::parse(&inq[..n]).ok_or_else(|| {
            DeviceError::Protocol("INQUIRY response shorter than 36 bytes".into())
        })?;
        if inquiry.peripheral_qualifier != 0 {
            return Err(DeviceError::Invalid(
                "logical unit not connected (peripheral qualifier != 0)".into(),
            ));
        }
        if inquiry.device_type != 0 {
            return Err(DeviceError::Invalid(format!(
                "not a direct-access block device (SCSI peripheral type {:#04x})",
                inquiry.device_type
            )));
        }

        s.run(&scsi::test_unit_ready(), Dir::None)?;

        // Write-protect state is advisory: a drive that does not implement MODE SENSE simply
        // reports "unknown" (never assumed writable); a disconnect is still an error.
        let mut ms = [0u8; 4];
        let write_protected = match s.run(&scsi::mode_sense_6(), Dir::In(&mut ms)) {
            Ok(n) => scsi::parse_mode_sense_6_write_protect(&ms[..n.min(4)]),
            Err(DeviceError::Disconnected) => return Err(DeviceError::Disconnected),
            Err(e) => {
                s.log(format!(
                    "MODE SENSE(6) unavailable ({e}); write-protect state unknown"
                ));
                None
            }
        };

        let mut cap10 = [0u8; 8];
        let n = s.run(&scsi::read_capacity_10(), Dir::In(&mut cap10))?;
        let (last10, bs10) = scsi::parse_read_capacity_10(&cap10[..n])
            .ok_or_else(|| DeviceError::Protocol("short READ CAPACITY(10) response".into()))?;
        let (last_lba, block_size, use16) = if last10 == u32::MAX {
            let mut cap16 = [0u8; 32];
            let n = s.run(&scsi::read_capacity_16(), Dir::In(&mut cap16))?;
            let (l, b) = scsi::parse_read_capacity_16(&cap16[..n])
                .ok_or_else(|| DeviceError::Protocol("short READ CAPACITY(16) response".into()))?;
            (l, b, true)
        } else {
            (last10 as u64, bs10, false)
        };
        if !VALID_BLOCK_SIZES.contains(&block_size) {
            return Err(DeviceError::Invalid(format!(
                "unsupported logical block size {block_size}"
            )));
        }
        let blocks = last_lba
            .checked_add(1)
            .ok_or_else(|| DeviceError::Invalid("capacity overflow".into()))?;
        let capacity = blocks
            .checked_mul(block_size as u64)
            .ok_or_else(|| DeviceError::Invalid("capacity overflow".into()))?;
        let per_cmd_cap = if use16 { u32::MAX as u64 } else { 0xFFFF };
        let max_blocks_per_cmd =
            ((s.cfg.max_transfer_bytes / block_size as usize) as u64).clamp(1, per_cmd_cap);

        let identity = DeviceIdentity {
            path: info.path,
            vendor: inquiry.vendor.clone(),
            model: inquiry.product.clone(),
            serial: info.serial,
            vendor_id: Some(info.vendor_id),
            product_id: Some(info.product_id),
            capacity_bytes: capacity,
            logical_block_size: block_size,
            connection: ConnectionType::Usb,
            // Reached only through the USB host stack of an external port, so
            // it can never be the phone's internal storage.
            removable: true,
            is_system: false,
        };
        s.log(format!(
            "opened {} {} rev {}: {} blocks x {} B ({} bytes), RMB={}, CDB={}",
            inquiry.vendor,
            inquiry.product,
            inquiry.revision,
            blocks,
            block_size,
            capacity,
            inquiry.removable,
            if use16 { "16" } else { "10" }
        ));
        Ok(Self {
            s,
            blocks,
            block_size,
            max_blocks_per_cmd,
            use16,
            sync_supported: true,
            write_protected,
            inquiry,
            identity,
        })
    }

    pub fn inquiry(&self) -> &InquiryData {
        &self.inquiry
    }
    /// `Some(true)` if the drive reports itself write-protected, `Some(false)` if it reports
    /// writable, `None` if it could not be determined.
    pub fn write_protected(&self) -> Option<bool> {
        self.write_protected
    }
    pub fn supports_sync_cache(&self) -> bool {
        self.sync_supported
    }
    /// Drain the diagnostic log collected so far.
    pub fn take_log(&mut self) -> Vec<String> {
        std::mem::take(&mut self.s.log)
    }
    pub fn is_disconnected(&self) -> bool {
        self.s.dead
    }
    pub fn into_transport(self) -> T {
        self.s.t
    }
    pub fn transport(&self) -> &T {
        &self.s.t
    }
    /// Mutable transport access for fault injection in tests.
    #[cfg(any(test, feature = "mock"))]
    pub fn transport_mut(&mut self) -> &mut T {
        &mut self.s.t
    }

    /// Validate alignment and bounds *before* any command is sent.
    fn rw(&mut self, lba: u64, len: usize) -> Result<(), DeviceError> {
        if self.s.dead {
            return Err(DeviceError::Disconnected);
        }
        check_access(
            lba,
            len,
            self.block_size,
            self.blocks * self.block_size as u64,
        )?;
        Ok(())
    }

    fn cdb(&self, write: bool, lba: u64, blocks: u32) -> Vec<u8> {
        match (self.use16, write) {
            (false, false) => scsi::read_10(lba as u32, blocks as u16),
            (false, true) => scsi::write_10(lba as u32, blocks as u16),
            (true, false) => scsi::read_16(lba, blocks),
            (true, true) => scsi::write_16(lba, blocks),
        }
    }
}

impl<T: BulkTransport> BlockDevice for ScsiBlockDevice<T> {
    fn capacity_bytes(&self) -> Result<u64, DeviceError> {
        Ok(self.blocks * self.block_size as u64)
    }
    fn logical_block_size(&self) -> Result<u32, DeviceError> {
        Ok(self.block_size)
    }

    fn read_blocks(&mut self, lba: u64, buffer: &mut [u8]) -> Result<usize, DeviceError> {
        self.rw(lba, buffer.len())?;
        let bs = self.block_size as usize;
        let max = self.max_blocks_per_cmd as usize * bs;
        let mut done = 0usize;
        while done < buffer.len() {
            let n = (buffer.len() - done).min(max);
            let cdb = self.cdb(false, lba + (done / bs) as u64, (n / bs) as u32);
            let got = self.s.run(&cdb, Dir::In(&mut buffer[done..done + n]))?;
            if got != n {
                return Err(DeviceError::Protocol(format!(
                    "short read: {got} of {n} bytes"
                )));
            }
            done += n;
        }
        Ok(done)
    }

    fn write_blocks(&mut self, lba: u64, data: &[u8]) -> Result<usize, DeviceError> {
        self.rw(lba, data.len())?;
        let bs = self.block_size as usize;
        let max = self.max_blocks_per_cmd as usize * bs;
        let mut done = 0usize;
        while done < data.len() {
            let n = (data.len() - done).min(max);
            let cdb = self.cdb(true, lba + (done / bs) as u64, (n / bs) as u32);
            self.s.run(&cdb, Dir::Out(&data[done..done + n]))?;
            done += n;
        }
        Ok(done)
    }

    fn flush(&mut self) -> Result<(), DeviceError> {
        if self.s.dead {
            return Err(DeviceError::Disconnected);
        }
        if !self.sync_supported {
            return Ok(());
        }
        match self.s.run(&scsi::synchronize_cache_10(), Dir::None) {
            Ok(_) => Ok(()),
            Err(DeviceError::Invalid(m)) => {
                // Device does not implement SYNCHRONIZE CACHE; WRITE(10) data is
                // then considered committed on completion. Recorded in the log.
                self.sync_supported = false;
                self.s.log(format!(
                    "SYNCHRONIZE CACHE not supported ({m}); continuing without it"
                ));
                Ok(())
            }
            Err(e) => Err(e),
        }
    }

    fn device_identity(&self) -> DeviceIdentity {
        self.identity.clone()
    }
}
