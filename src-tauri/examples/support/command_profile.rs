use anyhow::{ensure, Context, Result};
use std::{
    fs,
    path::{Path, PathBuf},
};

pub const MARKER: &str = "Order.IsolatedCommandRecordingFixture.v1.98da7324";

pub fn marked() -> Result<PathBuf> {
    let profile = PathBuf::from(std::env::var_os("APPDATA").context("Missing fixture APPDATA")?);
    let profile = dunce::canonicalize(profile)?;
    ensure!(
        std::env::var_os("ORDER_TEST_COMMAND_FIXTURE").as_deref() == Some(MARKER.as_ref())
            && profile.join("order-test-profile").is_file()
            && profile.join("order-native-fixture").is_file()
            && fs::read_to_string(profile.join("order-command-fixture"))? == MARKER,
        "Expected a marked disposable command fixture profile"
    );
    Ok(profile)
}

pub fn executable(root: &Path) -> PathBuf {
    root.join("command-fixture").join("node.exe")
}

pub fn check_script(root: &Path, script: &Path) -> Result<()> {
    ensure!(
        script == root.join("command-fixture").join("fixture.mjs")
            && fs::read_to_string(script)? == format!("// {MARKER}\n"),
        "Expected the disposable script fixture"
    );
    Ok(())
}
