use super::*;
use crate::application::terminal::serial_display_name;
use crate::domain::SerialPortKind;

impl Workbench {
    #[inline(never)]
    fn flash_uf2_row(&self, volume: &uf2::Uf2Volume, cx: &mut Context<Self>) -> AnyElement {
        let identity = volume.identity.clone();
        let selected = self.flash.selected_volumes.contains(&identity);
        let disabled = self.flash.busy();
        let preset = self.flash.catalog.as_ref().and_then(|catalog| {
            catalog.preset_for_volume(&volume.label, volume.board_id.as_deref())
        });
        let drive = format!(
            "{} · {}",
            uf2_drive_path(&volume.mount).display(),
            volume.label
        );
        let board_title = preset
            .filter(|preset| !preset.display_name.is_empty() && preset.display_name != preset.key)
            .map(|preset| preset.display_name.as_str())
            .or(volume.model.as_deref());
        let board = format!("Board-ID: {}", volume.board_id.as_deref().unwrap_or("?"));
        let mut details_parts = Vec::new();
        if let Some(title) = board_title {
            details_parts.push(title.to_owned());
        }
        details_parts.push(board.clone());
        if let Some(bl_ver) = volume.bootloader_version.as_deref() {
            details_parts.push(format!(
                "{}: {bl_ver}",
                tr("firmware.metadata.bootloader_version")
            ));
        }
        let details = details_parts.join(" · ");
        let mut tooltip_lines = vec![drive.clone()];
        if let Some(title) = board_title {
            tooltip_lines.push(title.to_owned());
        }
        tooltip_lines.push(board);
        if let Some(bl_ver) = volume.bootloader_version.as_deref() {
            tooltip_lines.push(format!(
                "{}: {bl_ver}",
                tr("firmware.metadata.bootloader_version")
            ));
        }
        let label = SharedString::from(tooltip_lines.join("\n"));
        let primary = cx.theme().primary;
        let mut top_row = div()
            .w_full()
            .min_w_0()
            .flex()
            .items_center()
            .justify_between()
            .gap_2()
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .text_sm()
                    .font_weight(FontWeight::SEMIBOLD)
                    .truncate()
                    .child(drive),
            );
        let mut badges = div().flex().flex_shrink_0().items_center().gap_1();
        if let Some(chip) = preset.and_then(|preset| preset.bootloader_mcu) {
            badges = badges.child(flash_badge(
                chip_label(chip),
                cx.theme().border.opacity(0.5),
                cx.theme().muted_foreground,
            ));
        }
        if preset.is_some() {
            badges = badges.child(flash_badge(
                tr("firmware.uf2.board_recognized"),
                cx.theme().success.opacity(0.14),
                cx.theme().success,
            ));
        } else {
            badges = badges.child(flash_badge(
                tr("firmware.uf2.board_unrecognized"),
                cx.theme().warning.opacity(0.16),
                cx.theme().warning,
            ));
        }
        top_row = top_row.child(badges);
        Checkbox::new(SharedString::from(format!("uf2-target-{identity}")))
            .w_full()
            .min_w_0()
            .flex_shrink_0()
            .p_2p5()
            .rounded_md()
            .border_1()
            .border_color(if selected { primary } else { cx.theme().input })
            .bg(if selected {
                cx.theme().accent
            } else {
                cx.theme().background
            })
            .when(!disabled, |row| {
                row.hover(|style| style.border_color(primary))
            })
            .accessibility_label(label.clone())
            .tooltip(label)
            .child(
                div()
                    .w_full()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(top_row)
                    .child(
                        div()
                            .w_full()
                            .min_w_0()
                            .text_xs()
                            .text_color(cx.theme().muted_foreground)
                            .truncate()
                            .child(details),
                    ),
            )
            .checked(selected)
            .disabled(disabled)
            .on_click(cx.listener(move |this, checked: &bool, _, cx| {
                let changed = if *checked {
                    this.flash.selected_volumes.insert(identity.clone())
                } else {
                    this.flash.selected_volumes.remove(&identity)
                };
                if changed {
                    this.flash.uf2_selection_generation += 1;
                    this.flash.clear_review();
                    cx.notify();
                }
            }))
            .into_any_element()
    }

    #[inline(never)]
    pub(super) fn flash_uf2_preset_group(
        &self,
        preset: &board_catalog::FlashPreset,
        id_prefix: &str,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let mut buttons = Vec::new();
        for (target_index, path, target_name) in preset.firmware_candidates() {
            let target = preset.targets.get(target_index);
            // Named variants may intentionally share one resource; None identifies the bootloader.
            let target_identity =
                target.map(|target| target.name.as_deref().unwrap_or(preset.key.as_str()));
            let role_badge = if self.flash.category == ImageCategory::Bootloader {
                Some(SharedString::from(tr("firmware.variant.bootloader")))
            } else {
                target.and_then(|target| target.esb_ota_kind).map(|kind| {
                    SharedString::from(ota_role_label_for_receiver(
                        kind == board_catalog::EsbOtaKind::Receiver,
                    ))
                })
            };
            let accessibility_suffix = SharedString::from(format!(
                "{} · {target_name}",
                tr(if self.flash.category == ImageCategory::Bootloader {
                    "firmware.source.configured_bootloader"
                } else {
                    "firmware.source.configured"
                })
            ));
            // Legacy presets may store a bootloader upgrade in `firmware`.
            // The shared image predicate, not the configuration field, decides
            // which category exposes the configured file.
            if let Some(button) = self.flash_configured_choice(
                SharedString::from(format!(
                    "{id_prefix}:{:?}:{target_identity:?}:{path:?}:{}",
                    preset.key,
                    if self.flash.category == ImageCategory::Bootloader {
                        "bootloader"
                    } else {
                        "application"
                    }
                ))
                .into(),
                accessibility_suffix,
                SharedString::from(target_name.to_owned()),
                role_badge,
                path,
                cx,
            ) {
                buttons.push(button);
            }
        }
        if buttons.is_empty() {
            return None;
        }
        let mut header = div()
            .w_full()
            .min_w_0()
            .flex()
            .items_center()
            .justify_between()
            .gap_2()
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .text_xs()
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(cx.theme().muted_foreground)
                    .truncate()
                    .child(preset.display_name.clone()),
            );
        if let Some(chip) = preset.bootloader_mcu {
            header = header.child(flash_badge(
                chip_label(chip),
                cx.theme().border.opacity(0.45),
                cx.theme().muted_foreground,
            ));
        }
        let mut group = div()
            .w_full()
            .min_w_0()
            .flex()
            .flex_col()
            .gap_1p5()
            .child(header);
        for button in buttons {
            group = group.child(button);
        }
        Some(group.into_any_element())
    }

    #[inline(never)]
    fn flash_dfu_port(&self, index: usize, cx: &mut Context<Self>) -> AnyElement {
        let busy = self.flash.busy();
        let port = &self.inventory.ports[index];
        let name = port.port_name.clone();
        let is_bootloader = port.is_open_dfu_bootloader()
            && crate::domain::console_port_allowed(port, &self.inventory);
        let display_name = self.serial_device_label(
            &port.port_name,
            serial_display_name(&port.port_name, &port.label),
        );
        let label = SharedString::from(format!("{} · {display_name}", port.port_name));
        let mut meta = Vec::new();
        match port.kind {
            SerialPortKind::Usb => meta.push(tr("firmware.serial_dfu.port_kind.usb")),
            SerialPortKind::Bluetooth => meta.push(tr("firmware.serial_dfu.port_kind.bluetooth")),
            SerialPortKind::Pci => meta.push(tr("firmware.serial_dfu.port_kind.pci")),
            SerialPortKind::Unknown => {}
        }
        if let (Some(vid), Some(pid)) = (port.vid, port.pid) {
            meta.push(format!("{vid:04X}:{pid:04X}"));
        }
        if let Some(product) = port
            .product
            .as_deref()
            .filter(|value| !value.trim().is_empty() && value.trim() != display_name.trim())
        {
            meta.push(product.trim().to_owned());
        }
        let badge = if is_bootloader {
            flash_badge(
                tr("firmware.opendfu.bootloader_ready"),
                cx.theme().success.opacity(0.16),
                cx.theme().success,
            )
        } else {
            flash_badge(
                tr("firmware.opendfu.running_port"),
                cx.theme().border.opacity(0.45),
                cx.theme().muted_foreground,
            )
        };
        context_button(
            Button::new(SharedString::from(format!("dfu-port-{name}")))
                .small()
                .h_auto()
                .py_2()
                .w_full()
                .min_w_0()
                .accessibility_label(label.clone())
                .tooltip(self.serial_device_label(
                    &port.port_name,
                    format!("{} · {}", port.port_name, port.label),
                ))
                .child(
                    div()
                        .w_full()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .gap_1()
                        .text_left()
                        .child(
                            div()
                                .w_full()
                                .min_w_0()
                                .flex()
                                .items_center()
                                .justify_between()
                                .gap_2()
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .text_sm()
                                        .font_weight(FontWeight::MEDIUM)
                                        .truncate()
                                        .child(label),
                                )
                                .child(badge),
                        )
                        .when(!meta.is_empty(), |col| {
                            col.child(
                                div()
                                    .w_full()
                                    .min_w_0()
                                    .text_xs()
                                    .text_color(cx.theme().muted_foreground)
                                    .truncate()
                                    .child(meta.join(" · ")),
                            )
                        }),
                )
                .disabled(busy),
            self.flash.selected_port.as_ref() == Some(&name),
            cx,
        )
        .on_click(cx.listener(move |this, _, _, cx| {
            this.flash.selected_port = Some(name.clone());
            this.flash.review = None;
            cx.notify();
        }))
        .into_any_element()
    }

    #[inline(never)]
    pub(super) fn flash_uf2_targets(&self, cx: &mut Context<Self>) -> AnyElement {
        let busy = self.flash.busy();
        let total = self.flash.volumes.len();
        let count = self.flash.selected_volumes.len();
        let guidance = if total == 0 {
            tr("firmware.uf2.no_volume")
        } else if count == 0 {
            tr("firmware.uf2.select_help")
        } else {
            rust_i18n::t!("firmware.uf2.selected", count = count).to_string()
        };
        let mut header_actions = div().flex().flex_wrap().items_center().gap_1();
        if total > 1 {
            header_actions = header_actions
                .child(
                    Button::new("uf2-select-all")
                        .small()
                        .ghost()
                        .label(tr("firmware.uf2.select_all"))
                        .disabled(busy || count == total)
                        .on_click(cx.listener(|this, _, _, cx| {
                            let before = this.flash.selected_volumes.len();
                            this.flash.selected_volumes.extend(
                                this.flash
                                    .volumes
                                    .iter()
                                    .map(|volume| volume.identity.clone()),
                            );
                            if this.flash.selected_volumes.len() != before {
                                this.flash.uf2_selection_generation += 1;
                                this.flash.clear_review();
                                cx.notify();
                            }
                        })),
                )
                .child(
                    Button::new("uf2-clear-selection")
                        .small()
                        .ghost()
                        .label(tr("common.action.clear_selection"))
                        .disabled(busy || count == 0)
                        .on_click(cx.listener(|this, _, _, cx| {
                            if !this.flash.selected_volumes.is_empty() {
                                this.flash.selected_volumes.clear();
                                this.flash.uf2_selection_generation += 1;
                                this.flash.clear_review();
                                cx.notify();
                            }
                        })),
                );
        }
        header_actions = header_actions.child(
            Button::new("scan-uf2")
                .small()
                .icon(IconName::RefreshCw)
                .label(tr("firmware.uf2.refresh"))
                .disabled(busy || self.flash.volume_scan.is_some())
                .on_click(cx.listener(|this, _, _, cx| {
                    this.scan_flash_volumes();
                    cx.notify();
                })),
        );
        let mut title_row = div().flex().items_center().gap_2().child(
            div()
                .text_base()
                .font_weight(FontWeight::SEMIBOLD)
                .child(tr("firmware.uf2.select_drives")),
        );
        if total > 0 {
            title_row = title_row.child(flash_badge(
                format!("{count} / {total}"),
                if count > 0 {
                    cx.theme().primary.opacity(0.16)
                } else {
                    cx.theme().border.opacity(0.45)
                },
                if count > 0 {
                    cx.theme().primary
                } else {
                    cx.theme().muted_foreground
                },
            ));
        }
        let mut panel = flash_panel(cx)
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .child(title_row)
                    .child(header_actions),
            )
            .child(
                div()
                    .id("uf2-drive-status")
                    .role(Role::Status)
                    .aria_label(guidance.clone())
                    .test_support()
                    .text_xs()
                    .text_color(cx.theme().muted_foreground)
                    .whitespace_normal()
                    .child(guidance),
            );
        if total == 0 {
            panel = panel.child(
                div()
                    .min_w_0()
                    .w_full()
                    .p_2p5()
                    .rounded_md()
                    .border_1()
                    .border_color(cx.theme().border.opacity(0.6))
                    .bg(cx.theme().background)
                    .flex()
                    .flex_col()
                    .gap_1()
                    .text_xs()
                    .text_color(cx.theme().muted_foreground)
                    .whitespace_normal()
                    .child(
                        div()
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(cx.theme().foreground)
                            .child(tr("firmware.uf2.empty_steps_title")),
                    )
                    .child(tr("firmware.uf2.empty_step_reset"))
                    .child(tr("firmware.uf2.empty_step_serial")),
            );
        }
        for volume in &self.flash.volumes {
            panel = panel.child(self.flash_uf2_row(volume, cx));
        }
        if total > 0 {
            panel = panel.child(
                div().flex().justify_end().child(
                    Button::new("uf2-reboot")
                        .small()
                        .ghost()
                        .label(tr("firmware.action.exit_dfu"))
                        .disabled(busy || count == 0)
                        .on_click(cx.listener(|this, _, _, cx| {
                            let volumes = this.flash.selected_live_volumes();
                            if !volumes.is_empty() {
                                this.review_flash(Action::Reboot(volumes));
                            }
                            cx.notify();
                        })),
                ),
            );
        }
        panel.into_any_element()
    }

    #[inline(never)]
    pub(super) fn flash_dfu_targets(&self, cx: &mut Context<Self>) -> AnyElement {
        let busy = self.flash.busy();
        let mut bootloader_indices = Vec::new();
        let mut other_indices = Vec::new();
        for (index, port) in self.inventory.ports.iter().enumerate() {
            if port.is_open_dfu_bootloader()
                && crate::domain::console_port_allowed(port, &self.inventory)
            {
                bootloader_indices.push(index);
            } else {
                other_indices.push(index);
            }
        }
        let selected_port = self.flash_selected_port().ok();
        let selected_is_bootloader = selected_port.as_ref().is_some_and(|port| {
            port.is_open_dfu_bootloader()
                && crate::domain::console_port_allowed(port, &self.inventory)
        });
        let status_badge = if !bootloader_indices.is_empty() {
            flash_badge(
                tr("firmware.opendfu.bootloader_ready"),
                cx.theme().success.opacity(0.16),
                cx.theme().success,
            )
        } else {
            flash_badge(
                tr("firmware.opendfu.awaiting_bootloader"),
                cx.theme().border.opacity(0.45),
                cx.theme().muted_foreground,
            )
        };
        let mut panel = flash_panel(cx)
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(
                                div()
                                    .text_base()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .child(tr("firmware.step.select_devices")),
                            )
                            .child(status_badge),
                    )
                    .child(
                        Button::new("dfu-refresh")
                            .small()
                            .icon(IconName::RefreshCw)
                            .label(tr("firmware.serial.refresh"))
                            .disabled(busy)
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.scan_inventory(cx);
                                this.flash.selected_port = None;
                                cx.notify();
                            })),
                    ),
            )
            .child(
                div()
                    .text_xs()
                    .text_color(cx.theme().muted_foreground)
                    .whitespace_normal()
                    .child(tr("firmware.opendfu.select_port_help")),
            );
        if self.inventory.ports.is_empty() {
            panel = panel.child(
                div()
                    .min_w_0()
                    .w_full()
                    .p_2p5()
                    .rounded_md()
                    .border_1()
                    .border_color(cx.theme().border.opacity(0.6))
                    .bg(cx.theme().background)
                    .text_xs()
                    .text_color(cx.theme().muted_foreground)
                    .whitespace_normal()
                    .child(tr("firmware.serial.connect_help")),
            );
        } else {
            for index in bootloader_indices.into_iter().chain(other_indices) {
                panel = panel.child(self.flash_dfu_port(index, cx));
            }
        }
        if selected_is_bootloader {
            panel = panel.child(
                div()
                    .min_w_0()
                    .w_full()
                    .p_2p5()
                    .rounded_md()
                    .border_1()
                    .border_color(cx.theme().success.opacity(0.5))
                    .bg(cx.theme().success.opacity(0.08))
                    .text_xs()
                    .text_color(cx.theme().foreground)
                    .whitespace_normal()
                    .child(tr("firmware.opendfu.ready_to_flash")),
            );
        }
        panel = panel.child(
            div()
                .min_w_0()
                .w_full()
                .pt_2()
                .border_t_1()
                .border_color(cx.theme().border.opacity(0.6))
                .flex()
                .flex_col()
                .gap_2()
                .child(
                    Button::new("dfu-enter")
                        .small()
                        .label(tr("firmware.action.enter_holyiot_dfu"))
                        .disabled(
                            busy || self.flash.selected_port.is_none() || selected_is_bootloader,
                        )
                        .on_click(cx.listener(|this, _, _, cx| {
                            match this.flash_selected_port() {
                                Ok(port) => this.review_flash(Action::Enter(port)),
                                Err(error) => this.flash.set_error(this.flash_mode(), error),
                            }
                            cx.notify();
                        })),
                )
                .child(
                    div()
                        .min_w_0()
                        .w_full()
                        .text_xs()
                        .text_color(cx.theme().muted_foreground)
                        .whitespace_normal()
                        .child(tr("firmware.opendfu.magnet_help")),
                ),
        );
        panel.into_any_element()
    }
}
