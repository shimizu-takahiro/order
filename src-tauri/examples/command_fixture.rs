// A disposable argv and process-tree recording fixture. Run only in the
// marked private profile installed by the command launcher suite.
use anyhow::{ensure, Context, Result};
use serde_json::json;
use std::{
    fs,
    io::{stdout, Write},
    os::windows::process::CommandExt,
    path::Path,
    process::{Command, Stdio},
    thread::sleep,
    time::{Duration, Instant},
};
use windows_sys::Win32::System::Threading::CREATE_NO_WINDOW;

#[path = "support/command_profile.rs"]
mod profile;

fn main() -> Result<()> {
    let profile = profile::marked()?;
    let root = profile.parent().context("Missing command fixture root")?;
    let cwd = dunce::canonicalize(std::env::current_dir()?)?;
    let executable = dunce::canonicalize(std::env::current_exe()?)?;
    ensure!(
        cwd.starts_with(root),
        "Expected disposable working directory"
    );
    ensure!(
        executable == profile::executable(root),
        "Expected the disposable node.exe copy"
    );
    let mut args = std::env::args().skip(1);
    let entry = args.next().context("Missing fixture entry")?;
    match entry.as_str() {
        "--fixture-child" => {
            spawn(&executable, "--fixture-grandchild")?;
            fs::write(
                profile.join("command-child.txt"),
                std::process::id().to_string(),
            )?;
            sleep(Duration::from_secs(120));
            return Ok(());
        }
        "--fixture-grandchild" => {
            fs::write(
                profile.join("command-descendant.txt"),
                std::process::id().to_string(),
            )?;
            sleep(Duration::from_secs(120));
            return Ok(());
        }
        _ => profile::check_script(root, Path::new(&entry))?,
    }
    let args = args.collect::<Vec<_>>();
    println!("{}", json!({ "args": args, "cwd": cwd }));
    stdout().flush()?;
    match args.first().map(String::as_str) {
        Some("flood") => {
            let mut output = stdout().lock();
            let mut errors = std::io::stderr().lock();
            output.write_all(b"\x1b[32m")?;
            for _ in 0..32 {
                output.write_all(&[b'o'; 4096])?;
                errors.write_all(&[b'e'; 4096])?;
            }
        }
        Some("fail") => {
            eprintln!("Fixture exit 7");
            std::process::exit(7);
        }
        Some(mode @ ("wait" | "orphan")) => {
            let child = profile.join("command-child.txt");
            let grandchild = profile.join("command-descendant.txt");
            for marker in [&child, &grandchild] {
                if marker.is_file() {
                    fs::remove_file(marker)?;
                }
            }
            spawn(&executable, "--fixture-child")?;
            let deadline = Instant::now() + Duration::from_secs(2);
            while !(child.is_file() && grandchild.is_file()) {
                ensure!(
                    Instant::now() < deadline,
                    "Fixture descendants did not start"
                );
                sleep(Duration::from_millis(10));
            }
            if mode == "wait" {
                sleep(Duration::from_secs(120));
            }
        }
        Some("lease") => {
            sleep(Duration::from_millis(500));
            let path = dunce::canonicalize(args.get(1).context("Missing lease path")?)?;
            let staged = dunce::canonicalize(std::env::temp_dir().join("Order/staging")).ok();
            ensure!(
                path.starts_with(root) || staged.as_ref().is_some_and(|p| path.starts_with(p)),
                "Attachment is outside the disposable profile"
            );
            let file = fs::File::open(path)?;
            println!("{}", json!({ "leaseBytes": file.metadata()?.len() }));
        }
        _ => {}
    }
    Ok(())
}

fn spawn(executable: &Path, flag: &str) -> Result<()> {
    Command::new(executable)
        .arg(flag)
        .creation_flags(CREATE_NO_WINDOW)
        .stdin(Stdio::null())
        .spawn()?;
    Ok(())
}
