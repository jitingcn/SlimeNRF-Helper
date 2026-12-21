use super::*;

// Preserve every frozen assignment, including different images with identical filenames.
// Only the receiver presentation is regrouped; execution order stays in OtaPlanGroup.
pub(super) fn ota_confirmation_receivers(
    groups: &[OtaPlanGroup],
) -> std::collections::BTreeMap<&str, Vec<(usize, &OtaPlanGroup)>> {
    let mut receivers = std::collections::BTreeMap::<_, Vec<_>>::new();
    for (index, group) in groups.iter().enumerate() {
        if let Some(target) = group.targets.first() {
            receivers
                .entry(target.receiver.key.as_str())
                .or_default()
                .push((index, group));
        }
    }
    receivers
}

impl FlashState {
    fn review_requires_risk(&self) -> bool {
        self.review_policy == ConfirmationPolicy::Minimal
            && self.review_compatibility != Compatibility::Matched
            && self.review.as_ref().is_some_and(Action::is_firmware_update)
    }

    fn review_acknowledged(&self) -> bool {
        if self.review_requires_risk() {
            self.risk_acknowledged
        } else {
            self.acknowledged
        }
    }

    pub(super) fn take_confirmed_action(&mut self) -> Option<Action> {
        if self.busy() || !self.review_acknowledged() {
            return None;
        }
        let mut action = self.review.take()?;
        let approval = if self.review_policy == ConfirmationPolicy::Minimal
            && self.review_compatibility != Compatibility::Matched
            && action.is_firmware_update()
        {
            firmware_update::CompatibilityApproval::RiskAccepted
        } else {
            firmware_update::CompatibilityApproval::Standard
        };
        action.approve(approval);
        self.acknowledged = false;
        self.risk_acknowledged = false;
        if matches!(action, Action::EsbGroups(_)) {
            self.ota_presentation = OtaPresentation::Running;
        }
        Some(action)
    }
}

impl Workbench {
    pub(super) fn review_flash(&mut self, action: Action) {
        if matches!(action, Action::Ble(..)) && !self.preferences.advanced_features {
            return;
        }
        self.flash.batch_review = false;
        self.flash.review_policy =
            ConfirmationPolicy::from_preference(self.preferences.minimal_firmware_confirmation);
        self.flash.review_compatibility =
            planning::action_compatibility(&action, self.flash.catalog.as_ref());
        self.flash.risk_acknowledged = false;
        self.flash.review = Some(action);
        self.flash.acknowledged = false;
        self.flash.error = None;
    }

    pub(super) fn start_firmware_action(
        &mut self,
        mut action: Action,
        approval: firmware_update::CompatibilityApproval,
    ) {
        if self.shutting_down || self.flash.busy() {
            return;
        }
        action.approve(approval);
        if matches!(action, Action::EsbGroups(_)) {
            self.flash.ota_presentation = OtaPresentation::Running;
        }
        self.reserve_flash_action(action);
    }

