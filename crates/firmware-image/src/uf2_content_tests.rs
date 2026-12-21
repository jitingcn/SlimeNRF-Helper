use super::{
    BootloaderInfo, Nrf52Chip, Uf2ContentError, Uf2ImagePurpose, inspect_uf2,
    parse_bootloader_image, prepare_for_target, validate_uf2_content,
};
use std::{borrow::Cow, fmt::Write as _};

fn set_word(bytes: &mut [u8], offset: usize, value: u32) {
    bytes[offset..offset + 4].copy_from_slice(&value.to_le_bytes());
}

fn block(address: u32, number: u32, count: u32, family: u32) -> Vec<u8> {
    let mut bytes = vec![0; 512];
    for (offset, value) in [
        (0, 0x0a324655),
        (4, 0x9e5d5157),
        (8, 0x2000),
        (12, address),
        (16, 256),
        (20, number),
        (24, count),
        (28, family),
        (508, 0x0ab16f30),
    ] {
        set_word(&mut bytes, offset, value);
    }
    bytes
}

fn updater(chip: Nrf52Chip) -> Vec<u8> {
    let (flash, ram, family) = match chip {
        Nrf52Chip::Nrf52833 => (0x80000, 0x20000, 0x621e937a),
        Nrf52Chip::Nrf52840 => (0x100000, 0x40000, 0xada52840),
    };
    let mut bytes = block(flash - 0xc000, 0, 3, 0xd663823c);
    bytes.extend(block(flash - 0x2800, 1, 3, 0xd663823c));
    bytes.extend(block(0x10001000, 2, 3, 0xd663823c));
    for (index, value) in [
        0x1e9e10f1, 0x20227a79, 5, 100, 204, flash, 205, ram, 208, 0x12097693, 209, family, 210,
        0x20,
    ]
    .into_iter()
    .enumerate()
    {
        set_word(&mut bytes, 512 + 32 + index * 4, value);
    }
    set_word(&mut bytes, 1024 + 32 + 0x14, flash - 0xc000);
    set_word(&mut bytes, 1024 + 32 + 0x18, flash - 0x2000);
    bytes
}

#[test]
fn bootloader_content_is_chip_specific_and_reports_both_families() {
    for (chip, other, family) in [
        (Nrf52Chip::Nrf52833, Nrf52Chip::Nrf52840, 0x621e937a),
        (Nrf52Chip::Nrf52840, Nrf52Chip::Nrf52833, 0xada52840),
    ] {
        let bytes = updater(chip);
        let purpose = Uf2ImagePurpose::Bootloader(chip);
        let facts = validate_uf2_content(&bytes, purpose).unwrap();
        assert_eq!(facts.actual_family_id, 0xd663823c);
        assert_eq!(facts.expected_application_family_id, family);
        assert!(validate_uf2_content(&bytes, Uf2ImagePurpose::Application).is_err());
        assert!(validate_uf2_content(&bytes, Uf2ImagePurpose::Bootloader(other)).is_err());
        let mut application = bytes.clone();
        for block in application.as_chunks_mut::<512>().0 {
            set_word(block, 28, family);
        }
        assert!(validate_uf2_content(&application, purpose).is_err());
    }
}

