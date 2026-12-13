use super::*;
use crate::catalog::ActionId;

fn path() -> &'static str {
    if cfg!(windows) {
        r"C:\Programs\Example.exe"
    } else {
        "/Programs/Example.exe"
    }
}

fn app_config(extra: &str, target: &str) -> String {
    format!("[commands.example]\ntitle = 'Example'\n{extra}\n[commands.example.target]\nkind = 'app'\nexecutable = '{}'\n{target}", path())
}

#[test]
fn disabled_commands_require_opt_in_and_a_command_named_exec_takes_its_alias() {
    let disabled = Settings::compile(&app_config("", "")).unwrap();
    assert!(disabled.commands.get("example").is_none());
    assert!(disabled
        .registry
        .get(&ActionId::Custom("example".into()))
        .is_none());
    let source = format!(
        "[commands.exec]\ntitle = 'exec'\nenabled = true\n\
         target = {{ kind = 'prompt', template = 'Prompt {{text}}' }}\n{}",
        app_config("enabled = true\naliases = ['run-example']", "")
    );
    let config = Settings::compile(&source).unwrap();
    assert_eq!(
        config.registry.get(&ActionId::Exec).unwrap().aliases,
        Vec::<String>::new()
    );
    assert_eq!(
        config.expand_prompt("exec", "draft").unwrap(),
        "Prompt draft"
    );
    let action = config
        .registry
        .get(&ActionId::Custom("example".into()))
        .unwrap();
    assert!(action.fallback_label.is_none());
    assert_eq!(action.aliases, ["example", "run-example"]);
    assert!(!serde_json::to_string(action)
        .unwrap()
        .contains("Example.exe"));
    assert!(Settings::compile(&format!(
        "[launcher]\ndefault_action = 'example'\n{}",
        app_config("enabled = true", "")
    ))
    .is_err());
    assert!(Settings::compile(&format!(
        "[commands.other]\ntitle = 'other'\nenabled = true\naliases = ['run-example']\n\
         target = {{ kind = 'prompt', template = 'other' }}\n{}",
        app_config("enabled = true\naliases = ['run-example']", "")
    ))
    .is_err());
}

#[test]
fn app_binds_discrete_arguments_and_expands_only_declared_files() {
    let source = app_config(
        "enabled = true\nfields = [{ name = 'file_label', label = 'Label', kind = 'text' }, { name = 'pages', label = 'Pages', kind = 'integer' }, { name = 'color', label = 'Color', kind = 'choice', choices = ['Blue', 'Red'] }]",
        "args = ['--label', '{file_label}', '{pages}', '{color}', '{files}', '{workspace}']",
    );
    let config = Settings::compile(&source).unwrap();
    let definition = config.commands.definitions().pop().unwrap();
    assert!(definition.accepts_files);
    let command = config.commands.get("example").unwrap();
    let directory = Path::new(path()).parent().unwrap();
    let attachment = directory.join("data file.txt");
    let mut values = BTreeMap::from([
        ("file_label".into(), "quote\" & more".into()),
        ("pages".into(), "+004".into()),
        ("color".into(), "Blue".into()),
    ]);
    let ExpandedCommand::App { args, .. } = command
        .expand(&values, directory, std::slice::from_ref(&attachment))
        .unwrap()
    else {
        panic!("expected app")
    };
    assert_eq!(
        args,
        [
            "--label",
            "quote\" & more",
            "4",
            "Blue",
            attachment.to_str().unwrap(),
            directory.to_str().unwrap()
        ]
    );
    for injection in ["--mode=script", " /open", "@args.txt", "embedded\0null"] {
        values.insert("file_label".into(), injection.into());
        assert!(
            command.expand(&values, directory, &[]).is_err(),
            "{injection:?}"
        );
    }
    let config = Settings::compile(&app_config("enabled = true", "")).unwrap();
    assert!(config
        .commands
        .get("example")
        .unwrap()
        .expand(&BTreeMap::new(), directory, &[attachment])
        .is_err());
}

