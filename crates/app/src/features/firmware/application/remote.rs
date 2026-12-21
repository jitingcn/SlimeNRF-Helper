use super::*;
use gpui_kit::component::input::Input;

fn artifact_firmware_hints(
    catalog: &board_catalog::Catalog,
    artifact: &source::Artifact,
) -> Vec<board_catalog::FirmwareHint> {
    if artifact.version.channel == source::SourceChannel::BootloaderCi {
        return catalog.match_bootloader_board(&artifact.name);
    }
    let mut hints = catalog.match_filename(&artifact.name);
    if artifact.version.channel.is_release()
        || !hints.is_empty()
        || artifact
            .name
            .rsplit_once('.')
            .is_some_and(|(_, extension)| {
                ["uf2", "hex", "bin", "zip"]
                    .iter()
                    .any(|known| extension.eq_ignore_ascii_case(known))
            })
    {
        return hints;
    }
    // CI labels retain the complete firmware stem, including version/profile suffixes.
    // Extracted members are independently matched by their actual filenames.
    let mut filename = String::with_capacity(artifact.name.len() + 4);
    filename.push_str(&artifact.name);
    for extension in [".uf2", ".hex"] {
        filename.truncate(artifact.name.len());
        filename.push_str(extension);
        for hint in catalog.match_filename(&filename) {
            if !hints.contains(&hint) {
                hints.push(hint);
            }
        }
    }
    hints
}

impl FlashState {
    pub(super) fn show_remote(&mut self, remote: bool) {
        // A source tab is presentation only: preserve the frozen update and all caches.
        self.remote_view = remote;
    }

    pub(super) fn is_latest(&self, mode: Mode, version: &source::Version) -> bool {
        self.remote_current(mode)
            && self.channel == version.channel
            && self.latest_version == Some((version.channel, version.id))
    }

    fn remote_sources(
        &self,
    ) -> Option<Arc<crate::features::firmware::remote_config::RemoteConfig>> {
        if !self.catalog_loaded || self.catalog_error.is_some() {
            return None;
        }
        self.catalog
            .as_ref()
            .map(|catalog| Arc::clone(&catalog.remote_firmware))
    }

    fn remote_category_for(&self, mode: Mode) -> ImageCategory {
        self.category_for(mode)
    }

    fn remote_current(&self, mode: Mode) -> bool {
        self.remote_category == self.remote_category_for(mode)
            && self.channel.is_bootloader() == (self.remote_category == ImageCategory::Bootloader)
    }

    fn source_channel(&self, mode: Mode) -> source::SourceChannel {
        if self.remote_current(mode) {
            self.channel
        } else if self.remote_category_for(mode) == ImageCategory::Bootloader {
            source::SourceChannel::BootloaderRelease
        } else {
            self.application_channel
        }
    }

    pub(super) fn clear_remote(&mut self) {
        self.remote_generation += 1;
        self.versions.clear();
        self.artifacts = None;
        self.selected_version = None;
        self.latest_version = None;
    }

    pub(super) fn select_category(&mut self, category: ImageCategory) {
        if self.category == category {
            return;
        }
        self.category = category;
        self.show_all_bundled_presets = false;
        self.clear_review();
        self.image = None;
        self.images.clear();
        self.variant_filter = None;
        self.clear_remote();
        self.remote_category = category;
        self.channel = if category == ImageCategory::Bootloader {
            source::SourceChannel::BootloaderRelease
        } else {
            self.application_channel
        };
    }

    pub(super) fn select_esb_category(&mut self, category: ImageCategory) {
        if self.esb_category == category {
            return;
        }
        self.esb_category = category;
        self.clear_review();
        self.assignments.clear();
        self.images.clear();
        self.ota_batch_result = None;
        self.variant_filter = None;
        self.source_revision += 1;
        for state in self.ota_defaults.values_mut() {
            state.attempted = category == ImageCategory::Bootloader;
            state.explicit = false;
            state.error = None;
        }
        for epoch in self.group_epochs.values_mut() {
            epoch.revision += 1;
        }
        if self.error_origin == Mode::Esb {
            self.error = None;
        }
        if self.remote_category != category {
            self.clear_remote();
            self.remote_category = category;
            self.channel = if category == ImageCategory::Bootloader {
                source::SourceChannel::BootloaderRelease
            } else {
                self.application_channel
            };
        }
        if self.ota_presentation == OtaPresentation::Configuring
            && self.ota_step > OtaStep::Firmware
        {
            self.ota_step = OtaStep::Firmware;
        }
    }

