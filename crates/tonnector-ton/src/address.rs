use std::fmt;
use std::str::FromStr;

use crc::{Crc, CRC_16_XMODEM};
use serde::{Deserialize, Serialize};
use tonnector_crypto::{from_base64_flexible, from_hex_32, to_base64_url_nopad, to_hex};

use crate::{Result, TonError};

const CRC16_CCITT: Crc<u16> = Crc::<u16>::new(&CRC_16_XMODEM);

/// Compute TON's standard CRC16-CCITT (XMODEM polynomial `0x1021`, init `0x0000`).
pub fn crc16_ccitt(data: &[u8]) -> u16 {
    CRC16_CCITT.checksum(data)
}

/// Parsed TON standard address (`workchain:hash_part`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct TonAddress {
    pub workchain: i32,
    pub hash: [u8; 32],
    /// Parsed bounceable flag when decoded from a user-friendly address (`true` by default for raw).
    pub bounceable: bool,
    /// Parsed testnet-only flag when decoded from a user-friendly address.
    pub testnet_only: bool,
}

impl TonAddress {
    /// Create a new standard address from workchain and 32-byte account hash.
    pub const fn new(workchain: i32, hash: [u8; 32]) -> Self {
        Self {
            workchain,
            hash,
            bounceable: true,
            testnet_only: false,
        }
    }

    /// Parse either raw (`0:abcd...`) or user-friendly base64/base64url (`EQ...` / `UQ...` / `kQ...` / `0Q...`).
    pub fn parse(input: &str) -> Result<Self> {
        let s = input.trim();
        if s.is_empty() {
            return Err(TonError::InvalidAddress("empty address".into()));
        }
        if let Some((wc_str, hash_str)) = s.split_once(':') {
            let workchain: i32 = wc_str
                .trim()
                .parse()
                .map_err(|_| TonError::InvalidAddress(format!("invalid workchain: {wc_str}")))?;
            let hash = from_hex_32(hash_str)
                .map_err(|e| TonError::InvalidAddress(format!("invalid hash: {e}")))?;
            return Ok(Self::new(workchain, hash));
        }

        let bytes = from_base64_flexible(s)
            .map_err(|e| TonError::InvalidAddress(format!("invalid base64: {e}")))?;
        if bytes.len() != 36 {
            return Err(TonError::InvalidAddress(format!(
                "expected 36 bytes, got {}",
                bytes.len()
            )));
        }

        let expected_crc = u16::from_be_bytes([bytes[34], bytes[35]]);
        let actual_crc = crc16_ccitt(&bytes[..34]);
        if expected_crc != actual_crc {
            return Err(TonError::InvalidChecksum);
        }

        let tag = bytes[0];
        let testnet_only = (tag & 0x80) != 0;
        let base_tag = tag & 0x7f;
        let bounceable = match base_tag {
            0x11 => true,
            0x51 => false,
            _ => {
                return Err(TonError::InvalidAddress(format!(
                    "unsupported address tag: 0x{tag:02x}"
                )));
            }
        };

        let workchain = (bytes[1] as i8) as i32;
        let mut hash = [0u8; 32];
        hash.copy_from_slice(&bytes[2..34]);

        Ok(Self {
            workchain,
            hash,
            bounceable,
            testnet_only,
        })
    }

    /// Raw address format: `<workchain>:<64-hex-chars>`.
    pub fn to_raw(&self) -> String {
        format!("{}:{}", self.workchain, to_hex(&self.hash))
    }

    /// User-friendly base64url (no padding) address (`EQ...`, `UQ...`, `kQ...`, `0Q...`).
    pub fn to_friendly(&self, bounceable: bool, testnet: bool) -> String {
        let mut tag: u8 = if bounceable { 0x11 } else { 0x51 };
        if testnet {
            tag |= 0x80;
        }
        let mut buf = [0u8; 36];
        buf[0] = tag;
        buf[1] = (self.workchain as i8) as u8;
        buf[2..34].copy_from_slice(&self.hash);
        let crc = crc16_ccitt(&buf[..34]);
        buf[34] = (crc >> 8) as u8;
        buf[35] = (crc & 0xff) as u8;
        to_base64_url_nopad(&buf)
    }

    /// Convenience representation with all three canonical formats.
    pub fn formats(&self, testnet: bool) -> AddressFormats {
        AddressFormats {
            raw: self.to_raw(),
            bounceable: self.to_friendly(true, testnet),
            non_bounceable: self.to_friendly(false, testnet),
        }
    }
}

/// Readable address bundle returned by Transaction Inspector & Wallet API.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AddressFormats {
    pub raw: String,
    pub bounceable: String,
    pub non_bounceable: String,
}

impl fmt::Display for TonAddress {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.to_raw())
    }
}

impl FromStr for TonAddress {
    type Err = TonError;

    fn from_str(s: &str) -> Result<Self> {
        Self::parse(s)
    }
}

/// Convert nanotons (decimal string) to a clean TON decimal string (9 decimal places trimmed).
pub fn format_nano_to_ton(nano_str: &str) -> Result<String> {
    let trimmed = nano_str.trim();
    let value: u128 = trimmed
        .parse()
        .map_err(|_| TonError::InvalidAmount(trimmed.to_string()))?;
    let whole = value / 1_000_000_000;
    let frac = value % 1_000_000_000;
    if frac == 0 {
        Ok(whole.to_string())
    } else {
        let frac_str = format!("{frac:09}");
        let trimmed_frac = frac_str.trim_end_matches('0');
        Ok(format!("{whole}.{trimmed_frac}"))
    }
}
