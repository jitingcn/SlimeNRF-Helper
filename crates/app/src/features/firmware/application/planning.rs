use super::*;

pub(super) fn target_label(target: &esb_ota::Target) -> String {
    if target.id == esb_ota::RECEIVER_ID {
        format!("{} · {}", target.receiver.label, target.info.board_target)
    } else {
        format!(
            "{} · #{} · {} · {}",
            target.receiver.label,
            target.id,
            target.address.as_deref().unwrap_or("?"),
            target.info.board_target
        )
    }
}

pub(super) fn ota_role(target: &esb_ota::Target) -> &'static str {
    if target.id == esb_ota::RECEIVER_ID {
        "Receiver"
    } else {
        "Tracker"
    }
}

pub(super) fn validate_ota_image(
    image: &Image,
    target: &esb_ota::Target,
    policy: ConfirmationPolicy,
) -> Result<(), String> {
    if let Some(error) = &image.validation_error {
        return Err(error.clone());
    }
    if image.bootloader_parsed.is_some() {
        return Err(tr("firmware.error.image_method_mismatch"));
    }
    if !firmware_page_matches(
        Mode::Esb,
        ImageCategory::Application,
        &image.name,
        &image.hints,
        std::iter::once(target),
        false,
        policy,
    ) {
        return Err(tr("firmware.error.image_method_mismatch"));
    }
    if policy == ConfirmationPolicy::Standard {
        if !image.local && image.hints.is_empty() {
            return Err(tr("firmware.error.unknown_remote_target"));
        }
        if image.hints.len() > 1 {
            return Err(tr("firmware.error.ambiguous_target"));
        }
    }
    if target.id == esb_ota::RECEIVER_ID && target.info.bootloader == "nrf5_opendfu" {
        return Err(tr("firmware.error.receiver_requires_opendfu"));
    }
    if target.info.protocol_version != 1
        || !matches!(
            target.info.bootloader.as_str(),
            "none" | "adafruit_uf2" | "mcuboot"
        )
        || target.info.board_target.trim().is_empty()
    {
        return Err(tr("firmware.error.unsupported_method"));
    }
    let parsed = image
        .parsed
        .as_ref()
        .ok_or_else(|| tr("firmware.error.esb_image_format"))?;
    if (target.info.bootloader == "mcuboot") != parsed.mcuboot {
        return Err(tr("firmware.error.mcuboot_image_format"));
    }
    if let Some(error) = &image.uf2_application_error {
        return Err(error.clone());
    }
    if let Some(family) = image.uf2_family {
        let board = target.info.board_target.to_ascii_lowercase();
        if (board.contains("nrf52840") && family != 0xada5_2840)
            || (board.contains("nrf52833") && family != 0x621e_937a)
        {
            return Err(format!(
                "UF2 family {family:#010x} does not match queried target {}",
                target.info.board_target
            ));
        }
    }
    if policy == ConfirmationPolicy::Standard
        && let Some(hint) = image.hints.first()
    {
        let kind = if target.id == esb_ota::RECEIVER_ID {
            board_catalog::EsbOtaKind::Receiver
        } else {
            board_catalog::EsbOtaKind::Tracker
        };
        if hint.bootloader
            || hint.kind.is_some_and(|value| value != kind)
            || board_catalog::canonical_board(&hint.board_target)
                != board_catalog::canonical_board(&target.info.board_target)
        {
            return Err(tr("firmware.error.board_role_mismatch"));
        }
    }
    Ok(())
}

fn configured_family(chip: firmware::Nrf52Chip) -> u32 {
    match chip {
        firmware::Nrf52Chip::Nrf52833 => 0x621e_937a,
        firmware::Nrf52Chip::Nrf52840 => 0xada5_2840,
    }
}

pub(super) fn validate_ota_catalog_mcu(
    image: &Image,
    target: &esb_ota::Target,
    catalog: Option<&board_catalog::Catalog>,
) -> Result<(), String> {
    let (Some(family), Some(catalog)) = (image.uf2_family, catalog) else {
        return Ok(());
    };
    let kind = if target.id == esb_ota::RECEIVER_ID {
        board_catalog::EsbOtaKind::Receiver
    } else {
        board_catalog::EsbOtaKind::Tracker
    };
    let board = board_catalog::canonical_board(&target.info.board_target);
    for preset in catalog.presets() {
        if preset.targets.iter().any(|configured| {
            configured.esb_ota_kind == Some(kind)
                && board_catalog::canonical_board(configured.name.as_deref().unwrap_or(&preset.key))
                    == board
        }) && preset
            .bootloader_mcu
            .is_some_and(|chip| configured_family(chip) != family)
        {
            return Err(format!(
                "UF2 family {family:#010x} does not match the configured MCU for {}",
                target.info.board_target
            ));
        }
    }
    Ok(())
}

