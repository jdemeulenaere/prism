//! The records' section of a built library, read from the file without loading it (D14 of
//! `rust-packages`): Mach-O's segment commands and ELF's section headers, 64-bit and
//! little-endian, the only forms the host targets produce.

use prism_object::foreign::{ELF_SECTION, MACHO_SECTION};

const MACHO_MAGIC_64: u32 = 0xFEED_FACF;
const LC_SEGMENT_64: u32 = 0x19;
const ELF_MAGIC: [u8; 4] = [0x7F, b'E', b'L', b'F'];

/// The bytes of the records' section of the library `file`, or `None` when it has none.
pub fn records_section(file: &[u8]) -> Result<Option<&[u8]>, String> {
    if file.len() >= 4 && read_u32(file, 0)? == MACHO_MAGIC_64 {
        return macho_section(file);
    }
    if file.len() >= 4 && file[..4] == ELF_MAGIC {
        return elf_section(file);
    }
    Err("not a 64-bit Mach-O or ELF library".to_string())
}

fn read_u16(file: &[u8], at: usize) -> Result<u16, String> {
    let end = at.checked_add(2).ok_or_else(truncated)?;
    let bytes = file.get(at..end).ok_or_else(truncated)?;
    Ok(u16::from_le_bytes([bytes[0], bytes[1]]))
}

fn read_u32(file: &[u8], at: usize) -> Result<u32, String> {
    let end = at.checked_add(4).ok_or_else(truncated)?;
    let bytes = file.get(at..end).ok_or_else(truncated)?;
    Ok(u32::from_le_bytes(bytes.try_into().expect("four bytes")))
}

fn read_u64(file: &[u8], at: usize) -> Result<u64, String> {
    let end = at.checked_add(8).ok_or_else(truncated)?;
    let bytes = file.get(at..end).ok_or_else(truncated)?;
    Ok(u64::from_le_bytes(bytes.try_into().expect("eight bytes")))
}

fn truncated() -> String {
    "the library file ends early".to_string()
}

fn malformed(what: &str) -> String {
    format!("a {} is malformed", what)
}

/// A fixed-size name field: its bytes up to the first zero.
fn name(field: &[u8]) -> &[u8] {
    let end = field
        .iter()
        .position(|byte| *byte == 0)
        .unwrap_or(field.len());
    &field[..end]
}

/// The bytes `offset..offset + size` of the file.
fn range(file: &[u8], offset: u64, size: u64) -> Result<&[u8], String> {
    let start = usize::try_from(offset).map_err(|_| truncated())?;
    let end = start
        .checked_add(usize::try_from(size).map_err(|_| truncated())?)
        .ok_or_else(truncated)?;
    file.get(start..end).ok_or_else(truncated)
}

/// Mach-O: the header (32 bytes), then `ncmds` load commands; a `LC_SEGMENT_64` command (72
/// bytes) is followed by its `nsects` sections of 80 bytes: `sectname[16]`, `segname[16]`,
/// `addr`, `size`, `offset` (u32), ...
fn macho_section(file: &[u8]) -> Result<Option<&[u8]>, String> {
    let commands = read_u32(file, 16)? as usize;
    let mut at = 32usize;
    for _ in 0..commands {
        let command = read_u32(file, at)?;
        let size_offset = at.checked_add(4).ok_or_else(truncated)?;
        let size = read_u32(file, size_offset)? as usize;
        if size < 8 {
            return Err(malformed("Mach-O load command"));
        }
        let next = at.checked_add(size).ok_or_else(truncated)?;
        if next > file.len() {
            return Err(truncated());
        }
        if command == LC_SEGMENT_64 {
            if size < 72 {
                return Err(malformed("Mach-O load command"));
            }
            let nsects_offset = at.checked_add(64).ok_or_else(truncated)?;
            let sections = read_u32(file, nsects_offset)? as usize;
            let sections_bytes = sections
                .checked_mul(80)
                .and_then(|bytes| bytes.checked_add(72))
                .ok_or_else(|| malformed("Mach-O load command"))?;
            if sections_bytes > size {
                return Err(malformed("Mach-O load command"));
            }
            for index in 0..sections {
                let section = at
                    .checked_add(72)
                    .and_then(|base| {
                        index
                            .checked_mul(80)
                            .and_then(|offset| base.checked_add(offset))
                    })
                    .ok_or_else(truncated)?;
                let section_end = section.checked_add(80).ok_or_else(truncated)?;
                let header = file.get(section..section_end).ok_or_else(truncated)?;
                if name(&header[0..16]) == MACHO_SECTION.1.as_bytes()
                    && name(&header[16..32]) == MACHO_SECTION.0.as_bytes()
                {
                    let size = read_u64(file, section.checked_add(40).ok_or_else(truncated)?)?;
                    let offset = u64::from(read_u32(
                        file,
                        section.checked_add(48).ok_or_else(truncated)?,
                    )?);
                    return range(file, offset, size).map(Some);
                }
            }
        }
        at = next;
    }
    Ok(None)
}