#[test]
fn updater_rejects_conflicting_missing_or_unflashed_chip_metadata() {
    let purpose = Uf2ImagePurpose::Bootloader(Nrf52Chip::Nrf52840);
    let baseline = updater(Nrf52Chip::Nrf52840);
    for (offset, value) in [
        (512 + 32, 0),                   // no CF2 magic
        (512 + 32 + 8, 0),               // no used entries
        (512 + 32 + 12, u32::MAX),       // unbounded capacity
        (512 + 32 + 8, 32),              // used entries absent from UF2
        (512 + 32 + 5 * 4, 0x80000),     // wrong flash capacity
        (512 + 32 + 7 * 4, 0x20000),     // wrong RAM capacity
        (512 + 32 + 11 * 4, 0x621e937a), // wrong application family
        (512 + 32 + 10 * 4, 204),        // duplicate flash, missing family
        (512 + 8, 0x2001),               // NOFLASH cannot attest CF2
        (1024 + 32 + 0x14, 0x74000),     // wrong UICR boot address
        (1024 + 32 + 0x18, 0x7e000),     // wrong MBR parameter page
        (1024 + 12, 0x10001100),         // unsupported UICR record
        (12, 0x100000),                  // payload exceeds chip capacity
        (12, 0x1000),                    // application/SoftDevice region
    ] {
        let mut malformed = baseline.clone();
        set_word(&mut malformed, offset, value);
        assert!(
            validate_uf2_content(&malformed, purpose).is_err(),
            "offset {offset}, value {value:#x}"
        );
    }
    let mut comment_code = baseline;
    set_word(&mut comment_code, 8, 0x2001);
    assert!(validate_uf2_content(&comment_code, purpose).is_err());
}

#[test]
fn application_families_capacity_and_structural_only_inspection_are_distinct() {
    for (family, limit) in [
        (0xada52840, 1024 * 1024),
        (0x621e937a, 512 * 1024),
        (0x1b57745f, 512 * 1024),
    ] {
        let valid = block(limit - 256, 0, 1, family);
        let facts = validate_uf2_content(&valid, Uf2ImagePurpose::Application).unwrap();
        assert_eq!(facts.actual_family_id, family);
        assert_eq!(facts.expected_application_family_id, family);
        let excessive = block(limit, 0, 1, family);
        assert!(matches!(
            validate_uf2_content(&excessive, Uf2ImagePurpose::Application),
            Err(Uf2ContentError::FlashCapacityExceeded { address, family_id })
                if address == limit && family_id == family
        ));
        let uicr = block(0x10001000, 0, 1, family);
        assert!(validate_uf2_content(&uicr, Uf2ImagePurpose::Application).is_ok());
    }
    let current = block(0x1000, 0, 1, 0x12345678);
    assert_eq!(inspect_uf2(&current).unwrap().family_id, Some(0x12345678));
    assert!(validate_uf2_content(&current, Uf2ImagePurpose::Application).is_err());
    let mut untagged = block(0x1000, 0, 1, 0xada52840);
    set_word(&mut untagged, 8, 0);
    assert_eq!(inspect_uf2(&untagged).unwrap().family_id, None);
    assert!(validate_uf2_content(&untagged, Uf2ImagePurpose::Application).is_err());
}

fn hex_line(offset: u16, kind: u8, data: &[u8]) -> String {
    let count = u8::try_from(data.len()).unwrap();
    let mut record = format!(":{count:02X}{offset:04X}{kind:02X}");
    let [high, low] = offset.to_be_bytes();
    let mut sum = count
        .wrapping_add(high)
        .wrapping_add(low)
        .wrapping_add(kind);
    for &byte in data {
        write!(record, "{byte:02X}").unwrap();
        sum = sum.wrapping_add(byte);
    }
    writeln!(record, "{:02X}", sum.wrapping_neg()).unwrap();
    record
}

fn full_bootloader_payload(chip: Nrf52Chip, board_id: &str, version: Option<&str>) -> Vec<u8> {
    let mut data = vec![0xffu8; 0x9900];
    let boot_start = chip.bootloader_start();
    set_word(&mut data, 0, 0x2000_0000 + chip.ram_bytes());
    set_word(&mut data, 4, boot_start + 0x101);
    set_word(&mut data, 0x100, 0xbf00_bf00);
    let mut info_text = String::new();
    if let Some(version) = version {
        info_text.push_str(&format!("UF2 Bootloader {version}\r\n"));
    }
    info_text.push_str(&format!("Board-ID: {board_id}\r\n"));
    data[0x200..0x200 + info_text.len()].copy_from_slice(info_text.as_bytes());
    for (index, value) in [
        0x1e9e_10f1u32,
        0x2022_7a79,
        5,
        100,
        204,
        chip.flash_bytes(),
        205,
        chip.ram_bytes(),
        208,
        0x1209_7693,
        209,
        chip.application_family(),
        210,
        0x20,
    ]
    .into_iter()
    .enumerate()
    {
        set_word(&mut data, 0x9800 + index * 4, value);
    }
    data
}

