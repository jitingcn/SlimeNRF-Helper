use super::*;

pub(super) fn configured_opendfu_options(
    configured: Option<&board_catalog::OpenDfuTarget>,
) -> Result<secure_dfu::Options, String> {
    match configured {
        Some(target) => Ok(secure_dfu::Options {
            hw_version: target.hw_version,
            app_version: target.app_version,
            sd_req: parse_sd_req(&target.sd_req)?,
            ..secure_dfu::Options::default()
        }),
        None => Ok(secure_dfu::Options::default()),
    }
}

pub(super) fn local_image_provenance(path: &std::path::Path) -> String {
    use std::path::Component;

    #[cfg(windows)]
    let native = {
        use std::path::Prefix;
        // Verbatim and device paths have special parsing rules; their spelling is
        // meaningful, including forward slashes and dot components.
        if matches!(
            path.components().next(),
            Some(Component::Prefix(prefix))
                if prefix.kind().is_verbatim() || matches!(prefix.kind(), Prefix::DeviceNS(_))
        ) {
            return path.display().to_string();
        }
        PathBuf::from(path.to_string_lossy().replace('/', "\\"))
    };
    #[cfg(windows)]
    let path = native.as_path();

    // Do not collapse "..": it can traverse a symlink. This label is never used
    // for file access or configured-target identity.
    let normalized: PathBuf = path
        .components()
        .filter(|component| !matches!(component, Component::CurDir))
        .collect();
    if normalized.as_os_str().is_empty() && !path.as_os_str().is_empty() {
        ".".into()
    } else {
        normalized.display().to_string()
    }
}

pub(super) fn load_image(resource: Resource, cancel: &AtomicBool) -> Result<Image, String> {
    let name = resource
        .filename()
        .ok_or("Invalid firmware filename")?
        .to_owned();
    let content = resource.read(64 * 1024 * 1024, cancel)?;
    let provenance = match &resource {
        Resource::File(path) => local_image_provenance(path),
        Resource::Bundled(member) => format!("Bundled · {member}"),
    };
    let mut image = make_image(name, content.bytes, provenance, content.digest, true);
    image.resource = Some(Arc::new(resource));
    if let Some(error) = &image.validation_error {
        return Err(error.clone());
    }
    Ok(image)
}

pub(super) fn make_image(
    name: String,
    bytes: Vec<u8>,
    provenance: String,
    digest: String,
    local: bool,
) -> Image {
    let extension = name.rsplit('.').next().unwrap_or("").to_ascii_lowercase();
    let validation = match extension.as_str() {
        "uf2" | "hex" | "bin" => firmware::parse_image(&name, &bytes)
            .map(|parsed| Some(Arc::new(parsed)))
            .map_err(String::from),
        "zip" => Ok(None),
        _ => Err("Choose UF2, Intel HEX, MCUboot BIN or DFU ZIP firmware".into()),
    };
    let (parsed, validation_error) = match validation {
        Ok(parsed) => (parsed, None),
        Err(error) => (None, Some(error)),
    };
    let (uf2_family, uf2_application_error) = if extension == "uf2" && validation_error.is_none() {
        match firmware::validate_uf2_content(&bytes, Uf2ImagePurpose::Application) {
            Ok(facts) => (Some(facts.expected_application_family_id), None),
            Err(error) => (None, Some(error.to_string())),
        }
    } else {
        (None, None)
    };
    let (bootloader_parsed, bootloader_error) = if validation_error.is_some() {
        (None, validation_error.clone())
    } else if matches!(extension.as_str(), "uf2" | "hex") {
        match firmware::parse_bootloader_image(&name, &bytes) {
            Ok(parsed) => (Some(Arc::new(parsed)), None),
            Err(error) => (None, Some(error.to_string())),
        }
    } else {
        (
            None,
            Some("Bootloader OTA requires a nosd UF2 or Intel HEX image".into()),
        )
    };
    Image {
        name,
        bytes: bytes.into(),
        provenance,
        resource: None,
        digest,
        local,
        parsed,
        bootloader_parsed,
        bootloader_error,
        hints: Arc::from([]),
        acquisition_policy: source::BootloaderNamePolicy::CanonicalOnly,
        uf2_family,
        uf2_application_error,
        approval: None,
        validation_error,
    }
}

fn parse_sd_req(value: &str) -> Result<Vec<u32>, String> {
    if value.trim().is_empty() || value.trim().eq_ignore_ascii_case("none") {
        return Ok(Vec::new());
    }
    value
        .split(',')
        .map(|part| {
            let part = part.trim();
            let result =
                if let Some(hex) = part.strip_prefix("0x").or_else(|| part.strip_prefix("0X")) {
                    u32::from_str_radix(hex, 16)
                } else {
                    part.parse()
                };
            result.map_err(|_| format!("Invalid configured SoftDevice requirement: {part}"))
        })
        .collect()
}