    pub(super) fn prepare_remote(&mut self, mode: Mode, destination: &ImageDestination) {
        self.explicit_image_intent(destination);
        if !self.remote_current(mode) {
            let channel = self.source_channel(mode);
            self.clear_remote();
            self.remote_category = self.remote_category_for(mode);
            self.channel = channel;
            self.variant_filter = None;
        }
    }

    pub(super) fn select_channel(&mut self, channel: source::SourceChannel) {
        if self.channel == channel
            || channel.is_bootloader() != (self.remote_category == ImageCategory::Bootloader)
        {
            return;
        }
        self.channel = channel;
        if !channel.is_bootloader() {
            self.application_channel = channel;
        }
        self.clear_remote();
        self.variant_filter = None;
    }
    fn bootloader_name_policy(&self) -> source::BootloaderNamePolicy {
        match self.confirmation_policy {
            ConfirmationPolicy::Standard => source::BootloaderNamePolicy::CanonicalOnly,
            ConfirmationPolicy::Minimal => source::BootloaderNamePolicy::AllowUnclassified,
        }
    }

    fn remote_request(&self) -> RemoteRequest {
        RemoteRequest {
            category: self.remote_category,
            channel: self.channel,
            name_policy: self.bootloader_name_policy(),
            generation: self.remote_generation,
            version: self.selected_version,
        }
    }

    // The directory belongs to the selected upstream source, not to an update target.
    fn accepts_remote_catalog(&self, request: &RemoteRequest) -> bool {
        request.category == self.remote_category
            && request.channel == self.channel
            && request.name_policy == self.bootloader_name_policy()
            && request.generation == self.remote_generation
            && request.version == self.selected_version
    }

    fn remote_target_revision(
        &self,
        mode: Mode,
        destination: &ImageDestination,
    ) -> Option<RemoteTargetRevision> {
        match destination {
            ImageDestination::Ota { key, .. } => Some(RemoteTargetRevision::Ota {
                focus: self.ota_focus_generation,
                members: self.group_epochs.get(key)?.revision,
            }),
            ImageDestination::Global if mode == Mode::Uf2 => {
                Some(RemoteTargetRevision::Uf2(self.uf2_selection_generation))
            }
            ImageDestination::Global => Some(RemoteTargetRevision::Global),
        }
    }

    fn begin_remote_image(&mut self, mode: Mode) -> Option<RemoteImageRequest> {
        if !self.remote_current(mode) {
            return None;
        }
        let destination = self.destination(mode)?;
        self.explicit_image_intent(&destination);
        Some(RemoteImageRequest {
            catalog: self.remote_request(),
            mode,
            target_revision: self.remote_target_revision(mode, &destination)?,
            destination,
            generation: self.remote_download_generation,
        })
    }

    fn accepts_remote_image(&self, mode: Mode, request: &RemoteImageRequest) -> bool {
        request.mode == mode
            && self.remote_current(mode)
            && self.accepts_remote_catalog(&request.catalog)
            && request.generation == self.remote_download_generation
            && match &request.destination {
                ImageDestination::Global => true,
                ImageDestination::Ota { key, .. } => {
                    self.active_group.as_ref() == Some(key)
                        && self.destination_exists(&request.destination)
                }
            }
            && self.remote_target_revision(mode, &request.destination)
                == Some(request.target_revision)
    }

    pub(super) fn apply_remote(&mut self, mode: Mode, payload: Payload) {
        match payload {
            Payload::Versions(request, versions)
                if self.accepts_remote_catalog(&request)
                    && versions
                        .iter()
                        .all(|version| version.channel == request.channel) =>
            {
                self.versions = versions;
                self.artifacts = None;
                self.selected_version = None;
            }
            Payload::Latest(request, version, artifacts)
                if self.accepts_remote_catalog(&request)
                    && version.channel == request.channel
                    && artifacts.iter().all(|artifact| {
                        artifact.version.channel == request.channel
                            && artifact.version.id == version.id
                    }) =>
            {
                self.latest_version = Some((version.channel, version.id));
                self.selected_version = Some(version.id);
                self.versions = vec![version];
                self.artifacts = Some(artifacts);
            }
            Payload::Artifacts(request, artifacts)
                if self.accepts_remote_catalog(&request)
                    && artifacts.iter().all(|artifact| {
                        artifact.version.channel == request.channel
                            && Some(artifact.version.id) == request.version
                    }) =>
            {
                self.artifacts = Some(artifacts);
            }
            Payload::RemoteImages(request, images) if self.accepts_remote_image(mode, &request) => {
                self.apply_images(request.destination, images);
            }
            _ => {}
        }
    }

