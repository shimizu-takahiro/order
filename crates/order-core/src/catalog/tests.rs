use super::*;

#[test]
fn builtins_have_unique_descriptors() {
    let cfg = Settings::compile(crate::settings::DEFAULT_CONFIG).unwrap();
    let actions = cfg.registry.for_provider(&cfg, "codex");
    assert_eq!(actions.len(), ActionId::ALL.len());
    for id in ActionId::ALL {
        let action = cfg.registry.get(&id).unwrap();
        assert_eq!(action.id, id);
    }
    let ask = actions.iter().find(|a| a.id == ActionId::Ask).unwrap();
    assert_eq!(ask.primary.label, "Ask Codex");
    assert_eq!(ask.route, ActionRoute::Submit);
    assert_eq!(ask.fallback_label.as_deref(), Some("Ask Codex"));
    assert!(Settings::parse("[launcher]\ndefault_action='workspace'").is_err());
}

#[test]
fn launcher_routes_use_capabilities_independent_of_labels_and_custom_names() {
    let cfg = Settings::compile(concat!(
        "[actions.find]\ntitle='Different label'\n",
        "[commands.find]\nenabled=true\ntitle='Find'\n[commands.find.target]\nkind='prompt'\ntemplate='{text}'\n"
    )).unwrap();
    for (id, route) in [
        (
            ActionId::Find,
            ActionRoute::Search {
                mode: SearchMode::Find,
            },
        ),
        (
            ActionId::Grep,
            ActionRoute::Search {
                mode: SearchMode::Grep,
            },
        ),
        (
            ActionId::Exec,
            ActionRoute::Chooser {
                chooser: ChooserKind::Exec,
            },
        ),
        (
            ActionId::History,
            ActionRoute::Chooser {
                chooser: ChooserKind::History,
            },
        ),
        (ActionId::Calc, ActionRoute::Calculator),
        (ActionId::Custom("find".into()), ActionRoute::Command),
    ] {
        assert_eq!(cfg.registry.get(&id).unwrap().route, route);
    }
}

#[test]
fn additional_aliases_preserve_custom_names_and_explicit_overrides() {
    let defaults = Settings::compile(crate::settings::DEFAULT_CONFIG).unwrap();
    assert_eq!(
        defaults.registry.get(&ActionId::Ask).unwrap().aliases,
        ["chat", "ask", "a"]
    );
    assert_eq!(
        defaults.registry.get(&ActionId::Workspace).unwrap().aliases,
        ["switch", "workspace", "ws"]
    );
    let taken = Settings::compile("[commands.chat]\ntitle='chat'\nenabled=true\ntarget={kind='prompt', template='Custom'}\naliases=['SWITCH']").unwrap();
    assert_eq!(
        taken.registry.get(&ActionId::Ask).unwrap().aliases,
        ["ask", "a"]
    );
    assert_eq!(
        taken.registry.get(&ActionId::Workspace).unwrap().aliases,
        ["workspace", "ws"]
    );
    let custom = Settings::compile("[actions.ask]\naliases=['askme']").unwrap();
    assert_eq!(
        custom.registry.get(&ActionId::Ask).unwrap().aliases,
        ["askme"]
    );
}

#[test]
fn custom_descriptors_never_expose_the_template() {
    let cfg = Settings::compile(
        "[commands.find]\ntitle='find'\nenabled=true\ntarget={kind='prompt', template='private: {text}'}\n[commands.echo]\ntitle='echo'\nenabled=true\ntarget={kind='prompt', template='{text}'}",
    )
    .unwrap();
    let actions = cfg.registry.for_provider(&cfg, "gemini");
    assert!(!serde_json::to_string(&actions)
        .unwrap()
        .contains("private:"));
}

#[test]
fn note_preserves_existing_prompt_names_and_aliases() {
    let cfg = Settings::compile("").unwrap();
    let note = cfg.registry.get(&ActionId::Note).unwrap();
    assert_eq!(note.aliases, ["note", "n"]);
    assert_eq!(note.primary.verb, Verb::SaveNote);
    assert_eq!(note.secondary.as_ref().unwrap().verb, Verb::SaveAndOpen);
    assert_eq!(note.attachment_policy, AttachmentPolicy::Any);
    assert!(note.fallback_label.is_none());
    assert!(Settings::parse("[launcher]\ndefault_action={builtin='note'}").is_err());

    let cfg = Settings::compile("[commands.note]\ntitle='note'\nenabled=true\ntarget={kind='prompt', template='Keep {text}'}").unwrap();
    let note = cfg.registry.get(&ActionId::Note).unwrap();
    assert_eq!(note.aliases, ["n"]);
    assert!(cfg.registry.get(&ActionId::Custom("note".into())).is_some());

    let cfg = Settings::compile("[commands.other]\ntitle='other'\nenabled=true\ntarget={kind='prompt', template='{text}'}\naliases=['N']").unwrap();
    assert_eq!(cfg.registry.get(&ActionId::Note).unwrap().aliases, ["note"]);
}

