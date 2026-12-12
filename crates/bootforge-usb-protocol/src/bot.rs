//! Command Block Wrapper / Command Status Wrapper encoding and validation.

use std::fmt;

pub const CBW_SIGNATURE: u32 = 0x4342_5355; // "USBC"
pub const CSW_SIGNATURE: u32 = 0x5342_5355; // "USBS"
pub const CBW_LEN: usize = 31;
pub const CSW_LEN: usize = 13;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BotError {
    BadLength(usize),
    BadSignature(u32),
    TagMismatch { expected: u32, got: u32 },
    BadStatus(u8),
    BadCdbLength(usize),
    ResidueTooLarge { residue: u32, expected: u32 },
}
impl fmt::Display for BotError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::BadLength(n) => write!(f, "wrapper has invalid length {n}"),
            Self::BadSignature(s) => write!(f, "wrapper has invalid signature {s:#010x}"),
            Self::TagMismatch { expected, got } => {
                write!(f, "CSW tag {got:#x} != CBW tag {expected:#x}")
            }
            Self::BadStatus(s) => write!(f, "CSW has reserved status {s:#04x}"),
            Self::BadCdbLength(n) => write!(f, "CDB length {n} not in 1..=16"),
            Self::ResidueTooLarge { residue, expected } => {
                write!(
                    f,
                    "CSW residue {residue} exceeds transfer length {expected}"
                )
            }
        }
    }
}
impl std::error::Error for BotError {}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Cbw {
    pub tag: u32,
    pub data_len: u32,
    pub dir_in: bool,
    pub lun: u8,
    pub cdb: Vec<u8>,
}

impl Cbw {
    pub fn to_bytes(&self) -> Result<[u8; CBW_LEN], BotError> {
        if self.cdb.is_empty() || self.cdb.len() > 16 {
            return Err(BotError::BadCdbLength(self.cdb.len()));
        }
        let mut b = [0u8; CBW_LEN];
        b[0..4].copy_from_slice(&CBW_SIGNATURE.to_le_bytes());
        b[4..8].copy_from_slice(&self.tag.to_le_bytes());
        b[8..12].copy_from_slice(&self.data_len.to_le_bytes());
        b[12] = if self.dir_in { 0x80 } else { 0x00 };
        b[13] = self.lun & 0x0F;
        b[14] = self.cdb.len() as u8;
        b[15..15 + self.cdb.len()].copy_from_slice(&self.cdb);
        Ok(b)
    }