pub(super) fn firmware_filter_matches(
    hints: &[board_catalog::FirmwareHint],
    variant: &str,
    targets: &[FirmwareFilterTarget],
    matched_only: bool,
    variant_filter: Option<&str>,
) -> bool {
    variant_filter.is_none_or(|filter| filter == variant)
        && (!matched_only
            || hints.iter().any(|hint| {
                targets.iter().any(|(board, kind)| {
                    if hint.bootloader {
                        board.eq_ignore_ascii_case(&hint.board_target)
                    } else {
                        *board == board_catalog::canonical_board(&hint.board_target)
                            && (kind.is_none() || *kind == hint.kind)
                    }
                })
            }))
}

fn image_category(variant: &str, hints: &[board_catalog::FirmwareHint]) -> ImageCategory {
    if variant == "Bootloader" || hints.iter().any(|hint| hint.bootloader) {
        ImageCategory::Bootloader
    } else {
        ImageCategory::Application
    }
}

fn is_nosd_hex_filename(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    let base = board_catalog::strip_download_suffix(&lower);
    base.ends_with("_nosd.hex")
}

pub(super) fn firmware_page_matches<'a>(
    mode: Mode,
    category: ImageCategory,
    name: &str,
    hints: &[board_catalog::FirmwareHint],
    targets: impl Iterator<Item = &'a esb_ota::Target> + Clone,
    archive: bool,
    policy: ConfirmationPolicy,
) -> bool {
    let variant = board_catalog::filename_variant(name);
    let actual_category = image_category(variant, hints);
    let expected = match mode {
        Mode::Uf2 | Mode::Esb => category,
        Mode::OpenDfu | Mode::Ble => ImageCategory::Application,
    };
    if actual_category != expected {
        return expected == ImageCategory::Bootloader
            && hints.is_empty()
            && variant == "Standard"
            && ((mode == Mode::Esb && is_nosd_hex_filename(name))
                || (policy == ConfirmationPolicy::Minimal
                    && (is_uf2_filename(name) || (mode == Mode::Esb && is_hex_filename(name)))));
    }
    if actual_category == ImageCategory::Application && policy == ConfirmationPolicy::Standard {
        if !matches!(variant, "Standard" | "DataCollect CDC")
            || hints
                .iter()
                .any(|hint| !matches!(hint.variant.as_str(), "Standard" | "DataCollect CDC"))
        {
            return false;
        }
        if (variant == "DataCollect CDC"
            || hints.iter().any(|hint| hint.variant == "DataCollect CDC"))
            && !hints
                .iter()
                .any(|hint| hint.kind == Some(board_catalog::EsbOtaKind::Receiver))
            && !(mode == Mode::Esb
                && targets
                    .clone()
                    .any(|target| target.id == esb_ota::RECEIVER_ID))
        {
            return false;
        }
    }
    let lower = name.to_ascii_lowercase();
    if policy == ConfirmationPolicy::Standard
        && actual_category == ImageCategory::Bootloader
        && lower.contains("datacollect")
    {
        return false;
    }
    let file = if archive {
        // An archive label is an advertisement; the downloaded image keeps its real name.
        let wrapped = lower.strip_suffix(".zip").unwrap_or(&lower);
        board_catalog::strip_download_suffix(wrapped)
    } else {
        &lower
    };
    let mcuboot = actual_category == ImageCategory::Application
        && (file.ends_with(".bin")
            || (policy == ConfirmationPolicy::Standard
                && (file.ends_with("_update")
                    || file.contains("mcuboot")
                    || hints.iter().any(|hint| hint.mcuboot))));
    let container =
        archive && !file.ends_with(".uf2") && !file.ends_with(".hex") && !file.ends_with(".bin");
    match mode {
        Mode::Uf2 => !mcuboot && (file.ends_with(".uf2") || container),
        Mode::OpenDfu => {
            !mcuboot && (file.ends_with(".hex") || file.ends_with(".zip") || container)
        }
        Mode::Ble => {
            !mcuboot
                && file.ends_with(".zip")
                && (policy == ConfirmationPolicy::Minimal || variant == "Standard")
        }
        Mode::Esb => {
            if expected == ImageCategory::Bootloader {
                if mcuboot || !(file.ends_with(".uf2") || file.ends_with(".hex") || container) {
                    return false;
                }
                let mut known = false;
                let compatible = targets.clone().any(|target| {
                    known = true;
                    ota_supported(target) && target.info.bootloader == "adafruit_uf2"
                });
                return compatible || !known;
            }
            if mcuboot && !(file.ends_with(".bin") || container) {
                return false;
            }
            if !(mcuboot || file.ends_with(".uf2") || file.ends_with(".hex") || container) {
                return false;
            }
            let mut known = false;
            let compatible = targets.clone().any(|target| {
                known = true;
                ota_supported(target)
                    && ((policy == ConfirmationPolicy::Minimal && container)
                        || (target.info.bootloader == "mcuboot") == mcuboot)
                    && (policy == ConfirmationPolicy::Minimal
                        || variant != "DataCollect CDC"
                        || target.id == esb_ota::RECEIVER_ID)
                    && (policy == ConfirmationPolicy::Minimal
                        || hints.is_empty()
                        || hints.iter().any(|hint| {
                            board_catalog::canonical_board(&hint.board_target)
                                == board_catalog::canonical_board(&target.info.board_target)
                                && hint.kind.is_none_or(|kind| {
                                    (kind == board_catalog::EsbOtaKind::Receiver)
                                        == (target.id == esb_ota::RECEIVER_ID)
                                })
                        }))
            });
            compatible || (!known && !mcuboot)
        }
    }
}