    #[inline(never)]
    pub(super) fn flash_review_controls(&self, cx: &mut Context<Self>) -> AnyElement {
        if self.flash.review.is_some() {
            return div().into_any_element();
        }
        let busy = self.flash.busy();
        let uf2 = self.flash_mode() == Mode::Uf2;
        let readiness = self.selected_flash_action();
        let batch_available = uf2
            && !busy
            && readiness
                .as_ref()
                .is_ok_and(|action| self.flash.batch_board(action).is_some());
        let immediate = self.preferences.minimal_firmware_confirmation
            && readiness.as_ref().is_ok_and(|action| {
                action.is_firmware_update()
                    && !action.is_esb_bootloader()
                    && planning::action_compatibility(action, self.flash.catalog.as_ref())
                        == Compatibility::Matched
            });
        let disabled_reason = if self.flash.querying() {
            Some(tr("firmware.query.reading"))
        } else if uf2 && self.flash.selected_volumes.is_empty() {
            Some(tr("firmware.uf2.select_first"))
        } else {
            readiness.as_ref().err().cloned()
        };
        let disabled = busy || readiness.is_err();
        let rendered_action = if immediate { readiness.ok() } else { None };
        let rendered_source_revision = self.flash.source_revision;
        let mut actions = div().flex().child(
            Button::new("flash-review")
                .label(tr(if immediate {
                    "firmware.action.start_update"
                } else {
                    "firmware.action.review"
                }))
                .primary()
                .when(!cx.theme().is_dark(), |button| button.outline())
                .disabled(disabled)
                .on_click(cx.listener(move |this, _, _, cx| {
                    match this.selected_flash_action() {
                        Ok(action) => {
                            let matched = this.preferences.minimal_firmware_confirmation
                                && action.is_firmware_update()
                                && !action.is_esb_bootloader()
                                && planning::action_compatibility(
                                    &action,
                                    this.flash.catalog.as_ref(),
                                ) == Compatibility::Matched;
                            if immediate
                                && rendered_source_revision == this.flash.source_revision
                                && matched
                                && rendered_action
                                    .as_ref()
                                    .is_some_and(|shown| shown.same_update(&action))
                            {
                                this.start_firmware_action(
                                    action,
                                    firmware_update::CompatibilityApproval::Matched,
                                );
                            } else {
                                this.review_flash(action);
                            }
                        }
                        Err(error) => this.flash.set_error(this.flash_mode(), error),
                    }
                    cx.notify();
                })),
        );
        actions = if uf2 {
            actions
                .flex_wrap()
                .gap_2()
                .child(self.uf2_batch_review_button(batch_available, cx))
        } else {
            actions.flex_col()
        };
        let guidance = disabled_reason.or_else(|| {
            (uf2 && !busy).then(|| {
                tr(if batch_available {
                    "firmware.uf2.batch_help"
                } else {
                    "firmware.uf2.batch_invalid"
                })
            })
        });
        if let Some(reason) = guidance {
            return div()
                .flex()
                .flex_col()
                .gap_3()
                .child(actions)
                .child(
                    div()
                        .text_sm()
                        .text_color(cx.theme().muted_foreground)
                        .whitespace_normal()
                        .child(reason),
                )
                .into_any_element();
        }
        actions.into_any_element()
    }

