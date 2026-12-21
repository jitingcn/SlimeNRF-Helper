use super::*;

#[cfg(test)]
#[path = "image_page/tests.rs"]
mod tests;

impl FlashState {
    fn variant_filter_is_available(
        &self,
        mode: Mode,
        targets: &[FirmwareFilterTarget],
        variant: &str,
    ) -> bool {
        self.category_for(mode) != ImageCategory::Bootloader
            && (variant != "DataCollect CDC"
                || targets.is_empty()
                || targets
                    .iter()
                    .any(|(_, kind)| *kind != Some(board_catalog::EsbOtaKind::Tracker)))
    }

    pub(super) fn visible_variant_filter(
        &self,
        mode: Mode,
        targets: &[FirmwareFilterTarget],
    ) -> Option<&str> {
        self.variant_filter
            .as_deref()
            .filter(|variant| self.variant_filter_is_available(mode, targets, variant))
    }
}

impl Workbench {
    #[inline(never)]
    pub(super) fn flash_columns(&self, cx: &mut Context<Self>) -> AnyElement {
        if self.flash_mode() == Mode::Esb {
            return self.flash_esb_workflow(cx);
        }
        let mut targets = div().flex().flex_col().min_w_0().gap_3();
        if let Some(batch) = &self.flash.uf2_batch {
            if batch.first.is_none() && self.flash.shows_activity(Mode::Uf2) {
                targets = targets.child(self.flash_activity(cx));
            }
            targets = targets.child(self.uf2_batch_drives(batch, cx));
            if self.flash.shows_results(Mode::Uf2) {
                targets = targets.child(self.flash_results(cx));
            }
        } else if self.flash.batch_review
            && let Some(action) = &self.flash.review
        {
            targets = targets
                .h_full()
                .min_h_0()
                .child(self.flash_confirmation(action, cx));
        } else {
            targets = targets.child(self.flash_targets(cx));
            if self.flash_mode() == Mode::Uf2 {
                targets = self
                    .flash_update_controls(targets, cx)
                    .child(self.flash_serial_dfu(cx));
            }
        }
        let left = div()
            .id(if self.flash.uf2_batch.is_some() {
                "uf2-batch-target-column"
            } else if self.flash.batch_review {
                "uf2-batch-review-column"
            } else {
                "firmware-target-column"
            })
            .flex_1()
            .min_w_0()
            .min_h_0()
            .h_full()
            .overflow_y_scroll()
            .overflow_x_hidden()
            .child(targets);
        div()
            .flex()
            .flex_1()
            .min_h_0()
            .min_w_0()
            .gap_3()
            .child(left)
            .child(self.flash_firmware_content(cx))
            .into_any_element()
    }

    #[inline(never)]
    fn flash_firmware_content(&self, cx: &mut Context<Self>) -> AnyElement {
        let mut page = div()
            .id(if self.flash.uf2_batch.is_some() {
                "uf2-batch-image-column"
            } else {
                "firmware-image-column"
            })
            .flex_1()
            .h_full()
            .min_h_0()
            .min_w_0()
            .flex()
            .flex_col()
            .gap_3()
            .overflow_y_scroll()
            .overflow_x_hidden();
        if let Some(batch) = &self.flash.uf2_batch {
            return page
                .child(self.uf2_batch_image(batch, cx))
                .into_any_element();
        }
        if let Some(error) = &self.flash.catalog_error {
            page = page.child(div().text_sm().child(format!(
                "{}: {error}",
                tr("firmware.error.configuration_unavailable")
            )));
        }
        let mode = self.flash_mode();
        let selected_name = self.flash.displayed_image(mode).map(|image| {
            image
                .name
                .rsplit(['/', '\\'])
                .next()
                .unwrap_or(&image.name)
                .to_owned()
        });
        let heading = div()
            .flex()
            .flex_wrap()
            .items_center()
            .justify_between()
            .gap_2()
            .child(
                div()
                    .text_base()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(tr("firmware.step.choose_firmware")),
            )
            .when(matches!(mode, Mode::Uf2 | Mode::OpenDfu), |row| {
                row.child(match selected_name {
                    Some(name) => {
                        let full = format!("{}: {name}", tr("firmware.image.selected"));
                        let tooltip = full.clone();
                        div()
                            .id("firmware-selected-summary")
                            .min_w_0()
                            .max_w(px(280.))
                            .px_1p5()
                            .py_0p5()
                            .rounded_sm()
                            .bg(cx.theme().primary.opacity(0.14))
                            .text_xs()
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(cx.theme().primary)
                            .truncate()
                            .tooltip(move |window, cx| {
                                Tooltip::new(tooltip.clone()).build(window, cx)
                            })
                            .child(full)
                            .into_any_element()
                    }
                    None => flash_badge(
                        tr("firmware.assignment.empty"),
                        cx.theme().border.opacity(0.45),
                        cx.theme().muted_foreground,
                    )
                    .into_any_element(),
                })
            });
        page = if mode == Mode::Uf2 {
            page.child(
                flash_panel(cx)
                    .child(heading)
                    .child(self.flash_image_categories(cx)),
            )
        } else {
            page.child(flash_panel(cx).child(heading))
        };
        page = page.child(self.flash_source_picker(cx));
        if self.flash_mode() == Mode::Uf2 {
            if self.has_image_choices() {
                page = page.child(self.flash_image_choices(cx));
            }
        } else {
            page = self.flash_update_controls(page.child(self.flash_image_panel(cx)), cx);
        }
        page.into_any_element()
    }