fn board_target_chip(board_target: &str) -> Option<firmware::Nrf52Chip> {
    let lower = board_target.to_ascii_lowercase();
    match (lower.contains("nrf52840"), lower.contains("nrf52833")) {
        (true, false) => Some(firmware::Nrf52Chip::Nrf52840),
        (false, true) => Some(firmware::Nrf52Chip::Nrf52833),
        _ => None,
    }
}

pub(super) fn validate_ota_image_for_category(
    image: &Image,
    target: &esb_ota::Target,
    category: ImageCategory,
    catalog: Option<&board_catalog::Catalog>,
    policy: ConfirmationPolicy,
) -> Result<esb_ota::EsbImagePurpose, String> {
    match category {
        ImageCategory::Application => {
            validate_ota_image(image, target, policy)?;
            validate_ota_catalog_mcu(image, target, catalog)?;
            Ok(esb_ota::EsbImagePurpose::Application)
        }
        ImageCategory::Bootloader => {
            if let Some(error) = &image.validation_error {
                return Err(error.clone());
            }
            if target.id == esb_ota::RECEIVER_ID && target.info.bootloader == "nrf5_opendfu" {
                return Err(tr("firmware.error.receiver_requires_opendfu"));
            }
            if target.info.protocol_version != 1 || target.info.board_target.trim().is_empty() {
                return Err(tr("firmware.error.unsupported_method"));
            }
            if target.info.bootloader != "adafruit_uf2" {
                return Err(tr("firmware.error.esb_bootloader_requires_uf2"));
            }
            let parsed = image.bootloader_parsed.as_ref().ok_or_else(|| {
                image
                    .bootloader_error
                    .clone()
                    .unwrap_or_else(|| tr("firmware.error.esb_bootloader_image_format"))
            })?;
            let bl = parsed
                .bootloader
                .as_ref()
                .ok_or_else(|| tr("firmware.error.esb_bootloader_image_format"))?;
            if !firmware_page_matches(
                Mode::Esb,
                ImageCategory::Bootloader,
                &image.name,
                &image.hints,
                std::iter::once(target),
                false,
                policy,
            ) {
                return Err(tr("firmware.error.image_method_mismatch"));
            }
            if let Some(target_chip) = board_target_chip(&target.info.board_target)
                && target_chip != bl.chip
            {
                return Err(format!(
                    "Bootloader image chip {:?} does not match queried target {}",
                    bl.chip, target.info.board_target
                ));
            }
            let kind = if target.id == esb_ota::RECEIVER_ID {
                board_catalog::EsbOtaKind::Receiver
            } else {
                board_catalog::EsbOtaKind::Tracker
            };
            let catalog =
                catalog.ok_or_else(|| tr("firmware.error.esb_bootloader_identity_required"))?;
            let spec = catalog.esb_bootloader_spec(kind, &target.info.board_target)?;
            if bl.chip != spec.mcu {
                return Err(format!(
                    "Bootloader image chip {:?} does not match configured MCU {:?} for {}",
                    bl.chip, spec.mcu, target.info.board_target
                ));
            }
            if !spec
                .allowed_board_ids
                .iter()
                .any(|allowed| allowed == &bl.board_id)
            {
                return Err(tr("firmware.error.esb_bootloader_board_mismatch"));
            }
            if policy == ConfirmationPolicy::Standard {
                if !image.local && image.hints.is_empty() {
                    return Err(tr("firmware.error.unknown_remote_target"));
                }
                if !image.hints.is_empty()
                    && !image.hints.iter().any(|hint| {
                        hint.bootloader
                            && hint
                                .board_target
                                .eq_ignore_ascii_case(&spec.bootloader_board)
                    })
                {
                    return Err(tr("firmware.error.esb_bootloader_board_mismatch"));
                }
            }
            Ok(esb_ota::EsbImagePurpose::Bootloader(spec.mcu))
        }
    }
}

