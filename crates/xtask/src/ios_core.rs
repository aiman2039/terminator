//! `cargo xtask ios-core`: Swift bindings and `ios/RelayCore.xcframework` for the
//! relay protocol core (`crates/relay-proto`, feature `uniffi`).
//!
//! The Swift bindings need only the host toolchain. The XCFramework needs Xcode
//! (not only the Command Line Tools) and the iOS Rust targets; this task never
//! installs them.

use crate::harness;
use anyhow::{Context, Result};
use std::path::Path;

const PACKAGE: &str = "terminator-relay-proto";
const LIB: &str = "libterminator_relay_proto";
const TARGETS: [&str; 2] = ["aarch64-apple-ios", "aarch64-apple-ios-sim"];

pub fn run(debug: bool) -> Result<()> {
    let root = harness::root();
    let shell = xshell::Shell::new()?;
    shell.change_dir(&root);
    let profile = if debug { "debug" } else { "release" };
    let release: &[&str] = if debug { &[] } else { &["--release"] };

    // 1. Swift bindings from a host build (library mode reads UniFFI metadata).
    // These outputs do not depend on the iOS profile, so always use the debug
    // profile: bindings generation is faster and shares the host cache with
    // simulator builds even when archiving a release XCFramework.
    xshell::cmd!(
        shell,
        "cargo rustc -p {PACKAGE} --lib --features uniffi --crate-type cdylib"
    )
    .run()?;
    let host_lib = root.join(format!("target/debug/{LIB}.{}", host_dylib_ext()));
    let generated = root.join("ios/RelayCoreGenerated");
    let headers = generated.join("include");
    if generated.exists() {
        std::fs::remove_dir_all(&generated)?;
    }
    std::fs::create_dir_all(&headers)?;
    xshell::cmd!(shell, "cargo run -p {PACKAGE} --features uniffi-cli --bin uniffi-bindgen -- generate --library {host_lib} --language swift --out-dir {generated}").run()?;
    move_headers(&generated, &headers)?;
    println!("Swift bindings: {}", generated.display());

    // 2. iOS static libraries and the XCFramework.
    require_xcode(&shell)?;
    require_targets(&shell)?;
    let mut args = Vec::new();
    for target in TARGETS {
        xshell::cmd!(shell, "cargo rustc -p {PACKAGE} --lib {release...} --features uniffi --target {target} --crate-type staticlib").run()?;
        args.push("-library".to_owned());
        args.push(
            root.join(format!("target/{target}/{profile}/{LIB}.a"))
                .display()
                .to_string(),
        );
        args.push("-headers".to_owned());
        args.push(headers.display().to_string());
    }
    let output = root.join("ios/RelayCore.xcframework");
    if output.exists() {
        std::fs::remove_dir_all(&output)?;
    }
    xshell::cmd!(
        shell,
        "xcodebuild -create-xcframework {args...} -output {output}"
    )
    .run()?;
    println!("XCFramework: {}", output.display());
    Ok(())
}

fn host_dylib_ext() -> &'static str {
    if cfg!(target_os = "macos") {
        "dylib"
    } else {
        "so"
    }
}

/// The XCFramework wants the C header and a `module.modulemap` in one folder;
/// the Swift file stays beside it for the app target.
fn move_headers(generated: &Path, headers: &Path) -> Result<()> {
    for entry in std::fs::read_dir(generated)? {
        let path = entry?.path();
        let name = path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or_default()
            .to_owned();
        if name.ends_with(".h") {
            std::fs::rename(&path, headers.join(&name))?;
        } else if name.ends_with(".modulemap") {
            std::fs::rename(&path, headers.join("module.modulemap"))?;
        }
    }
    Ok(())
}

fn require_xcode(shell: &xshell::Shell) -> Result<()> {
    let ok = xshell::cmd!(shell, "xcodebuild -version")
        .quiet()
        .ignore_stderr()
        .read()
        .is_ok()
        && xshell::cmd!(shell, "xcrun --sdk iphoneos --show-sdk-path")
            .quiet()
            .ignore_stderr()
            .read()
            .is_ok();
    anyhow::ensure!(
        ok,
        "Xcode is required to build ios/RelayCore.xcframework (the Command Line Tools alone have no iOS SDK).\n\
         Install Xcode, then run: sudo xcode-select -s /Applications/Xcode.app/Contents/Developer\n\
         The Swift bindings above were made without it."
    );
    Ok(())
}

fn require_targets(shell: &xshell::Shell) -> Result<()> {
    let installed = xshell::cmd!(shell, "rustup target list --installed")
        .quiet()
        .read()
        .context("rustup is required to check the iOS targets")?;
    let missing: Vec<&str> = TARGETS
        .into_iter()
        .filter(|target| !installed.lines().any(|line| line.trim() == *target))
        .collect();
    anyhow::ensure!(
        missing.is_empty(),
        "Missing Rust targets. Run: rustup target add {}",
        missing.join(" ")
    );
    Ok(())
}
