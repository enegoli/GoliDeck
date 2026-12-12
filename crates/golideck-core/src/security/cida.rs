//! Bounds-checked parser for Win32 `CFSTR_SHELLIDLIST` (`CIDA`) payloads received
//! during OLE drag-and-drop.
//!
//! Ensures every `ITEMIDLIST` chain terminates with a 2-byte zero `mkid.cb` inside
//! the buffer before raw pointers are passed to `ILCombine` / `SHGetNameFromIDList`.

/// Maximum number of items accepted from a single drag-and-drop CIDA payload.
pub const MAX_CIDA_ITEMS: usize = 1024;
/// Maximum number of SHITEMID links walked per ITEMIDLIST to prevent cycles/DoS.
const MAX_IDLIST_LINKS: usize = 256;

/// Validated byte offsets into a `CIDA` buffer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ValidatedCida {
    pub parent_offset: usize,
    pub item_offsets: Vec<usize>,
}

/// Verifies that an `ITEMIDLIST` starting at `offset` within `bytes` is completely
/// bounded inside `bytes` and ends with a 2-byte zero terminator (`cb == 0`).
pub fn is_valid_idlist(bytes: &[u8], offset: usize) -> bool {
    let mut pos = offset;
    for _ in 0..MAX_IDLIST_LINKS {
        if pos.checked_add(2).is_none_or(|end| end > bytes.len()) {
            return false;
        }
        let cb = u16::from_le_bytes([bytes[pos], bytes[pos + 1]]) as usize;
        if cb == 0 {
            return true;
        }
        // Each SHITEMID must be at least 2 bytes (its own cb field) and stay in bounds.
        if cb < 2 {
            return false;
        }
        let Some(next) = pos.checked_add(cb) else {
            return false;
        };
        if next > bytes.len() {
            return false;
        }
        pos = next;
    }
    false
}

/// Validates a raw `CIDA` buffer and returns the verified parent and child offsets.
pub fn parse_cida(bytes: &[u8]) -> Option<ValidatedCida> {
    if bytes.len() < 8 {
        return None;
    }
    let read_u32 = |off: usize| -> Option<usize> {
        let end = off.checked_add(4)?;
        if end > bytes.len() {
            return None;
        }
        Some(u32::from_le_bytes([
            bytes[off],
            bytes[off + 1],
            bytes[off + 2],
            bytes[off + 3],
        ]) as usize)
    };

    let count = read_u32(0)?;
    if count == 0 || count > MAX_CIDA_ITEMS {
        return None;
    }
    // Header layout: cidl (u32) + (count + 1) offsets (u32 each).
    let header_bytes = count.checked_add(2)?.checked_mul(4)?;
    if header_bytes > bytes.len() {
        return None;
    }

    let parent_offset = read_u32(4)?;
    if parent_offset < header_bytes || !is_valid_idlist(bytes, parent_offset) {
        return None;
    }

    let mut item_offsets = Vec::with_capacity(count);
    for i in 0..count {
        let off = read_u32(8 + i * 4)?;
        if off < header_bytes || !is_valid_idlist(bytes, off) {
            return None;
        }
        item_offsets.push(off);
    }

    Some(ValidatedCida {
        parent_offset,
        item_offsets,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_well_formed_cida() {
        // cidl = 1, parent at 12 (2-byte null idlist), item 0 at 14 (4-byte item + 2-byte null)
        let mut buf = Vec::new();
        buf.extend_from_slice(&1u32.to_le_bytes()); // cidl
        buf.extend_from_slice(&12u32.to_le_bytes()); // parent_off
        buf.extend_from_slice(&14u32.to_le_bytes()); // item[0]
        // parent: cb=0
        buf.extend_from_slice(&0u16.to_le_bytes());
        // item[0]: cb=4, payload=[1,2], cb=0
        buf.extend_from_slice(&4u16.to_le_bytes());
        buf.extend_from_slice(&[1, 2]);
        buf.extend_from_slice(&0u16.to_le_bytes());

        let parsed = parse_cida(&buf).expect("valid CIDA");
        assert_eq!(parsed.parent_offset, 12);
        assert_eq!(parsed.item_offsets, vec![14]);
    }

    #[test]
    fn rejects_unterminated_and_truncated_idlists() {
        // Unterminated item: cb=4 points past buffer end
        let mut buf = Vec::new();
        buf.extend_from_slice(&1u32.to_le_bytes());
        buf.extend_from_slice(&12u32.to_le_bytes());
        buf.extend_from_slice(&14u32.to_le_bytes());
        buf.extend_from_slice(&0u16.to_le_bytes()); // parent
        buf.extend_from_slice(&100u16.to_le_bytes()); // OOB cb
        assert!(parse_cida(&buf).is_none());

        // Missing null terminator after valid item
        let mut buf2 = Vec::new();
        buf2.extend_from_slice(&1u32.to_le_bytes());
        buf2.extend_from_slice(&12u32.to_le_bytes());
        buf2.extend_from_slice(&14u32.to_le_bytes());
        buf2.extend_from_slice(&0u16.to_le_bytes());
        buf2.extend_from_slice(&4u16.to_le_bytes());
        buf2.extend_from_slice(&[1, 2]);
        assert!(parse_cida(&buf2).is_none());

        // cb = 1 (invalid smaller than header)
        let mut buf3 = Vec::new();
        buf3.extend_from_slice(&1u32.to_le_bytes());
        buf3.extend_from_slice(&12u32.to_le_bytes());
        buf3.extend_from_slice(&14u32.to_le_bytes());
        buf3.extend_from_slice(&0u16.to_le_bytes());
        buf3.extend_from_slice(&1u16.to_le_bytes());
        buf3.extend_from_slice(&0u16.to_le_bytes());
        assert!(parse_cida(&buf3).is_none());

        // Huge cidl overflow
        let mut buf4 = Vec::new();
        buf4.extend_from_slice(&u32::MAX.to_le_bytes());
        buf4.extend_from_slice(&0u32.to_le_bytes());
        assert!(parse_cida(&buf4).is_none());
    }
}
