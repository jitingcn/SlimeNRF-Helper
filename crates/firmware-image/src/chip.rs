use super::{Error, ErrorKind, MAX_IMAGE_SIZE, Uf2Record, u32le, uf2_records};
use std::collections::BTreeMap;

const BL_MBR_SIZE: u32 = 0x1000;
const BL_CONFIG_OFFSET: u32 = 0x9800;
const BL_CONFIG_SIZE: u32 = 0x800;
const BL_IMAGE_MAX_SIZE: u32 = 0xa000;
const BL_UICR_START: u32 = 0x1000_1000;
const BL_UICR_END: u32 = 0x1000_2000;
const BL_UICR_NRFFW0: u32 = 0x1000_1014;
const BL_UICR_NRFFW1: u32 = 0x1000_1018;
const CF2_MAGIC0: u32 = 0x1e9e_10f1;
const CF2_MAGIC1: u32 = 0x2022_7a79;
const CF2_KEY_FLASH: u32 = 204;
const CF2_KEY_RAM: u32 = 205;
const CF2_KEY_BOARD_ID: u32 = 208;
const CF2_KEY_FAMILY: u32 = 209;
const BL_RAM_START: u32 = 0x2000_8000;

/// nRF52 chip layouts supported for bootloader updater validation.
#[derive(Clone, Copy, Debug, Eq, PartialEq, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Nrf52Chip {
    /// nRF52833 with 512 KiB flash.
    Nrf52833,
    /// nRF52840 with 1 MiB flash.
    Nrf52840,
}

/// Content facts extracted from a validated Adafruit nRF52 bootloader image.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct BootloaderInfo {
    /// Target nRF52 chip layout attested by address range, UICR, and CF2.
    pub chip: Nrf52Chip,
    /// Single unambiguous `Board-ID:` string embedded in the bootloader binary.
    pub board_id: String,
    /// Optional `UF2 Bootloader ...` version string embedded in the bootloader binary.
    pub version: Option<String>,
    /// Nonzero CF2 board identifier (key 208).
    pub cf2_board_id: u32,
}

impl Nrf52Chip {
    const ALL: [Self; 2] = [Self::Nrf52833, Self::Nrf52840];

    /// Application UF2 family ID for this chip.
    pub fn application_family(self) -> u32 {
        match self {
            Self::Nrf52833 => 0x621e_937a,
            Self::Nrf52840 => 0xada5_2840,
        }
    }

    /// Total internal flash capacity in bytes.
    pub fn flash_bytes(self) -> u32 {
        match self {
            Self::Nrf52833 => 512 * 1024,
            Self::Nrf52840 => 1024 * 1024,
        }
    }

    /// Total internal RAM capacity in bytes.
    pub fn ram_bytes(self) -> u32 {
        match self {
            Self::Nrf52833 => 128 * 1024,
            Self::Nrf52840 => 256 * 1024,
        }
    }

    /// Starting flash address of the 40 KiB Adafruit nRF52 bootloader region.
    pub fn bootloader_start(self) -> u32 {
        self.flash_bytes() - 0xc000
    }

    /// Maximum size in bytes of the Adafruit nRF52 bootloader + CF2 region.
    pub fn bootloader_size(self) -> u32 {
        BL_IMAGE_MAX_SIZE
    }

    /// Starting address of the 2 KiB CF2 configuration table.
    pub fn cf2_config_start(self) -> u32 {
        self.mbr_params_page() - BL_CONFIG_SIZE
    }

    /// Starting address of the Nordic MBR parameter storage page.
    pub fn mbr_params_page(self) -> u32 {
        self.flash_bytes() - 0x2000
    }

