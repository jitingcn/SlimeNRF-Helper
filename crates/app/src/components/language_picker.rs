use crate::features::settings::store::Language;
use gpui_kit::component::{
    IconName, Sizable,
    button::Button,
    menu::{DropdownMenu, PopupMenuItem},
};
use gpui_kit::{Anchor, App, IntoElement, Styled as _, Window};

pub(crate) fn language_picker(
    id: &'static str,
    current: Language,
    on_change: impl Fn(Language, &mut Window, &mut App) + Clone + 'static,
) -> impl IntoElement {
    let name = current.native_name();
    let title = rust_i18n::t!("app.settings.language.title");
    Button::new(id)
        .outline()
        .small()
        .max_w_full()
        .icon(IconName::Globe)
        .label(name)
        .accessibility_label(format!("{title}: {name}"))
        .dropdown_caret(true)
        .dropdown_menu_with_anchor(Anchor::TopRight, move |menu, _, _| {
            Language::ALL
                .iter()
                .fold(menu.scrollable(true), |menu, &language| {
                    let on_change = on_change.clone();
                    menu.item(
                        PopupMenuItem::new(language.native_name())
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
