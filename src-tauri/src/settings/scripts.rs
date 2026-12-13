//! Read bounded metadata from local directories explicitly selected in Settings.
use anyhow::{ensure, Context, Result};
use order_app::{commands::resolve, script_headers};
use order_core::{
    commands::{validate_script_interpreter, validate_script_paths, DiscoveredScript},
    settings::{Configuration, ScriptFolder},
};
use order_win::registered::CheckedPath;
use std::{
    fs,
    path::PathBuf,
    sync::{mpsc, Mutex},
    time::Duration,
};
use tauri::{AppHandle, Manager};

const MAX_ENTRIES: usize = 512;
const MAX_CANDIDATES: usize = 128;

#[derive(Default)]
pub(crate) struct ScriptWatcher(Mutex<Option<notify::RecommendedWatcher>>);

pub(crate) fn watch(app: &AppHandle, folders: &[ScriptFolder]) -> Result<()> {
    use notify::{Event, EventKind, RecursiveMode, Watcher};
    let current = app.state::<ScriptWatcher>();
    let previous = current.0.lock().unwrap().take();
    drop(previous);
    if folders.is_empty() {
        return Ok(());
    }
    let (tx, rx) = mpsc::sync_channel(1);
    let mut watcher = notify::recommended_watcher(move |event: notify::Result<Event>| {
        if event.is_ok_and(|event| !matches!(event.kind, EventKind::Access(_))) {
            let _ = tx.try_send(());
        }
    })?;
    let mut watching = false;
    for folder in folders {
        if let Ok(_directory) = CheckedPath::open_exact(&folder.path, true) {
            watcher
                .watch(&folder.path, RecursiveMode::NonRecursive)
                .with_context(|| format!("Watch script folder {}", folder.path.display()))?;
            watching = true;
        }
    }
    if watching {
        let owner = app.clone();
        std::thread::spawn(move || {
            while rx.recv().is_ok() {
                while rx.recv_timeout(Duration::from_millis(140)).is_ok() {}
                super::queue_reload(owner.clone());
            }
        });
        let replaced = current.0.lock().unwrap().replace(watcher);
        drop(replaced);
    }
    Ok(())
}

pub(crate) fn load(config: Configuration) -> Result<Configuration> {
    let mut candidates = Vec::new();
    let mut warnings = Vec::new();
    let mut remaining = MAX_CANDIDATES;
    for folder in &config.script_folders {
        if remaining == 0 {
            warnings.push(format!("Scanned the first {MAX_CANDIDATES} script files"));
            break;
        }
        if let Err(error) = scan(folder, &mut remaining, &mut candidates, &mut warnings) {
            warnings.push(format!("{}: {error:#}", folder.path.display()));
        }
    }
    config.with_discovered_scripts(candidates, warnings)
}

fn scan(
    folder: &ScriptFolder,
    remaining: &mut usize,
    candidates: &mut Vec<DiscoveredScript>,
    warnings: &mut Vec<String>,
) -> Result<()> {
    let _directory = CheckedPath::open_exact(&folder.path, true)?;
    let interpreter = resolve(&folder.interpreter, false).context("Find the script interpreter")?;
    validate_script_interpreter(&interpreter)?;
    let files = fs::read_dir(&folder.path)?
        .take(MAX_ENTRIES + 1)
        .collect::<std::io::Result<Vec<_>>>()?;
    ensure!(
        files.len() <= MAX_ENTRIES,
        "Use a folder with at most {MAX_ENTRIES} entries"
    );
    let mut paths: Vec<PathBuf> = files
        .into_iter()
        .filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_file()))
        .map(|entry| entry.path())
        .filter(|path| validate_script_paths(&interpreter, path).is_ok())
        .collect();
    paths.sort_by_cached_key(|path| (path.to_string_lossy().to_lowercase(), path.clone()));
    for path in paths {
        if *remaining == 0 {
            warnings.push(format!(
                "Scanned the first {MAX_CANDIDATES} script files in the selected folders"
            ));
            break;
        }
        *remaining -= 1;
        match read_script(path.clone(), interpreter.clone()) {
            Ok(Some(script)) => candidates.push(script),
            Ok(None) => {}
            Err(error) => warnings.push(format!("{}: {error:#}", path.display())),
        }
    }
    Ok(())
}

fn read_script(path: PathBuf, interpreter: PathBuf) -> Result<Option<DiscoveredScript>> {
    let file = CheckedPath::open_exact(&path, false)?;
    script_headers::read(
        file.file(),
        path,
        interpreter,
        file.identity.source_version(),
    )
}

pub(crate) fn check_source(script: &DiscoveredScript) -> Result<[(PathBuf, CheckedPath); 2]> {
    let folder = script
        .script
        .parent()
        .context("The script folder is unavailable")?;
    let directory = CheckedPath::open_exact(folder, true)?;
    let file = CheckedPath::open_exact(&script.script, false)?;
    ensure!(
        file.identity.source_version() == script.source_version,
        "The discovered script changed. Reload Settings and review it again."
    );
    Ok([
        (script.script.clone(), file),
        (folder.to_owned(), directory),
    ])
}

#[cfg(test)]
mod tests {
    use super::*;
    use order_core::{catalog::ActionId, settings::Settings};

    #[test]
    fn only_matching_top_level_scripts_are_listed_and_collisions_are_stable() {
        let temp = tempfile::tempdir().unwrap();
        let root = dunce::canonicalize(temp.path()).unwrap();
        let interpreter = root.join("python.exe");
        fs::write(&interpreter, []).unwrap();
        fs::write(
            root.join("z.py"),
            "# @order.id hello\n# @order.title Loser\n",
        )
        .unwrap();
        fs::write(
            root.join("a.py"),
            "# @order.id hello\n# @order.title First\n",
        )
        .unwrap();
        fs::write(root.join("ask.py"), "# @order.title Builtin collision\n").unwrap();
        fs::write(
            root.join("unrelated.js"),
            "// @order.title Other language\n",
        )
        .unwrap();
        fs::write(root.join("private.py"), "print('not registered')\n").unwrap();
        fs::create_dir(root.join("nested")).unwrap();
        fs::write(root.join("nested/value.py"), "# @order.title Nested\n").unwrap();
        let source = format!(
            "[[script_folders]]\npath = '{}'\ninterpreter = '{}'\n",
            root.display(),
            interpreter.display()
        );
        let config = load(Settings::compile(&source).unwrap()).unwrap();
        assert!(config.commands.get("hello").unwrap().requires_review());
        assert_eq!(
            config
                .registry
                .get(&ActionId::Custom("hello".into()))
                .unwrap()
                .title,
            "First"
        );
        assert_eq!(config.discovered_scripts().len(), 1);
        assert_eq!(config.discovery_warnings().len(), 2);
        assert!((*config).commands.is_empty());
        assert!(config.registry.get(&ActionId::Ask).is_some());
        let original = config.discovered_scripts()[0].source_version.clone();
        assert!(check_source(&config.discovered_scripts()[0]).is_ok());
        let new = root.join("replacement.py");
        fs::write(&new, "# @order.id hello\n# @order.title Changed\n").unwrap();
        fs::remove_file(root.join("a.py")).unwrap();
        fs::rename(new, root.join("a.py")).unwrap();
        assert!(check_source(&config.discovered_scripts()[0]).is_err());
        let changed = load(Settings::compile(&source).unwrap()).unwrap();
        assert_ne!(changed.discovered_scripts()[0].source_version, original);
        assert!(!config.same_runtime_settings(&changed));
    }
}