/// ELF64: the header gives the section headers' offset (`e_shoff`, at 40), their size (at 58),
/// count (at 60) and the index of the names' section (at 62); a section header (64 bytes) has
/// its name's offset first, its file offset at 24 and its size at 32.
fn elf_section(file: &[u8]) -> Result<Option<&[u8]>, String> {
    if file.get(4) != Some(&2) || file.get(5) != Some(&1) {
        return Err("not a 64-bit little-endian ELF library".to_string());
    }
    let headers = usize::try_from(read_u64(file, 40)?).map_err(|_| truncated())?;
    let header_size = read_u16(file, 58)? as usize;
    let count = read_u16(file, 60)? as usize;
    let names_index = read_u16(file, 62)? as usize;
    if count == 0 {
        return Ok(None);
    }
    if header_size < 64 || names_index >= count {
        return Err(malformed("ELF section header table"));
    }
    let header = |index: usize| -> Result<usize, String> {
        index
            .checked_mul(header_size)
            .and_then(|offset| headers.checked_add(offset))
            .ok_or_else(truncated)
    };
    let names_header = header(names_index)?;
    let names_offset = read_u64(file, names_header.checked_add(24).ok_or_else(truncated)?)?;
    let names_size = read_u64(file, names_header.checked_add(32).ok_or_else(truncated)?)?;
    let names = range(file, names_offset, names_size)?;
    for index in 0..count {
        let entry = header(index)?;
        let name_at = read_u32(file, entry)? as usize;
        let section_name = names.get(name_at..).map(name).unwrap_or_default();
        if section_name == ELF_SECTION.as_bytes() {
            let offset = read_u64(file, entry.checked_add(24).ok_or_else(truncated)?)?;
            let size = read_u64(file, entry.checked_add(32).ok_or_else(truncated)?)?;
            return range(file, offset, size).map(Some);
        }
    }
    Ok(None)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A Mach-O file of one segment holding the records' section.
    fn macho(contents: &[u8]) -> Vec<u8> {
        let mut file = vec![0u8; 32 + 72 + 80];
        file[0..4].copy_from_slice(&MACHO_MAGIC_64.to_le_bytes());
        file[16..20].copy_from_slice(&1u32.to_le_bytes());
        file[32..36].copy_from_slice(&LC_SEGMENT_64.to_le_bytes());
        file[36..40].copy_from_slice(&(72u32 + 80).to_le_bytes());
        file[32 + 64..32 + 68].copy_from_slice(&1u32.to_le_bytes());
        let section = 32 + 72;
        file[section..section + 10].copy_from_slice(b"prism_meta");
        file[section + 16..section + 22].copy_from_slice(b"__DATA");
        file[section + 40..section + 48].copy_from_slice(&(contents.len() as u64).to_le_bytes());
        let offset = file.len() as u32;
        file[section + 48..section + 52].copy_from_slice(&offset.to_le_bytes());
        file.extend_from_slice(contents);
        file
    }

    #[test]
    fn a_macho_section_is_found() {
        let file = macho(b"PRB\x01records");
        assert_eq!(
            records_section(&file).unwrap(),
            Some(&b"PRB\x01records"[..])
        );
    }

    #[test]
    fn a_file_that_ends_early_is_an_error() {
        let file = macho(b"records");
        assert!(records_section(&file[..120]).is_err());
        assert!(records_section(b"text").is_err());
    }

    #[test]
    fn an_elf_section_is_found() {
        // Header, then the contents, the names, and three section headers: null, names, records.
        let contents = b"PRB\x01elf";
        let names = b"\0.shstrtab\0prism_meta\0";
        let mut file = vec![0u8; 64];
        file[0..4].copy_from_slice(&ELF_MAGIC);
        file[4] = 2;
        file[5] = 1;
        let contents_at = file.len() as u64;
        file.extend_from_slice(contents);
        let names_at = file.len() as u64;
        file.extend_from_slice(names);
        let headers = file.len() as u64;
        file[40..48].copy_from_slice(&headers.to_le_bytes());
        file[58..60].copy_from_slice(&64u16.to_le_bytes());
        file[60..62].copy_from_slice(&3u16.to_le_bytes());
        file[62..64].copy_from_slice(&1u16.to_le_bytes());
        let header = |file: &mut Vec<u8>, name: u32, offset: u64, size: u64| {
            let mut bytes = vec![0u8; 64];
            bytes[0..4].copy_from_slice(&name.to_le_bytes());
            bytes[24..32].copy_from_slice(&offset.to_le_bytes());
            bytes[32..40].copy_from_slice(&size.to_le_bytes());
            file.extend_from_slice(&bytes);
        };
        header(&mut file, 0, 0, 0);
        header(&mut file, 1, names_at, names.len() as u64);
        header(&mut file, 11, contents_at, contents.len() as u64);
        assert_eq!(records_section(&file).unwrap(), Some(&contents[..]));
    }

    #[test]
    fn malformed_headers_return_err_without_panicking() {
        // Mach-O LC_SEGMENT_64 whose cmdsize < 72.
        let mut short_segment = vec![0u8; 32 + 16];
        short_segment[0..4].copy_from_slice(&MACHO_MAGIC_64.to_le_bytes());
        short_segment[16..20].copy_from_slice(&1u32.to_le_bytes());
        short_segment[32..36].copy_from_slice(&LC_SEGMENT_64.to_le_bytes());
        short_segment[36..40].copy_from_slice(&16u32.to_le_bytes());
        assert!(records_section(&short_segment).is_err());

        // Mach-O LC_SEGMENT_64 whose nsects overflows.
        let mut huge_sections = macho(b"");
        huge_sections[32 + 64..32 + 68].copy_from_slice(&u32::MAX.to_le_bytes());
        assert!(records_section(&huge_sections).is_err());

        // ELF with overflowing e_shoff.
        let mut overflow_elf = vec![0u8; 64];
        overflow_elf[0..4].copy_from_slice(&ELF_MAGIC);
        overflow_elf[4] = 2;
        overflow_elf[5] = 1;
        overflow_elf[40..48].copy_from_slice(&u64::MAX.to_le_bytes());
        overflow_elf[58..60].copy_from_slice(&64u16.to_le_bytes());
        overflow_elf[60..62].copy_from_slice(&2u16.to_le_bytes());
        overflow_elf[62..64].copy_from_slice(&1u16.to_le_bytes());
        assert!(records_section(&overflow_elf).is_err());

        // ELF with out-of-range shstrndx or tiny e_shentsize.
        overflow_elf[40..48].copy_from_slice(&64u64.to_le_bytes());
        overflow_elf[62..64].copy_from_slice(&5u16.to_le_bytes());
        assert!(records_section(&overflow_elf).is_err());
        overflow_elf[62..64].copy_from_slice(&0u16.to_le_bytes());
        overflow_elf[58..60].copy_from_slice(&8u16.to_le_bytes());
        assert!(records_section(&overflow_elf).is_err());
    }
}