    #[inline(never)]
    fn flash_update_controls<E: ParentElement>(&self, mut page: E, cx: &mut Context<Self>) -> E {
        let uf2 = self.flash_mode() == Mode::Uf2;
        if let Some(action) = &self.flash.review {
            page = page.child(self.flash_confirmation(action, cx));
        } else if uf2 {
            if let Some(image) = self.flash.displayed_image(Mode::Uf2) {
                let mut header = div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .child(
                        div()
                            .text_base()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(tr("firmware.confirmation.title")),
                    );
                if !self.flash.selected_volumes.is_empty() {
                    let badge = match self.preview_compatibility(image) {
                        Compatibility::Matched => flash_badge(
                            tr("firmware.compatibility.badge_matched"),
                            cx.theme().success.opacity(0.16),
                            cx.theme().success,
                        ),
                        Compatibility::Unknown => flash_badge(
                            tr("firmware.compatibility.badge_unknown"),
                            cx.theme().warning.opacity(0.18),
                            cx.theme().warning,
                        ),
                        Compatibility::Mismatch => flash_badge(
                            tr("firmware.compatibility.badge_mismatch"),
                            cx.theme().danger.opacity(0.16),
                            cx.theme().danger,
                        ),
                    };
                    header = header.child(badge);
                }
                page = page.child(
                    flash_panel(cx)
                        .child(header)
                        .child(self.flash_image_details(image, cx))
                        .child(self.flash_review_controls(cx)),
                );
            } else if !self.flash.selected_volumes.is_empty() {
                page = page.child(
                    flash_panel(cx)
                        .child(
                            div()
                                .text_base()
                                .font_weight(FontWeight::SEMIBOLD)
                                .child(tr("firmware.confirmation.title")),
                        )
                        .child(
                            div()
                                .text_xs()
                                .text_color(cx.theme().muted_foreground)
                                .whitespace_normal()
                                .child(tr("firmware.uf2.choose_on_right")),
                        ),
                );
            }
        } else {
            page = page.child(self.flash_review_controls(cx));
        }
        if self.flash.shows_activity(self.flash_mode()) {
            page = page.child(self.flash_activity(cx));
        }
        if self.flash.shows_results(self.flash_mode()) {
            page = page.child(self.flash_results(cx));
        }
        page
    }

    #[inline(never)]
    pub(super) fn flash_mode_tabs(&self, cx: &mut Context<Self>) -> AnyElement {
        if let Some(batch) = &self.flash.uf2_batch {
            return self.uf2_batch_header(batch, cx);
        }
        let busy = self.flash.busy();
        let mode = self.flash_mode();
        let modes = if self.active_page == FeaturePage::Uf2 {
            [
                (Mode::Uf2, "firmware.mode.uf2"),
                (Mode::OpenDfu, "firmware.mode.opendfu"),
            ]
        } else {
            [
                (Mode::Esb, "firmware.mode.esb"),
                (Mode::Ble, "firmware.mode.ble"),
            ]
        };
        let mut tabs = div().flex().gap_2();
        for (index, (value, label)) in modes.into_iter().enumerate() {
            if value == Mode::Ble && !self.preferences.advanced_features {
                continue;
            }
            tabs = tabs.child(
                context_button(
                    Button::new(("flash-mode", index))
                        .label(tr(label))
                        .disabled(busy),
                    mode == value,
                    cx,
                )
                .on_click(cx.listener(move |this, _, _, cx| {
                    if this.flash.busy()
                        || (value == Mode::Ble && !this.preferences.advanced_features)
                    {
                        return;
                    }
                    this.flash.transition_mode(value);
                    this.sync_esb_page();
                    cx.notify();
                })),
            );
        }
        let explanation = match mode {
            Mode::Uf2 => "firmware.mode.uf2_help",
            Mode::OpenDfu => "firmware.mode.opendfu_help",
            Mode::Esb => "firmware.mode.esb_help",
            Mode::Ble => "firmware.mode.ble_help",
        };
        div()
            .flex()
            .flex_col()
            .gap_2()
            .flex_shrink_0()
            .child(tabs)
            .child(
                div()
                    .text_sm()
                    .text_color(cx.theme().muted_foreground)
                    .whitespace_normal()
                    .child(tr(explanation)),
            )
            .into_any_element()
    }

