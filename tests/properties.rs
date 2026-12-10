//! Property tests: hostile manifest text must never panic the parser.

use proptest::prelude::*;

use slopguard::manifest::{normalize_pypi, Ecosystem};

fn any_text() -> impl Strategy<Value = String> {
    proptest::collection::vec(any::<char>(), 0..512).prop_map(|chars| chars.into_iter().collect())
}

proptest! {
    #[test]
    fn cargo_parser_never_panics(text in any_text()) {
        let dir = tempfile::tempdir().expect("temp dir");
        let path = dir.path().join("Cargo.toml");
        std::fs::write(&path, &text).expect("write");
        let _ = slopguard::manifest::parse(&path);
    }

    #[test]
    fn package_json_parser_never_panics(text in any_text()) {
        let dir = tempfile::tempdir().expect("temp dir");
        let path = dir.path().join("package.json");
        std::fs::write(&path, &text).expect("write");
        let _ = slopguard::manifest::parse(&path);
    }

    #[test]
    fn requirements_parser_never_panics(text in any_text()) {
        let dir = tempfile::tempdir().expect("temp dir");
        let path = dir.path().join("requirements.txt");
        std::fs::write(&path, &text).expect("write");
        let parsed = slopguard::manifest::parse(&path).expect("requirements never fails");
        for dependency in parsed {
            prop_assert!(!dependency.name.is_empty());
            prop_assert!(!dependency.name.contains(char::is_whitespace));
        }
    }

    #[test]
    fn go_mod_parser_never_panics(text in any_text()) {
        let dir = tempfile::tempdir().expect("temp dir");
        let path = dir.path().join("go.mod");
        std::fs::write(&path, &text).expect("write");
        let _ = slopguard::manifest::parse(&path);
    }

    #[test]
    fn pypi_normalization_is_idempotent(name in "[A-Za-z0-9._-]{0,32}") {
        let once = normalize_pypi(&name);
        let twice = normalize_pypi(&once);
        prop_assert_eq!(once.clone(), twice);
        prop_assert!(!once.contains('_'));
        prop_assert!(!once.contains('.'));
    }

    #[test]
    fn ecosystem_labels_round_trip(index in 0usize..4) {
        let ecosystems = [Ecosystem::Cargo, Ecosystem::Npm, Ecosystem::Pypi, Ecosystem::Go];
        let ecosystem = ecosystems[index];
        prop_assert_eq!(Ecosystem::from_label(ecosystem.label()), Some(ecosystem));
    }
}
