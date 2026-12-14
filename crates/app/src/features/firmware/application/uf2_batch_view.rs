use super::*;

fn batch_image_kind(image: &Image, purpose: Uf2ImagePurpose) -> String {
    match purpose {
        Uf2ImagePurpose::Bootloader(_) => tr("firmware.category.bootloader"),
        Uf2ImagePurpose::Application => {
            let category = tr("firmware.category.application");
            if let [hint] = image.hints.as_ref()
                && let Some(kind) = hint.kind
            {
                let role = ota_role_label_for_receiver(kind == board_catalog::EsbOtaKind::Receiver);
                let variant = firmware_variant_label(&hint.variant);
                format!("{category} · {role} · {variant}")
            } else {
                category
            }
        }
    }
}

impl Workbench {
    pub(super) fn uf2_batch_review_button(
        &self,
        available: bool,
        cx: &mut Context<Self>,
    ) -> Button {
        Button::new("uf2-batch-review")
            .label(tr("firmware.uf2.batch_review"))
            .disabled(!available)
            .on_click(cx.listener(|this, _, _, cx| {
                if this.shutting_down || this.flash.busy() || this.flash_mode() != Mode::Uf2 {
                    return;
                }
                match this.selected_flash_action() {
                    Ok(action) if this.flash.batch_board(&action).is_some() => {
                        this.review_flash(action);
                        this.flash.batch_review = true;
                    }
                    Ok(_) => this
                        .flash
                        .set_error(Mode::Uf2, tr("firmware.uf2.batch_invalid")),
                    Err(error) => this.flash.set_error(Mode::Uf2, error),
                }
                cx.notify();
            }))
    }

    #[inline(never)]
    pub(super) fn uf2_batch_scope(&self, action: &Action, cx: &App) -> AnyElement {
        let (Action::Uf2(_, image, purpose), Some(board)) =
            (action, self.flash.batch_board(action))
        else {
            return flash_target_text(tr("firmware.uf2.batch_invalid"));
        };
        div()
            .flex()
            .flex_col()
            .gap_2()
            .text_sm()
            .whitespace_normal()
            .child(
                div()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(batch_image_kind(image, *purpose)),
            )
            .child(rust_i18n::t!("firmware.uf2.batch_scope", board = board).to_string())
            .child(
                div()
                    .text_color(cx.theme().warning)
                    .child(tr("firmware.uf2.batch_wiring")),
            )
            .child(tr("firmware.uf2.batch_identity"))
            .into_any_element()
    }

    #[inline(never)]
    pub(super) fn uf2_batch_header(
        &self,
        batch: &uf2_batch::Uf2Batch,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let title = rust_i18n::t!("firmware.uf2.batch_active", count = batch.completed).to_string();
        let status = tr(if batch.first.is_some() {
            "firmware.uf2.batch_checking"
        } else if batch.in_flight.is_empty() {
            "firmware.uf2.batch_waiting"
        } else {
            "firmware.uf2.batch_writing"
        });
        div()
            .flex()
            .flex_shrink_0()
            .items_center()
            .gap_3()
            .child(
                div()
                    .id("uf2-batch-status")
                    .role(Role::Status)
                    .aria_label(format!("{title}. {status}"))
                    .test_support()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .whitespace_normal()
                    .child(
                        div()
                            .text_base()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(title),
                    )
                    .child(div().text_sm().child(status)),
            )
            .child(
                Button::new("uf2-batch-stop")
                    .label(tr("firmware.uf2.batch_stop"))
                    .primary()
                    .when(!cx.theme().is_dark(), |button| button.outline())
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.flash.stop_uf2_batch();
                        cx.notify();
                    })),
            )
            .into_any_element()
    }

    #[inline(never)]
    pub(super) fn uf2_batch_drives(&self, batch: &uf2_batch::Uf2Batch, cx: &App) -> AnyElement {
        let mut panel = flash_panel(cx).child(
            div()
                .text_base()
                .font_weight(FontWeight::SEMIBOLD)
                .child(tr("firmware.uf2.batch_drives")),
        );
        if self.flash.volumes.is_empty() {
            panel = panel.child(flash_target_text(tr("firmware.uf2.batch_empty")));
        }
        for volume in &self.flash.volumes {
            let id = &volume.identity;
            let state = if let Some(first) = &batch.first {
                if first.iter().any(|initial| initial.identity == *id) {
                    "firmware.uf2.batch_checking"
                } else {
                    "firmware.uf2.batch_skipped"
                }
            } else if batch.in_flight.contains(id) {
                "firmware.uf2.batch_submitted"
            } else if volume.board_id.as_deref() != Some(batch.board_id.as_str()) {
                "firmware.uf2.batch_skipped_board"
            } else if self
                .flash
                .results
                .iter()
                .any(|(target, _)| target.key == *id)
            {
                "firmware.uf2.batch_copied"
            } else if batch.seen.contains(id) {
                "firmware.uf2.batch_skipped_seen"
            } else {
                "firmware.uf2.batch_pending"
            };
            panel = panel.child(
                div()
                    .min_w_0()
                    .text_sm()
                    .whitespace_normal()
                    .child(div().font_weight(FontWeight::SEMIBOLD).child(format!(
                        "{} · {}",
                        uf2_drive_path(&volume.mount).display(),
                        volume.label
                    )))
                    .child(format!(
                        "Board-ID: {} · {}",
                        volume.board_id.as_deref().unwrap_or("?"),
                        tr(state)
                    )),
            );
        }
        panel.into_any_element()
    }

    #[inline(never)]
    pub(super) fn uf2_batch_image(&self, batch: &uf2_batch::Uf2Batch, cx: &App) -> AnyElement {
        flash_panel(cx)
            .text_sm()
            .whitespace_normal()
            .child(
                div()
                    .text_base()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(tr("firmware.uf2.batch_locked")),
            )
            .child(format!("Board-ID: {}", batch.board_id))
            .child(batch_image_kind(&batch.image, batch.purpose))
            .child(self.flash_image_identity(&batch.image, "batch", cx))
            .child(
                div()
                    .text_color(cx.theme().warning)
                    .child(tr("firmware.uf2.batch_wiring")),
            )
            .when(
                matches!(batch.purpose, Uf2ImagePurpose::Bootloader(_)),
                |panel| {
                    panel.child(
                        div()
                            .text_color(cx.theme().warning)
                            .child(tr("firmware.confirmation.bootloader_risk")),
                    )
                },
            )
            .child(tr("firmware.uf2.batch_identity"))
            .child(tr("firmware.uf2.batch_stop_help"))
            .into_any_element()
    }
}