    pub(super) fn select_version(&mut self, id: u64) -> bool {
        if self.selected_version == Some(id) && self.artifacts.is_some() {
            return false;
        }
        self.remote_generation += 1;
        // A failed or cancelled request must never expose the previous version's files.
        self.artifacts = None;
        self.selected_version = Some(id);
        true
    }
}

impl Workbench {
    #[inline(never)]
    pub(super) fn flash_remote_picker(&self, cx: &mut Context<Self>) -> AnyElement {
        let current = self.flash.remote_current(self.flash_mode());
        let targets = self.flash_filter_targets();
        let mut panel = flash_panel(cx).child(
            div()
                .text_xs()
                .text_color(cx.theme().muted_foreground)
                .whitespace_normal()
                .child(tr("firmware.remote.help")),
        );
        panel = panel.child(self.flash_remote_channels(cx));
        panel = panel.child(self.flash_remote_load_controls(cx));
        if current && !self.flash.versions.is_empty() {
            panel = panel.child(self.flash_remote_versions(cx));
        } else {
            panel = panel.child(
                div()
                    .min_w_0()
                    .w_full()
                    .p_2()
                    .rounded_md()
                    .border_1()
                    .border_color(cx.theme().border.opacity(0.6))
                    .bg(cx.theme().background)
                    .text_xs()
                    .text_color(cx.theme().muted_foreground)
                    .whitespace_normal()
                    .child(tr("firmware.remote.idle_help")),
            );
        }
        panel = panel.child(self.flash_firmware_filters(&targets, cx));
        if current
            && (!self.flash.matched_only || !targets.is_empty())
            && let Some(artifacts) = self.flash.artifacts.as_deref()
        {
            panel = panel.child(self.flash_remote_artifacts(artifacts, &targets, cx));
        }
        panel.into_any_element()
    }

    #[inline(never)]
    fn flash_remote_channel(
        &self,
        index: usize,
        channel: source::SourceChannel,
        label: &'static str,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let busy = self.flash.busy();
        context_button(
            Button::new(("firmware-channel", index))
                .label(tr(label))
                .disabled(busy),
            self.flash.source_channel(self.flash_mode()) == channel,
            cx,
        )
        .on_click(cx.listener(move |this, _, _, cx| {
            let mode = this.flash_mode();
            if this.flash.remote_current(mode) && this.flash.channel == channel {
                return;
            }
            let Some(destination) = this.flash.destination(mode) else {
                return;
            };
            this.flash.prepare_remote(mode, &destination);
            this.flash.select_channel(channel);
            cx.notify();
        }))
        .into_any_element()
    }

    #[inline(never)]
    fn flash_remote_channels(&self, cx: &mut Context<Self>) -> AnyElement {
        if self.flash.remote_category_for(self.flash_mode()) == ImageCategory::Bootloader {
            return div()
                .flex()
                .flex_wrap()
                .gap_2()
                .child(self.flash_remote_channel(
                    0,
                    source::SourceChannel::BootloaderRelease,
                    "firmware.remote.channel.bootloader_release",
                    cx,
                ))
                .child(self.flash_remote_channel(
                    1,
                    source::SourceChannel::BootloaderCi,
                    "firmware.remote.channel.bootloader_ci",
                    cx,
                ))
                .into_any_element();
        }
        let mut channels = div().flex().flex_wrap().gap_2();
        for (index, (channel, label)) in [
            (
                source::SourceChannel::Release,
                "firmware.remote.channel.release",
            ),
            (
                source::SourceChannel::TrackerCi,
                "firmware.remote.channel.tracker_ci",
            ),
            (
                source::SourceChannel::ReceiverCi,
                "firmware.remote.channel.receiver_ci",
            ),
        ]
        .into_iter()
        .enumerate()
        {
            channels = channels.child(self.flash_remote_channel(index, channel, label, cx));
        }
        channels.into_any_element()
    }

