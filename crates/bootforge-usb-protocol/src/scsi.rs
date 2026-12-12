//! SCSI command descriptor blocks and response parsing (SPC/SBC subset).

use bootforge_core::DeviceError;

pub const OP_TEST_UNIT_READY: u8 = 0x00;
pub const OP_REQUEST_SENSE: u8 = 0x03;
pub const OP_INQUIRY: u8 = 0x12;
pub const OP_MODE_SENSE_6: u8 = 0x1A;
pub const OP_READ_CAPACITY_10: u8 = 0x25;
pub const OP_READ_10: u8 = 0x28;
pub const OP_WRITE_10: u8 = 0x2A;
pub const OP_SYNC_CACHE_10: u8 = 0x35;
pub const OP_READ_16: u8 = 0x88;
pub const OP_WRITE_16: u8 = 0x8A;
pub const OP_SERVICE_ACTION_IN_16: u8 = 0x9E;
pub const SA_READ_CAPACITY_16: u8 = 0x10;

pub const INQUIRY_LEN: u8 = 36;
pub const SENSE_LEN: u8 = 18;

pub fn test_unit_ready() -> Vec<u8> {
    vec![OP_TEST_UNIT_READY, 0, 0, 0, 0, 0]
}
pub fn request_sense() -> Vec<u8> {
    vec![OP_REQUEST_SENSE, 0, 0, 0, SENSE_LEN, 0]
}
pub fn inquiry() -> Vec<u8> {
    vec![OP_INQUIRY, 0, 0, 0, INQUIRY_LEN, 0]
}
/// MODE SENSE(6), all pages, header only (4 bytes): used to read the write-protect bit.
pub fn mode_sense_6() -> Vec<u8> {
    vec![OP_MODE_SENSE_6, 0x08, 0x3F, 0, 4, 0]
}

/// Parses the 4-byte MODE SENSE(6) header. `Some(true)` = the device reports write-protected
/// (WP bit of the device-specific parameter). `None` when the response is too short.
pub fn parse_mode_sense_6_write_protect(b: &[u8]) -> Option<bool> {
    if b.len() < 4 {
        return None;
    }
    Some(b[2] & 0x80 != 0)
}

