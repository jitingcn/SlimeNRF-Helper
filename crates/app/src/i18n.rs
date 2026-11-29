use crate::features::settings::store::Language;

/// Set the shared application and GPUI component locale; report an effective change.
pub(crate) fn set_language(language: Language) -> bool {
    let code = language.code();
    if &*gpui_kit::component::locale() == code {
        return false;
    }
    gpui_kit::component::set_locale(code);
    true
}

/// Translate application UI keys, never device output, user-provided names, or arbitrary errors.
/// Stored operation results, errors, and history retain their creation language.
pub fn tr(key: &str) -> String {
    rust_i18n::t!(key).to_string()
}

#[cfg(test)]
mod tests;