    #[inline(never)]
    fn flash_remote_load_controls(&self, cx: &mut Context<Self>) -> AnyElement {
        let busy = self.flash.busy() || self.flash.remote_sources().is_none();
        div()
            .flex()
            .flex_wrap()
            .gap_2()
            .child(
                Button::new("firmware-versions")
                    .small()
                    .icon(IconName::RefreshCw)
                    .label(tr("firmware.remote.load_versions"))
                    .disabled(busy)
                    .on_click(cx.listener(|this, _, _, cx| {
                        let mode = this.flash_mode();
                        let Some(destination) = this.flash.destination(mode) else {
                            return;
                        };
                        this.flash.prepare_remote(mode, &destination);
                        this.flash.clear_remote();
                        let request = this.flash.remote_request();
                        let Some(sources) = this.flash.remote_sources() else {
                            return;
                        };
                        let client = this.async_io.http_client();
                        this.start_flash_async(move |cancel, reporter| async move {
                            source::list_versions(
                                &client,
                                sources.as_ref(),
                                request.channel,
                                request.name_policy,
                                &cancel,
                                &mut |value| reporter.emit(value),
                            )
                            .await
                            .map(|versions| Payload::Versions(request, versions))
                        });
                        cx.notify();
                    })),
            )
            .child(
                Button::new("firmware-latest")
                    .small()
                    .when(
                        !self.flash.remote_current(self.flash_mode())
                            || self.flash.versions.is_empty(),
                        |button| {
                            button
                                .primary()
                                .when(!cx.theme().is_dark(), |button| button.outline())
                        },
                    )
                    .icon(IconName::RefreshCw)
                    .label(tr("firmware.remote.latest_available"))
                    .disabled(busy)
                    .on_click(cx.listener(|this, _, _, cx| {
                        let mode = this.flash_mode();
                        let Some(destination) = this.flash.destination(mode) else {
                            return;
                        };
                        this.flash.prepare_remote(mode, &destination);
                        this.flash.clear_remote();
                        let request = this.flash.remote_request();
                        let Some(sources) = this.flash.remote_sources() else {
                            return;
                        };
                        let client = this.async_io.http_client();
                        this.start_flash_async(move |cancel, reporter| async move {
                            source::latest(
                                &client,
                                sources.as_ref(),
                                request.channel,
                                request.name_policy,
                                &cancel,
                                &mut |value| reporter.emit(value),
                            )
                            .await
                            .map(|(version, artifacts)| {
                                Payload::Latest(request, version, artifacts)
                            })
                        });
                        cx.notify();
                    })),
            )
            .into_any_element()
    }

    #[inline(never)]
    fn flash_remote_version(&self, index: usize, cx: &mut Context<Self>) -> AnyElement {
        let busy = self.flash.busy() || self.flash.remote_sources().is_none();
        let version = &self.flash.versions[index];
        let selected = self.flash.selected_version == Some(version.id);
        let date = crate::components::date_label::display_date(&version.published_at)
            .unwrap_or_else(|| version.published_at.clone());
        let latest = self.flash.is_latest(self.flash_mode(), version);
        context_button(
            Button::new(SharedString::from(format!(
                "firmware-version-{:?}-{}",
                version.channel, version.id
            )))
            .small()
            .w_full()
            .min_w_0()
            .flex_shrink_0()
            .accessibility_label(format!(
                "Choose firmware version {} · {}",
                version.name, version.published_at
            ))
            .tooltip(if latest {
                format!(
                    "{} · {}\n{}\n{}",
                    version.name,
                    version.published_at,
                    version.url,
                    tr("firmware.remote.latest_help")
                )
            } else {
                format!(
                    "{} · {}\n{}",
                    version.name, version.published_at, version.url
                )
            })
            .child(
                div()
                    .w_full()
                    .min_w_0()
                    .flex()
                    .items_center()
                    .gap_2()
                    .text_left()
                    .child(
                        div()
                            .min_w_0()
                            .flex_1()
                            .truncate()
                            .child(version.name.clone()),
                    )
                    .child(
                        div()
                            .flex_shrink_0()
                            .text_xs()
                            .text_color(cx.theme().muted_foreground)
                            .child(date),
                    )
                    .when(latest, |row| {
                        row.child(
                            div()
                                .flex_shrink_0()
                                .text_xs()
                                .text_color(cx.theme().success)
                                .child(tr("firmware.remote.latest_channel")),
                        )
                    }),
            )
            .disabled(busy),
            selected,
            cx,
        )
        .on_click(cx.listener(move |this, _, _, cx| {
            if !this.flash.remote_current(this.flash_mode()) {
                return;
            }
            let Some(id) = this.flash.versions.get(index).map(|version| version.id) else {
                return;
            };
            let Some(sources) = this.flash.remote_sources() else {
                return;
            };
            if !this.flash.select_version(id) {
                return;
            }
            let version = this.flash.versions[index].clone();
            let request = this.flash.remote_request();
            let client = this.async_io.http_client();
            this.start_flash_async(move |cancel, reporter| async move {
                source::list_artifacts(
                    &client,
                    sources.as_ref(),
                    &version,
                    request.name_policy,
                    &cancel,
                    &mut |value| reporter.emit(value),
                )
                .await
                .map(|artifacts| Payload::Artifacts(request, artifacts))
            });
            cx.notify();
        }))
        .into_any_element()
    }