    #[inline(never)]
    fn flash_image_categories(&self, cx: &mut Context<Self>) -> AnyElement {
        let mut panel = div().flex().flex_col().gap_2().min_w_0();
        let mut tabs = div().min_w_0().flex().flex_wrap().gap_2();
        for (index, (category, label)) in [
            (ImageCategory::Application, "firmware.category.application"),
            (ImageCategory::Bootloader, "firmware.category.bootloader"),
        ]
        .into_iter()
        .enumerate()
        {
            tabs = tabs.child(
                context_button(
                    Button::new(("firmware-category", index))
                        .label(tr(label))
                        .disabled(self.flash.busy()),
                    self.flash.category == category,
                    cx,
                )
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.flash.select_category(category);
                    cx.notify();
                })),
            );
        }
        panel = panel.child(tabs);
        if self.flash.category == ImageCategory::Bootloader {
            panel = panel.child(
                div()
                    .text_sm()
                    .text_color(cx.theme().warning)
                    .whitespace_normal()
                    .child(tr("firmware.confirmation.bootloader_risk")),
            );
        } else {
            let shared_board = self.flash.catalog.as_ref().is_some_and(|catalog| {
                self.flash.volumes.iter().any(|volume| {
                    self.flash.selected_volumes.contains(&volume.identity)
                        && catalog
                            .preset_for_volume(&volume.label, volume.board_id.as_deref())
                            .is_some_and(|preset| preset.targets.len() > 1)
                })
            });
            let bootloader_only_volume = self.flash.catalog.as_ref().is_some_and(|catalog| {
                self.flash.volumes.iter().any(|volume| {
                    (self.flash.selected_volumes.is_empty()
                        || self.flash.selected_volumes.contains(&volume.identity))
                        && catalog
                            .preset_for_volume(&volume.label, volume.board_id.as_deref())
                            .is_some_and(|preset| {
                                preset.targets.is_empty()
                                    && (preset.bootloader.is_some()
                                        || preset.bootloader_board.is_some())
                            })
                })
            });
            panel = panel.child(
                div()
                    .text_xs()
                    .text_color(cx.theme().muted_foreground)
                    .whitespace_normal()
                    .child(tr(if shared_board {
                        "firmware.category.shared_board_help"
                    } else {
                        "firmware.category.application_help"
                    })),
            );
            if bootloader_only_volume {
                panel = panel.child(
                    div()
                        .min_w_0()
                        .w_full()
                        .p_2()
                        .rounded_md()
                        .border_1()
                        .border_color(cx.theme().warning.opacity(0.5))
                        .bg(cx.theme().warning.opacity(0.08))
                        .flex()
                        .flex_wrap()
                        .items_center()
                        .justify_between()
                        .gap_2()
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .text_xs()
                                .whitespace_normal()
                                .child(tr("firmware.category.bootloader_only_hint")),
                        )
                        .child(
                            Button::new("uf2-switch-bootloader")
                                .small()
                                .label(tr("firmware.category.switch_bootloader"))
                                .disabled(self.flash.busy())
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.flash.select_category(ImageCategory::Bootloader);
                                    cx.notify();
                                })),
                        ),
                );
            }
        }
        panel.into_any_element()
    }

    #[inline(never)]
    pub(super) fn flash_esb_categories(&self, cx: &mut Context<Self>) -> AnyElement {
        let mut panel = flash_panel(cx);
        let mut tabs = div().min_w_0().flex().flex_wrap().gap_2();
        for (index, (category, label)) in [
            (ImageCategory::Application, "firmware.category.application"),
            (ImageCategory::Bootloader, "firmware.category.bootloader"),
        ]
        .into_iter()
        .enumerate()
        {
            tabs = tabs.child(
                context_button(
                    Button::new(("esb-firmware-category", index))
                        .label(tr(label))
                        .disabled(self.flash.busy()),
                    self.flash.esb_category == category,
                    cx,
                )
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.flash.select_esb_category(category);
                    cx.notify();
                })),
            );
        }
        panel = panel.child(tabs);
        if self.flash.esb_category == ImageCategory::Bootloader {
            panel = panel.child(
                div()
                    .text_sm()
                    .text_color(cx.theme().warning)
                    .whitespace_normal()
                    .child(tr("firmware.confirmation.bootloader_risk")),
            );
        } else {
            panel = panel.child(
                div()
                    .text_xs()
                    .text_color(cx.theme().muted_foreground)
                    .whitespace_normal()
                    .child(tr("firmware.category.application_help")),
            );
        }
        panel.into_any_element()
    }

    #[inline(never)]
    fn flash_image_details(&self, image: &Image, cx: &App) -> AnyElement {
        let mut details = div().flex().flex_col().gap_2();
        details = details.child(self.flash_image_identity(image, "chosen", cx));
        if let Err(error) = self.validate_page_image(image) {
            details = details.child(
                div()
                    .text_sm()
                    .text_color(cx.theme().warning)
                    .whitespace_normal()
                    .child(error),
            );
        }
        if self.preferences.minimal_firmware_confirmation {
            let compatibility = self.preview_compatibility(image);
            if compatibility != Compatibility::Matched {
                details = details.child(
                    div()
                        .id("firmware-image-compatibility-warning")
                        .text_sm()
                        .text_color(cx.theme().warning)
                        .whitespace_normal()
                        .child(tr(if compatibility == Compatibility::Mismatch {
                            "firmware.compatibility.mismatch"
                        } else {
                            "firmware.compatibility.unknown"
                        })),
                );
            }
        }
        if matches!(
            (
                self.flash_mode(),
                self.flash.category_for(self.flash_mode())
            ),
            (Mode::Esb | Mode::Uf2, ImageCategory::Bootloader)
        ) {
            if let Some(label) = bootloader_image_summary(image) {
                details = details.child(
                    div()
                        .text_xs()
                        .text_color(cx.theme().muted_foreground)
                        .whitespace_normal()
                        .child(label),
                );
            } else if self.flash_mode() == Mode::Esb
                && let Some(error) = &image.bootloader_error
            {
                details = details.child(
                    div()
                        .text_sm()
                        .text_color(cx.theme().warning)
                        .whitespace_normal()
                        .child(error.clone()),
                );
            }
        }
        let hints = &image.hints;
        if hints.is_empty() && image.local && !self.preferences.minimal_firmware_confirmation {
            details = details.child(
                div()
                    .text_sm()
                    .child(tr("firmware.image.unknown_local_target")),
            );
        }
        for hint in hints.iter() {
            details = details.child(
                div()
                    .text_xs()
                    .text_color(cx.theme().muted_foreground)
                    .whitespace_normal()
                    .child(format!(
                        "{} · {}",
                        hint.board_target,
                        firmware_variant_label(&hint.variant)
                    )),
            );
        }
        if image.name.to_ascii_lowercase().contains("datacollect") {
            details = details.child(
                div()
                    .text_sm()
                    .child(tr("firmware.image.datacollect_interfaces")),
            );
        }
        details.into_any_element()
    }

    #[inline(never)]
    pub(super) fn flash_image_identity(
        &self,
        image: &Image,
        context: &str,
        cx: &App,
    ) -> AnyElement {
        let mut panel = div()
            .flex()
            .flex_col()
            .gap_1()
            .min_w_0()
            .w_full()
            .child(
                div()
                    .id(SharedString::from(format!("flash-image-name-{context}")))
                    .min_w_0()
                    .w_full()
                    .text_sm()
                    .font_weight(FontWeight::SEMIBOLD)
                    .truncate()
                    .tooltip({
                        let identity = format!(
                            "{}\n{}\nSHA-256 {}",
                            image.name, image.provenance, image.digest
                        );
                        move |window, cx| Tooltip::new(identity.clone()).build(window, cx)
                    })
                    .child(
                        image
                            .name
                            .rsplit(['/', '\\'])
                            .next()
                            .unwrap_or(&image.name)
                            .to_owned(),
                    ),
            )
            .child(
                div()
                    .min_w_0()
                    .text_xs()
                    .text_color(cx.theme().muted_foreground)
                    .child(clipped(
                        format!("flash-image-source-{context}"),
                        image.provenance.as_str(),
                    )),
            );
        if self.flash_mode() != Mode::Esb || self.preferences.advanced_features {
            panel = panel.child(
                div()
                    .min_w_0()
                    .text_xs()
                    .text_color(cx.theme().muted_foreground)
                    .child(clipped(
                        format!("flash-image-sha-{context}"),
                        format!("SHA-256 {}", image.digest),
                    )),
            );
        }
        panel.into_any_element()
    }

    #[inline(never)]
    fn flash_image_variant(&self, index: usize, cx: &mut Context<Self>) -> AnyElement {
        let busy = self.flash.busy();
        let image = &self.flash.images[index];
        let mut row = div().min_w_0().flex_shrink_0().flex().flex_col().gap_2();
        let destination = self.flash.images_destination.clone();
        let chosen = image.clone();
        let variant_id = match &destination {
            ImageDestination::Global => {
                format!("image-variant-global-{:?}-{}", image.name, image.digest)
            }
            ImageDestination::Ota { key, generation } => format!(
                "image-variant-ota-{key:?}-{generation}-{:?}-{}",
                image.name, image.digest
            ),
        };
        let selected = self
            .flash
            .displayed_image(self.flash_mode())
            .is_some_and(|value| value.digest == image.digest && value.name == image.name);
        row = row.child(
            context_button(
                Button::new(SharedString::from(variant_id))
                    .small()
                    .w_full()
                    .min_w_0()
                    .accessibility_label(format!("Choose firmware {}", image.name))
                    .tooltip(image.name.clone())
                    .child(
                        div()
                            .w_full()
                            .min_w_0()
                            .truncate()
                            .text_left()
                            .child(image.name.clone()),
                    )
                    .disabled(busy || image.validation_error.is_some()),
                selected,
                cx,
            )
            .on_click(cx.listener(move |this, _, _, cx| {
                if this.flash.destination(this.flash_mode()).as_ref() == Some(&destination)
                    && let Err(error) = this.flash.choose_image(&destination, chosen.clone())
                {
                    this.flash.set_error(this.flash_mode(), error);
                }
                cx.notify();
            })),
        );
        if let Some(error) = &image.validation_error {
            row = row.child(
                div()
                    .text_sm()
                    .text_color(cx.theme().danger)
                    .child(error.clone()),
            );
        }
        row.into_any_element()
    }

    #[inline(never)]
    pub(super) fn flash_source_picker(&self, cx: &mut Context<Self>) -> AnyElement {
        let remote = self.flash.remote_view && self.flash_mode() != Mode::Ble;
        let mut panel = div().min_w_0().flex().flex_col().gap_2();
        if self.flash_mode() != Mode::Ble {
            let mut sources = div().id("firmware-source-tabs").flex().gap_1();
            for (id, label, show_remote) in [
                ("firmware-source-local", "firmware.source.local", false),
                ("firmware-source-remote", "firmware.source.remote", true),
            ] {
                sources = sources.child(
                    context_button(
                        Button::new(id).small().ghost().flex_1().label(tr(label)),
                        remote == show_remote,
                        cx,
                    )
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.flash.show_remote(show_remote);
                        cx.notify();
                    })),
                );
            }
            panel = panel.child(sources);
        }
        panel
            .child(if remote {
                self.flash_remote_picker(cx)
            } else {
                self.flash_local_picker(cx)
            })
            .child(
                div()
                    .text_xs()
                    .text_color(cx.theme().muted_foreground)
                    .whitespace_normal()
                    .child(tr(if self.flash_mode() == Mode::Esb {
                        "firmware.batch.drop_hint"
                    } else {
                        "firmware.image.drop_hint"
                    })),
            )
            .into_any_element()
    }

    #[inline(never)]
    fn flash_local_picker(&self, cx: &mut Context<Self>) -> AnyElement {
        let mut panel = flash_panel(cx)
            .child(
                div()
                    .text_xs()
                    .text_color(cx.theme().muted_foreground)
                    .whitespace_normal()
                    .child(tr(if cfg!(feature = "embed-firmware") {
                        "firmware.source.bundled_help"
                    } else {
                        "firmware.source.configured_help"
                    })),
            )
            .child(
                Button::new("flash-local")
                    .label(tr(if self.flash_mode() == Mode::Esb {
                        "firmware.batch.choose_local"
                    } else {
                        "firmware.action.choose_local"
                    }))
                    .disabled(self.flash.busy())
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.choose_firmware(cx);
                        cx.notify();
                    })),
            );
        match self.flash_mode() {
            Mode::Esb => panel = panel.child(self.flash_ota_preset(cx)),
            Mode::Uf2 => {
                if let Some(catalog) = &self.flash.catalog {
                    let mut shown_keys = BTreeSet::new();
                    let mut matched_groups = Vec::new();
                    for volume in &self.flash.volumes {
                        if !self.flash.selected_volumes.is_empty()
                            && !self.flash.selected_volumes.contains(&volume.identity)
                        {
                            continue;
                        }
                        if let Some(preset) =
                            catalog.preset_for_volume(&volume.label, volume.board_id.as_deref())
                            && shown_keys.insert(preset.key.as_str())
                            && let Some(group) =
                                self.flash_uf2_preset_group(preset, "uf2-preset", cx)
                        {
                            matched_groups.push(group);
                        }
                    }
                    let mut extra_presets = Vec::new();
                    let mut seen_extra = shown_keys.clone();
                    for preset in catalog.board_targets.values() {
                        if !seen_extra.insert(preset.key.as_str()) {
                            continue;
                        }
                        let has_candidate = preset.firmware_candidates().any(|(_, path, _)| {
                            if path.is_intentionally_omitted() {
                                return false;
                            }
                            let name = path.filename().unwrap_or_default();
                            let hints = catalog.match_filename(name);
                            self.candidate_allowed(name, &hints, false)
                        });
                        if has_candidate {
                            extra_presets.push(preset);
                        }
                    }
                    if !matched_groups.is_empty() {
                        let mut matched_section = div()
                            .w_full()
                            .min_w_0()
                            .pt_2()
                            .border_t_1()
                            .border_color(cx.theme().border.opacity(0.6))
                            .flex()
                            .flex_col()
                            .gap_2()
                            .child(
                                div()
                                    .text_xs()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(cx.theme().foreground)
                                    .child(tr("firmware.uf2.matched_presets")),
                            );
                        for group in matched_groups {
                            matched_section = matched_section.child(group);
                        }
                        panel = panel.child(matched_section);
                    } else {
                        panel = panel.child(
                            div()
                                .min_w_0()
                                .w_full()
                                .pt_2()
                                .border_t_1()
                                .border_color(cx.theme().border.opacity(0.6))
                                .text_xs()
                                .text_color(cx.theme().muted_foreground)
                                .whitespace_normal()
                                .child(tr(if self.flash.volumes.is_empty() {
                                    "firmware.uf2.no_drive_presets_help"
                                } else {
                                    "firmware.uf2.no_matched_presets_help"
                                })),
                        );
                    }
                    if !extra_presets.is_empty() {
                        let expanded = self.flash.show_all_bundled_presets;
                        let toggle_label = if expanded {
                            tr("firmware.uf2.hide_other_presets")
                        } else {
                            rust_i18n::t!(
                                "firmware.uf2.show_other_presets",
                                count = extra_presets.len()
                            )
                            .to_string()
                        };
                        let mut extra_section = div()
                            .w_full()
                            .min_w_0()
                            .pt_2()
                            .border_t_1()
                            .border_color(cx.theme().border.opacity(0.45))
                            .flex()
                            .flex_col()
                            .gap_2()
                            .child(
                                Button::new("uf2-toggle-all-presets")
                                    .small()
                                    .ghost()
                                    .icon(if expanded {
                                        IconName::ChevronDown
                                    } else {
                                        IconName::ChevronRight
                                    })
                                    .label(toggle_label)
                                    .disabled(self.flash.busy())
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.flash.show_all_bundled_presets =
                                            !this.flash.show_all_bundled_presets;
                                        cx.notify();
                                    })),
                            );
                        if expanded {
                            for preset in extra_presets {
                                if let Some(group) =
                                    self.flash_uf2_preset_group(preset, "uf2-catalog-preset", cx)
                                {
                                    extra_section = extra_section.child(group);
                                }
                            }
                        }
                        panel = panel.child(extra_section);
                    }
                }
            }
            Mode::OpenDfu => {
                if let Some(catalog) = &self.flash.catalog {
                    for (index, target) in catalog.opendfu_targets.iter().enumerate() {
                        panel = panel.children(
                            self.flash_configured_choice(
                                ("opendfu-preset", index).into(),
                                format!("{} · {}", tr("firmware.source.configured"), target.name)
                                    .into(),
                                target.name.clone().into(),
                                Some(tr("common.device_role.receiver").into()),
                                &target.firmware,
                                cx,
                            ),
                        );
                    }
                }
            }
            Mode::Ble => {
                if let Some(catalog) = &self.flash.catalog {
                    for (index, target) in catalog.ble_ota_targets.iter().enumerate() {
                        panel = panel.children(
                            self.flash_configured_button(
                                ("ble-preset", index).into(),
                                format!(
                                    "{} · {}",
                                    tr("firmware.source.configured"),
                                    target.display_name
                                )
                                .into(),
                                &target.package,
                                cx,
                            ),
                        );
                    }
                }
            }
        }
        panel.into_any_element()
    }

    #[inline(never)]
    pub(super) fn flash_image_panel(&self, cx: &mut Context<Self>) -> AnyElement {
        let mode = self.flash_mode();
        let mut image_panel = flash_panel(cx).child(
            div()
                .text_sm()
                .font_weight(FontWeight::SEMIBOLD)
                .child(tr("firmware.image.selected")),
        );
        if let Some(image) = self.flash.displayed_image(mode) {
            image_panel = image_panel.child(self.flash_image_details(image, cx));
        } else {
            image_panel = image_panel.child(
                div()
                    .text_sm()
                    .text_color(cx.theme().muted_foreground)
                    .whitespace_normal()
                    .child(tr("firmware.image.choose_help")),
            );
        }
        if self.has_image_choices() {
            image_panel = image_panel.child(self.flash_image_choices(cx));
        }
        if mode == Mode::Ble {
            image_panel =
                image_panel.child(div().text_sm().child(tr("firmware.error.ble_zip_required")));
        }
        image_panel.into_any_element()
    }

    fn has_image_choices(&self) -> bool {
        let mode = self.flash_mode();
        self.flash.destination(mode).as_ref() == Some(&self.flash.images_destination)
            && match self.flash.images.as_slice() {
                [] => false,
                [image] => {
                    self.flash.displayed_image(mode).is_none() || image.validation_error.is_some()
                }
                _ => true,
            }
    }

    #[inline(never)]
    fn flash_image_choices(&self, cx: &mut Context<Self>) -> AnyElement {
        let targets = self.flash_filter_targets();
        let variant_filter = self
            .flash
            .visible_variant_filter(self.flash_mode(), &targets);
        let mut list = div()
            .id("firmware-image-choices")
            .min_w_0()
            .max_h(px(144.))
            .flex_shrink_0()
            .flex()
            .flex_col()
            .gap_1();
        let mut count = 0;
        for (index, image) in self.flash.images.iter().enumerate() {
            if self.candidate_allowed(&image.name, &image.hints, false)
                && firmware_filter_matches(
                    &image.hints,
                    &source::variant(&image.name),
                    &targets,
                    self.flash.matched_only && !targets.is_empty(),
                    variant_filter,
                )
            {
                count += 1;
                list = list.child(self.flash_image_variant(index, cx));
            }
        }
        if count == 0 {
            list = list.child(div().text_sm().child(tr("firmware.image.no_compatible")));
        }
        list.overflow_y_scroll().into_any_element()
    }

    #[inline(never)]
    pub(super) fn flash_ota_assignments(&self, cx: &mut Context<Self>) -> AnyElement {
        let mut panel = flash_panel(cx).child(
            div()
                .text_sm()
                .font_weight(FontWeight::SEMIBOLD)
                .child(tr("firmware.assignment.title")),
        );
        let groups = self.ota_assignment_groups();
        if groups.is_empty() {
            panel = panel.child(
                div()
                    .text_sm()
                    .whitespace_normal()
                    .child(tr("firmware.assignment.select_devices")),
            );
        }
        for group in groups {
            panel = panel.child(self.flash_ota_assignment_row(&group, cx));
        }
        if self.flash.unresolved_tracker_selection() {
            panel = panel.child(
                div()
                    .text_sm()
                    .whitespace_normal()
                    .text_color(cx.theme().muted_foreground)
                    .child(tr(if self.flash.querying() {
                        "firmware.query.reading"
                    } else {
                        "firmware.error.tracker_info_required"
                    })),
            );
        }
        panel.into_any_element()
    }

    #[inline(never)]
    fn flash_ota_assignment_row(
        &self,
        group: &OtaAssignmentView,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let key = group.key.clone();
        let selected = self.flash.active_group.as_ref() == Some(&key);
        let status = if group.image_name.is_some() {
            "firmware.assignment.selected"
        } else {
            "firmware.assignment.empty"
        };
        let bl_versions = (!group.bootloader_versions.is_empty()).then(|| {
            format!(
                "{}: {}",
                tr("firmware.metadata.bootloader_version"),
                group.bootloader_versions.join(", ")
            )
        });
        let mut tooltip = format!(
            "{}\n{}",
            group.board_target,
            group.image_name.clone().unwrap_or_else(|| tr(status))
        );
        if let Some(bl_versions) = &bl_versions {
            tooltip.push('\n');
            tooltip.push_str(bl_versions);
        }
        let mut subtitle = if self.preferences.advanced_features {
            format!(
                "{} · {}: {}",
                tr(status),
                tr("firmware.metadata.bootloader"),
                group.bootloader
            )
        } else {
            tr(status)
        };
        if let Some(bl_versions) = &bl_versions {
            subtitle.push_str(" · ");
            subtitle.push_str(bl_versions);
        }
        context_button(
            Button::new(SharedString::from(format!("ota-group-{key}")))
                .small()
                .h_auto()
                .w_full()
                .min_w_0()
                .p_2()
                .accessibility_label(format!("Choose firmware for {} · {tooltip}", group.label))
                .tooltip(tooltip)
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
                                .text_sm()
                                .font_weight(FontWeight::SEMIBOLD)
                                .whitespace_normal()
                                .child(group.label.clone()),
                        )
                        .child(
                            div()
                                .text_xs()
                                .text_color(cx.theme().muted_foreground)
                                .whitespace_normal()
                                .child(subtitle),
                        ),
                ),
            selected,
            cx,
        )
        .on_click(cx.listener(move |this, _, _, cx| {
            this.flash.reconcile_groups(Some(key.clone()));
            cx.notify();
        }))
        .into_any_element()
    }

    #[inline(never)]
    fn flash_ota_preset(&self, cx: &mut Context<Self>) -> AnyElement {
        let Some(key) = self.flash.active_group.as_deref() else {
            return div().into_any_element();
        };
        let mut panel = div().flex().flex_col().gap_2().min_w_0();
        if self.flash.esb_category == ImageCategory::Bootloader {
            match self.flash.esb_bootloader_spec(key) {
                Ok(spec) => {
                    let mut shown = false;
                    if let Some(resource) = &spec.bootloader
                        && let Some(button) = self.flash_configured_button(
                            "ota-internal-bootloader".into(),
                            format!(
                                "{} · {}",
                                tr("firmware.source.configured_bootloader"),
                                spec.display_name
                            )
                            .into(),
                            resource,
                            cx,
                        )
                    {
                        panel = panel.child(button);
                        shown = true;
                    }
                    for (index, resource) in spec.additional_bootloaders.iter().enumerate() {
                        if let Some(button) = self.flash_configured_button(
                            ("ota-configured-bootloader", index).into(),
                            format!(
                                "{} · {}",
                                tr("firmware.source.configured_bootloader"),
                                spec.display_name
                            )
                            .into(),
                            resource,
                            cx,
                        ) {
                            panel = panel.child(button);
                            shown = true;
                        }
                    }
                    if !shown {
                        panel = panel.child(
                            div()
                                .text_xs()
                                .whitespace_normal()
                                .text_color(cx.theme().muted_foreground)
                                .child(tr("firmware.source.bootloader_esb_help")),
                        );
                    }
                }
                Err(error) => {
                    panel = panel.child(
                        div()
                            .text_xs()
                            .whitespace_normal()
                            .text_color(cx.theme().muted_foreground)
                            .child(error),
                    );
                }
            }
            return panel.into_any_element();
        }
        let path = self.flash.internal_image_resource(key);
        if path
            .as_ref()
            .is_ok_and(|path| path.is_intentionally_omitted())
        {
            panel = panel.child(
                div()
                    .text_sm()
                    .whitespace_normal()
                    .child(tr("firmware.source.not_embedded")),
            );
        }
        let configured = self.flash.internal_image_target(key).ok();
        let target_name = configured
            .and_then(|target| target.name.as_deref())
            .unwrap_or(key);
        if let Ok(path) = &path {
            panel = panel.children(self.flash_configured_button(
                "ota-internal-firmware".into(),
                format!("{} · {target_name}", tr("firmware.source.internal")).into(),
                path,
                cx,
            ));
        }
        if let Some(target) = configured {
            for (index, resource) in target.additional_firmware.iter().enumerate() {
                if path.as_ref().is_ok_and(|default| *default == resource) {
                    continue;
                }
                panel = panel.children(self.flash_configured_button(
                    ("ota-configured-firmware", index).into(),
                    format!("{} · {target_name}", tr("firmware.source.configured")).into(),
                    resource,
                    cx,
                ));
            }
        }
        if path
            .as_ref()
            .is_ok_and(|path| matches!(path, Resource::Bundled(_)))
        {
            panel = panel.child(
                div()
                    .id("ota-internal-caption")
                    .text_xs()
                    .whitespace_normal()
                    .text_color(cx.theme().muted_foreground)
                    .child(tr("firmware.source.bundled_version_unknown"))
                    .tooltip(|window, cx| {
                        Tooltip::new(tr("firmware.source.bundled_version_help")).build(window, cx)
                    }),
            );
        }
        let error = self
            .flash
            .ota_defaults
            .get(key)
            .and_then(|state| state.error.as_deref())
            .or_else(|| path.as_ref().err().map(String::as_str));
        if let Some(error) = error {
            panel = panel.child(div().text_sm().whitespace_normal().child(format!(
                "{}: {error}",
                tr("firmware.source.internal_unavailable"),
            )));
        }
        panel.into_any_element()
    }

    #[inline(never)]
    pub(super) fn flash_firmware_filters(
        &self,
        targets: &[FirmwareFilterTarget],
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let mut panel = div().min_w_0().flex().flex_col().gap_2().child(
            Checkbox::new("firmware-matched")
                .label(tr("firmware.filter.matching_boards"))
                .checked(self.flash.matched_only)
                .disabled(self.flash.busy())
                .on_click(cx.listener(|this, checked: &bool, _, cx| {
                    this.flash.matched_only = *checked;
                    cx.notify();
                })),
        );
        if targets.is_empty() && self.flash.matched_only {
            let message = tr("firmware.filter.known_target_required");
            panel = panel.child(
                div()
                    .min_w_0()
                    .w_full()
                    .p_2()
                    .rounded_md()
                    .border_1()
                    .border_color(cx.theme().border.opacity(0.6))
                    .bg(cx.theme().background)
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .child(
                        div()
                            .id("firmware-filter-unknown-target")
                            .role(Role::Status)
                            .aria_label(message.clone())
                            .test_support()
                            .flex_1()
                            .min_w_0()
                            .text_xs()
                            .text_color(cx.theme().muted_foreground)
                            .whitespace_normal()
                            .child(message),
                    )
                    .child(
                        Button::new("firmware-show-all-files")
                            .small()
                            .label(tr("firmware.filter.show_all"))
                            .disabled(self.flash.busy())
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.flash.matched_only = false;
                                cx.notify();
                            })),
                    ),
            );
        }
        panel = panel.child(
            div()
                .min_w_0()
                .flex()
                .flex_wrap()
                .items_center()
                .gap_2()
                .child(self.flash_variant_filters(targets, cx))
                .child(
                    Button::new("firmware-clear-filters")
                        .small()
                        .ghost()
                        .label(tr("firmware.filter.clear"))
                        .disabled(
                            self.flash.busy()
                                || (!self.flash.matched_only
                                    && self.flash.variant_filter.is_none()),
                        )
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.flash.matched_only = false;
                            this.flash.variant_filter = None;
                            cx.notify();
                        })),
                ),
        );
        panel.into_any_element()
    }

    #[inline(never)]
    fn flash_variant_filters(
        &self,
        targets: &[FirmwareFilterTarget],
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let mut row = div().min_w_0().flex().flex_wrap().gap_1();
        let mode = self.flash_mode();
        for (index, variant) in ["Standard", "DataCollect CDC"].into_iter().enumerate() {
            if !self
                .flash
                .variant_filter_is_available(mode, targets, variant)
            {
                continue;
            }
            row = row.child(
                context_button(
                    Button::new(("firmware-variant-filter", index))
                        .small()
                        .label(firmware_variant_label(variant).into_owned())
                        .disabled(self.flash.busy()),
                    self.flash.variant_filter.as_deref() == Some(variant),
                    cx,
                )
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.flash.variant_filter = Some(variant.to_string());
                    cx.notify();
                })),
            );
        }
        row.into_any_element()
    }
}