    pub fn parse(b: &[u8]) -> Result<Self, BotError> {
        if b.len() != CBW_LEN {
            return Err(BotError::BadLength(b.len()));
        }
        let sig = u32::from_le_bytes(b[0..4].try_into().unwrap());
        if sig != CBW_SIGNATURE {
            return Err(BotError::BadSignature(sig));
        }
        let n = (b[14] & 0x1F) as usize;
        if n == 0 || n > 16 {
            return Err(BotError::BadCdbLength(n));
        }
        Ok(Self {
            tag: u32::from_le_bytes(b[4..8].try_into().unwrap()),
            data_len: u32::from_le_bytes(b[8..12].try_into().unwrap()),
            dir_in: b[12] & 0x80 != 0,
            lun: b[13] & 0x0F,
            cdb: b[15..15 + n].to_vec(),
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CswStatus {
    Passed,
    Failed,
    PhaseError,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Csw {
    pub tag: u32,
    pub residue: u32,
    pub status: CswStatus,
}

impl Csw {
    pub fn to_bytes(&self) -> [u8; CSW_LEN] {
        let mut b = [0u8; CSW_LEN];
        b[0..4].copy_from_slice(&CSW_SIGNATURE.to_le_bytes());
        b[4..8].copy_from_slice(&self.tag.to_le_bytes());
        b[8..12].copy_from_slice(&self.residue.to_le_bytes());
        b[12] = match self.status {
            CswStatus::Passed => 0,
            CswStatus::Failed => 1,
            CswStatus::PhaseError => 2,
        };
        b
    }

    /// Validate a CSW against the CBW that preceded it (BOT spec 6.3.1/6.3.2:
    /// exactly 13 bytes, valid signature, matching tag).
    pub fn parse(b: &[u8], expected_tag: u32, transfer_len: u32) -> Result<Self, BotError> {
        if b.len() != CSW_LEN {
            return Err(BotError::BadLength(b.len()));
        }
        let sig = u32::from_le_bytes(b[0..4].try_into().unwrap());
        if sig != CSW_SIGNATURE {
            return Err(BotError::BadSignature(sig));
        }
        let tag = u32::from_le_bytes(b[4..8].try_into().unwrap());
        if tag != expected_tag {
            return Err(BotError::TagMismatch {
                expected: expected_tag,
                got: tag,
            });
        }
        let residue = u32::from_le_bytes(b[8..12].try_into().unwrap());
        let status = match b[12] {
            0 => CswStatus::Passed,
            1 => CswStatus::Failed,
            2 => CswStatus::PhaseError,
            s => return Err(BotError::BadStatus(s)),
        };
        if residue > transfer_len {
            return Err(BotError::ResidueTooLarge {
                residue,
                expected: transfer_len,
            });
        }
        Ok(Self {
            tag,
            residue,
            status,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cbw_exact_layout() {
        let c = Cbw {
            tag: 0x1122_3344,
            data_len: 0x200,
            dir_in: true,
            lun: 0,
            cdb: vec![0x28, 0, 0, 0, 0, 0, 0, 0, 1, 0],
        };
        let b = c.to_bytes().unwrap();
        assert_eq!(&b[0..4], b"USBC");
        assert_eq!(&b[4..8], &[0x44, 0x33, 0x22, 0x11]);
        assert_eq!(&b[8..12], &[0x00, 0x02, 0, 0]);
        assert_eq!(b[12], 0x80);
        assert_eq!(b[13], 0);
        assert_eq!(b[14], 10);
        assert_eq!(b[15], 0x28);
        assert_eq!(b[25..31], [0; 6]);
        assert_eq!(Cbw::parse(&b).unwrap(), c);
    }

    #[test]
    fn cbw_rejects_bad_cdb_len_and_sig() {
        let mut c = Cbw {
            tag: 1,
            data_len: 0,
            dir_in: false,
            lun: 0,
            cdb: vec![],
        };
        assert!(matches!(c.to_bytes(), Err(BotError::BadCdbLength(0))));
        c.cdb = vec![0; 17];
        assert!(matches!(c.to_bytes(), Err(BotError::BadCdbLength(17))));
        c.cdb = vec![0; 6];
        let mut b = c.to_bytes().unwrap();
        b[0] = 0;
        assert!(matches!(Cbw::parse(&b), Err(BotError::BadSignature(_))));
        assert!(matches!(Cbw::parse(&b[..30]), Err(BotError::BadLength(30))));
    }

    #[test]
    fn csw_validation() {
        let ok = Csw {
            tag: 7,
            residue: 0,
            status: CswStatus::Passed,
        }
        .to_bytes();
        assert_eq!(&ok[0..4], b"USBS");
        assert_eq!(Csw::parse(&ok, 7, 512).unwrap().status, CswStatus::Passed);
        assert!(matches!(
            Csw::parse(&ok, 8, 512),
            Err(BotError::TagMismatch { .. })
        ));
        assert!(matches!(
            Csw::parse(&ok[..12], 7, 512),
            Err(BotError::BadLength(12))
        ));
        let mut bad = ok;
        bad[3] = 0;
        assert!(matches!(
            Csw::parse(&bad, 7, 512),
            Err(BotError::BadSignature(_))
        ));
        let mut bad = ok;
        bad[12] = 3;
        assert!(matches!(
            Csw::parse(&bad, 7, 512),
            Err(BotError::BadStatus(3))
        ));
        let big = Csw {
            tag: 7,
            residue: 600,
            status: CswStatus::Passed,
        }
        .to_bytes();
        assert!(matches!(
            Csw::parse(&big, 7, 512),
            Err(BotError::ResidueTooLarge { .. })
        ));
        let f = Csw {
            tag: 7,
            residue: 512,
            status: CswStatus::Failed,
        }
        .to_bytes();
        assert_eq!(Csw::parse(&f, 7, 512).unwrap().status, CswStatus::Failed);
        let p = Csw {
            tag: 7,
            residue: 0,
            status: CswStatus::PhaseError,
        }
        .to_bytes();
        assert_eq!(Csw::parse(&p, 7, 0).unwrap().status, CswStatus::PhaseError);
    }
}
