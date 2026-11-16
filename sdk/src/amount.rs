use alloy::primitives::{keccak256, B256, U256};

use crate::error::VaultError;

/// Parse a human decimal string (e.g. `"12.5"`) into base units for a token with `decimals` decimals.
///
/// Rejects negative numbers, non-digits, empty input, and more fractional digits than the token supports
/// (silently rounding money is never what an agent operator wants).
pub fn parse_amount(input: &str, decimals: u8) -> Result<U256, VaultError> {
    let bad = || VaultError::InvalidAmount(input.to_string());
    let s = input.trim();
    if s.is_empty() {
        return Err(bad());
    }
    let (whole, frac) = match s.split_once('.') {
        Some((w, f)) => (w, f),
        None => (s, ""),
    };
    if (whole.is_empty() && frac.is_empty())
        || !whole.chars().all(|c| c.is_ascii_digit())
        || !frac.chars().all(|c| c.is_ascii_digit())
        || frac.len() > decimals as usize
    {
        return Err(bad());
    }
    let mut digits = String::with_capacity(whole.len() + decimals as usize);
    digits.push_str(if whole.is_empty() { "0" } else { whole });
    digits.push_str(frac);
    for _ in frac.len()..decimals as usize {
        digits.push('0');
    }
    U256::from_str_radix(&digits, 10).map_err(|_| bad())
}

/// Format base units as a human decimal string with trailing zeros trimmed.
pub fn format_amount(value: U256, decimals: u8) -> String {
    let mut s = value.to_string();
    let d = decimals as usize;
    if d == 0 {
        return s;
    }
    if s.len() <= d {
        s = format!("{}{}", "0".repeat(d - s.len() + 1), s);
    }
    let (whole, frac) = s.split_at(s.len() - d);
    let frac = frac.trim_end_matches('0');
    if frac.is_empty() {
        whole.to_string()
    } else {
        format!("{whole}.{frac}")
    }
}

/// Turn a free-form reference (invoice id, order id, ...) into the contract's `bytes32 memo`.
///
/// Strings of up to 32 bytes are stored left-aligned and zero-padded, exactly like Solidity's
/// `bytes32("inv-1")`, so they are human-readable in explorers. Longer strings are hashed with keccak256.
pub fn memo_from_str(reference: &str) -> B256 {
    let bytes = reference.as_bytes();
    if bytes.len() <= 32 {
        let mut out = [0u8; 32];
        out[..bytes.len()].copy_from_slice(bytes);
        B256::from(out)
    } else {
        keccak256(bytes)
    }
}

/// Best-effort inverse of [`memo_from_str`] for short, printable memos.
pub fn memo_to_string(memo: B256) -> Option<String> {
    let bytes = memo.as_slice();
    let end = bytes.iter().position(|b| *b == 0).unwrap_or(32);
    if end == 0 || bytes[end..].iter().any(|b| *b != 0) {
        return None;
    }
    let s = std::str::from_utf8(&bytes[..end]).ok()?;
    s.chars().all(|c| !c.is_control()).then(|| s.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_whole_and_fractional() {
        assert_eq!(parse_amount("12", 6).unwrap(), U256::from(12_000_000u64));
        assert_eq!(parse_amount("12.5", 6).unwrap(), U256::from(12_500_000u64));
        assert_eq!(parse_amount("0.000001", 6).unwrap(), U256::from(1u64));
        assert_eq!(parse_amount(".5", 2).unwrap(), U256::from(50u64));
        assert_eq!(parse_amount("7", 0).unwrap(), U256::from(7u64));
    }

    #[test]
    fn rejects_bad_amounts() {
        for bad in ["", " ", ".", "-1", "1.2.3", "abc", "1e6", "0.0000001"] {
            assert!(parse_amount(bad, 6).is_err(), "{bad:?} should be rejected");
        }
        assert!(parse_amount("1.5", 0).is_err());
    }

    #[test]
    fn formats_round_trip() {
        for (s, d) in [
            ("12.5", 6u8),
            ("0.000001", 6),
            ("100", 6),
            ("0", 6),
            ("3", 0),
        ] {
            assert_eq!(format_amount(parse_amount(s, d).unwrap(), d), s);
        }
    }

    #[test]
    fn memo_matches_solidity_bytes32_for_short_strings() {
        let m = memo_from_str("inv-1");
        assert_eq!(&m.as_slice()[..5], b"inv-1");
        assert!(m.as_slice()[5..].iter().all(|b| *b == 0));
        assert_eq!(memo_to_string(m).as_deref(), Some("inv-1"));
    }

    #[test]
    fn long_memos_are_hashed() {
        let long = "x".repeat(40);
        assert_eq!(memo_from_str(&long), keccak256(long.as_bytes()));
        assert_eq!(memo_to_string(memo_from_str(&long)), None);
    }
}