pub(super) fn ota_bootloader_compatibility(
    image: &Image,
    target: &esb_ota::Target,
    catalog: Option<&board_catalog::Catalog>,
) -> Compatibility {
    let Some(bl) = image
        .bootloader_parsed
        .as_ref()
        .and_then(|parsed| parsed.bootloader.as_ref())
    else {
        return Compatibility::Mismatch;
    };
    if target.info.bootloader != "adafruit_uf2" {
        return Compatibility::Mismatch;
    }
    if board_target_chip(&target.info.board_target).is_some_and(|chip| chip != bl.chip) {
        return Compatibility::Mismatch;
    }
    let kind = if target.id == esb_ota::RECEIVER_ID {
        board_catalog::EsbOtaKind::Receiver
    } else {
        board_catalog::EsbOtaKind::Tracker
    };
    let Some(spec) = catalog.and_then(|catalog| {
        catalog
            .esb_bootloader_spec(kind, &target.info.board_target)
            .ok()
    }) else {
        return Compatibility::Unknown;
    };
    if bl.chip != spec.mcu
        || !spec
            .allowed_board_ids
            .iter()
            .any(|allowed| allowed == &bl.board_id)
    {
        return Compatibility::Mismatch;
    }
    if image.unclassified_bootloader_source() || image.hints.is_empty() {
        return Compatibility::Unknown;
    }
    if image.hints.iter().all(|hint| {
        hint.bootloader
            && hint.variant == "Bootloader"
            && hint
                .board_target
                .eq_ignore_ascii_case(&spec.bootloader_board)
    }) {
        Compatibility::Matched
    } else {
        Compatibility::Mismatch
    }
}

pub(super) fn ota_compatibility(image: &Image, target: &esb_ota::Target) -> Compatibility {
    let kind = if target.id == esb_ota::RECEIVER_ID {
        board_catalog::EsbOtaKind::Receiver
    } else {
        board_catalog::EsbOtaKind::Tracker
    };
    if image.hints.is_empty() {
        return Compatibility::Unknown;
    }
    if image.hints.iter().any(|hint| {
        hint.bootloader
            || hint.kind.is_some_and(|value| value != kind)
            || board_catalog::canonical_board(&hint.board_target)
                != board_catalog::canonical_board(&target.info.board_target)
            || !matches!(hint.variant.as_str(), "Standard" | "DataCollect CDC")
            || (hint.variant == "DataCollect CDC" && kind != board_catalog::EsbOtaKind::Receiver)
    }) {
        return Compatibility::Mismatch;
    }
    if image.hints.len() == 1 && image.hints[0].kind == Some(kind) {
        Compatibility::Matched
    } else {
        Compatibility::Unknown
    }
}

fn uf2_compatibility<'a>(
    volumes: impl Iterator<Item = &'a uf2::Uf2Volume>,
    image: &Image,
    application: bool,
    catalog: Option<&board_catalog::Catalog>,
) -> Compatibility {
    if image.hints.is_empty() {
        return Compatibility::Unknown;
    }
    if image.hints.iter().any(|hint| {
        hint.bootloader == application || (!application && hint.variant != "Bootloader")
    }) {
        return Compatibility::Mismatch;
    }
    let mut result = if !application && image.unclassified_bootloader_source() {
        Compatibility::Unknown
    } else {
        Compatibility::Matched
    };
    let mut any = false;
    for volume in volumes {
        any = true;
        let Some(preset) = catalog.and_then(|catalog| {
            catalog.preset_for_volume(&volume.label, volume.board_id.as_deref())
        }) else {
            result = result.max(Compatibility::Unknown);
            continue;
        };
        if image
            .hints
            .iter()
            .any(|hint| !uf2_preset_matches(preset, &image.name, std::slice::from_ref(hint)))
        {
            return Compatibility::Mismatch;
        }
        if application && image.hints.len() != 1 {
            result = result.max(Compatibility::Unknown);
            continue;
        }
        let hint = &image.hints[0];
        if !matches!(
            hint.variant.as_str(),
            "Standard" | "DataCollect CDC" | "Bootloader"
        ) || (hint.variant == "DataCollect CDC"
            && hint.kind != Some(board_catalog::EsbOtaKind::Receiver))
        {
            return Compatibility::Mismatch;
        }
        if application
            && !preset.targets.iter().any(|target| {
                hint.kind.is_some()
                    && hint.kind == target.esb_ota_kind
                    && board_catalog::canonical_board(&hint.board_target)
                        == board_catalog::canonical_board(
                            target.name.as_deref().unwrap_or(&preset.key),
                        )
            })
        {
            result = result.max(Compatibility::Unknown);
        }
    }
    if any { result } else { Compatibility::Unknown }
}