    #[inline(never)]
    fn flash_remote_versions(&self, cx: &mut Context<Self>) -> AnyElement {
        let mut versions = div()
            .id("firmware-version-list")
            .min_w_0()
            .max_h(px(140.))
            .flex_shrink_0()
            .flex()
            .flex_col()
            .gap_1();
        for index in 0..self.flash.versions.len() {
            versions = versions.child(self.flash_remote_version(index, cx));
        }
        versions.overflow_y_scroll().into_any_element()
    }

    #[inline(never)]
    fn flash_remote_artifact(
        &self,
        index: usize,
        artifact: &source::Artifact,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let busy = self.flash.busy();
        let loaded = self
            .flash
            .displayed_image(self.flash_mode())
            .is_some_and(|image| {
                !image.local
                    && (artifact
                        .sha256
                        .as_deref()
                        .is_some_and(|sha| sha.eq_ignore_ascii_case(&image.digest))
                        || (image.name.eq_ignore_ascii_case(&artifact.name)
                            && image.provenance.contains(&artifact.version.name)))
            });
        context_button(
            Button::new(SharedString::from(format!(
                "firmware-artifact-{:?}-{}-{}",
                artifact.version.channel, artifact.version.id, artifact.id
            )))
            .small()
            .h_auto()
            .py_2()
            .w_full()
            .min_w_0()
            .flex_shrink_0()
            .accessibility_label(format!(
                "Load firmware {} · {} · {} · {} B",
                artifact.version.name,
                artifact.name,
                firmware_variant_label(&artifact.variant),
                artifact.size
            ))
            .tooltip(format!(
                "{} · {} · {} B\n{}\n{}",
                artifact.name,
                firmware_variant_label(&artifact.variant),
                artifact.size,
                artifact.url,
                if self.flash_mode() != Mode::Esb || self.preferences.advanced_features {
                    artifact.sha256.as_deref().unwrap_or("")
                } else {
                    ""
                }
            ))
            .child(
                div()
                    .w_full()
                    .min_w_0()
                    .flex()
                    .items_center()
                    .gap_2()
                    .text_left()
                    .child(
                        div()
                            .min_w_0()
                            .flex_1()
                            .flex()
                            .flex_col()
                            .child(div().truncate().child(artifact.name.clone()))
                            .child(
                                div()
                                    .truncate()
                                    .text_xs()
                                    .text_color(cx.theme().muted_foreground)
                                    .child(format!(
                                        "{} · {}",
                                        firmware_variant_label(&artifact.variant),
                                        format_file_size(artifact.size)
                                    )),
                            ),
                    )
                    .child(if loaded {
                        flash_badge(
                            tr("firmware.remote.loaded_image"),
                            cx.theme().success.opacity(0.16),
                            cx.theme().success,
                        )
                        .into_any_element()
                    } else {
                        div()
                            .flex_shrink_0()
                            .text_xs()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(if busy {
                                cx.theme().muted_foreground
                            } else {
                                cx.theme().primary
                            })
                            .child(tr("firmware.remote.load_image"))
                            .into_any_element()
                    }),
            )
            .disabled(busy),
            loaded,
            cx,
        )
        .on_click(cx.listener(move |this, _, _, cx| {
            if let Some(artifact) = this
                .flash
                .artifacts
                .as_ref()
                .and_then(|artifacts| artifacts.get(index))
                .cloned()
            {
                let Some(sources) = this.flash.remote_sources() else {
                    return;
                };
                let Some(request) = this.flash.begin_remote_image(this.flash_mode()) else {
                    return;
                };
                let name_policy = request.catalog.name_policy;
                let client = this.async_io.http_client();
                this.start_flash_async(move |cancel, reporter| async move {
                    let files = source::download(
                        &client,
                        sources.as_ref(),
                        &artifact,
                        name_policy,
                        &cancel,
                        &mut |value| reporter.emit(value),
                    )
                    .await?;
                    // Firmware decoding and image construction must not stall the
                    // shared network/BLE driver; retain its join through cancel.
                    let images = tokio::task::spawn_blocking(move || {
                        files
                            .into_iter()
                            .map(|file| {
                                let mut image = make_image(
                                    file.name,
                                    file.bytes,
                                    file.provenance,
                                    file.sha256,
                                    false,
                                );
                                image.acquisition_policy = name_policy;
                                image
                            })
                            .collect()
                    })
                    .await
                    .map_err(|error| format!("Firmware image worker failed: {error}"))?;
                    if cancel.load(std::sync::atomic::Ordering::Acquire) {
                        return Err("Firmware acquisition cancelled".into());
                    }
                    Ok(Payload::RemoteImages(request, images))
                });
            }
            cx.notify();
        }))
        .into_any_element()
    }

