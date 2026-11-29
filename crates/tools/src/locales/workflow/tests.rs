use super::*;

fn setup(english: &str) -> tempfile::TempDir {
    let directory = tempfile::tempdir().expect("create a temporary catalogs directory");
    fs::write(directory.path().join(ENGLISH), english).expect("write the English catalog");
    directory
}

fn invoke(directory: &tempfile::TempDir, args: &[&str]) -> Result<(), String> {
    let args: Vec<_> = args.iter().copied().map(OsString::from).collect();
    run_in(directory.path(), &args)
}

#[test]
fn new_seeds_a_nested_template_without_overwriting_a_catalog() {
    let directory = setup("app:\n  'null': \"A: # %{name} \\\"quoted\\\"\\nNext line\"\n");
    let path = directory.path().join("fr-CA.yml");
    invoke(&directory, &["new", "fr-CA"]).unwrap();

    let (template, catalog) = read_catalog(&path).unwrap();
    assert!(template.contains(" # TRANSLATE"));
    assert_eq!(
        catalog.messages()["app.null"],
        "A: # %{name} \"quoted\"\nNext line"
    );
    invoke(&directory, &["check", "fr-CA"]).unwrap();

    let reviewed = "# Keep this comment\napp:\n  'null': 'Texte %{name}'\n";
    fs::write(&path, reviewed).unwrap();
    assert!(invoke(&directory, &["new", "fr-CA"]).is_err());
    assert_eq!(fs::read_to_string(path).unwrap(), reviewed);
    for args in [["new", "../fr"], ["new", "fr.yml"], ["sync", "en"]] {
        assert!(invoke(&directory, &args).is_err(), "accepted {args:?}");
    }
}

#[test]
fn check_aggregates_missing_extra_and_placeholder_diagnostics() {
    let directory = setup("app: {first: 'Open %{file} in %{app}', second: Close}");
    fs::write(
        directory.path().join("fr.yml"),
        "app: {first: '%{app} : %{file} (%{file})', second: Fermer}",
    )
    .unwrap();
    fs::write(
        directory.path().join("de.yml"),
        "app: {first: 'Öffne %{datei} in %{app}', old: Alt}",
    )
    .unwrap();
    fs::write(
        directory.path().join("es.yml"),
        "app:\n  first: Texto\n  first: Otro texto\n",
    )
    .unwrap();

    invoke(&directory, &["check", "fr"]).unwrap();
    let error = invoke(&directory, &["check"]).unwrap_err();
    for diagnostic in [
        "de.yml",
        "Missing key: app.second",
        "Extra key: app.old",
        "Placeholder mismatch: app.first",
        "\"file\"",
        "\"datei\"",
        "es.yml",
        "duplicate entry",
    ] {
        assert!(
            error.contains(diagnostic),
            "missing {diagnostic:?}: {error}"
        );
    }
}

#[test]
fn sync_inserts_only_missing_text_and_preserves_comments_and_line_endings() {
    let directory = setup(
        "app:\n  tools:\n    existing: 'First %{name}'\n    missing: \"Steps for %{name}\\nDetails\"\n  title: Title\n  update:\n    hint: Hint\nnotices:\n  open: Open\n",
    );
    let path = directory.path().join("fr.yml");
    let existing = "# French\napp: # app comment\n  tools:\n    # Keep as written\n    existing: |-\n      Texte %{name}\n      another: \"literal, not a new key\"\n  # Sidebar title\n  title: 'Outils' # note\n# End of catalog\n";
    fs::write(&path, existing.replace('\n', "\r\n")).unwrap();

    invoke(&directory, &["sync", "fr"]).unwrap();

    let expected = existing
        .replace(
            "  # Sidebar title",
            "    missing: \"Steps for %{name}\\nDetails\" # TRANSLATE\n  # Sidebar title",
        )
        .replace(
            "# End of catalog",
            "  update:\n    hint: \"Hint\" # TRANSLATE\nnotices:\n  open: \"Open\" # TRANSLATE\n# End of catalog",
        )
        .replace('\n', "\r\n");
    assert_eq!(fs::read_to_string(&path).unwrap(), expected);
    invoke(&directory, &["check", "fr"]).unwrap();
    invoke(&directory, &["sync", "fr"]).unwrap();
    assert_eq!(fs::read_to_string(path).unwrap(), expected);
}

#[test]
fn sync_leaves_unrelated_flow_sections_extra_keys_and_placeholders_alone() {
    let directory = setup("app: {label: 'Value %{name}', open: Open}\nnotice: {title: Notice}\n");
    let path = directory.path().join("fr.yml");
    let existing =
        "notice: {title: Avis} # as written\napp:\n  extra: Texte\n  label: 'Texte %{nom}'";
    fs::write(&path, existing).unwrap();

    invoke(&directory, &["sync", "fr"]).unwrap();

    assert_eq!(
        fs::read_to_string(path).unwrap(),
        format!("{existing}\n  open: \"Open\" # TRANSLATE\n")
    );
    let error = invoke(&directory, &["check", "fr"]).unwrap_err();
    assert!(error.contains("Extra key: app.extra"), "{error}");
    assert!(error.contains("Placeholder mismatch: app.label"), "{error}");
    assert!(!error.contains("Missing key"), "{error}");
}

#[test]
fn sync_refuses_conflicting_sections_and_affected_flow_mappings_without_writing() {
    let directory = setup("app:\n  title: English\n  dialog:\n    close: Close\n");
    let path = directory.path().join("fr.yml");
    for (existing, diagnostic) in [
        (
            "app:\n  title:\n    former: Texte\n",
            "app.title; it is already a section",
        ),
        (
            "app:\n  dialog: Texte\n",
            "app.dialog is already a translation",
        ),
        ("app: {title: Texte}\n", "use a block mapping for app"),
    ] {
        fs::write(&path, existing).unwrap();
        let error = invoke(&directory, &["sync", "fr"]).unwrap_err();
        assert!(error.contains(diagnostic), "{error}");
        assert_eq!(fs::read_to_string(&path).unwrap(), existing);
    }
}