fn opendfu_compatibility(image: &Image, catalog: Option<&board_catalog::Catalog>) -> Compatibility {
    let expected = catalog
        .and_then(|catalog| image.configured_opendfu(catalog))
        .map(|target| target.name.as_str())
        .unwrap_or("holyiot-21017");
    if image.hints.iter().any(|hint| {
        hint.bootloader
            || hint.kind == Some(board_catalog::EsbOtaKind::Tracker)
            || board_catalog::canonical_board(&hint.board_target)
                != board_catalog::canonical_board(expected)
            || !matches!(hint.variant.as_str(), "Standard" | "DataCollect CDC")
    }) {
        Compatibility::Mismatch
    } else if image.hints.len() == 1
        && image.hints[0].kind == Some(board_catalog::EsbOtaKind::Receiver)
    {
        Compatibility::Matched
    } else {
        Compatibility::Unknown
    }
}

pub(super) fn action_compatibility(
    action: &Action,
    catalog: Option<&board_catalog::Catalog>,
) -> Compatibility {
    match action {
        Action::Uf2(volumes, image, purpose) => uf2_compatibility(
            volumes.iter(),
            image,
            *purpose == Uf2ImagePurpose::Application,
            catalog,
        ),
        Action::EsbGroups(groups) => {
            if groups.is_empty() || groups.iter().any(|group| group.targets.is_empty()) {
                return Compatibility::Unknown;
            }
            groups
                .iter()
                .flat_map(|group| {
                    group.targets.iter().map(|target| match group.purpose {
                        esb_ota::EsbImagePurpose::Application => {
                            ota_compatibility(&group.image, target)
                        }
                        esb_ota::EsbImagePurpose::Bootloader(_) => {
                            ota_bootloader_compatibility(&group.image, target, catalog)
                        }
                    })
                })
                .max()
                .unwrap_or(Compatibility::Unknown)
        }
        Action::OpenDfu(_, image, _) => opendfu_compatibility(image, catalog),
        Action::Ble(..) | Action::Reboot(..) | Action::Enter(..) | Action::QueryGroups(..) => {
            Compatibility::Unknown
        }
    }
}

pub(super) fn plan_ota_groups(state: &FlashState) -> Result<Vec<OtaPlanGroup>, String> {
    if state.selected_targets.is_empty() {
        return Err(tr("firmware.error.query_select_first"));
    }
    if state.unresolved_tracker_selection() {
        return Err(tr("firmware.error.tracker_info_required"));
    }
    let mut groups = std::collections::BTreeMap::<(bool, String, String), OtaPlanGroup>::new();
    for key in &state.selected_targets {
        let target = state
            .targets
            .iter()
            .find(|target| ota_target_key(target) == *key)
            .ok_or_else(|| format!("{key}: {}", tr("firmware.error.target_disappeared")))?;
        let assignment = ota_assignment_key(target);
        let image = state.assignments.get(&assignment).ok_or_else(|| {
            format!(
                "{} · {}: {}",
                target.info.board_target,
                ota_role_label(target),
                tr("firmware.error.assign_every_group")
            )
        })?;
        let purpose = validate_ota_image_for_category(
            image,
            target,
            state.esb_category,
            state.catalog.as_ref(),
            state.confirmation_policy,
        )?;
        let entry = groups
            .entry((
                target.id == esb_ota::RECEIVER_ID,
                target.receiver.key.clone(),
                assignment,
            ))
            .or_insert_with(|| OtaPlanGroup {
                targets: Vec::new(),
                image: image.clone(),
                purpose,
            });
        if entry.purpose != purpose {
            return Err(tr("firmware.error.bootloader_mcu_mismatch"));
        }
        entry.targets.push(target.clone());
    }
    // All relay tracker groups finish before any receiver can reboot itself.
    Ok(groups.into_values().collect())
}

pub(super) fn ota_supported(target: &esb_ota::Target) -> bool {
    target.info.protocol_version == 1
        && matches!(
            target.info.bootloader.as_str(),
            "none" | "adafruit_uf2" | "mcuboot"
        )
}