pub(super) fn uf2_preset_matches(
    preset: &board_catalog::FlashPreset,
    name: &str,
    hints: &[board_catalog::FirmwareHint],
) -> bool {
    hints.iter().any(|hint| {
        if hint.bootloader {
            if hint.kind.is_some()
                || hint.mcuboot
                || hint.variant != "Bootloader"
                || !preset.matches_bootloader_name(name)
            {
                return false;
            }
            if let Some(board) = &preset.bootloader_board {
                return board.eq_ignore_ascii_case(&hint.board_target);
            }
        }
        let board = board_catalog::canonical_board(&hint.board_target);
        (hint.bootloader && board == board_catalog::canonical_board(&preset.key))
            || preset.targets.iter().any(|target| {
                board
                    == board_catalog::canonical_board(target.name.as_deref().unwrap_or(&preset.key))
                    && (hint.bootloader
                        || hint.kind.is_none()
                        || target.esb_ota_kind.is_none()
                        || hint.kind == target.esb_ota_kind)
            })
    })
}

fn is_uf2_filename(name: &str) -> bool {
    name.rsplit_once('.')
        .is_some_and(|(_, extension)| extension.eq_ignore_ascii_case("uf2"))
}

fn is_hex_filename(name: &str) -> bool {
    name.rsplit_once('.')
        .is_some_and(|(_, extension)| extension.eq_ignore_ascii_case("hex"))
}

impl Image {
    pub(super) fn can_auto_select_global(&self, category: ImageCategory) -> bool {
        if self.local || !is_uf2_filename(&self.name) {
            return true;
        }
        let variant = board_catalog::filename_variant(&self.name);
        image_category(variant, &self.hints) == category
            && (category == ImageCategory::Application || !self.unclassified_bootloader_source())
    }

    pub(super) fn validate_uf2_selection(
        &self,
        category: ImageCategory,
        policy: ConfirmationPolicy,
    ) -> Result<(), String> {
        // A manually chosen file can have a conflicting name. Planning still checks
        // the selected purpose against the bytes and every target.
        if policy == ConfirmationPolicy::Standard
            && !firmware_page_matches(
                Mode::Uf2,
                category,
                &self.name,
                &self.hints,
                std::iter::empty(),
                false,
                policy,
            )
        {
            return Err(tr("firmware.error.image_method_mismatch"));
        }
        if !is_uf2_filename(&self.name) {
            return Err(tr("firmware.error.uf2_required"));
        }
        Ok(())
    }

    pub(super) fn unclassified_bootloader_source(&self) -> bool {
        !self.local
            && self.acquisition_policy == source::BootloaderNamePolicy::AllowUnclassified
            && !source::is_bootloader_update(self.name.rsplit('/').next().unwrap_or(&self.name))
    }

    pub(super) fn configured_opendfu<'a>(
        &self,
        catalog: &'a board_catalog::Catalog,
    ) -> Option<&'a board_catalog::OpenDfuTarget> {
        catalog
            .opendfu_targets
            .iter()
            .find(|target| self.resource.as_deref() == Some(&target.firmware))
    }
}

struct LocalFirmwareRequest {
    mode: Mode,
    destination: Option<ImageDestination>,
    groups: Vec<ota_batch::OtaBatchGroup>,
}