#[test]
fn refuses_missing_fields_ambiguous_templates_and_executable_modes() {
    assert!(Settings::compile(&app_config("", "shell = true")).is_err());
    for args in [
        "['--flag={text}']",
        "['{unknown}']",
        "['{text}', '{files}', '{files}']",
        "['{files}']",
    ] {
        let source = app_config(
            "enabled = true\nfields = [{ name = 'text', label = 'Text', kind = 'text' }]",
            &format!("args = {args}"),
        );
        assert!(Settings::compile(&source).is_err(), "{args}");
    }
    let directory = Path::new(path()).parent().unwrap();
    for bad in [
        "script.cmd",
        "script.bat",
        "script.lnk",
        "node.exe",
        "pythonw.exe",
        "Example.exe:stream",
    ] {
        assert!(validate_app_path(&directory.join(bad)).is_err(), "{bad}");
    }
    for fixed_only in [
        "cmd.exe",
        "PowerShell.exe",
        "pwsh.exe",
        "wt.exe",
        "WindowsTerminal.exe",
        "explorer.exe",
        "git.exe",
        "uv.exe",
        "go.exe",
        "dotnet.exe",
        "bun.exe",
        "deno.exe",
    ] {
        let executable = directory.join(fixed_only);
        assert!(
            validate_app_arguments(&executable, false).is_ok(),
            "{fixed_only}"
        );
        assert!(
            validate_app_arguments(&executable, true).is_err(),
            "{fixed_only}"
        );
    }
    assert!(
        validate_script_paths(&directory.join("node.exe"), &directory.join("test.py")).is_err()
    );
    assert!(
        validate_script_paths(&directory.join("cmd.exe"), &directory.join("test.cmd")).is_err()
    );
    assert!(
        validate_script_paths(&directory.join("python.exe"), &directory.join("test.py")).is_ok()
    );
    assert_eq!(
        validate_script_paths(
            &directory.join("PowerShell.exe"),
            &directory.join("test.ps1")
        )
        .unwrap(),
        ["-NoLogo", "-NoProfile", "-NonInteractive", "-File"]
    );
    assert!(
        validate_script_paths(&directory.join("pwsh.exe"), &directory.join("test.cmd")).is_err()
    );
}

#[test]
fn url_encoding_preserves_fixed_authority_and_literal_parameter_boundaries() {
    let command = |url: &str| {
        format!("[commands.lookup]\nenabled = true\ntitle = 'Lookup'\nfields = [{{ name = 'term', label = 'Term', kind = 'text' }}]\n[commands.lookup.target]\nkind = 'url'\nurl = '{url}'")
    };
    let config = Settings::compile(&command(
        "https://example.org:8443/find/{term}?q={term}&source=order",
    ))
    .unwrap();
    let lookup = config.commands.get("lookup").unwrap();
    let input = "字/?q=#&value=%2f";
    let expand = |value: &str| {
        lookup.expand(
            &BTreeMap::from([("term".into(), value.into())]),
            Path::new(path()),
            &[],
        )
    };
    let ExpandedCommand::Url(result) = expand(input).unwrap() else {
        panic!("expected URL")
    };
    assert_eq!(result.host_str(), Some("example.org"));
    assert_eq!(result.port(), Some(8443));
    assert_eq!(
        result.path(),
        "/find/%E5%AD%97%2F%3Fq%3D%23%26value%3D%252f"
    );
    assert_eq!(
        result.query_pairs().collect::<Vec<_>>(),
        [
            ("q".into(), input.into()),
            ("source".into(), "order".into())
        ]
    );
    for dot in [".", ".."] {
        assert!(expand(dot).is_err());
    }
    for invalid in [
        "file://example.org/{term}",
        "https://{term}/",
        "https://user@example.org/{term}",
        "https://example.org/?{term}=value",
        "https://example.org/#{term}",
        "https://example.org/%{term}",
        "https://example.org/?q={{term}}",
        "https://example.org/{term",
        "https://example.org/{workspace}/{term}",
        "https://example.org\\{term}",
    ] {
        assert!(Settings::compile(&command(invalid)).is_err(), "{invalid}");
    }
}