fn full_bootloader_uf2(chip: Nrf52Chip, board_id: &str, version: Option<&str>) -> Vec<u8> {
    let payload = full_bootloader_payload(chip, board_id, version);
    let boot_start = chip.bootloader_start();
    let chunks = payload.len() / 256;
    let total = (chunks + 2) as u32; // MBR + BL chunks + UICR
    let mut out = Vec::with_capacity(total as usize * 512);
    out.extend(block(0x0000, 0, total, 0xd663_823c));
    for i in 0..chunks {
        let mut blk = block(
            boot_start + (i * 256) as u32,
            (i + 1) as u32,
            total,
            0xd663_823c,
        );
        blk[32..32 + 256].copy_from_slice(&payload[i * 256..(i + 1) * 256]);
        out.extend(blk);
    }
    let mut uicr = block(0x1000_1000, total - 1, total, 0xd663_823c);
    set_word(&mut uicr, 32 + 0x14, boot_start);
    set_word(&mut uicr, 32 + 0x18, chip.mbr_params_page());
    out.extend(uicr);
    out
}

fn full_bootloader_hex(
    chip: Nrf52Chip,
    board_id: &str,
    version: Option<&str>,
    include_uicr: bool,
) -> Vec<u8> {
    let payload = full_bootloader_payload(chip, board_id, version);
    let boot_start = chip.bootloader_start();
    let mut out = String::new();
    // MBR snippet that must be validated and stripped.
    out.push_str(&hex_line(0, 4, &[0x00, 0x00]));
    out.push_str(&hex_line(0x0000, 0, &[0x00; 16]));
    let mut current_upper = 0u16;
    let mut offset = 0usize;
    while offset < payload.len() {
        let addr = boot_start + offset as u32;
        let upper = (addr >> 16) as u16;
        if upper != current_upper {
            out.push_str(&hex_line(0, 4, &upper.to_be_bytes()));
            current_upper = upper;
        }
        let chunk = (payload.len() - offset).min(16);
        out.push_str(&hex_line(
            (addr & 0xffff) as u16,
            0,
            &payload[offset..offset + chunk],
        ));
        offset += chunk;
    }
    if include_uicr {
        out.push_str(&hex_line(0, 4, &0x1000u16.to_be_bytes()));
        let mut uicr_words = [0u8; 8];
        uicr_words[..4].copy_from_slice(&boot_start.to_le_bytes());
        uicr_words[4..8].copy_from_slice(&chip.mbr_params_page().to_le_bytes());
        out.push_str(&hex_line(0x1014, 0, &uicr_words));
    }
    out.push_str(&hex_line(0, 1, &[]));
    out.into_bytes()
}

