//! Software BOT/SCSI *target* for protocol tests with fault injection.
//! Compiled only for tests or with the `mock` feature; it is a test double
//! and is never reachable from production code paths.

use crate::bot::{Cbw, Csw, CswStatus, CBW_LEN};
use crate::scsi::*;
use crate::transport::{BulkTransport, TransportError};

#[derive(Default, Clone)]
pub struct Faults {
    pub unit_attention_on_first_command: bool,
    pub not_ready_count: u32,
    pub stall_csw_once: bool,
    pub bad_csw_tag_once: bool,
    pub phase_error_once: bool,
    pub stall_read_data_once: bool,
    pub disconnect_after_commands: Option<u32>,
    pub hang_on_write_lba: Option<u64>,
    pub no_sync_cache: bool,
    pub no_mode_sense: bool,
    pub force_capacity16: bool,
    pub report_block_size: Option<u32>,
    pub device_type: u8,
}

pub struct MockBotTarget {
    pub storage: Vec<u8>,
    pub block_size: u32,
    pub write_protected: bool,
    pub faults: Faults,
    pub reset_count: u32,
    pub opcodes: Vec<u8>,
    ua_pending: bool,
    halted_in: bool,
    halted_out: bool,
    hung: bool,
    disconnected: bool,
    sense: [u8; 18],
    in_data: Vec<u8>,
    csw: Option<[u8; 13]>,
    pending: Option<(Cbw, Vec<u8>)>,
    cmd_count: u32,
}

fn be32(b: &[u8]) -> u32 {
    u32::from_be_bytes(b[..4].try_into().unwrap())
}
fn be64(b: &[u8]) -> u64 {
    u64::from_be_bytes(b[..8].try_into().unwrap())
}

impl MockBotTarget {
    pub fn new(capacity: usize, block_size: u32) -> Self {
        Self {
            storage: vec![0; capacity],
            block_size,
            write_protected: false,
            ua_pending: false,
            faults: Faults::default(),
            reset_count: 0,
            opcodes: vec![],
            halted_in: false,
            halted_out: false,
            hung: false,
            disconnected: false,
            sense: [0; 18],
            in_data: vec![],
            csw: None,
            pending: None,
            cmd_count: 0,
        }
    }

    pub fn with_faults(mut self, f: Faults) -> Self {
        self.ua_pending = f.unit_attention_on_first_command;
        self.faults = f;
        self
    }

    fn set_sense(&mut self, key: u8, asc: u8, ascq: u8) {
        self.sense = [0; 18];
        self.sense[0] = 0x70;
        self.sense[2] = key;
        self.sense[7] = 10;
        self.sense[12] = asc;
        self.sense[13] = ascq;
    }

    fn finish(&mut self, cbw: &Cbw, failed: bool, residue: u32) {
        let mut tag = cbw.tag;
        if self.faults.bad_csw_tag_once {
            self.faults.bad_csw_tag_once = false;
            tag ^= 0xFFFF;
        }
        let status = if self.faults.phase_error_once {
            self.faults.phase_error_once = false;
            CswStatus::PhaseError
        } else if failed {
            CswStatus::Failed
        } else {
            CswStatus::Passed
        };
        self.csw = Some(
            Csw {
                tag,
                residue,
                status,
            }
            .to_bytes(),
        );
    }

    fn range(&self, cdb: &[u8]) -> Option<(u64, u64)> {
        let (lba, n) = match cdb[0] {
            OP_READ_10 | OP_WRITE_10 => (
                be32(&cdb[2..]) as u64,
                u16::from_be_bytes([cdb[7], cdb[8]]) as u64,
            ),
            _ => (be64(&cdb[2..]), be32(&cdb[10..]) as u64),
        };
        let bs = self.block_size as u64;
        if (lba + n) * bs <= self.storage.len() as u64 {
            Some((lba * bs, n * bs))
        } else {
            None
        }
    }