pub(super) fn ota_update_guidance(target: &esb_ota::Target) -> Option<OtaUpdateGuidance> {
    if ota_supported(target) {
        return None;
    }
    Some(match target.info.bootloader.as_str() {
        "nrf5_opendfu" => OtaUpdateGuidance::OpenDfu,
        "adafruit_uf2" => OtaUpdateGuidance::Uf2,
        _ => OtaUpdateGuidance::DocumentedMethod,
    })
}

pub(super) fn validate_live_ota_targets<'a, 'b>(
    targets: impl IntoIterator<Item = &'a esb_ota::Target>,
    receivers: &[ReceiverEndpoint],
    trackers: impl Iterator<Item = &'b TrackerLink> + Clone,
) -> Result<(), String> {
    for target in targets {
        if !receivers.iter().any(|receiver| {
            receiver.key == target.receiver.key
                && receiver.path == target.receiver.path
                && receiver.serial_number == target.receiver.serial_number
        }) {
            return Err(tr("firmware.error.receiver_disappeared"));
        }
        if target.id == esb_ota::RECEIVER_ID {
            continue;
        }
        let tracker = trackers
            .clone()
            .find(|tracker| {
                tracker.receiver_key == target.receiver.key && tracker.slot == target.id
            })
            .filter(|tracker| tracker.online)
            .ok_or_else(|| tr("firmware.error.wait_tracker_data"))?;
        let address = tracker
            .address
            .as_deref()
            .and_then(crate::domain::normalize_address)
            .ok_or_else(|| tr("firmware.error.wait_tracker_data"))?;
        if Some(address)
            != target
                .address
                .as_deref()
                .and_then(crate::domain::normalize_address)
        {
            return Err(tr("firmware.error.tracker_address_changed"));
        }
    }
    Ok(())
}

pub(super) fn plan_uf2_action(
    catalog: Option<&board_catalog::Catalog>,
    category: ImageCategory,
    volumes: Vec<uf2::Uf2Volume>,
    image: Image,
    policy: ConfirmationPolicy,
) -> Result<Action, String> {
    if let Some(error) = &image.validation_error {
        return Err(error.clone());
    }
    image.validate_uf2_selection(category, policy)?;
    if volumes.is_empty() {
        return Err(tr("firmware.error.select_target"));
    }
    let hints = &image.hints;
    let purpose = match category {
        ImageCategory::Bootloader => {
            if policy == ConfirmationPolicy::Standard
                && (hints.iter().any(|hint| !hint.bootloader) || (!image.local && hints.is_empty()))
            {
                return Err(tr("firmware.error.bootloader_board_mismatch"));
            }
            let mut requested_chip = None;
            for volume in &volumes {
                let preset = catalog
                    .and_then(|catalog| {
                        catalog.preset_for_volume(&volume.label, volume.board_id.as_deref())
                    })
                    .ok_or_else(|| tr("firmware.error.bootloader_identity_required"))?;
                let chip = preset
                    .bootloader_mcu
                    .ok_or_else(|| tr("firmware.error.bootloader_identity_required"))?;
                if policy == ConfirmationPolicy::Standard
                    && !hints.is_empty()
                    && !uf2_preset_matches(preset, &image.name, hints)
                {
                    return Err(tr("firmware.error.bootloader_board_mismatch"));
                }
                if requested_chip.is_some_and(|previous| previous != chip) {
                    return Err(tr("firmware.error.bootloader_mcu_mismatch"));
                }
                requested_chip = Some(chip);
            }
            Uf2ImagePurpose::Bootloader(requested_chip.expect("nonempty selected volumes"))
        }
        ImageCategory::Application => {
            if policy == ConfirmationPolicy::Standard && !image.local && hints.is_empty() {
                return Err(tr("firmware.error.unknown_remote_target"));
            }
            if policy == ConfirmationPolicy::Standard && hints.len() > 1 {
                return Err(tr("firmware.error.ambiguous_target"));
            }
            if policy == ConfirmationPolicy::Standard && !hints.is_empty() {
                for volume in &volumes {
                    let preset = catalog.and_then(|catalog| {
                        catalog.preset_for_volume(&volume.label, volume.board_id.as_deref())
                    });
                    if preset.is_some_and(|preset| !uf2_preset_matches(preset, &image.name, hints))
                    {
                        return Err(tr("firmware.error.board_role_mismatch"));
                    }
                    if preset.is_none() && !image.local {
                        return Err(tr("firmware.error.unknown_volume_board"));
                    }
                }
            }
            Uf2ImagePurpose::Application
        }
    };
    for volume in &volumes {
        uf2::validate_for_volume(volume, &image.bytes, purpose)?;
        if purpose == Uf2ImagePurpose::Application
            && let Some(family) = image.uf2_family
            && let Some(chip) = catalog
                .and_then(|catalog| {
                    catalog.preset_for_volume(&volume.label, volume.board_id.as_deref())
                })
                .and_then(|preset| preset.bootloader_mcu)
            && family != configured_family(chip)
        {
            return Err(format!(
                "UF2 family {family:#010x} does not match the configured target MCU"
            ));
        }
    }
    Ok(Action::Uf2(volumes, image, purpose))
}