#[test]
fn parse_bootloader_image_validates_uf2_and_hex_and_borrows_on_prepare() {
    for (chip, board_id) in [
        (Nrf52Chip::Nrf52840, "nRF52840-SlimeNRFTracker-ProMicro"),
        (Nrf52Chip::Nrf52833, "nRF52833-sorakage-Cheesecake-R33"),
    ] {
        let uf2 = full_bootloader_uf2(chip, board_id, Some("0.11.3-slimenrf"));
        let parsed =
            parse_bootloader_image("update-board_bootloader-0.11.3_nosd.uf2", &uf2).unwrap();
        assert_eq!(parsed.base_address, chip.bootloader_start());
        assert_eq!(parsed.data.len(), 0x9900);
        assert!(!parsed.mcuboot);
        assert_eq!(
            parsed.bootloader,
            Some(BootloaderInfo {
                chip,
                board_id: board_id.into(),
                version: Some("0.11.3-slimenrf".into()),
                cf2_board_id: 0x1209_7693,
            })
        );
        let prepared = prepare_for_target(&parsed, 0x26000).unwrap();
        assert!(matches!(prepared, Cow::Borrowed(_)));
        assert_eq!(prepared.base_address, chip.bootloader_start());

        for include_uicr in [true, false] {
            let hex = full_bootloader_hex(chip, board_id, Some("0.11.3-slimenrf"), include_uicr);
            let parsed_hex = parse_bootloader_image("board_nosd.hex", &hex).unwrap();
            assert_eq!(parsed_hex.base_address, chip.bootloader_start());
            assert_eq!(parsed_hex.data, parsed.data);
            assert_eq!(parsed_hex.crc32, parsed.crc32);
            assert_eq!(parsed_hex.bootloader, parsed.bootloader);
        }
    }
}