    fn execute(&mut self, cbw: Cbw, out: Vec<u8>) {
        let op = cbw.cdb[0];
        self.opcodes.push(op);
        let data_len = cbw.data_len;
        if self.ua_pending && op != OP_INQUIRY && op != OP_REQUEST_SENSE {
            self.ua_pending = false;
            self.set_sense(6, 0x29, 0);
            return self.finish(&cbw, true, if cbw.dir_in { data_len } else { 0 });
        }
        let reported_bs = self.faults.report_block_size.unwrap_or(self.block_size);
        let blocks = (self.storage.len() as u64) / self.block_size as u64;
        match op {
            OP_TEST_UNIT_READY => {
                if self.faults.not_ready_count > 0 {
                    self.faults.not_ready_count -= 1;
                    self.set_sense(2, 0x04, 0x01);
                    return self.finish(&cbw, true, 0);
                }
                self.finish(&cbw, false, 0)
            }
            OP_INQUIRY => {
                let mut d = vec![b' '; 36];
                d[0] = self.faults.device_type;
                d[1] = 0x80;
                d[2] = 6;
                d[3] = 2;
                d[4] = 31;
                d[8..12].copy_from_slice(b"ACME");
                d[16..25].copy_from_slice(b"MockStick");
                d[32..36].copy_from_slice(b"1.00");
                d.truncate(data_len as usize);
                self.in_data = d;
                self.finish(&cbw, false, data_len - self.in_data.len() as u32)
            }
            OP_MODE_SENSE_6 => {
                if self.faults.no_mode_sense {
                    // A real device stalls bulk-IN when it rejects a command that expected data.
                    self.halted_in = true;
                    self.set_sense(5, 0x20, 0);
                    return self.finish(&cbw, true, data_len);
                }
                let mut d = vec![3u8, 0, if self.write_protected { 0x80 } else { 0 }, 0];
                d.truncate(data_len as usize);
                self.in_data = d;
                self.finish(&cbw, false, data_len - self.in_data.len() as u32)
            }
            OP_READ_CAPACITY_10 => {
                let last = if self.faults.force_capacity16 {
                    u32::MAX
                } else {
                    (blocks - 1) as u32
                };
                let mut d = last.to_be_bytes().to_vec();
                d.extend_from_slice(&reported_bs.to_be_bytes());
                self.in_data = d;
                self.finish(&cbw, false, 0)
            }
            OP_SERVICE_ACTION_IN_16 => {
                let mut d = vec![0u8; 32];
                d[0..8].copy_from_slice(&(blocks - 1).to_be_bytes());
                d[8..12].copy_from_slice(&reported_bs.to_be_bytes());
                self.in_data = d;
                self.finish(&cbw, false, 0)
            }
            OP_READ_10 | OP_READ_16 => match self.range(&cbw.cdb) {
                None => {
                    self.set_sense(5, 0x21, 0);
                    self.finish(&cbw, true, data_len)
                }
                Some((off, n)) => {
                    if self.faults.stall_read_data_once {
                        self.faults.stall_read_data_once = false;
                        self.halted_in = true;
                        self.set_sense(3, 0x11, 0);
                        return self.finish(&cbw, true, data_len);
                    }
                    self.in_data = self.storage[off as usize..(off + n) as usize].to_vec();
                    self.finish(&cbw, false, 0)
                }
            },
            OP_WRITE_10 | OP_WRITE_16 => {
                if self.write_protected {
                    self.set_sense(7, 0x27, 0);
                    return self.finish(&cbw, true, 0);
                }
                let lba = if op == OP_WRITE_10 {
                    be32(&cbw.cdb[2..]) as u64
                } else {
                    be64(&cbw.cdb[2..])
                };
                if self.faults.hang_on_write_lba == Some(lba) {
                    self.hung = true;
                    return;
                }
                match self.range(&cbw.cdb) {
                    None => {
                        self.set_sense(5, 0x21, 0);
                        self.finish(&cbw, true, 0)
                    }
                    Some((off, n)) => {
                        debug_assert_eq!(n as usize, out.len());
                        self.storage[off as usize..(off + n) as usize].copy_from_slice(&out);
                        self.finish(&cbw, false, 0)
                    }
                }
            }
            OP_SYNC_CACHE_10 => {
                if self.faults.no_sync_cache {
                    self.set_sense(5, 0x20, 0);
                    return self.finish(&cbw, true, 0);
                }
                self.finish(&cbw, false, 0)
            }
            OP_REQUEST_SENSE => {
                let n = (data_len as usize).min(18);
                self.in_data = self.sense[..n].to_vec();
                self.sense = [0; 18];
                self.finish(&cbw, false, data_len - n as u32)
            }
            _ => {
                self.set_sense(5, 0x20, 0);
                self.finish(&cbw, true, if cbw.dir_in { data_len } else { 0 })
            }
        }
    }
}