impl Workbench {
    pub(super) fn preview_compatibility(&self, image: &Image) -> Compatibility {
        match self.flash_mode() {
            Mode::Uf2 => uf2_compatibility(
                self.flash
                    .volumes
                    .iter()
                    .filter(|volume| self.flash.selected_volumes.contains(&volume.identity)),
                image,
                self.flash.category == ImageCategory::Application,
                self.flash.catalog.as_ref(),
            ),
            Mode::Esb => self
                .flash
                .targets
                .iter()
                .filter(|target| {
                    self.flash
                        .selected_targets
                        .contains(&ota_target_key(target))
                        && self.flash.active_group.as_deref()
                            == Some(ota_assignment_key(target).as_str())
                })
                .map(|target| match self.flash.esb_category {
                    ImageCategory::Application => ota_compatibility(image, target),
                    ImageCategory::Bootloader => {
                        ota_bootloader_compatibility(image, target, self.flash.catalog.as_ref())
                    }
                })
                .max()
                .unwrap_or(Compatibility::Unknown),
            Mode::OpenDfu => {
                if self.flash_selected_port().is_ok_and(|port| {
                    port.is_open_dfu_bootloader()
                        && crate::domain::console_port_allowed(&port, &self.inventory)
                }) {
                    opendfu_compatibility(image, self.flash.catalog.as_ref())
                } else {
                    Compatibility::Unknown
                }
            }
            Mode::Ble => Compatibility::Unknown,
        }
    }

    pub(super) fn selected_flash_action(&self) -> Result<Action, String> {
        if self.flash_mode() == Mode::Esb {
            let groups = plan_ota_groups(&self.flash)?;
            self.validate_flash_ota_routes(&groups)?;
            return Ok(Action::EsbGroups(groups));
        }
        let image = self
            .flash
            .image
            .clone()
            .ok_or_else(|| tr("firmware.error.choose_image_first").to_string())?;
        if self.flash_mode() == Mode::Uf2 {
            let volumes = self
                .flash
                .volumes
                .iter()
                .filter(|volume| self.flash.selected_volumes.contains(&volume.identity))
                .cloned()
                .collect();
            return plan_uf2_action(
                self.flash.catalog.as_ref(),
                self.flash.category,
                volumes,
                image,
                ConfirmationPolicy::from_preference(self.preferences.minimal_firmware_confirmation),
            );
        }
        if let Some(error) = &image.validation_error {
            return Err(error.clone());
        }
        self.validate_page_image(&image)?;
        let mode = self.flash_mode();
        let hints = &image.hints;
        if self.flash.confirmation_policy == ConfirmationPolicy::Standard
            && !image.local
            && hints.is_empty()
        {
            return Err(tr("firmware.error.unknown_remote_target").to_string());
        }
        if self.flash.confirmation_policy == ConfirmationPolicy::Standard && hints.len() > 1 {
            return Err(tr("firmware.error.ambiguous_target").to_string());
        }
        match mode {
            Mode::Uf2 => unreachable!("UF2 is planned with frozen write authorization above"),
            Mode::OpenDfu => {
                if !image.name.to_ascii_lowercase().ends_with(".hex")
                    && !image.name.to_ascii_lowercase().ends_with(".zip")
                {
                    return Err(tr("firmware.error.opendfu_image_format").to_string());
                }
                let port = self.flash_selected_port()?;
                if !port.is_open_dfu_bootloader()
                    || !crate::domain::console_port_allowed(&port, &self.inventory)
                {
                    return Err(tr("firmware.error.select_bootloader_port").to_string());
                }
                let configured = self
                    .flash
                    .catalog
                    .as_ref()
                    .and_then(|catalog| image.configured_opendfu(catalog));
                let board = configured
                    .map(|target| target.name.as_str())
                    .unwrap_or("holyiot-21017");
                if self.flash.confirmation_policy == ConfirmationPolicy::Standard
                    && let Some(hint) = hints.first()
                    && (hint.kind == Some(board_catalog::EsbOtaKind::Tracker)
                        || board_catalog::canonical_board(&hint.board_target)
                            != board_catalog::canonical_board(board))
                {
                    return Err(tr("firmware.error.board_role_mismatch").to_string());
                }
                let options = configured_opendfu_options(configured)?;
                Ok(Action::OpenDfu(port, image, options))
            }
            Mode::Esb => plan_ota_groups(&self.flash).map(Action::EsbGroups),
            Mode::Ble => {
                if !image.local || !image.name.to_ascii_lowercase().ends_with(".zip") {
                    return Err(tr("firmware.error.ble_zip_required").to_string());
                }
                let devices: Vec<_> = self
                    .flash
                    .ble
                    .iter()
                    .filter(|device| self.flash.selected_ble.contains(&device.id))
                    .cloned()
                    .collect();
                if devices.is_empty() {
                    return Err(tr("firmware.error.select_target").to_string());
                }
                Ok(Action::Ble(devices, image))
            }
        }
    }

