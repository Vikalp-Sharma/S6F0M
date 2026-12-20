//! UF2 packing for the RP2040 ROM bootloader (family 0xE48BFF56).

use s6vm::*;

pub const UF2_MAGIC_START0: u32 = 0x0A32_4655;
pub const UF2_MAGIC_START1: u32 = 0x9E5D_5157;
pub const UF2_MAGIC_END: u32 = 0x0AB1_6F30;
pub const UF2_FLAG_FAMILY_ID: u32 = 0x0000_2000;
pub const RP2040_FAMILY_ID: u32 = 0xE48B_FF56;

/// Convert a raw flash image at `base_addr` into one contiguous UF2 stream.
pub fn to_uf2(image: &[u8], base_addr: u32) -> Vec<u8> {
    let blocks = (image.len() + 255) / 256;
    let mut out = Vec::with_capacity(blocks * 512);
    for block in 0..blocks {
        let mut payload = [0u8; 256];
        let start = block * 256;
        let end = (start + 256).min(image.len());
        if start < end {
            payload[..end - start].copy_from_slice(&image[start..end]);
        }
        let mut b = [0u8; 512];
        put(&mut b, 0, UF2_MAGIC_START0);
        put(&mut b, 4, UF2_MAGIC_START1);
        put(&mut b, 8, UF2_FLAG_FAMILY_ID);
        put(&mut b, 12, base_addr.wrapping_add(start as u32));
        put(&mut b, 16, 256);
        put(&mut b, 20, block as u32);
        put(&mut b, 24, blocks as u32);
        put(&mut b, 28, RP2040_FAMILY_ID);
        b[32..288].copy_from_slice(&payload);
        put(&mut b, 508, UF2_MAGIC_END);
        out.extend_from_slice(&b);
    }
    out
}

fn put(buf: &mut [u8; 512], at: usize, v: u32) {
    buf[at..at + 4].copy_from_slice(&v.to_le_bytes());
}

/// Embed the prebuilt S6F0M RP2040 runtime, pad to the program offset, add the
/// compiled S6F0M module, and return a UF2 file for drag-and-drop flashing.
pub fn build_uf2(runtime: &[u8], module: &[u8]) -> Result<Vec<u8>, String> {
    if runtime.is_empty() {
        return Err("RP2040 runtime image is empty; run `make runtime` first".to_string());
    }
    if runtime.len() > MAX_RUNTIME_BYTES {
        return Err(format!(
            "RP2040 runtime is {} bytes, larger than the {} byte flash slot",
            runtime.len(),
            MAX_RUNTIME_BYTES
        ));
    }
    if module.is_empty() {
        return Err("compiled module is empty".to_string());
    }
    let end = (PROGRAM_FLASH_OFFSET as usize)
        .checked_add(module.len())
        .ok_or_else(|| "module size overflow".to_string())?;
    if end > 0x20_0000 {
        return Err(format!(
            "firmware image is {end} bytes; the XIAO RP2040 flash is 2097152 bytes"
        ));
    }
    let mut image = Vec::with_capacity(end);
    image.extend_from_slice(runtime);
    image.resize(PROGRAM_FLASH_OFFSET as usize, 0);
    image.extend_from_slice(module);
    Ok(to_uf2(&image, FLASH_BASE))
}

/// Parse basic UF2 metadata, used by tests and `s6f0m probe`.
pub fn uf2_block_count(uf2: &[u8]) -> Option<u32> {
    if uf2.len() < 512 {
        return None;
    }
    if rd32(uf2, 0) != UF2_MAGIC_START0 || rd32(uf2, 4) != UF2_MAGIC_START1 || rd32(uf2, 508) != UF2_MAGIC_END {
        return None;
    }
    Some(rd32(uf2, 24))
}

fn rd32(buf: &[u8], at: usize) -> u32 {
    u32::from_le_bytes([buf[at], buf[at + 1], buf[at + 2], buf[at + 3]])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn uf2_has_expected_blocks_and_family() {
        let image = vec![0xAAu8; 300];
        let uf2 = to_uf2(&image, FLASH_BASE);
        assert_eq!(uf2.len(), 2 * 512);
        assert_eq!(uf2_block_count(&uf2), Some(2));
        assert_eq!(rd32(&uf2, 28), RP2040_FAMILY_ID);
        assert_eq!(rd32(&uf2, 12), FLASH_BASE);
        assert_eq!(rd32(&uf2, 512 + 12), FLASH_BASE + 256);
    }

    #[test]
    fn layout_places_module_at_program_offset() {
        let runtime = vec![1u8; 128];
        let module = b"S6F1test";
        let uf2 = build_uf2(&runtime, module).unwrap();
        let blocks = uf2_block_count(&uf2).unwrap() as usize;
        assert_eq!(blocks * 512, uf2.len());
        let block_at_program = PROGRAM_FLASH_OFFSET as usize / 256;
        let at = block_at_program * 512 + 32;
        assert_eq!(&uf2[at..at + 8], module);
    }
}
