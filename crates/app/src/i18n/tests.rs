use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::Path,
};

use slimenrf_tools::locales::Catalog;

use crate::features::settings::store::Language;

#[test]
fn actual_catalogs_match_registration_compiled_translations_and_english_fallback() {
    const UNKNOWN_LOCALE: &str = "x-slimenrf-unregistered";

    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../locales");
    let files: BTreeSet<_> = fs::read_dir(&root)
        .expect("read application locale directory")
        .map(|entry| entry.expect("read locale entry").path())
        .collect();
    let registered: BTreeSet<_> = Language::ALL
        .iter()
        .map(|language| language.code())
        .collect();
    let expected_files: BTreeSet<_> = registered
        .iter()
        .map(|locale| root.join(format!("{locale}.yml")))
        .collect();
    assert_eq!(files, expected_files, "every catalog must be registered");
    assert_eq!(
        crate::_rust_i18n_available_locales()
            .iter()
            .map(|locale| locale.as_ref())
            .collect::<BTreeSet<_>>(),
        registered
    );
    let catalogs: BTreeMap<_, _> = registered
        .into_iter()
        .map(|locale| {
            let filename = format!("{locale}.yml");
            let content = fs::read_to_string(root.join(&filename)).expect("read locale catalog");
            let catalog = Catalog::parse(&filename, &content).expect("valid locale catalog");
            (locale, catalog)
        })
        .collect();

    let english = &catalogs[Language::English.code()];
    for (&locale, catalog) in &catalogs {
        let issues = english.issues(catalog);
        assert!(issues.is_empty(), "{locale}: {}", issues.join("\n"));
        for (key, expected) in catalog.messages() {
            let key = key.as_str();
            assert_eq!(
                crate::_rust_i18n_backend()
                    .translate(locale, key)
                    .as_deref(),
                Some(expected.as_str()),
                "Compiled catalog differs: {locale}: {key}"
            );
            assert_eq!(rust_i18n::t!(key, locale = locale), expected.as_str());
        }
    }

    for (key, expected) in english.messages() {
        let key = key.as_str();
        assert_eq!(
            rust_i18n::t!(key, locale = UNKNOWN_LOCALE),
            expected.as_str(),
            "English fallback differs: {key}"
        );
    }
    let missing = "contract_probe.missing_translation";
    assert!(crate::_rust_i18n_try_translate(UNKNOWN_LOCALE, missing).is_none());
    assert_eq!(rust_i18n::t!(missing, locale = UNKNOWN_LOCALE), missing);
}
