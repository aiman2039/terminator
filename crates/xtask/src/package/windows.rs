//! Native Windows setup plus the portable compatibility archive.
use crate::harness::root;
use anyhow::{Context, Result, ensure};
use std::{fs, path::Path, process::Command, time::Duration};

pub(super) fn installer(app: &Path, staging: &Path, destination: &Path) -> Result<()> {
    let runtime = std::env::var_os("WINSPARKLE_DIR")
        .context("Set WINSPARKLE_DIR to the verified WinSparkle 0.9.4 distribution")?;
    let runtime = Path::new(&runtime);
    fs::copy(
        runtime.join("x64/Release/WinSparkle.dll"),
        app.join("WinSparkle.dll"),
    )?;
    let license = app.join("licenses/WinSparkle");
    fs::create_dir_all(&license)?;
    for name in ["COPYING", "COPYING.expat"] {
        fs::copy(runtime.join(name), license.join(name))?;
    }
    let compiler = std::env::var_os("INNO_SETUP_COMPILER")
        .unwrap_or_else(|| r"C:\Program Files (x86)\Inno Setup 6\ISCC.exe".into());
    let version = crate::release::version::current(&root())?;
    let file_version = version
        .split('-')
        .next()
        .context("Missing package version")?;
    let mut command = Command::new(compiler);
    command
        .arg(format!("/DAppVersion={version}"))
        .arg(format!("/DFileVersion={file_version}.0"))
        .arg(format!("/DSourceDir={}", app.display()))
        .arg(format!("/DOutputDir={}", staging.display()))
        .arg(root().join("scripts/windows/terminator.iss"));
    terminator_core::run_command(
        command,
        terminator_core::CommandOptions {
            timeout: Duration::from_mins(10),
            ..Default::default()
        },
    )
    .context("Build the Windows installer with Inno Setup 6")?;
    let installer = staging.join("terminator-windows-setup.exe");
    ensure!(
        installer.is_file(),
        "Inno Setup did not produce an installer"
    );
    let target = destination.join("terminator-windows-setup.exe");
    fs::rename(installer, &target)?;
    println!("{}", target.display());
    Ok(())
}
