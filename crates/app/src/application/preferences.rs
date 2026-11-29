use super::{
    Workbench,
    command_panel::{CommandPreparation, PendingCommand, PrepareAction},
};
use crate::{
    components::language_picker::language_picker,
    features::settings::{
        store::{Language, Preferences},
        theme,
    },
    i18n::{self, tr},
};
use gpui_kit::base::TestSupportExt as _;
use gpui_kit::component::{ActiveTheme, button::Button};
use gpui_kit::{AnyElement, Context, IntoElement, Role, Window, div, prelude::*};

impl Workbench {
    pub(super) fn language_picker(
        &self,
        id: &'static str,
        cx: &Context<Self>,
    ) -> impl IntoElement + use<> {
        let owner = cx.weak_entity();
        language_picker(
            id,
            self.preferences.language,
            move |language, window, cx| {
                let _ = owner.update(cx, |this, cx| {
                    this.set_language(language, window, cx);
                });
            },
        )
    }

    pub(super) fn preference_save_status(&self, cx: &mut Context<Self>) -> AnyElement {
        let mut status = div().flex_shrink_0().flex().flex_col().gap_2();
        if let Some(error) = &self.preferences_io.load_error {
            status = status.child(
                div()
                    .text_sm()
                    .whitespace_normal()
                    .text_color(cx.theme().danger)
                    .child(
                        rust_i18n::t!("app.settings.error.load_unchanged", error = error)
                            .to_string(),
                    ),
            );
        }
        if let Some(error) = &self.preferences_io.save_error {
            let message =
                rust_i18n::t!("app.settings.error.session_only", error = error).to_string();
            status = status
                .child(
                    div()
                        .id("settings-save-error")
                        .role(Role::Alert)
                        .test_support()
                        .aria_label(message.clone())
                        .text_sm()
                        .whitespace_normal()
                        .text_color(cx.theme().danger)
                        .child(message),
                )
                .child(
                    Button::new("retry-save-preferences")
                        .label(tr("app.settings.action.retry_save"))
                        .on_click(cx.listener(|this, _, _, cx| this.save_preferences(cx))),
                );
        }
        status.into_any_element()
    }

    fn refresh_input_placeholders(&self, window: &mut Window, cx: &mut Context<Self>) {
        self.settings.refresh_placeholder(window, cx);
        self.command_search.update(cx, |input, cx| {
            input.set_placeholder(tr("commands.search.placeholder"), window, cx);
        });
        self.firmware_search.update(cx, |input, cx| {
            input.set_placeholder(tr("firmware.remote.search.placeholder"), window, cx);
        });
        self.batch_input.update(cx, |input, cx| {
            input.set_placeholder(tr("serial.terminal.command_placeholder.batch"), window, cx);
        });
        for terminal in self.terminals.values() {
            terminal.input.update(cx, |input, cx| {
                input.set_placeholder(tr("serial.terminal.command_placeholder.single"), window, cx);
            });
        }
        let parameter = match &self.sidebar.pending {
            Some(PendingCommand::Parameter { preset, input, .. }) => Some((*preset, input)),
            Some(PendingCommand::Connecting(CommandPreparation {
                action:
                    PrepareAction::Preset {
                        preset,
                        input: Some(input),
                    },
                ..
            })) => Some((*preset, input)),
            _ => None,
        };
        if let Some((preset, input)) = parameter {
            input.update(cx, |input, cx| {
                input.set_placeholder(tr(preset.parameter.hint()), window, cx);
            });
        }
        self.replay
            .update(cx, |replay, cx| replay.locale_changed(window, cx));
    }

    fn refresh_pending_status(&mut self) {
        // Prepared target captions stay with their frozen command facts.
        for (port, terminal) in &mut self.terminals {
            if terminal
                .pending
                .as_ref()
                .is_some_and(|pending| pending.error.is_none())
            {
                terminal.status = Some(
                    rust_i18n::t!("serial.terminal.status.connecting", port = port)
                        .to_string()
                        .into(),
                );
            }
        }
    }

    pub(super) fn set_language(
        &mut self,
        language: Option<Language>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.shutting_down {
            return;
        }
        let choice_changed = self.preferences.language != language;
        self.preferences.language = language;
        self.refresh_language(window, cx);
        if choice_changed {
            self.save_preferences(cx);
        }
    }

    fn refresh_language(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let language = self
            .preferences
            .language
            .unwrap_or_else(Language::from_system);
        if !i18n::set_language(language) {
            return;
        }
        #[cfg(target_os = "macos")]
        super::bootstrap::set_macos_menus(cx);
        self.refresh_pending_status();
        self.refresh_input_placeholders(window, cx);
        self.refresh_temperature_locale(cx);
        self.refresh_rssi_locale(cx);
        self.refresh_notices_locale(cx);
        self.scan_inventory(cx);
        cx.refresh_windows();
    }

    pub(super) fn update_preferences(
        &mut self,
        preferences: Preferences,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.shutting_down || self.preferences == preferences {
            return;
        }
        let advanced_changed = self.preferences.advanced_features != preferences.advanced_features;
        if advanced_changed
            && !self
                .flash
                .prepare_advanced_features(preferences.advanced_features)
        {
            return;
        }
        let language_choice_changed = self.preferences.language != preferences.language;
        let theme_changed = self.preferences.appearance != preferences.appearance
            || self.preferences.accent != preferences.accent;
        self.preferences = preferences;
        self.flash
            .set_confirmation_policy(self.preferences.minimal_firmware_confirmation);
        if advanced_changed {
            self.sync_esb_page();
        }
        if theme_changed {
            theme::apply(&self.preferences, cx);
        }
        if language_choice_changed {
            self.refresh_language(window, cx);
        }
        self.save_preferences(cx);
    }
}