#[test]
fn parse_bootloader_image_rejects_softdevice_corrupt_metadata_and_wrong_formats() {
    let chip = Nrf52Chip::Nrf52840;
    // SoftDevice record at 0x1000 inside HEX must be rejected before stripping.
    let mut with_sd = String::from_utf8(full_bootloader_hex(
        chip,
        "nRF52840-SlimeNRFTracker-ProMicro",
        None,
        true,
    ))
    .unwrap();
    with_sd = with_sd.replace(":00000001FF\n", "");
    with_sd.push_str(&hex_line(0, 4, &[0x00, 0x00]));
    with_sd.push_str(&hex_line(0x1000, 0, &[0xaa; 16]));
    with_sd.push_str(&hex_line(0, 1, &[]));
    assert!(parse_bootloader_image("board_s140.hex", with_sd.as_bytes()).is_err());

    // Wrong UF2 family (application image) rejected.
    let app_uf2 = block(0x1000, 0, 1, 0xada5_2840);
    assert!(parse_bootloader_image("app.uf2", &app_uf2).is_err());

    // Unsupported container formats rejected.
    assert!(parse_bootloader_image("update.bin", &[0; 64]).is_err());
    assert!(parse_bootloader_image("package.zip", b"PK\x03\x04").is_err());

    // Missing Board-ID rejected.
    let mut no_board = full_bootloader_uf2(chip, "nRF52840-SlimeNRFTracker-ProMicro", None);
    for b in &mut no_board {
        if *b == b':' {
            *b = b'_';
        }
    }
    assert!(parse_bootloader_image("missing_id.uf2", &no_board).is_err());

    // Duplicate Board-ID rejected.
    let mut dup_hex = full_bootloader_payload(chip, "nRF52840-SlimeNRFTracker-ProMicro", None);
    let second = b"Board-ID: Other-Board\r\n";
    dup_hex[0x300..0x300 + second.len()].copy_from_slice(second);
    let mut hex_str = String::new();
    let boot_start = chip.bootloader_start();
    let mut current_upper = 0u16;
    for (i, chunk) in dup_hex.chunks(16).enumerate() {
        let addr = boot_start + (i * 16) as u32;
        let upper = (addr >> 16) as u16;
        if upper != current_upper {
            hex_str.push_str(&hex_line(0, 4, &upper.to_be_bytes()));
            current_upper = upper;
        }
        hex_str.push_str(&hex_line((addr & 0xffff) as u16, 0, chunk));
    }
    hex_str.push_str(&hex_line(0, 1, &[]));
    assert!(parse_bootloader_image("dup.hex", hex_str.as_bytes()).is_err());

    // Zero CF2 board ID (key 208) rejected.
    let mut zero_cf2 = full_bootloader_uf2(chip, "nRF52840-SlimeNRFTracker-ProMicro", None);
    let cf2_block_idx = 1 + (0x9800 / 256);
    set_word(&mut zero_cf2, cf2_block_idx * 512 + 32 + 9 * 4, 0);
    assert!(parse_bootloader_image("zero_cf2.uf2", &zero_cf2).is_err());

    // Wrong UICR in HEX rejected.
    let mut bad_uicr = String::from_utf8(full_bootloader_hex(
        chip,
        "nRF52840-SlimeNRFTracker-ProMicro",
        None,
        false,
    ))
    .unwrap();
    bad_uicr = bad_uicr.replace(":00000001FF\n", "");
    bad_uicr.push_str(&hex_line(0, 4, &0x1000u16.to_be_bytes()));
    bad_uicr.push_str(&hex_line(0x1014, 0, &0x74000u32.to_le_bytes()));
    bad_uicr.push_str(&hex_line(0, 1, &[]));
    assert!(parse_bootloader_image("bad_uicr.hex", bad_uicr.as_bytes()).is_err());

    // Reset_Handler pointing at MSP vector (boot_start | 1) rejected.
    let mut reset_at_msp = full_bootloader_uf2(chip, "nRF52840-SlimeNRFTracker-ProMicro", None);
    set_word(&mut reset_at_msp, 512 + 32 + 4, chip.bootloader_start() | 1);
    assert!(parse_bootloader_image("reset_at_msp.uf2", &reset_at_msp).is_err());

    // Reset_Handler = 0xffffffff must return Err without integer overflow panic.
    let mut erased_reset = full_bootloader_uf2(chip, "nRF52840-SlimeNRFTracker-ProMicro", None);
    set_word(&mut erased_reset, 512 + 32 + 4, 0xffff_ffff);
    assert!(parse_bootloader_image("erased_reset.uf2", &erased_reset).is_err());

    // Erased first Thumb halfword (0xbf00ffff) at Reset_Handler (offset 0x100 = block 2) rejected.
    let mut halfword_erased = full_bootloader_uf2(chip, "nRF52840-SlimeNRFTracker-ProMicro", None);
    set_word(&mut halfword_erased, 2 * 512 + 32, 0xbf00_ffff);
    assert!(parse_bootloader_image("halfword_erased.uf2", &halfword_erased).is_err());

    // Erased CF2 board ID (0xffffffff) rejected.
    let mut erased_cf2_id = full_bootloader_uf2(chip, "nRF52840-SlimeNRFTracker-ProMicro", None);
    set_word(
        &mut erased_cf2_id,
        cf2_block_idx * 512 + 32 + 9 * 4,
        0xffff_ffff,
    );
    assert!(parse_bootloader_image("erased_cf2.uf2", &erased_cf2_id).is_err());

    // Sparse HEX missing bytes inside CF2 entries (key 208 value omitted) must be rejected.
    let payload = full_bootloader_payload(chip, "nRF52840-SlimeNRFTracker-ProMicro", None);
    let mut sparse_hex = String::new();
    let boot_start = chip.bootloader_start();
    sparse_hex.push_str(&hex_line(0, 4, &((boot_start >> 16) as u16).to_be_bytes()));
    // Emit code region + CF2 up to key 208 (offset 0x9824), skip 4 bytes (key 208 value), emit key 209..end.
    for chunk_start in (0..0x9824usize).step_by(16) {
        let chunk_end = (chunk_start + 16).min(0x9824);
        let addr = boot_start + chunk_start as u32;
        sparse_hex.push_str(&hex_line(
            (addr & 0xffff) as u16,
            0,
            &payload[chunk_start..chunk_end],
        ));
    }
    for chunk_start in (0x9828..payload.len()).step_by(16) {
        let chunk_end = (chunk_start + 16).min(payload.len());
        let addr = boot_start + chunk_start as u32;
        sparse_hex.push_str(&hex_line(
            (addr & 0xffff) as u16,
            0,
            &payload[chunk_start..chunk_end],
        ));
    }
    sparse_hex.push_str(&hex_line(0, 1, &[]));
    assert!(parse_bootloader_image("sparse_cf2_nosd.hex", sparse_hex.as_bytes()).is_err());
}