    #[inline(never)]
    fn flash_remote_artifacts(
        &self,
        directory: &[source::Artifact],
        targets: &[FirmwareFilterTarget],
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let variant_filter = self
            .flash
            .visible_variant_filter(self.flash_mode(), targets);
        let query = self.firmware_search.read(cx).value().trim().to_lowercase();
        let searching = !query.is_empty();
        let mut eligible_count = 0;
        let mut count = 0;
        let mut artifacts = div()
            .id("firmware-artifact-list")
            .min_w_0()
            .max_h(px(280.))
            .flex_shrink_0()
            .flex()
            .flex_col()
            .gap_1();
        for (index, artifact) in directory.iter().enumerate() {
            let hints = self
                .flash
                .catalog
                .as_ref()
                .map(|catalog| artifact_firmware_hints(catalog, artifact))
                .unwrap_or_default();
            if self.candidate_allowed(&artifact.name, &hints, true)
                && firmware_filter_matches(
                    &hints,
                    &artifact.variant,
                    targets,
                    self.flash.matched_only,
                    variant_filter,
                )
            {
                eligible_count += 1;
                if searching
                    && !artifact.name.to_lowercase().contains(&query)
                    && !firmware_variant_label(&artifact.variant)
                        .to_lowercase()
                        .contains(&query)
                {
                    continue;
                }
                count += 1;
                artifacts = artifacts.child(self.flash_remote_artifact(index, artifact, cx));
            }
        }
        if eligible_count == 0 {
            let message = tr("firmware.image.no_compatible");
            artifacts = artifacts.child(
                div()
                    .id("firmware-artifact-no-compatible")
                    .role(Role::Status)
                    .aria_label(message.clone())
                    .test_support()
                    .text_sm()
                    .whitespace_normal()
                    .child(message),
            );
        } else if count == 0 {
            let message = tr("firmware.remote.search.empty");
            artifacts = artifacts.child(
                div()
                    .flex()
                    .flex_col()
                    .items_start()
                    .gap_2()
                    .child(
                        div()
                            .id("firmware-artifact-search-empty")
                            .role(Role::Status)
                            .aria_label(message.clone())
                            .test_support()
                            .text_sm()
                            .whitespace_normal()
                            .child(message),
                    )
                    .child(
                        Button::new("firmware-artifact-clear-search")
                            .label(tr("firmware.remote.search.clear"))
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.firmware_search
                                    .update(cx, |input, cx| input.set_value("", window, cx));
                                this.firmware_search.focus_handle(cx).focus(window, cx);
                            })),
                    ),
            );
        }
        div()
            .min_w_0()
            .flex()
            .flex_col()
            .gap_2()
            .child(
                div()
                    .min_w_0()
                    .w_full()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(
                        div().flex_1().min_w_0().child(
                            Input::new(&self.firmware_search)
                                .id("firmware-artifact-search")
                                .aria_label(tr("firmware.remote.search.placeholder"))
                                .prefix(IconName::Search)
                                .cleanable(true),
                        ),
                    )
                    .child(
                        div()
                            .flex_shrink_0()
                            .text_xs()
                            .text_color(cx.theme().muted_foreground)
                            .child(format!("{count} / {}", directory.len())),
                    ),
            )
            .child(artifacts.overflow_y_scroll())
            .into_any_element()
    }
}

#[cfg(test)]
#[path = "remote_regression_tests.rs"]
mod remote_regression_tests;