    pub(crate) fn validate_bootloader(self, bytes: &[u8]) -> Result<(), Error> {
        let (records, metadata) = uf2_records(bytes)?;
        if metadata.family_id != Some(0xd663_823c) {
            return Err(Error::new(
                ErrorKind::Unsupported,
                "Bootloader updates require UF2 family 0xd663823c, not an application image",
            ));
        }
        let flash = self.flash_bytes();
        // Adafruit_nRF52_Bootloader b43e929, linker/nrf52833.ld and
        // linker/nrf52840.ld: a 40 KiB bootloader reservation, 2 KiB CF2
        // region, then the MBR parameter and settings pages. These are the
        // supported updater layouts, not offsets inferred from a filename.
        let boot_start = flash - 0xc000;
        let params = flash - 0x2000;
        let config = params - 0x800;
        let mut has_code = false;
        let mut has_uicr = false;
        for &(address, data) in &records {
            // ghostfat.c is_uf2_block requires 256-byte aligned payloads.
            // uf2_records rejects NOFLASH and unsupported flags rather than
            // letting comment records supply authorization metadata.
            if data.len() != 256 || !address.is_multiple_of(256) {
                return Err(Error::malformed(
                    "Bootloader UF2 requires aligned 256-byte payloads",
                ));
            }
            let end = address + data.len() as u32;
            if address == 0x1000_1000 {
                if u32le(data, 0x14) != boot_start || u32le(data, 0x18) != params {
                    return Err(Error::new(
                        ErrorKind::Unsupported,
                        format!("Bootloader UICR layout does not match {self:?}"),
                    ));
                }
                has_uicr = true;
            } else if end <= 0x1000 {
                // nosd updaters carry the MBR, which the device skips.
            } else if address >= boot_start && end <= params {
                has_code |= address < config;
            } else {
                return Err(Error::new(
                    ErrorKind::Unsupported,
                    format!(
                        "Bootloader UF2 address {address:#010x}..{end:#010x} is outside the {self:?} bootloader/MBR layout"
                    ),
                ));
            }
        }
        if !has_uicr || !has_code {
            return Err(Error::malformed(
                "Bootloader UF2 is missing its UICR or bootloader code",
            ));
        }
        self.validate_cf2(&records, config, params)
    }