    pub(super) fn flash_selected_port(&self) -> Result<SerialEndpoint, String> {
        self.inventory
            .ports
            .iter()
            .find(|port| Some(&port.port_name) == self.flash.selected_port.as_ref())
            .cloned()
            .ok_or_else(|| tr("firmware.error.select_serial_port").to_string())
    }

    pub(super) fn validate_flash_ota_routes(&self, groups: &[OtaPlanGroup]) -> Result<(), String> {
        let trackers = self
            .inventory
            .receivers
            .iter()
            .filter_map(|receiver| self.monitor.observation(&receiver.key))
            .flat_map(|observation| observation.trackers.iter());
        validate_live_ota_targets(
            groups.iter().flat_map(|group| group.targets.iter()),
            &self.inventory.receivers,
            trackers,
        )
    }

    pub(in crate::application) fn ota_assignment_groups(&self) -> Vec<OtaAssignmentView> {
        let mut groups =
            std::collections::BTreeMap::<String, (&esb_ota::Target, usize, BTreeSet<String>)>::new(
            );
        for target in &self.flash.targets {
            if self
                .flash
                .selected_targets
                .contains(&ota_target_key(target))
            {
                let group = groups
                    .entry(ota_assignment_key(target))
                    .or_insert_with(|| (target, 0, BTreeSet::new()));
                group.1 += 1;
                if let Some(bl_ver) = target.info.bootloader_version.as_deref() {
                    group.2.insert(bl_ver.to_owned());
                }
            }
        }
        groups
            .into_iter()
            .map(
                |(key, (target, count, bootloader_versions))| OtaAssignmentView {
                    label: format!(
                        "{} · {}",
                        self.flash
                            .catalog
                            .as_ref()
                            .and_then(|catalog| {
                                let kind = if target.id == esb_ota::RECEIVER_ID {
                                    board_catalog::EsbOtaKind::Receiver
                                } else {
                                    board_catalog::EsbOtaKind::Tracker
                                };
                                catalog
                                    .presets()
                                    .find(|preset| {
                                        preset.display_name != preset.key
                                            && preset.targets.iter().any(|configured| {
                                                configured.esb_ota_kind == Some(kind)
                                                    && configured.name.as_deref()
                                                        == Some(target.info.board_target.as_str())
                                            })
                                    })
                                    .map(|preset| preset.display_name.as_str())
                            })
                            .unwrap_or(&target.info.board_target),
                        if target.id == esb_ota::RECEIVER_ID {
                            rust_i18n::t!("firmware.selection.receiver_count", count = count)
                                .to_string()
                        } else {
                            rust_i18n::t!("firmware.selection.tracker_count", count = count)
                                .to_string()
                        }
                    ),
                    board_target: target.info.board_target.clone(),
                    bootloader: target.info.bootloader.clone(),
                    bootloader_versions: bootloader_versions.into_iter().collect(),
                    image_name: self
                        .flash
                        .assignments
                        .get(&key)
                        .map(|image| image.name.clone()),
                    key,
                },
            )
            .collect()
    }
}