#[test]
fn utility_descriptors_use_explicit_input_and_attachment_policies() {
    let cfg = Settings::compile(crate::settings::DEFAULT_CONFIG).unwrap();
    for (id, verb, alias, input, policy) in [
        (
            ActionId::Show,
            Verb::Show,
            "show",
            ActionInput::None,
            AttachmentPolicy::None,
        ),
        (
            ActionId::Code,
            Verb::Code,
            "code",
            ActionInput::None,
            AttachmentPolicy::None,
        ),
        (
            ActionId::Open,
            Verb::Open,
            "open",
            ActionInput::Open,
            AttachmentPolicy::OneFile,
        ),
        (
            ActionId::Calc,
            Verb::CopyResult,
            "calc",
            ActionInput::Calculation,
            AttachmentPolicy::None,
        ),
        (
            ActionId::Find,
            Verb::Find,
            "find",
            ActionInput::Search,
            AttachmentPolicy::None,
        ),
        (
            ActionId::Grep,
            Verb::Grep,
            "grep",
            ActionInput::Search,
            AttachmentPolicy::None,
        ),
    ] {
        let action = cfg.registry.get(&id).unwrap();
        assert_eq!(action.aliases, [alias]);
        assert_eq!(action.primary.verb, verb);
        assert_eq!(action.input, input);
        assert_eq!(action.attachment_policy, policy);
        assert!(action.secondary.is_none());
        assert!(action.fallback_label.is_none());
        assert_eq!(
            serde_json::from_value::<ActionId>(serde_json::json!({"builtin": id.name()})).unwrap(),
            id
        );
    }
    assert_eq!(
        cfg.registry.get(&ActionId::Calc).unwrap().primary.label,
        "Copy result"
    );
}

#[test]
fn commands_take_the_names_of_soft_named_builtins_and_tagged_ids_select_either() {
    let cfg = Settings::compile(
        "[launcher]\npinned=['show',{builtin='show'}]\ndefault_action='show'\n\
         [commands.show]\ntitle='show'\nenabled=true\ntarget={kind='prompt', template='Review {text}'}\naliases=['CODE']\n\
         [commands.open]\ntitle='open'\nenabled=true\ntarget={kind='prompt', template='Summarize {text}'}",
    )
    .unwrap();
    let custom = ActionId::Custom("show".into());
    assert_eq!(cfg.launcher.default_action, custom);
    assert_eq!(cfg.launcher.pinned, [custom.clone(), ActionId::Show]);
    assert_eq!(cfg.registry.get(&custom).unwrap().aliases, ["show", "CODE"]);
    assert_eq!(
        serde_json::from_value::<ActionId>(serde_json::json!({"custom": "show"})).unwrap(),
        custom
    );
    for id in [ActionId::Show, ActionId::Code, ActionId::Open] {
        assert!(cfg.registry.get(&id).unwrap().aliases.is_empty());
    }
    assert!(Settings::parse("[launcher]\ndefault_action={builtin='open'}").is_err());
}

#[test]
fn calc_preserves_custom_prompts_and_aliases() {
    let cfg = Settings::compile(
        "[launcher]\ndefault_action='calc'\npinned=['calc',{builtin='calc'}]\n\
         [commands.calc]\ntitle='calc'\nenabled=true\ntarget={kind='prompt', template='Work with {text}'}",
    )
    .unwrap();
    let custom = ActionId::Custom("calc".into());
    assert_eq!(cfg.launcher.default_action, custom);
    assert_eq!(cfg.launcher.pinned, [custom.clone(), ActionId::Calc]);
    assert_eq!(cfg.registry.get(&custom).unwrap().aliases, ["calc"]);
    assert!(cfg
        .registry
        .get(&ActionId::Calc)
        .unwrap()
        .aliases
        .is_empty());

    let cfg =
        Settings::compile("[commands.other]\ntitle='other'\nenabled=true\ntarget={kind='prompt', template='Work with {text}'}\naliases=['CALC']").unwrap();
    assert!(cfg
        .registry
        .get(&ActionId::Calc)
        .unwrap()
        .aliases
        .is_empty());
    assert!(Settings::parse("[launcher]\ndefault_action={builtin='calc'}").is_err());
}

#[test]
fn workspace_search_preserves_custom_prompt_ids_and_aliases() {
    let cfg = Settings::compile(
        "[launcher]\ndefault_action='find'\npinned=['find',{builtin='find'},{builtin='grep'}]\n\
         [commands.find]\ntitle='find'\nenabled=true\ntarget={kind='prompt', template='Work with {text}'}\naliases=['GREP']",
    )
    .unwrap();
    let custom = ActionId::Custom("find".into());
    assert_eq!(cfg.launcher.default_action, custom);
    assert_eq!(
        cfg.launcher.pinned,
        [custom.clone(), ActionId::Find, ActionId::Grep]
    );
    assert_eq!(cfg.registry.get(&custom).unwrap().aliases, ["find", "GREP"]);
    assert_eq!(cfg.registry.get(&custom).unwrap().primary.verb, Verb::Ask);
    for id in [ActionId::Find, ActionId::Grep] {
        assert!(cfg.registry.get(&id).unwrap().aliases.is_empty());
        assert!(Settings::parse(&format!("[launcher]\ndefault_action='{}'", id.name())).is_err());
    }
}