impl BulkTransport for MockBotTarget {
    fn bulk_out(&mut self, data: &[u8], _t: u32) -> Result<usize, TransportError> {
        if self.disconnected {
            return Err(TransportError::Disconnected);
        }
        if self.halted_out {
            return Err(TransportError::Stall);
        }
        if let Some((cbw, mut buf)) = self.pending.take() {
            buf.extend_from_slice(data);
            if buf.len() >= cbw.data_len as usize {
                self.execute(cbw, buf);
            } else {
                self.pending = Some((cbw, buf));
            }
            return Ok(data.len());
        }
        if data.len() != CBW_LEN {
            self.halted_out = true;
            return Err(TransportError::Stall);
        }
        let cbw = match Cbw::parse(data) {
            Ok(c) => c,
            Err(_) => {
                self.halted_out = true;
                return Err(TransportError::Stall);
            }
        };
        if let Some(n) = self.faults.disconnect_after_commands {
            if self.cmd_count >= n {
                self.disconnected = true;
                return Err(TransportError::Disconnected);
            }
        }
        self.cmd_count += 1;
        if cbw.data_len > 0 && !cbw.dir_in {
            self.pending = Some((cbw, Vec::new()));
        } else {
            self.execute(cbw, Vec::new());
        }
        Ok(data.len())
    }

    fn bulk_in(&mut self, buf: &mut [u8], _t: u32) -> Result<usize, TransportError> {
        if self.disconnected {
            return Err(TransportError::Disconnected);
        }
        if self.hung {
            return Err(TransportError::Timeout);
        }
        if self.halted_in {
            return Err(TransportError::Stall);
        }
        if !self.in_data.is_empty() {
            let n = buf.len().min(self.in_data.len());
            buf[..n].copy_from_slice(&self.in_data[..n]);
            self.in_data.clear();
            return Ok(n);
        }
        if let Some(c) = self.csw {
            if self.faults.stall_csw_once {
                self.faults.stall_csw_once = false;
                self.halted_in = true;
                return Err(TransportError::Stall);
            }
            buf[..13].copy_from_slice(&c);
            self.csw = None;
            return Ok(13);
        }
        Err(TransportError::Timeout)
    }

    fn clear_halt(&mut self, endpoint_in: bool) -> Result<(), TransportError> {
        if self.disconnected {
            return Err(TransportError::Disconnected);
        }
        if endpoint_in {
            self.halted_in = false;
        } else {
            self.halted_out = false;
        }
        Ok(())
    }

    fn bot_reset(&mut self) -> Result<(), TransportError> {
        if self.disconnected {
            return Err(TransportError::Disconnected);
        }
        self.reset_count += 1;
        self.pending = None;
        self.csw = None;
        self.in_data.clear();
        self.hung = false;
        self.halted_in = false;
        self.halted_out = false;
        Ok(())
    }
}
