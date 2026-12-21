use crate::features::firmware::{bundled_resources::Resource, remote_config::RemoteConfig};
use serde::Deserialize;
use std::{collections::BTreeMap, sync::Arc};

mod filename_hints;
mod identities;
mod inventory;
mod loading;
pub use filename_hints::filename_variant;
pub(crate) use identities::{bootloader_board, strip_download_suffix};

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq, PartialOrd, Ord)]
#[serde(rename_all = "lowercase")]
pub enum EsbOtaKind {
    Tracker,
    Receiver,
}

#[derive(Clone, Debug, Default, Deserialize)]
pub struct FlashTarget {
    pub name: Option<String>,
    pub firmware: Option<Resource>,
    #[serde(default)]
    pub firmware_aliases: Vec<String>,
    #[serde(skip)]
    pub additional_firmware: Vec<Resource>,
    pub ota_firmware: Option<Resource>,
    pub esb_ota_kind: Option<EsbOtaKind>,
    pub esb_ota_firmware: Option<Resource>,
    pub esb_ota_mcuboot_firmware: Option<Resource>,
}
impl FlashTarget {
    pub fn image_for_bootloader(&self, bootloader: &str) -> Result<&Resource, String> {
        let path = match bootloader {
            "mcuboot" => self.esb_ota_mcuboot_firmware.as_ref(),
            "nrf5_opendfu" => {
                return Err(
                    "OpenDFU targets require serial HEX/Secure DFU; ESB OTA is not supported"
                        .into(),
                );
            }
            "adafruit_uf2" | "none" => self.esb_ota_firmware.as_ref().or(self.firmware.as_ref()),
            _ => return Err(format!("Unknown device bootloader: {bootloader}")),
        };
        path.ok_or_else(|| format!("No firmware configured for bootloader {bootloader}"))
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EsbBootloaderSpec {
    pub board_id: String,
    pub allowed_board_ids: Vec<String>,
    pub bootloader_board: String,
    pub mcu: slimenrf_firmware_image::image::Nrf52Chip,
    pub display_name: String,
    pub bootloader: Option<Resource>,
    pub additional_bootloaders: Vec<Resource>,
}

#[derive(Clone, Debug)]
pub struct FlashPreset {
    pub key: String,
    pub display_name: String,
    pub bootloader: Option<Resource>,
    pub bootloader_board: Option<String>,
    pub bootloader_mcu: Option<slimenrf_firmware_image::image::Nrf52Chip>,
    pub additional_bootloaders: Vec<Resource>,
    pub success: Option<String>,
    pub targets: Vec<FlashTarget>,
}

impl FlashPreset {
    /// Exact defaults and precomputed alternatives; iteration never performs I/O.
    pub fn firmware_candidates(&self) -> impl Iterator<Item = (usize, &Resource, &str)> {
        self.targets
            .iter()
            .enumerate()
            .flat_map(move |(index, target)| {
                target
                    .firmware
                    .iter()
                    .chain(&target.additional_firmware)
                    .map(move |resource| {
                        (
                            index,
                            resource,
                            target.name.as_deref().unwrap_or(&self.display_name),
                        )
                    })
            })
            .chain(
                self.bootloader
                    .iter()
                    .chain(&self.additional_bootloaders)
                    .map(move |resource| {
                        (self.targets.len(), resource, self.display_name.as_str())
                    }),
            )
    }
}

fn hw_default() -> u32 {
    52
}
fn app_default() -> u32 {
    1
}
fn sd_default() -> String {
    "0x00".into()
}
#[derive(Clone, Debug, Deserialize)]
pub struct OpenDfuTarget {
    pub name: String,
    pub firmware: Resource,
    #[serde(default = "hw_default")]
    pub hw_version: u32,
    #[serde(default = "app_default")]
    pub app_version: u32,
    #[serde(default = "sd_default")]
    pub sd_req: String,
    pub success: Option<String>,
}
#[derive(Clone, Debug)]
pub struct BleOtaTarget {
    pub package: Resource,
    pub display_name: String,
    pub success: Option<String>,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FirmwareHint {
    pub board_target: String,
    pub kind: Option<EsbOtaKind>,
    pub variant: String,
    pub mcuboot: bool,
    pub bootloader: bool,
}
#[derive(Clone, Debug)]
pub struct Catalog {
    pub poll_interval_seconds: f64,
    pub info_filename: String,
    pub board_volume_labels: Vec<String>,
    pub legacy_targets: BTreeMap<String, FlashPreset>,
    pub board_targets: BTreeMap<String, FlashPreset>,
    pub application_targets: BTreeMap<String, FlashPreset>,
    pub opendfu_targets: Vec<OpenDfuTarget>,
    pub ble_ota_targets: Vec<BleOtaTarget>,
    pub remote_firmware: Arc<RemoteConfig>,
}
impl Default for Catalog {
    fn default() -> Self {
        Self {
            poll_interval_seconds: 2.,
            info_filename: "INFO_UF2.TXT".into(),
            board_volume_labels: vec!["SLIMENRF".into()],
            legacy_targets: BTreeMap::new(),
            board_targets: BTreeMap::new(),
            application_targets: BTreeMap::new(),
            opendfu_targets: Vec::new(),
            ble_ota_targets: Vec::new(),
            remote_firmware: Arc::new(RemoteConfig::default()),
        }
    }
}
fn normalized(value: &str) -> String {
    value.trim().to_lowercase().replace('\\', "/")
}

impl Catalog {
    pub fn presets(&self) -> impl Iterator<Item = &FlashPreset> {
        self.legacy_targets
            .values()
            .chain(self.board_targets.values())
            .chain(self.application_targets.values())
    }
    pub fn preset_for_volume(&self, label: &str, board_id: Option<&str>) -> Option<&FlashPreset> {
        if let Some(board_id) = board_id {
            // Positive Board-ID metadata always outranks legacy volume labels.
            // An unrecognized ID must never select a different board by label.
            return self.board_targets.get(board_id);
        }
        self.legacy_targets.get(label)
    }
    pub fn ota_target(&self, kind: EsbOtaKind, board: &str) -> Result<&FlashTarget, String> {
        let board = board.trim();
        if board.is_empty() {
            return Err("Device did not report a board target".into());
        }
        let usable = |target: &&FlashTarget| {
            target.esb_ota_kind == Some(kind)
                && (target.firmware.is_some()
                    || target.esb_ota_firmware.is_some()
                    || !target.additional_firmware.is_empty()
                    || target.esb_ota_mcuboot_firmware.is_some())
        };
        // Exact target names always win over preset display/volume aliases.
        for preset in self.presets() {
            if let Some(target) = preset
                .targets
                .iter()
                .filter(usable)
                .find(|target| target.name.as_deref().unwrap_or(&preset.key) == board)
            {
                return Ok(target);
            }
        }
        let normalized_board = canonical_board(board);
        let mut matches = Vec::new();
        for preset in self.presets() {
            for target in preset.targets.iter().filter(usable) {
                if canonical_board(target.name.as_deref().unwrap_or(&preset.key))
                    == normalized_board
                    || normalized(&preset.key) == normalized_board
                    || normalized(&preset.display_name) == normalized_board
                {
                    matches.push(target);
                }
            }
        }
        match matches.as_slice() {
            [target] => Ok(target),
            [] => Err(format!("No {kind:?} firmware configured for board {board}")),
            _ => Err(format!(
                "Board alias {board} is ambiguous; use the device's exact board target"
            )),
        }
    }

    /// Resolves a queried ESB target to its unique bootloader board/MCU/Board-ID spec.
    ///
    /// Inspects only `board_targets` presets with explicit `bootloader_board` and
    /// `bootloader_mcu`, preventing legacy or historical duplicate entries from causing
    /// ambiguity or widening bootloader compatibility.
    pub fn esb_bootloader_spec(
        &self,
        kind: EsbOtaKind,
        board: &str,
    ) -> Result<EsbBootloaderSpec, String> {
        let board = board.trim();
        if board.is_empty() {
            return Err("Device did not report a board target".into());
        }
        let normalized_board = canonical_board(board);
        let mut matches = Vec::new();
        for preset in self.board_targets.values() {
            let (Some(bootloader_board), Some(mcu)) =
                (preset.bootloader_board.as_deref(), preset.bootloader_mcu)
            else {
                continue;
            };
            let exact_target = preset.targets.iter().any(|target| {
                target.esb_ota_kind == Some(kind)
                    && canonical_board(target.name.as_deref().unwrap_or(&preset.key))
                        == normalized_board
            });
            let promicro_variant = kind == EsbOtaKind::Tracker
                && preset.key == "nRF52840-SlimeNRFTracker-ProMicro"
                && normalized_board.starts_with("promicro_uf2/nrf52840/");
            let xiao_tracker = kind == EsbOtaKind::Tracker
                && normalized_board == "xiao_ble/nrf52840"
                && preset.key == "nRF52840-SeeedXiao-v1";
            let r3_tracker = kind == EsbOtaKind::Tracker
                && normalized_board == "slimenrf_r3/nrf52840/uf2"
                && preset.key == "nRF52840-SlimeNRFTracker-R3";
            if exact_target || promicro_variant || xiao_tracker || r3_tracker {
                matches.push((preset, bootloader_board, mcu));
            }
        }
        match matches.as_slice() {
            [(preset, bootloader_board, mcu)] => {
                let mut allowed_board_ids = vec![preset.key.clone()];
                if preset.key == "nRF52840-SlimeNRFTracker-ProMicro"
                    && normalized_board.starts_with("promicro_uf2/")
                {
                    allowed_board_ids.push("nRF52840-nicenano".into());
                }
                Ok(EsbBootloaderSpec {
                    board_id: preset.key.clone(),
                    allowed_board_ids,
                    bootloader_board: (*bootloader_board).to_owned(),
                    mcu: *mcu,
                    display_name: preset.display_name.clone(),
                    bootloader: preset.bootloader.clone(),
                    additional_bootloaders: preset.additional_bootloaders.clone(),
                })
            }
            [] => Err(format!(
                "No bootloader identity is configured for {kind:?} board {board}"
            )),
            _ => Err(format!(
                "Bootloader board mapping for {kind:?} board {board} is ambiguous"
            )),
        }
    }
}

/// Explicit historical configuration aliases, not a fuzzy hardware guess.
pub fn canonical_board(board: &str) -> String {
    let value = normalized(board);
    match value.as_str() {
        "holyiot-21017" => "holyiot_21017/nrf52840".into(),
        "xiao_ble/nrf52840-receiver" => "xiao_ble/nrf52840".into(),
        _ => value,
    }
}

pub fn valid_filename(name: &str) -> bool {
    !name.is_empty() && name != "." && name != ".." && !name.contains(['/', '\\', ':', '\0'])
}

#[cfg(test)]
mod tests;