    fn validate_cf2(self, records: &[Uf2Record<'_>], config: u32, end: u32) -> Result<(), Error> {
        // pinconfig.c / uf2/configkeys.h: two magic words, used and total
        // entry counts, then little-endian (key, value) pairs. Only used
        // entries must be present in the UF2; total describes the reserved
        // capacity and is deliberately larger than the emitted initializer.
        if word_at(records, config)? != 0x1e9e_10f1 || word_at(records, config + 4)? != 0x2022_7a79
        {
            return Err(Error::malformed(
                "Bootloader UF2 is missing the supported CF2 configuration header",
            ));
        }
        let used = word_at(records, config + 8)?;
        let total = word_at(records, config + 12)?;
        if used == 0 || used > total || total > (end - config - 16) / 8 {
            return Err(Error::malformed(
                "Bootloader UF2 has invalid CF2 entry counts",
            ));
        }
        let mut flash = None;
        let mut ram = None;
        let mut family = None;
        for entry in 0..used {
            let address = config + 16 + entry * 8;
            let key = word_at(records, address)?;
            let value = word_at(records, address + 4)?;
            let field = match key {
                204 => &mut flash,
                205 => &mut ram,
                209 => &mut family,
                _ => continue,
            };
            if field.replace(value).is_some() {
                return Err(Error::malformed(format!(
                    "Bootloader UF2 has duplicate CF2 chip key {key}"
                )));
            }
        }
        let expected_ram = match self {
            Self::Nrf52833 => 128 * 1024,
            Self::Nrf52840 => 256 * 1024,
        };
        if flash != Some(self.flash_bytes())
            || ram != Some(expected_ram)
            || family != Some(self.application_family())
        {
            return Err(Error::new(
                ErrorKind::Unsupported,
                format!("Bootloader UF2 CF2 chip identity does not match {self:?}"),
            ));
        }
        Ok(())
    }
}

fn word_at(records: &[Uf2Record<'_>], address: u32) -> Result<u32, Error> {
    let index = records.partition_point(|(start, _)| *start <= address);
    if let Some(&(start, data)) = index.checked_sub(1).and_then(|index| records.get(index)) {
        let offset = (address - start) as usize;
        if offset + 4 <= data.len() {
            return Ok(u32le(data, offset));
        }
    }
    Err(Error::malformed(format!(
        "Bootloader UF2 is missing CF2 data at {address:#010x}"
    )))
}

pub(crate) fn parse_bootloader_records(
    records: &[(u32, &[u8])],
    require_uicr: bool,
) -> Result<(Vec<u8>, BootloaderInfo), Error> {
    if records.is_empty() {
        return Err(Error::malformed("Bootloader image contains no data"));
    }
    let mut matched_chip: Option<Nrf52Chip> = None;
    let mut bl_records: Vec<(u32, &[u8])> = Vec::new();
    let mut uicr_bytes: BTreeMap<u32, u8> = BTreeMap::new();

    for &(address, data) in records {
        if data.is_empty() {
            continue;
        }
        let end = address
            .checked_add(u32::try_from(data.len()).map_err(|_| {
                Error::new(ErrorKind::Limit, "Bootloader firmware record too large")
            })?)
            .ok_or_else(|| Error::malformed("Bootloader firmware address overflow"))?;

        if end <= BL_MBR_SIZE {
            // nosd updaters may carry the MBR, which OTA skips after validation.
            continue;
        }
        if address >= BL_UICR_START && end <= BL_UICR_END {
            if require_uicr && address != BL_UICR_START {
                return Err(Error::new(
                    ErrorKind::Unsupported,
                    format!("Unsupported bootloader UICR record at {address:#010x}..{end:#010x}"),
                ));
            }
            for (offset, &byte) in data.iter().enumerate() {
                let pos = address + offset as u32;
                if let Some(prev) = uicr_bytes.insert(pos, byte)
                    && prev != byte
                {
                    return Err(Error::malformed(format!(
                        "Conflicting overlapping bootloader UICR byte at {pos:#010x}"
                    )));
                }
            }
            continue;
        }
        if address < MAX_IMAGE_SIZE as u32
            && let Some(chip) = Nrf52Chip::ALL
                .into_iter()
                .find(|chip| address >= chip.bootloader_start() && end <= chip.mbr_params_page())
        {
            if let Some(existing) = matched_chip
                && existing != chip
            {
                return Err(Error::new(
                    ErrorKind::Unsupported,
                    "Bootloader image spans multiple nRF52 chip layouts",
                ));
            }
            matched_chip = Some(chip);
            bl_records.push((address, data));
            continue;
        }
        return Err(Error::new(
            ErrorKind::Unsupported,
            format!(
                "Bootloader image contains unsupported flash range {address:#010x}..{end:#010x}; use a bootloader-only nosd UF2 or HEX without SoftDevice or application data"
            ),
        ));
    }

    let chip = matched_chip.ok_or_else(|| {
        Error::malformed("Bootloader image contains no nRF52840 or nRF52833 bootloader code")
    })?;
    let boot_start = chip.bootloader_start();
    let mbr_params = chip.mbr_params_page();

    for (reg_addr, expected, label) in [
        (BL_UICR_NRFFW0, boot_start, "NRFFW[0] (bootloader start)"),
        (BL_UICR_NRFFW1, mbr_params, "NRFFW[1] (MBR params)"),
    ] {
        let mut word_bytes = [0u8; 4];
        let mut present = 0usize;
        for (i, slot) in word_bytes.iter_mut().enumerate() {
            if let Some(&byte) = uicr_bytes.get(&(reg_addr + i as u32)) {
                *slot = byte;
                present += 1;
            }
        }
        if require_uicr && present != 4 {
            return Err(Error::malformed(format!(
                "Bootloader UF2 is missing UICR {label}"
            )));
        }
        if present > 0 {
            if present != 4 {
                return Err(Error::malformed(format!(
                    "Bootloader image contains a partial UICR {label} record"
                )));
            }
            let value = u32::from_le_bytes(word_bytes);
            if value != expected {
                return Err(Error::new(
                    ErrorKind::Unsupported,
                    format!(
                        "Bootloader UICR {label} mismatch for {chip:?}: {value:#010x} != {expected:#010x}"
                    ),
                ));
            }
        }
    }

    bl_records.sort_unstable_by_key(|(address, _)| *address);
    if bl_records[0].0 != boot_start {
        return Err(Error::malformed(format!(
            "Bootloader image must start at {boot_start:#010x} (got {:#010x})",
            bl_records[0].0
        )));
    }
    let mut max_end = boot_start;
    for pair in bl_records.windows(2) {
        if pair[0].0 + pair[0].1.len() as u32 > pair[1].0 {
            return Err(Error::malformed(
                "Bootloader image contains overlapping flash records",
            ));
        }
    }
    for &(address, data) in &bl_records {
        max_end = max_end.max(address + data.len() as u32);
    }
    let image_size = (max_end - boot_start) as usize;
    let min_size = (BL_CONFIG_OFFSET + 16) as usize;
    if image_size < min_size || image_size > BL_IMAGE_MAX_SIZE as usize {
        return Err(Error::malformed(format!(
            "Bootloader image size {image_size} is outside the valid {min_size}..={BL_IMAGE_MAX_SIZE} byte range"
        )));
    }

    let mut image = vec![0xffu8; image_size];
    let mut written = vec![false; image_size];
    for (address, data) in bl_records {
        let offset = (address - boot_start) as usize;
        image[offset..offset + data.len()].copy_from_slice(data);
        written[offset..offset + data.len()].fill(true);
    }

    let is_covered = |start: usize, len: usize| {
        start
            .checked_add(len)
            .is_some_and(|end| end <= written.len() && written[start..end].iter().all(|&b| b))
    };

    if !is_covered(0, 8) {
        return Err(Error::malformed(
            "Bootloader vector table (MSP/Reset_Handler) is incomplete",
        ));
    }
    let msp = u32le(&image, 0);
    let reset = u32le(&image, 4);
    let ram_end = 0x2000_0000 + chip.ram_bytes();
    if msp <= BL_RAM_START || msp > ram_end || !msp.is_multiple_of(4) || reset & 1 == 0 {
        return Err(Error::malformed(format!(
            "Invalid bootloader vector table (MSP={msp:#010x}, Reset={reset:#010x})"
        )));
    }
    let reset_pc = reset & !1;
    if reset_pc < boot_start + 8 || reset_pc > chip.cf2_config_start() - 4 {
        return Err(Error::malformed(format!(
            "Bootloader Reset_Handler {reset:#010x} is outside the bootloader code region"
        )));
    }
    let reset_offset = (reset_pc - boot_start) as usize;
    if !is_covered(reset_offset, 4)
        || u16::from_le_bytes([image[reset_offset], image[reset_offset + 1]]) == 0xffff
        || u32le(&image, reset_offset) == 0xffff_ffff
    {
        return Err(Error::malformed(
            "Bootloader Reset_Handler points to erased or missing flash",
        ));
    }

    let cf2_offset = BL_CONFIG_OFFSET as usize;
    if !is_covered(cf2_offset, 16) {
        return Err(Error::malformed(
            "Bootloader CF2 configuration header is incomplete",
        ));
    }
    if u32le(&image, cf2_offset) != CF2_MAGIC0 || u32le(&image, cf2_offset + 4) != CF2_MAGIC1 {
        return Err(Error::malformed(
            "Bootloader image is missing the supported CF2 configuration header",
        ));
    }
    let used = u32le(&image, cf2_offset + 8);
    let total = u32le(&image, cf2_offset + 12);
    let max_entries = (BL_CONFIG_SIZE - 16) / 8;
    if used == 0 || used > total || total > max_entries {
        return Err(Error::malformed(format!(
            "Bootloader image has invalid CF2 entry counts (used={used}, total={total})"
        )));
    }
    let cf2_entries_len = (used as usize) * 8;
    if cf2_offset + 16 + cf2_entries_len > image.len() {
        return Err(Error::malformed("Bootloader CF2 table is truncated"));
    }
    if !is_covered(cf2_offset + 16, cf2_entries_len) {
        return Err(Error::malformed(
            "Bootloader CF2 configuration entries contain missing bytes",
        ));
    }

    let mut flash = None;
    let mut ram = None;
    let mut cf2_board_id = None;
    let mut family = None;
    for entry in 0..used as usize {
        let entry_offset = cf2_offset + 16 + entry * 8;
        let key = u32le(&image, entry_offset);
        let value = u32le(&image, entry_offset + 4);
        let field = match key {
            CF2_KEY_FLASH => &mut flash,
            CF2_KEY_RAM => &mut ram,
            CF2_KEY_BOARD_ID => &mut cf2_board_id,
            CF2_KEY_FAMILY => &mut family,
            _ => continue,
        };
        if field.replace(value).is_some() {
            return Err(Error::malformed(format!(
                "Bootloader image has duplicate CF2 key {key}"
            )));
        }
    }
    let cf2_board_id = cf2_board_id
        .filter(|&id| id != 0 && id != 0xffff_ffff)
        .ok_or_else(|| {
            Error::malformed(
                "Bootloader CF2 configuration is missing a valid nonzero board ID (key 208)",
            )
        })?;
    if flash != Some(chip.flash_bytes())
        || ram != Some(chip.ram_bytes())
        || family != Some(chip.application_family())
    {
        return Err(Error::new(
            ErrorKind::Unsupported,
            format!("Bootloader CF2 chip identity does not match {chip:?}"),
        ));
    }

    let code_region = &image[..cf2_offset];
    let board_id = extract_board_id(code_region)?;
    let version = extract_bootloader_version(code_region);

    Ok((
        image,
        BootloaderInfo {
            chip,
            board_id,
            version,
            cf2_board_id,
        },
    ))
}

fn find_bytes(haystack: &[u8], needle: &[u8], from: usize) -> Option<usize> {
    if needle.is_empty() || from + needle.len() > haystack.len() {
        return None;
    }
    haystack[from..]
        .windows(needle.len())
        .position(|window| window == needle)
        .map(|offset| from + offset)
}

fn extract_board_id(code_region: &[u8]) -> Result<String, Error> {
    const PREFIX: &[u8] = b"Board-ID: ";
    let mut found = Vec::new();
    let mut cursor = 0;
    while let Some(idx) = find_bytes(code_region, PREFIX, cursor) {
        let start = idx + PREFIX.len();
        let mut end = start;
        while end < code_region.len() && code_region[end] != b'\r' && code_region[end] != b'\n' {
            let byte = code_region[end];
            if !(0x21..=0x7e).contains(&byte) {
                return Err(Error::malformed(
                    "Invalid non-ASCII byte in bootloader Board-ID string",
                ));
            }
            end += 1;
        }
        if end + 1 >= code_region.len()
            || code_region[end] != b'\r'
            || code_region[end + 1] != b'\n'
        {
            return Err(Error::malformed(
                "Unterminated Board-ID string in bootloader image",
            ));
        }
        let len = end - start;
        if len == 0 || len >= 64 {
            return Err(Error::malformed(
                "Invalid Board-ID length in bootloader image",
            ));
        }
        let text = std::str::from_utf8(&code_region[start..end])
            .map_err(|_| Error::malformed("Invalid UTF-8 in bootloader Board-ID"))?;
        found.push(text.to_owned());
        cursor = end + 2;
    }
    if found.len() != 1 {
        return Err(Error::malformed(format!(
            "Expected exactly 1 Board-ID in bootloader image, found {}",
            found.len()
        )));
    }
    Ok(found.pop().unwrap())
}

fn extract_bootloader_version(code_region: &[u8]) -> Option<String> {
    const PREFIX: &[u8] = b"UF2 Bootloader ";
    let idx = find_bytes(code_region, PREFIX, 0)?;
    let start = idx + PREFIX.len();
    let mut end = start;
    while end + 1 < code_region.len()
        && !(code_region[end] == b'\r' && code_region[end + 1] == b'\n')
    {
        let byte = code_region[end];
        if !(0x20..=0x7e).contains(&byte) || end - start > 64 {
            return None;
        }
        end += 1;
    }
    if end + 1 >= code_region.len() || code_region[end] != b'\r' || code_region[end + 1] != b'\n' {
        return None;
    }
    let text = std::str::from_utf8(&code_region[start..end]).ok()?.trim();
    (!text.is_empty()).then(|| text.to_owned())
}
