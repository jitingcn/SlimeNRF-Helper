use super::*;
use crate::application::terminal::serial_display_name;

impl Workbench {
    #[inline(never)]
    fn flash_uf2_row(&self, volume: &uf2::Uf2Volume, cx: &mut Context<Self>) -> AnyElement {
        let identity = volume.identity.clone();
        let selected = self.flash.selected_volumes.contains(&identity);
        let disabled = self.flash.busy();
        let drive = format!(
            "{} · {}",
            uf2_drive_path(&volume.mount).display(),
            volume.label
        );
        let board = format!("Board-ID: {}", volume.board_id.as_deref().unwrap_or("?"));
        let label = SharedString::from(format!("{drive}\n{board}"));
        let primary = cx.theme().primary;
        Checkbox::new(SharedString::from(format!("uf2-target-{identity}")))
            .w_full()
            .min_w_0()
            .flex_shrink_0()
            .p_3()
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
                    .text_base()
                    .font_weight(FontWeight::SEMIBOLD)
                    .truncate()
                    .child(drive),
            )
            .child(div().text_sm().truncate().child(board))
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
    pub(super) fn flash_uf2_presets(
        &self,
        mut panel: Div,
        volume: &uf2::Uf2Volume,
        preset: &board_catalog::FlashPreset,
        cx: &mut Context<Self>,
    ) -> Div {
        for (target_index, path, target_name) in preset.firmware_candidates() {
            // Named variants may intentionally share one resource; None identifies the bootloader.
            let target_identity = preset
                .targets
                .get(target_index)
                .map(|target| target.name.as_deref().unwrap_or(preset.key.as_str()));
            // Legacy presets may store a bootloader upgrade in `firmware`.
            // The shared image predicate, not the configuration field, decides
            // which category exposes the configured file.
            panel = panel.children(
                self.flash_configured_button(
                    SharedString::from(format!(
                        "uf2-preset:{:?}:{target_identity:?}:{path:?}:{}",
                        volume.identity,
                        if self.flash.category == ImageCategory::Bootloader {
                            "bootloader"
                        } else {
                            "application"
                        }
                    ))
                    .into(),
                    format!(
                        "{} · {target_name}",
                        tr(if self.flash.category == ImageCategory::Bootloader {
                            "firmware.source.configured_bootloader"
                        } else {
                            "firmware.source.configured"
                        })
                    )
                    .into(),
                    path,
                    cx,
                ),
            );
        }
        panel
    }

    #[inline(never)]
    fn flash_dfu_port(&self, index: usize, cx: &mut Context<Self>) -> AnyElement {
        let busy = self.flash.busy();
        let port = &self.inventory.ports[index];
        let name = port.port_name.clone();
        let label = SharedString::from(format!(
            "{} · {}",
            port.port_name,
            self.serial_device_label(
                &port.port_name,
                serial_display_name(&port.port_name, &port.label)
            )
        ));
        context_button(
            Button::new(SharedString::from(format!("dfu-port-{name}")))
                .small()
                .w_full()
                .min_w_0()
                .accessibility_label(label.clone())
                .tooltip(self.serial_device_label(
                    &port.port_name,
                    format!("{} · {}", port.port_name, port.label),
                ))
                .child(div().w_full().min_w_0().truncate().text_left().child(label))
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
        let count = self.flash.selected_volumes.len();
        let guidance = if self.flash.volumes.is_empty() {
            tr("firmware.uf2.no_volume")
        } else if count == 0 {
            tr("firmware.uf2.select_help")
        } else {
            rust_i18n::t!("firmware.uf2.selected", count = count).to_string()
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
                            .text_base()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(tr("firmware.uf2.select_drives")),
                    )
                    .child(
                        Button::new("scan-uf2")
                            .small()
                            .icon(IconName::RefreshCw)
                            .label(tr("firmware.uf2.refresh"))
                            .disabled(busy || self.flash.volume_scan.is_some())
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.scan_flash_volumes();
                                cx.notify();
                            })),
                    ),
            )
            .child(
                div()
                    .id("uf2-drive-status")
                    .role(Role::Status)
                    .aria_label(guidance.clone())
                    .test_support()
                    .text_sm()
                    .whitespace_normal()
                    .child(guidance),
            );
        for volume in &self.flash.volumes {
            panel = panel.child(self.flash_uf2_row(volume, cx));
        }
        if !self.flash.volumes.is_empty() {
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
        let mut panel = flash_panel(cx).child(
            div()
                .text_sm()
                .font_weight(FontWeight::SEMIBOLD)
                .child(tr("firmware.step.select_devices")),
        );
        panel = panel
            .child(
                div()
                    .text_sm()
                    .child(tr("firmware.opendfu.select_port_help")),
            )
            .child(
                div()
                    .min_w_0()
                    .w_full()
                    .text_xs()
                    .text_color(cx.theme().muted_foreground)
                    .whitespace_normal()
                    .child(tr("firmware.opendfu.magnet_help")),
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
            );
        if self.inventory.ports.is_empty() {
            panel = panel.child(
                div()
                    .text_sm()
                    .whitespace_normal()
                    .child(tr("firmware.serial.connect_help")),
            );
        }
        for index in 0..self.inventory.ports.len() {
            panel = panel.child(self.flash_dfu_port(index, cx));
        }
        panel = panel.child(
            Button::new("dfu-enter")
                .label(tr("firmware.action.enter_holyiot_dfu"))
                .disabled(busy || self.flash.selected_port.is_none())
                .on_click(cx.listener(|this, _, _, cx| {
                    match this.flash_selected_port() {
                        Ok(port) => this.review_flash(Action::Enter(port)),
                        Err(error) => this.flash.set_error(this.flash_mode(), error),
                    }
                    cx.notify();
                })),
        );
        panel.into_any_element()
    }
}
