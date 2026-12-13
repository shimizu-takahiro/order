use order_app::workspace::{
    register_folder, resolve_folder, same_path, Identities, Models, Registration, Resolver,
};
use order_core::settings::{PermissionPolicy, Settings, Workspace};
use std::{collections::BTreeMap, fs, path::Path};

fn resolve<'a>(
    config: &'a Settings,
    identities: &'a Identities,
    models: &'a Models,
) -> Resolver<'a> {
    Resolver {
        config,
        added: &[],
        identities,
        models,
        home: None,
    }
}

#[test]
fn windows_workspace_identity_matches_different_path_spellings() {
    assert!(same_path(
        Path::new(r"C:\Work\Repo\"),
        Path::new(r"c:\work\repo")
    ));
    assert!(same_path(Path::new(r"\\?\C:\Work"), Path::new("C:/work")));
    assert!(!same_path(Path::new(r"C:\Work\A"), Path::new(r"C:\Work\B")));
}

#[test]
fn added_folders_reuse_a_known_path_and_disambiguate_names() {
    let temp = tempfile::tempdir().unwrap();
    let a = temp.path().join("one/repo");
    let b = temp.path().join("two/repo");
    for path in [&a, &b] {
        fs::create_dir_all(path).unwrap();
    }
    let config = Settings::default();
    let models = BTreeMap::new();
    let mut identities = Identities::default();
    let mut added = Vec::new();
    for (path, expected) in [(&a, "repo"), (&a, "repo"), (&b, "repo (2)")] {
        identities.update(&config, &added, None);
        let entries = Resolver {
            config: &config,
            added: &added,
            identities: &identities,
            models: &models,
            home: None,
        }
        .choices();
        let resolved = resolve_folder(path, entries.clone()).unwrap();
        match register_folder(resolved, &entries) {
            Registration::Existing(id) => {
                assert_eq!(entries.iter().find(|w| w.id == id).unwrap().name, expected);
            }
            Registration::New(workspace) => {
                assert_eq!(workspace.name, expected);
                added.push(workspace);
            }
        }
    }
    assert_eq!(added.len(), 2);
    added[1].permission = Some(PermissionPolicy::AllowAll);
    let loaded: Vec<Workspace> =
        serde_json::from_slice(&serde_json::to_vec(&added).unwrap()).unwrap();
    identities.update(&config, &loaded, None);
    let resolver = Resolver {
        config: &config,
        added: &loaded,
        identities: &identities,
        models: &models,
        home: None,
    };
    let id = resolver.choices().last().unwrap().id;
    let chosen = resolver.selected(Some(id));
    assert_eq!(chosen.path, dunce::canonicalize(b).unwrap());
    assert_eq!(chosen.permission, PermissionPolicy::Ask);
}

#[test]
fn folder_registration_rechecks_identity_when_a_name_has_been_reused() {
    let temp = tempfile::tempdir().unwrap();
    let original = temp.path().join("repo");
    let replacement = temp.path().join("other");
    fs::create_dir_all(&original).unwrap();
    fs::create_dir_all(&replacement).unwrap();
    let mut config = Settings::default();
    config.workspaces.push(Workspace {
        name: "repo".into(),
        path: original.clone(),
        agent: None,
        model: None,
        permission: None,
    });
    let models = BTreeMap::new();
    let mut identities = Identities::default();
    identities.update(&config, &[], None);
    let initial = resolve(&config, &identities, &models).choices();
    let resolved = resolve_folder(&original, initial.clone()).unwrap();
    config.workspaces[0].path = replacement.clone();
    identities.update(&config, &[], None);
    let entries = resolve(&config, &identities, &models).choices();
    assert_ne!(entries[0].id, initial[0].id);
    assert!(identities.matches_saved(&entries[0], None, "REPO", &replacement));
    assert!(!identities.matches_saved(&entries[0], None, "repo", &original));
    assert!(!identities.matches_saved(&entries[0], Some(initial[0].id), "repo", &replacement));
    let Registration::New(added) = register_folder(resolved, &entries) else {
        panic!("the original directory needs a new registration");
    };
    assert_eq!(added.name, "repo (2)");
    assert_eq!(added.path, dunce::canonicalize(original).unwrap());
}

#[test]
fn resolver_uses_the_selected_provider_and_preserves_model_precedence() {
    let home = Path::new(r"C:\Users\example");
    let config = Settings::parse(
        "[actions.ask]\nagent='gemini'\n[agents.gemini]\nmodel='provider-default'\n\
         [[workspaces]]\nname='primary'\npath='~'\nmodel='workspace-default'\npermission='deny-requests'\n\
         [[workspaces]]\nname='secondary'\npath='~'\nagent='codex'",
    )
    .unwrap();
    let mut identities = Identities::default();
    identities.update(&config, &[], Some(home));
    let empty = Models::new();
    let primary = Resolver {
        home: Some(home),
        ..resolve(&config, &identities, &empty)
    }
    .selected(None);
    assert_eq!(primary.path, home);
    assert_eq!(primary.agent, "gemini");
    assert_eq!(primary.model.as_deref(), Some("workspace-default"));
    assert_eq!(primary.permission, PermissionPolicy::DenyRequests);
    let models = Models::from([(
        primary.id,
        BTreeMap::from([
            ("copilot".into(), "copilot-choice".into()),
            ("gemini".into(), "preferred".into()),
        ]),
    )]);
    let current = Resolver {
        home: Some(home),
        ..resolve(&config, &identities, &models)
    };
    assert_eq!(current.selected(None).model.as_deref(), Some("preferred"));
    assert_eq!(
        current
            .for_agent(&primary, "copilot")
            .unwrap()
            .model
            .as_deref(),
        Some("copilot-choice"),
    );
    let secondary = current.choices().pop().unwrap();
    assert_eq!(secondary.agent, "codex");
    assert_eq!(secondary.model, None);
}

#[test]
fn selection_models_and_history_follow_a_rename_after_reorder_and_restart() {
    let mut config = Settings::parse(
        "[[workspaces]]\nname='primary'\npath='~'\n\
         [[workspaces]]\nname='secondary'\npath='~'",
    )
    .unwrap();
    let mut identities = Identities::default();
    identities.update(&config, &[], None);
    let original = resolve(&config, &identities, &Models::new()).selected(None);
    let encoded = serde_json::to_value(&identities).unwrap();
    let mut loaded: Identities = serde_json::from_value(encoded).unwrap();
    config.workspaces[0].name = "renamed".into();
    config.workspaces.reverse();
    assert!(loaded.update(&config, &[], None));
    assert!(!loaded.update(&config, &[], None));
    let models = Models::from([(
        original.id,
        BTreeMap::from([("copilot".into(), "preferred".into())]),
    )]);
    let resolver = resolve(&config, &loaded, &models);
    let renamed = resolver.selected(Some(original.id));
    assert_eq!(renamed.name, "renamed");
    assert_eq!(renamed.model.as_deref(), Some("preferred"));
    assert!(loaded.matches_saved(&renamed, Some(original.id), "primary", &original.path));
    assert!(loaded.matches_saved(&renamed, None, "primary", &original.path));
    assert!(!loaded.matches_saved(&renamed, Some(original.id), "primary", Path::new("other")));
}