pub(super) fn single_firmware_path(
    mut paths: impl ExactSizeIterator<Item = PathBuf>,
) -> Result<PathBuf, String> {
    if paths.len() != 1 {
        return Err(tr("firmware.error.single_local_file"));
    }
    Ok(paths.next().unwrap())
}

pub(super) fn load_local_image(path: PathBuf, cancel: &AtomicBool) -> Result<Image, String> {
    let metadata =
        std::fs::metadata(&path).map_err(|error| format!("{}: {error}", path.display()))?;
    if !metadata.is_file() {
        return Err(tr("firmware.error.local_file_required"));
    }
    load_image(Resource::File(path), cancel)
}

impl Workbench {
    pub(super) fn choose_firmware(&mut self, cx: &mut Context<Self>) {
        if self.shutting_down || self.flash.busy() {
            return;
        }
        let mode = self.flash_mode();
        let destination = self.flash.destination(mode);
        if let Some(destination) = &destination {
            self.flash.explicit_image_intent(destination);
        } else if mode != Mode::Esb || self.flash.group_generations.is_empty() {
            return;
        }
        // A picker may stay open while defaults or device observations arrive.
        // Freeze every selected group now, without treating default completion as an edit.
        let groups = if mode == Mode::Esb {
            self.flash.ota_batch_scope()
        } else {
            Vec::new()
        };
        let request = LocalFirmwareRequest {
            mode,
            destination,
            groups,
        };
        self.flash.activity_origin = mode;
        self.flash.ble_activity = mode == Mode::Ble;
        let dialog = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: mode == Mode::Esb,
            prompt: Some(tr("firmware.image.choose_title").into()),
        });
        self.flash.chooser = Some(cx.spawn(async move |this, cx| {
            let chosen = dialog.await;
            let _ = this.update(cx, |this, cx| {
                this.flash.chooser = None;
                if this.shutting_down {
                    cx.notify();
                    return;
                }
                match chosen {
                    Ok(Ok(Some(paths))) => this.load_local_firmware(request, paths.into_iter()),
                    Ok(Err(error)) => this.flash.set_error(mode, error.to_string()),
                    Err(error) => this.flash.set_error(mode, error.to_string()),
                    _ => {}
                }
                cx.notify();
            });
        }));
    }

    pub(in crate::application) fn drop_firmware(
        &mut self,
        paths: &ExternalPaths,
        cx: &mut Context<Self>,
    ) {
        if self.shutting_down
            || self.flash.busy()
            || !matches!(self.active_page, FeaturePage::Uf2 | FeaturePage::Ota)
        {
            return;
        }
        let mode = self.flash_mode();
        let request = LocalFirmwareRequest {
            mode,
            destination: self.flash.destination(mode),
            groups: if mode == Mode::Esb {
                self.flash.ota_batch_scope()
            } else {
                Vec::new()
            },
        };
        self.load_local_firmware(request, paths.paths().iter().cloned());
        cx.notify();
    }

    fn load_local_firmware(
        &mut self,
        request: LocalFirmwareRequest,
        paths: impl ExactSizeIterator<Item = PathBuf>,
    ) {
        if self.shutting_down || self.flash.busy() {
            return;
        }
        if request.mode == Mode::Esb && paths.len() > 1 {
            let mut groups = request.groups;
            if groups.is_empty() {
                self.flash
                    .set_error(request.mode, tr("firmware.error.query_select_first"));
                return;
            }
            self.flash.begin_ota_batch(&mut groups);
            let paths = match ota_batch::distinct_batch_paths(paths) {
                Ok(paths) => paths,
                Err(error) => {
                    self.flash.set_error(request.mode, error);
                    return;
                }
            };
            let catalog = self.flash.catalog.clone();
            let esb_category = self.flash.esb_category;
            self.flash.ota_batch_inflight = true;
            self.flash.ota_batch_cancelled = false;
            self.start_flash_job_for(request.mode, ActivityKind::Preparation, move |cancel, _| {
                ota_batch::prepare_ota_batch(paths, groups, esb_category, catalog, cancel)
                    .map(Payload::OtaBatch)
            });
            if self.flash.job.is_none() {
                self.flash.ota_batch_inflight = false;
            }
            return;
        }
        let Some(destination) = request.destination else {
            self.flash
                .set_error(request.mode, tr("firmware.error.query_select_first"));
            return;
        };
        if !self.flash.destination_exists(&destination) {
            return;
        }
        let path = match single_firmware_path(paths) {
            Ok(path) => path,
            Err(error) => {
                self.flash.set_error(request.mode, error);
                return;
            }
        };
        self.flash.explicit_image_intent(&destination);
        // Revoke the previous confirmation even if this file fails validation.
        self.flash.clear_review();
        self.start_flash_job_for(request.mode, ActivityKind::Preparation, move |cancel, _| {
            load_local_image(path, cancel).map(|image| Payload::Images(destination, vec![image]))
        });
    }

    pub(super) fn load_configured_image(&mut self, path: Resource) {
        if self.shutting_down || self.flash.busy() {
            return;
        }
        let Some(destination) = self.flash.destination(self.flash_mode()) else {
            return;
        };
        self.flash.explicit_image_intent(&destination);
        self.flash.clear_review();
        self.start_flash_job(move |cancel, _| {
            load_image(path, cancel).map(|image| Payload::Images(destination, vec![image]))
        });
    }

    pub(super) fn candidate_allowed(
        &self,
        name: &str,
        hints: &[board_catalog::FirmwareHint],
        archive: bool,
    ) -> bool {
        let targets = self.flash.targets.iter().filter(|target| {
            self.flash
                .selected_targets
                .contains(&ota_target_key(target))
                && self.flash.active_group.as_deref() == Some(ota_assignment_key(target).as_str())
        });
        let mode = self.flash_mode();
        firmware_page_matches(
            mode,
            self.flash.category_for(mode),
            name,
            hints,
            targets,
            archive,
            ConfirmationPolicy::from_preference(self.preferences.minimal_firmware_confirmation),
        )
    }

    pub(super) fn validate_page_image(&self, image: &Image) -> Result<(), String> {
        if self.flash_mode() == Mode::Uf2 {
            return image.validate_uf2_selection(
                self.flash.category,
                ConfirmationPolicy::from_preference(self.preferences.minimal_firmware_confirmation),
            );
        }
        if self.candidate_allowed(&image.name, &image.hints, false) {
            Ok(())
        } else {
            Err(tr("firmware.error.image_method_mismatch"))
        }
    }

    pub(super) fn flash_filter_targets(&self) -> Vec<FirmwareFilterTarget> {
        let mut targets = Vec::new();
        match self.flash_mode() {
            Mode::Esb => {
                for target in &self.flash.targets {
                    if self
                        .flash
                        .selected_targets
                        .contains(&ota_target_key(target))
                        && self.flash.active_group.as_deref()
                            == Some(ota_assignment_key(target).as_str())
                    {
                        let kind = if target.id == esb_ota::RECEIVER_ID {
                            board_catalog::EsbOtaKind::Receiver
                        } else {
                            board_catalog::EsbOtaKind::Tracker
                        };
                        if self.flash.esb_category == ImageCategory::Bootloader {
                            if let Some(spec) = self.flash.catalog.as_ref().and_then(|catalog| {
                                catalog
                                    .esb_bootloader_spec(kind, &target.info.board_target)
                                    .ok()
                            }) {
                                targets.push((spec.bootloader_board.to_ascii_lowercase(), None));
                            }
                            continue;
                        }
                        let board = board_catalog::canonical_board(&target.info.board_target);
                        if board.is_empty() {
                            continue;
                        }
                        targets.push((board, Some(kind)));
                    }
                }
            }
            Mode::Uf2 => {
                if let Some(catalog) = &self.flash.catalog {
                    for volume in &self.flash.volumes {
                        if !self.flash.selected_volumes.contains(&volume.identity) {
                            continue;
                        }
                        if let Some(preset) =
                            catalog.preset_for_volume(&volume.label, volume.board_id.as_deref())
                        {
                            if self.flash.category == ImageCategory::Bootloader {
                                if let Some(board) = &preset.bootloader_board {
                                    targets.push((board.to_ascii_lowercase(), None));
                                    continue;
                                }
                                if preset.targets.is_empty() {
                                    targets
                                        .push((board_catalog::canonical_board(&preset.key), None));
                                }
                            }
                            for target in &preset.targets {
                                if self.flash.category == ImageCategory::Bootloader
                                    && preset.bootloader.is_none()
                                    && !target.has_bootloader_pin()
                                {
                                    continue;
                                }
                                targets.push((
                                    board_catalog::canonical_board(
                                        target.name.as_deref().unwrap_or(&preset.key),
                                    ),
                                    target.esb_ota_kind,
                                ));
                            }
                        }
                    }
                }
            }
            Mode::OpenDfu => {
                if let Some(catalog) = &self.flash.catalog {
                    for target in &catalog.opendfu_targets {
                        let board = board_catalog::canonical_board(&target.name);
                        if !board.is_empty() {
                            targets.push((board, Some(board_catalog::EsbOtaKind::Receiver)));
                        }
                    }
                }
            }
            Mode::Ble => {}
        }
        targets
    }
}
