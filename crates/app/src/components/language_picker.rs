use crate::features::settings::store::Language;
use gpui_kit::component::{
    IconName, Sizable,
    button::Button,
    menu::{DropdownMenu, PopupMenuItem},
};
use gpui_kit::{Anchor, App, IntoElement, SharedString, Styled as _, Window};

fn language_label(language: Option<Language>) -> SharedString {
    match language {
        Some(language) => SharedString::new_static(language.native_name()),
        None => rust_i18n::t!("app.settings.language.follow_system").into(),
    }
}

pub(crate) fn language_picker(
    id: &'static str,
    current: Option<Language>,
    on_change: impl Fn(Option<Language>, &mut Window, &mut App) + Clone + 'static,
) -> impl IntoElement {
    let name = language_label(current);
    let title = rust_i18n::t!("app.settings.language.title");
    Button::new(id)
        .outline()
        .small()
        .max_w_full()
        .icon(IconName::Globe)
        .accessibility_label(format!("{title}: {name}"))
        .label(name)
        .dropdown_caret(true)
        .dropdown_menu_with_anchor(Anchor::TopRight, move |menu, _, _| {
            std::iter::once(None)
                .chain(Language::ALL.iter().copied().map(Some))
                .fold(menu.scrollable(true), |menu, language| {
                    let on_change = on_change.clone();
                    menu.item(
                        PopupMenuItem::new(language_label(language))
                            .checked(language == current)
                            .on_click(move |_, window, cx| on_change(language, window, cx)),
                    )
                })
        })
}

#[cfg(test)]
pub(crate) fn click_language_option(language: Language, window: &mut Window, cx: &mut App) {
    use gpui_kit::test::TestWindowExt as _;

    let mut menu = window.within("popup-menu");
    let item = menu.find_by_label(language.native_name());
    let id = item.path().last().expect("language item ID").clone();
    menu.click(id, cx);
}
