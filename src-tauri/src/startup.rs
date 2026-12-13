use anyhow::{Context, Result};
use std::{ffi::OsString, io::ErrorKind, path::Path};
use winreg::{
    enums::{HKEY_CURRENT_USER, KEY_READ, KEY_SET_VALUE, KEY_WOW64_64KEY},
    RegKey,
};

const RUN: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
const NAME: &str = "Order Launcher";
fn command(exe: &Path) -> OsString {
    let mut value = OsString::from("\"");
    value.push(dunce::simplified(exe));
    value.push("\"");
    value
}
fn matches(key: &RegKey, exe: &Path) -> Result<bool> {
    match key.get_value::<OsString, _>(NAME) {
        Ok(value) => Ok(value.eq_ignore_ascii_case(command(exe))),
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(false),
        Err(e) => Err(e.into()),
    }
}
fn set(key: &RegKey, exe: &Path, enabled: bool) -> Result<()> {
    if enabled {
        key.set_value(NAME, &command(exe))?
    } else if matches(key, exe)? {
        key.delete_value(NAME)?;
    }
    Ok(())
}
pub fn enabled() -> Result<bool> {
    let hkcu = RegKey::predef(HKEY_CURRENT_USER);
    match hkcu.open_subkey_with_flags(RUN, KEY_READ | KEY_WOW64_64KEY) {
        Ok(key) => matches(&key, &std::env::current_exe()?),
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(false),
        Err(e) => Err(e.into()),
    }
}
pub fn toggle() -> Result<bool> {
    let exe = std::env::current_exe()?;
    let (key, _) = RegKey::predef(HKEY_CURRENT_USER)
        .create_subkey_with_flags(RUN, KEY_READ | KEY_SET_VALUE | KEY_WOW64_64KEY)
        .context("Open current-user sign-in registration")?;
    let next = !matches(&key, &exe)?;
    set(&key, &exe, next)?;
    Ok(next)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn quoted_registration_and_owned_removal() -> Result<()> {
        let root = RegKey::predef(HKEY_CURRENT_USER);
        let sub = format!(r"Software\OrderStartupTest-{}", uuid::Uuid::new_v4());
        let (key, _) = root.create_subkey(&sub)?;
        let exe = Path::new(r"C:\Test Programs\日本語\Order.exe");
        let outcome = (|| -> Result<()> {
            assert!(!matches(&key, exe)?);
            set(&key, exe, true)?;
            assert_eq!(
                key.get_value::<String, _>(NAME)?,
                r#""C:\Test Programs\日本語\Order.exe""#
            );
            assert!(matches(&key, exe)?);
            set(&key, Path::new(r"C:\Elsewhere\Order.exe"), false)?;
            assert!(matches(&key, exe)?);
            set(&key, exe, false)?;
            assert!(!matches(&key, exe)?);
            Ok(())
        })();
        drop(key);
        root.delete_subkey(&sub)?;
        outcome
    }
}