    #[inline(never)]
    pub(super) fn flash_confirmation(&self, action: &Action, cx: &mut Context<Self>) -> AnyElement {
        let esb = matches!(action, Action::EsbGroups(_));
        let mut panel = flash_panel(cx)
            .when(!esb, |panel| {
                panel.child(div().text_sm().font_weight(FontWeight::SEMIBOLD).child(tr(
                    if self.flash.batch_review {
                        "firmware.uf2.batch_title"
                    } else {
                        "firmware.confirmation.title"
                    },
                )))
            })
            .child(
                div()
                    .text_sm()
                    .when(!esb, |text| text.text_color(cx.theme().warning))
                    .whitespace_normal()
                    .child(tr(if esb {
                        "firmware.confirmation.esb_power"
                    } else {
                        "firmware.confirmation.wired_power"
                    })),
            )
            .when(esb, |panel| {
                panel.child(
                    div()
                        .text_xs()
                        .text_color(cx.theme().muted_foreground)
                        .whitespace_normal()
                        .child(tr("firmware.confirmation.wireless_recovery")),
                )
            });
        if self.flash.batch_review {
            panel = panel.child(self.uf2_batch_scope(action, cx));
        }
        if action.is_esb_bootloader() {
            panel = panel.child(
                div()
                    .text_sm()
                    .text_color(cx.theme().warning)
                    .whitespace_normal()
                    .child(tr("firmware.confirmation.bootloader_risk")),
            );
        }
        panel = panel.child(self.flash_confirmation_targets(action, cx));
        if self.flash.review_requires_risk() {
            panel = panel.child(
                div()
                    .id("firmware-compatibility-warning")
                    .test_support()
                    .text_sm()
                    .text_color(cx.theme().warning)
                    .whitespace_normal()
                    .child(tr(match self.flash.review_compatibility {
                        Compatibility::Mismatch => "firmware.compatibility.mismatch",
                        Compatibility::Unknown | Compatibility::Matched => {
                            "firmware.compatibility.unknown"
                        }
                    })),
            );
        }
        let image = match action {
            Action::Uf2(_, image, _) | Action::OpenDfu(_, image, _) | Action::Ble(_, image) => {
                Some(image)
            }
            Action::Reboot(_)
            | Action::Enter(_)
            | Action::QueryGroups(_)
            | Action::EsbGroups(_) => None,
        };
        if let Some(image) = image {
            panel = panel.child(self.flash_image_identity(image, "confirmation", cx));
            if image.local && image.hints.is_empty() && !self.flash.review_requires_risk() {
                panel = panel.child(
                    div()
                        .text_sm()
                        .text_color(cx.theme().warning)
                        .whitespace_normal()
                        .child(tr("firmware.image.unknown_local_target")),
                );
            }
            if matches!(action, Action::Uf2(_, _, Uf2ImagePurpose::Bootloader(_))) {
                panel = panel.child(
                    div()
                        .text_sm()
                        .text_color(cx.theme().warning)
                        .whitespace_normal()
                        .child(tr("firmware.confirmation.bootloader_risk")),
                );
            }
        }
        if self.flash.batch_review {
            return div()
                .flex()
                .flex_col()
                .min_h_0()
                .h_full()
                .gap_3()
                .child(
                    div()
                        .id("uf2-batch-review-details")
                        .min_h_0()
                        .overflow_y_scroll()
                        .child(panel),
                )
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .flex_shrink_0()
                        .gap_2()
                        .child(self.flash_confirmation_ack(cx))
                        .child(self.flash_confirmation_actions(cx)),
                )
                .into_any_element();
        }
        if self.flash.review_requires_risk() {
            panel = panel.child(
                Checkbox::new("firmware-risk-ack")
                    .label(tr("firmware.compatibility.acknowledge"))
                    .checked(self.flash.risk_acknowledged)
                    .disabled(self.flash.busy())
                    .on_click(cx.listener(|this, checked: &bool, _, cx| {
                        this.flash.risk_acknowledged = *checked;
                        cx.notify();
                    })),
            );
        } else {
            panel = panel.child(self.flash_confirmation_ack(cx));
        }
        panel = panel.child(self.flash_confirmation_actions(cx));
        panel.into_any_element()
    }

    #[inline(never)]
    fn flash_confirmation_targets(&self, action: &Action, cx: &App) -> AnyElement {
        let mut targets = div().min_w_0().w_full().flex().flex_col().gap_2();
        match action {
            Action::Uf2(volumes, _, _) => {
                for volume in volumes {
                    targets = targets.child(flash_target_text(format!(
                        "{} · {} · {}",
                        volume.label,
                        uf2_drive_path(&volume.mount).display(),
                        volume.board_id.as_deref().unwrap_or("?")
                    )));
                }
                if volumes.len() > 2 {
                    return div()
                        .id("uf2-confirmation-drives")
                        .max_h(px(92.))
                        .overflow_y_scroll()
                        .child(targets)
                        .into_any_element();
                }
            }
            Action::Reboot(volumes) => {
                for volume in volumes {
                    targets = targets.child(flash_target_text(format!(
                        "{} · {}",
                        tr("firmware.action.exit_dfu"),
                        uf2_drive_path(&volume.mount).display()
                    )));
                }
            }
            Action::Enter(port) => {
                targets = targets.child(flash_target_text(format!(
                    "{} · {} · {}",
                    tr("firmware.action.enter_holyiot_dfu"),
                    port.port_name,
                    self.frozen_serial_endpoint_label(port, port.label.clone())
                )));
            }
            Action::OpenDfu(port, _, _) => {
                targets = targets.child(flash_target_text(format!(
                    "{} · {}",
                    port.port_name,
                    self.frozen_serial_endpoint_label(port, port.label.clone())
                )));
            }
            Action::EsbGroups(groups) => {
                for receiver_groups in ota_confirmation_receivers(groups).into_values() {
                    targets = targets.child(self.flash_confirmation_receiver(&receiver_groups, cx));
                }
                return div()
                    .id("firmware-confirmation-targets")
                    .min_w_0()
                    .w_full()
                    .max_h(px(320.))
                    .overflow_y_scroll()
                    .child(targets.flex_shrink_0())
                    .into_any_element();
            }
            Action::Ble(devices, _) => {
                for device in devices {
                    targets = targets.child(flash_target_text(device.label()));
                }
            }
            Action::QueryGroups(_) => {}
        }
        targets.into_any_element()
    }

    #[inline(never)]
    fn flash_confirmation_ack(&self, cx: &mut Context<Self>) -> AnyElement {
        Checkbox::new("firmware-ack")
            .label(tr(if self.flash.batch_review {
                "firmware.uf2.batch_ack"
            } else {
                "firmware.confirmation.acknowledge"
            }))
            .checked(self.flash.acknowledged)
            .disabled(self.flash.busy())
            .on_click(cx.listener(|this, checked: &bool, _, cx| {
                this.flash.acknowledged = *checked;
                cx.notify();
            }))
            .into_any_element()
    }

    #[inline(never)]
    fn flash_confirmation_start(&self, cx: &mut Context<Self>) -> AnyElement {
        Button::new("firmware-confirm")
            .label(tr(if self.flash.batch_review {
                "firmware.uf2.batch_start"
            } else {
                "firmware.action.confirm_start"
            }))
            .primary()
            .when(!cx.theme().is_dark(), |button| button.outline())
            .when(self.flash.review_requires_risk(), |button| button.danger())
            .disabled(!self.flash.review_acknowledged() || self.flash.busy())
            .on_click(cx.listener(|this, _, _, cx| {
                if this.shutting_down {
                    return;
                }
                this.confirm_flash_review();
                cx.notify();
            }))
            .into_any_element()
    }

    #[inline(never)]
    fn flash_confirmation_back(&self, cx: &mut Context<Self>) -> AnyElement {
        Button::new("firmware-dismiss")
            .label(tr("common.action.back"))
            .disabled(self.flash.busy())
            .on_click(cx.listener(|this, _, _, cx| {
                this.flash.clear_review();
                if this.flash_mode() == Mode::Esb {
                    this.flash.ota_back();
                }
                cx.notify();
            }))
            .into_any_element()
    }

    #[inline(never)]
    fn flash_confirmation_actions(&self, cx: &mut Context<Self>) -> AnyElement {
        div()
            .flex()
            .gap_2()
            .child(self.flash_confirmation_start(cx))
            .child(self.flash_confirmation_back(cx))
            .into_any_element()
    }

    #[inline(never)]
    fn flash_confirmation_receiver(
        &self,
        groups: &[(usize, &OtaPlanGroup)],
        cx: &App,
    ) -> AnyElement {
        let receiver = &groups[0].1.targets[0].receiver;
        let receiver_name = receiver
            .serial_number
            .as_deref()
            .and_then(|serial| receiver.label.strip_suffix(serial))
            .and_then(|label| label.strip_suffix(" · "))
            .unwrap_or(&receiver.label);
        let mut panel = div()
            .min_w_0()
            .w_full()
            .flex_shrink_0()
            .flex()
            .flex_col()
            .gap_2()
            .p_3()
            .rounded_md()
            .border_1()
            .border_color(cx.theme().border)
            .bg(cx.theme().background)
            .child(
                div()
                    .min_w_0()
                    .text_sm()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(clipped(
                        format!("review-receiver-{}", receiver.key),
                        self.frozen_receiver_label(receiver, receiver_name),
                    )),
            )
            .child(
                div()
                    .min_w_0()
                    .text_xs()
                    .text_color(cx.theme().muted_foreground)
                    .child(clipped(
                        format!("review-receiver-id-{}", receiver.key),
                        receiver
                            .serial_number
                            .as_ref()
                            .unwrap_or(&receiver.key)
                            .clone(),
                    )),
            );
        for &(index, group) in groups {
            panel = panel.child(self.flash_confirmation_ota_group(index, group, cx));
        }
        panel.into_any_element()
    }

    #[inline(never)]
    fn flash_confirmation_ota_group(
        &self,
        index: usize,
        group: &OtaPlanGroup,
        cx: &App,
    ) -> AnyElement {
        let mut chips = div().min_w_0().flex().flex_wrap().gap_1();
        let tracker_count = group
            .targets
            .iter()
            .filter(|target| target.id != esb_ota::RECEIVER_ID)
            .count();
        for target in &group.targets {
            let label = if target.id == esb_ota::RECEIVER_ID {
                tr("common.device_role.receiver")
            } else {
                rust_i18n::t!("firmware.confirmation.tracker_slot", slot = target.id).to_string()
            };
            let label = if target.id == esb_ota::RECEIVER_ID {
                self.frozen_receiver_label(&target.receiver, label)
            } else {
                self.address_label(target.address.as_deref(), label)
            };
            let mut details = format!(
                "{}\n{}: {}\n{}: {}",
                label,
                tr("firmware.metadata.address"),
                target.address.as_deref().unwrap_or({
                    if target.id == esb_ota::RECEIVER_ID {
                        "—"
                    } else {
                        "?"
                    }
                }),
                tr("firmware.metadata.target"),
                target.info.board_target,
            );
            if let Some(bl_ver) = target.info.bootloader_version.as_deref() {
                details.push_str(&format!(
                    "\n{}: {bl_ver}",
                    tr("firmware.metadata.bootloader_version")
                ));
            }
            chips = chips.child(
                div()
                    .id(SharedString::from(format!(
                        "review-target-{index}-{}-{}",
                        target.receiver.key, target.id
                    )))
                    .flex_shrink_0()
                    .px_2()
                    .py_1()
                    .rounded_md()
                    .border_1()
                    .border_color(cx.theme().border)
                    .bg(cx.theme().muted)
                    .text_xs()
                    .tooltip(move |window, cx| Tooltip::new(details.clone()).build(window, cx))
                    .child(label),
            );
        }
        let bootloader_summary = matches!(group.purpose, esb_ota::EsbImagePurpose::Bootloader(_))
            .then(|| {
                group
                    .image
                    .bootloader_parsed
                    .as_ref()
                    .and_then(|parsed| parsed.bootloader.as_ref())
                    .map(|bl| {
                        let chip = match bl.chip {
                            firmware::Nrf52Chip::Nrf52833 => "nRF52833",
                            firmware::Nrf52Chip::Nrf52840 => "nRF52840",
                        };
                        match bl.version.as_deref() {
                            Some(version) => format!(
                                "{}: {} · {chip} · {version}",
                                tr("firmware.metadata.board_id"),
                                bl.board_id
                            ),
                            None => {
                                format!(
                                    "{}: {} · {chip}",
                                    tr("firmware.metadata.board_id"),
                                    bl.board_id
                                )
                            }
                        }
                    })
            })
            .flatten();
        div()
            .min_w_0()
            .w_full()
            .flex()
            .flex_col()
            .gap_2()
            .pt_2()
            .border_t_1()
            .border_color(cx.theme().border)
            .child(self.flash_image_identity(&group.image, &format!("review-{index}"), cx))
            .when_some(bootloader_summary, |panel, summary| {
                panel.child(
                    div()
                        .text_xs()
                        .text_color(cx.theme().muted_foreground)
                        .whitespace_normal()
                        .child(summary),
                )
            })
            .when(tracker_count > 0, |panel| {
                panel.child(
                    div()
                        .text_xs()
                        .text_color(cx.theme().muted_foreground)
                        .child(
                            rust_i18n::t!(
                                "firmware.confirmation.tracker_count",
                                count = tracker_count
                            )
                            .to_string(),
                        ),
                )
            })
            .child(chips)
            .into_any_element()
    }
}