pub fn read_capacity_10() -> Vec<u8> {
    vec![OP_READ_CAPACITY_10, 0, 0, 0, 0, 0, 0, 0, 0, 0]
}
pub fn read_capacity_16() -> Vec<u8> {
    let mut c = vec![0u8; 16];
    c[0] = OP_SERVICE_ACTION_IN_16;
    c[1] = SA_READ_CAPACITY_16;
    c[10..14].copy_from_slice(&32u32.to_be_bytes());
    c
}
pub fn read_10(lba: u32, blocks: u16) -> Vec<u8> {
    rw10(OP_READ_10, lba, blocks)
}
pub fn write_10(lba: u32, blocks: u16) -> Vec<u8> {
    rw10(OP_WRITE_10, lba, blocks)
}
fn rw10(op: u8, lba: u32, blocks: u16) -> Vec<u8> {
    let mut c = vec![0u8; 10];
    c[0] = op;
    c[2..6].copy_from_slice(&lba.to_be_bytes());
    c[7..9].copy_from_slice(&blocks.to_be_bytes());
    c
}
pub fn read_16(lba: u64, blocks: u32) -> Vec<u8> {
    rw16(OP_READ_16, lba, blocks)
}
pub fn write_16(lba: u64, blocks: u32) -> Vec<u8> {
    rw16(OP_WRITE_16, lba, blocks)
}
fn rw16(op: u8, lba: u64, blocks: u32) -> Vec<u8> {
    let mut c = vec![0u8; 16];
    c[0] = op;
    c[2..10].copy_from_slice(&lba.to_be_bytes());
    c[10..14].copy_from_slice(&blocks.to_be_bytes());
    c
}
/// SYNCHRONIZE CACHE(10) over the whole medium (LBA 0, 0 blocks = to end).
pub fn synchronize_cache_10() -> Vec<u8> {
    let mut c = vec![0u8; 10];
    c[0] = OP_SYNC_CACHE_10;
    c
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SenseKey {
    NoSense,
    Recovered,
    NotReady,
    MediumError,
    HardwareError,
    IllegalRequest,
    UnitAttention,
    DataProtect,
    BlankCheck,
    Aborted,
    Other(u8),
}
impl SenseKey {
    pub fn from_nibble(n: u8) -> Self {
        match n & 0x0F {
            0 => Self::NoSense,
            1 => Self::Recovered,
            2 => Self::NotReady,
            3 => Self::MediumError,
            4 => Self::HardwareError,
            5 => Self::IllegalRequest,
            6 => Self::UnitAttention,
            7 => Self::DataProtect,
            8 => Self::BlankCheck,
            0xB => Self::Aborted,
            o => Self::Other(o),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Sense {
    pub key: SenseKey,
    pub asc: u8,
    pub ascq: u8,
}

impl Sense {
    /// Parse fixed (0x70/0x71) or descriptor (0x72/0x73) format sense data.
    pub fn parse(b: &[u8]) -> Option<Sense> {
        let code = *b.first()? & 0x7F;
        match code {
            0x70 | 0x71 if b.len() >= 14 => Some(Sense {
                key: SenseKey::from_nibble(b[2]),
                asc: b[12],
                ascq: b[13],
            }),
            0x72 | 0x73 if b.len() >= 4 => Some(Sense {
                key: SenseKey::from_nibble(b[1]),
                asc: b[2],
                ascq: b[3],
            }),
            _ => None,
        }
    }

    /// Transient "becoming ready" (NOT READY, ASC 04h ASCQ 01h/..).
    pub fn is_becoming_ready(&self) -> bool {
        self.key == SenseKey::NotReady && self.asc == 0x04
    }
    pub fn is_no_medium(&self) -> bool {
        self.key == SenseKey::NotReady && self.asc == 0x3A
    }
    pub fn is_unit_attention(&self) -> bool {
        self.key == SenseKey::UnitAttention
    }
    pub fn is_invalid_opcode(&self) -> bool {
        self.key == SenseKey::IllegalRequest && self.asc == 0x20
    }

    pub fn into_error(self) -> DeviceError {
        let d = format!(
            "SCSI sense {:?} ASC {:02x} ASCQ {:02x}",
            self.key, self.asc, self.ascq
        );
        match self.key {
            SenseKey::DataProtect => DeviceError::WriteProtected,
            SenseKey::NotReady if self.is_no_medium() => {
                DeviceError::Media(format!("no medium present ({d})"))
            }
            SenseKey::NotReady
            | SenseKey::MediumError
            | SenseKey::HardwareError
            | SenseKey::BlankCheck => DeviceError::Media(d),
            SenseKey::IllegalRequest => DeviceError::Invalid(d),
            _ => DeviceError::Media(d),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InquiryData {
    pub peripheral_qualifier: u8,
    pub device_type: u8,
    pub removable: bool,
    pub vendor: String,
    pub product: String,
    pub revision: String,
}

impl InquiryData {
    pub fn parse(b: &[u8]) -> Option<Self> {
        if b.len() < 36 {
            return None;
        }
        let t = |s: &[u8]| String::from_utf8_lossy(s).trim().replace(['\0'], "");
        Some(Self {
            peripheral_qualifier: b[0] >> 5,
            device_type: b[0] & 0x1F,
            removable: b[1] & 0x80 != 0,
            vendor: t(&b[8..16]),
            product: t(&b[16..32]),
            revision: t(&b[32..36]),
        })
    }
}

/// Returns (last_lba, block_len).
pub fn parse_read_capacity_10(b: &[u8]) -> Option<(u32, u32)> {
    if b.len() < 8 {
        return None;
    }
    Some((
        u32::from_be_bytes(b[0..4].try_into().ok()?),
        u32::from_be_bytes(b[4..8].try_into().ok()?),
    ))
}
pub fn parse_read_capacity_16(b: &[u8]) -> Option<(u64, u32)> {
    if b.len() < 12 {
        return None;
    }
    Some((
        u64::from_be_bytes(b[0..8].try_into().ok()?),
        u32::from_be_bytes(b[8..12].try_into().ok()?),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cdb_layouts() {
        assert_eq!(test_unit_ready(), [0, 0, 0, 0, 0, 0]);
        assert_eq!(inquiry(), [0x12, 0, 0, 0, 36, 0]);
        assert_eq!(request_sense(), [0x03, 0, 0, 0, 18, 0]);
        assert_eq!(read_capacity_10(), [0x25, 0, 0, 0, 0, 0, 0, 0, 0, 0]);
        assert_eq!(
            read_10(0x0102_0304, 0x0506),
            [0x28, 0, 1, 2, 3, 4, 0, 5, 6, 0]
        );
        assert_eq!(
            write_10(0x0102_0304, 0x0506),
            [0x2A, 0, 1, 2, 3, 4, 0, 5, 6, 0]
        );
        assert_eq!(synchronize_cache_10(), [0x35, 0, 0, 0, 0, 0, 0, 0, 0, 0]);
        let r = read_16(0x0102_0304_0506_0708, 0x090A_0B0C);
        assert_eq!(r[0], 0x88);
        assert_eq!(&r[2..10], &[1, 2, 3, 4, 5, 6, 7, 8]);
        assert_eq!(&r[10..14], &[9, 10, 11, 12]);
        assert_eq!(write_16(1, 2)[0], 0x8A);
        let c = read_capacity_16();
        assert_eq!((c[0], c[1], &c[10..14]), (0x9E, 0x10, &[0, 0, 0, 32][..]));
        assert_eq!(c.len(), 16);
    }

    #[test]
    fn sense_fixed_and_descriptor() {
        let mut f = [0u8; 18];
        f[0] = 0x70;
        f[2] = 0x06;
        f[12] = 0x29;
        let s = Sense::parse(&f).unwrap();
        assert!(s.is_unit_attention());
        assert_eq!((s.asc, s.ascq), (0x29, 0));
        let d = [0x72, 0x02, 0x04, 0x01, 0, 0, 0, 0];
        let s = Sense::parse(&d).unwrap();
        assert!(s.is_becoming_ready());
        assert!(Sense::parse(&[0x70, 0, 0]).is_none());
        assert!(Sense::parse(&[0x55; 18]).is_none());
        assert!(Sense::parse(&[]).is_none());
    }

    #[test]
    fn sense_to_error_mapping() {
        let mk = |key, asc| Sense { key, asc, ascq: 0 };
        assert!(matches!(
            mk(SenseKey::DataProtect, 0x27).into_error(),
            DeviceError::WriteProtected
        ));
        assert!(matches!(
            mk(SenseKey::MediumError, 0x11).into_error(),
            DeviceError::Media(_)
        ));
        assert!(matches!(
            mk(SenseKey::IllegalRequest, 0x24).into_error(),
            DeviceError::Invalid(_)
        ));
        match mk(SenseKey::NotReady, 0x3A).into_error() {
            DeviceError::Media(m) => assert!(m.contains("no medium")),
            e => panic!("{e:?}"),
        }
    }

    #[test]
    fn inquiry_and_capacity_parse() {
        let mut b = [b' '; 36];
        b[0] = 0x00;
        b[1] = 0x80;
        b[8..12].copy_from_slice(b"ACME");
        b[16..21].copy_from_slice(b"Stick");
        let i = InquiryData::parse(&b).unwrap();
        assert_eq!(
            (
                i.device_type,
                i.removable,
                i.vendor.as_str(),
                i.product.as_str()
            ),
            (0, true, "ACME", "Stick")
        );
        assert!(InquiryData::parse(&b[..35]).is_none());
        assert_eq!(
            parse_read_capacity_10(&[0, 0, 0x0F, 0xFF, 0, 0, 2, 0]),
            Some((0x0FFF, 512))
        );
        assert_eq!(parse_read_capacity_10(&[0; 7]), None);
        let mut c = [0u8; 32];
        c[0..8].copy_from_slice(&0x1_0000_0000u64.to_be_bytes());
        c[8..12].copy_from_slice(&4096u32.to_be_bytes());
        assert_eq!(parse_read_capacity_16(&c), Some((0x1_0000_0000, 4096)));
    }
}
