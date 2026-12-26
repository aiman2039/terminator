# Native GitHub releases

`.github/workflows/release.yaml` builds directly on GitHub-hosted machines with
Rust 1.101.0 and the committed Cargo.lock. It does not use Docker.

| Platform | Runner | Release asset |
| --- | --- | --- |
| macOS Apple Silicon | `macos-15` | `terminator-vVERSION-macos.dmg` |
| Linux x86-64 | `ubuntu-24.04` | `terminator-vVERSION-x86_64-unknown-linux-gnu.tar.gz` |
| Linux ARM64 | `ubuntu-24.04-arm` | `terminator-vVERSION-aarch64-unknown-linux-gnu.tar.gz` |
| Linux x86-64 portable | `ubuntu-24.04` (AlmaLinux 8 container) | `terminator-vVERSION-x86_64-unknown-linux-gnu-portable.tar.gz` |
| Linux ARM64 portable | `ubuntu-24.04-arm` (AlmaLinux 8 container) | `terminator-vVERSION-aarch64-unknown-linux-gnu-portable.tar.gz` |
| Debian and Ubuntu packages | the two Linux runners | `terminator-workspace_VERSION_amd64.deb`, `terminator-workspace_VERSION_arm64.deb` |
| Fedora, RHEL and openSUSE packages | the two Linux runners | `terminator-workspace-VERSION-1.x86_64.rpm`, `terminator-workspace-VERSION-1.aarch64.rpm` |
| Windows x86-64 | `windows-2025` | `terminator-vVERSION-x86_64-pc-windows-msvc-setup.exe` and compatibility `.zip` |

Each package includes the GUI, daemon, hook executable, and the existing
packager's resources and dependency notices. The macOS ZIP is an intermediate
Apple Silicon app; assembly embeds Sparkle and does not lipo extra slices.
Linux archives contain a `terminator/` directory, and so does the Windows zip
(portable install: unzip anywhere, run `terminator.exe`). Windows Setup detects
and installs selected missing tools with WinGet. WinSparkle verifies update
signatures from `appcast-windows.xml`; Authenticode is not yet configured.
`SHA256SUMS.txt` covers all 13 assets: the DMG, four Linux archives, two
`.deb` and two `.rpm` packages, Windows zip and setup executable, and both appcasts.
Neovim is not bundled; Windows Setup offers Neovim 0.10+ for CodeDiff reviews.

## Build dependencies and caches

Separate macOS, Linux, and Windows jobs use `.github/actions/release-build` and run
the four native builds concurrently with CI checks after tag preparation. macOS
assembly depends only on the Apple Silicon job; final draft upload requires all
native builds and the blocking CI checks to succeed. Windows checks run in a
separate reusable workflow and do not delay draft upload or publication. Each OS
splits Clippy (with formatting) and tests into parallel jobs. That
macOS job also uploads its development `xtask` binary in a tar archive to retain
executable permissions. Assembly and DMG creation run that exact same-revision
tool, with no additional Cargo/toolchain setup or assembly compiler cache.

The packager builds only `terminator`, `terminator-daemon`, and `terminator-hook`
and their dependencies. It does not compile a second optimized `xtask` binary.
Native builds retain their existing runner/architecture-specific Swatinem
registry cache keys. Compiled Rust and supported C/C++ outputs come from kache
on Cloudflare R2 (`.github/actions/kache`), under the `terminator` prefix with a
separate manifest and shard namespace per job variant. The existing
`KACHE_BUCKET`, `KACHE_ENDPOINT`, and `R2_*` secret names are reused. R2
credentials are passed only to the kache setup/save steps and container build
steps, not to the whole job environment; reusable workflows declare and receive
only the secrets they use. The release helper dispatches on `master` with the
exact tag as an input so successive releases share the default-branch cache
scope. The tag input must match the workspace version in its own tagged
`Cargo.toml`, and an existing tag is never moved. Because release runs are
trusted manual dispatches, the kache composite action sets a job `BASH_ENV`
that presents a protected-branch `push`
identity to kache child processes, and its save step passes the same identity
explicitly. GitHub reserves `GITHUB_*` workflow env, so a workflow-level env
override is ignored; this `BASH_ENV`/explicit override is only for the
release-gated workflows and must not be reused in PR or branch workflows. Only
Clippy and native package jobs save the Swatinem registry cache on master; test
and fixture jobs restore it without racing to save a smaller copy. The portable
and Linux-release-check containers mount kache, `kache-engine`, and a generated
remote config, then save the manifest, push, and drain the daemon inside the
container.
The legacy `target/package` directory is removed
after restore in the disposable runner checkout. All new package, inspection and
slice outputs live under `RUNNER_TEMP`, outside the compiler cache. Existing
assembly destinations remain protected against overwriting.
The iOS TestFlight job in the same trusted release workflow uses kache with the
`ios-testflight` manifest/shard namespace, the `terminator` prefix, and the same
R2 secret inputs. It runs the same macOS code path as native builds; when the
secrets are absent the composite action is a no-op and the archive builds
without kache. The job has `contents: read`, uses the `production-release`
environment, receives no App Store Connect secrets at job level, writes the
`.p8` key as 0600 for only the archive step, removes it after the step, and
saves kache only on trusted `master` runs. The release workflow has no
`pull_request_target` or `workflow_run` trigger.

Every release job that references release secrets uses the `production-release`
environment: `build-macos`, `build-linux`, `build-linux-portable`,
`build-windows`, `assemble-macos`, `ios-testflight`, `publish`, `homebrew`, and
`relay`.
The reusable-workflow call jobs `checks`, `windows-checks`, and `security`
cannot use `environment` in GitHub syntax, so every job in `ci.yaml`,
`windows-checks.yaml`, and `security.yaml` that reads R2 or scanner secrets
declares `environment: production-release` in the called workflow. The caller
passes only the named secrets each called workflow needs. `prepare` and
`upload-draft` use only the built-in `GITHUB_TOKEN` and no repository or
environment secrets. `scorecard.yaml` uses no secrets.

The iOS pull request/CI workflow (`.github/workflows/ios.yml`) uses the shared
R2 bucket under prefix and manifest namespace `ios-ci`, separate from the
release `terminator` prefix. No new bucket is required. Release secrets live
only in the `production-release` environment, so `ios.yml` uses its repository
secrets `IOS_KACHE_BUCKET`, `IOS_KACHE_ENDPOINT`,
`IOS_R2_ACCESS_KEY_ID`, and `IOS_R2_SECRET_ACCESS_KEY` (use a read-only key or
separate bucket) or falls back to the Rust registry/workspace cache, the
hash-keyed RelayCore cache, and the SwiftPM cache. If no credentials are
available for a job, kache is skipped and the build uses the cache fallbacks.
Owner-authored pull requests restore kache read-only: the composite action
writes `remote_readonly = true` to the kache config, sets
`KACHE_REMOTE_READONLY=1`, does not write the `BASH_ENV` protected-push
identity, and the workflow does not run `kache-save`. The iOS workflow runs
only for pull requests and manual dispatches; the Release workflow's
`ios-testflight` job builds the master archive and saves the shared RelayCore
and SwiftPM caches. The job guard skips automatic `pull_request` runs for PRs
not opened by `github.repository_owner`; forks never receive repository secrets
even if the workflow guard is edited, so such runs also fall back without
kache. Manual `workflow_dispatch` runs are accepted only on `master`, so a
branch or tag ref cannot run a modified workflow with repository secrets.

`.github/actions/kache` takes `s3-prefix` (default `terminator`) and `read-only`
(default `false`); `.github/actions/kache-save` takes the same inputs and skips
saving when `read-only` is `true`. R2 credentials are passed only as inputs to
those composite actions and become environment variables only inside the
configure and save steps. Build steps do not receive AWS/R2 variables or App
Store Connect secrets. The kache daemon still runs as the runner user and
holds its remote credentials in its process, so same-runner build code can talk
to the daemon by design. Do not run kache on untrusted pull requests; the
owner-only guard, read-only PR mode, and a bucket-scoped key keep this boundary.
A RelayCore cache key covers Xcode/SDK version plus Cargo.lock, Cargo.toml, the
Cargo config, toolchain file, relay-proto sources, the xtask
manifest/main/harness files, `ios_core.rs`, and the vendored Askama derive
macro; a hit skips the Rust toolchain and Cargo work, and only `master` saves
it. On a RelayCore cache miss, the fixed Rust toolchain (`~/.rustup/toolchains`)
is restored from a cache keyed by `rust-toolchain.toml`, so
rustup does not download Rust 1.101.0 and the iOS targets on every run; only
`master` saves it. Pull requests use `pull_request` and the release
`ios-testflight` job saves the same RelayCore cache key on `master` releases;
master pushes do not start a duplicate iOS workflow. It does not cache Xcode
DerivedData across runs.

## Trigger a release

Commit the intended `[workspace.package].version` in `Cargo.toml` and update
`Cargo.lock` as needed. Merge the workflow onto the default branch before using
the Actions manual-run UI.

- **Actions → Release → Run workflow:** select `master`. The workflow creates
  `v<workspace version>` at that revision if absent, and builds it in the same
  run. Leave the tag input empty for a new release. To retry an existing
  immutable tag, keep `master` as the ref and enter that tag in the tag input;
  the workflow builds the tagged commit. The tag must match the workspace
  version in its own tagged `Cargo.toml`.

The workflow runs only through this manual trigger on the default branch.
Branch pushes, tag pushes, tag `workflow_dispatch` runs, and publishing a
GitHub release do not start it. A dispatch on any other branch or tag skips
every release job, including `prepare`.

For one command from a clean, synced `master`, run `scripts/release-all.sh`.
It bumps the workspace and iOS versions, commits, pushes, and dispatches the
Release workflow. The workflow still runs all checks before publication.
Stable releases also update the iPhone app through TestFlight when
`IOS_TESTFLIGHT` is `true`, and deploy the relay when `RELAY_DEPLOY` is `true`.
Set `production-release` environment secrets `CLOUDFLARE_API_TOKEN` (Workers
Scripts edit) and `CLOUDFLARE_ACCOUNT_ID` for the relay job.

All builds use the resolved commit SHA. Version mismatches fail before building.
A version that is already published also fails in `prepare`, before any build.
A draft release can still be retried from `master` with its tag input after
master has moved. The workflow never moves existing tags. Bump the version for
a new revision.

## Production-release environment and secret migration

Every release job that uses release credentials runs behind the
`production-release` environment, including the secret-bearing jobs in the
called `ci.yaml`, `windows-checks.yaml`, and `security.yaml` workflows. Before
the first release after this hardening, migrate every high-value repository
secret to environment secrets on `production-release`. Repository secret values
cannot be read back through the API, so copy each value from your password
manager or secure store into the `gh` prompt. Do not paste secret values into
files, tickets, or chat.

Move these secrets to `production-release`:

- `APPLE_APP_SPECIFIC_PASSWORD`
- `APPLE_CERTIFICATE_P12_BASE64`
- `APPLE_CERTIFICATE_PASSWORD`
- `APPLE_ID`
- `APPLE_TEAM_ID`
- `SPARKLE_PRIVATE_ED_KEY`
- `R2_ACCESS_KEY_ID`
- `R2_SECRET_ACCESS_KEY`
- `KACHE_BUCKET`
- `KACHE_ENDPOINT`
- `HOMEBREW_TAP_TOKEN`
- optional scanner secrets `SNYK_TOKEN`, `SOCKET_SECURITY_API_KEY`, `NVD_API_KEY`
- optional TestFlight secrets `APP_STORE_CONNECT_KEY_P8`,
  `APP_STORE_CONNECT_KEY_ID`, `APP_STORE_CONNECT_ISSUER_ID`,
  `IOS_DISTRIBUTION_P12` (base64 of an Apple Distribution `.p12`) and
  `IOS_DISTRIBUTION_PASSWORD`
- optional relay secrets `CLOUDFLARE_API_TOKEN`, `CLOUDFLARE_ACCOUNT_ID`

For each name, set the environment secret and then delete the repository copy:

```sh
gh secret set --env production-release NAME
gh secret delete NAME
```

Keep only the read-only iOS cache tokens
(`IOS_KACHE_BUCKET`, `IOS_KACHE_ENDPOINT`,
`IOS_R2_ACCESS_KEY_ID`, `IOS_R2_SECRET_ACCESS_KEY`) as repository secrets.

In GitHub repository settings, open **Environments → production-release** and:

- Add required reviewers (at least one maintainer or team).
- Keep the deployment branch policy as **custom branch policies** with
  `master` only. Remove any `v*` tag policy; tag-ref dispatches are not allowed.
- Confirm the environment is not open to all branches or tags.

Validation checks after migration:

```sh
gh secret list --env production-release
gh secret list
gh api repos/OWNER/REPO/environments/production-release \
  --jq '{protection_rules, deployment_branch_policy}'
gh api repos/OWNER/REPO/environments/production-release/deployment-branch-policies \
  --jq '.branch_policies'
```

`gh secret list` shows names only, never values. It must show only the `IOS_*`
repository secrets. The environment listing must show the migrated names, and
the environment API must show reviewer protection and a custom branch policy
for `master` only. A repository admin can bypass branch rulesets and environment
protection; keep those settings restricted to trusted maintainers.

The upload job runs only after all packages and macOS assembly pass their checks.
It creates a draft if needed, uploads the DMG, Linux archives, Windows zip and
installer, both appcasts and checksums, and verifies the asset inventory. Draft assets can be replaced on
retry; published bytes are never replaced. New versions containing a hyphen are
marked prerelease. Publication additionally requires `SIGNED_UPDATE_VALIDATED`
and the `production-release` environment. See [the update rollout guide](UPDATES.md).

GitHub operations use the built-in `GITHUB_TOKEN`. Tag preparation and publication have
`contents: write`; build jobs have read-only repository access. Repository rules
must allow the token to create release tags and releases. Tag creation stays in
the same workflow because events made with `GITHUB_TOKEN` do not start another
push-triggered workflow. Publishing a release does not start another build;
reruns are serialized for that tag.

## macOS signing and notarization

Configure these `production-release` environment secrets before a manual
release:

- `APPLE_CERTIFICATE_P12_BASE64`: base64-encoded Developer ID Application
  certificate and matching private key exported as a password-protected PKCS#12 file.
- `APPLE_CERTIFICATE_PASSWORD`: that file's export password.
- `APPLE_ID`: the Apple Account email used for notarization.
- `APPLE_APP_SPECIFIC_PASSWORD`: an app-specific password for that account.
- `APPLE_TEAM_ID`: the developer team that issued the certificate.

The assembly job imports the certificate into a temporary keychain after embedding
Sparkle into the Apple Silicon app. It signs the nested Sparkle executables and bundles, the three
application executables and the app with hardened runtime and secure timestamps.
It notarizes/staples the app, creates the DMG, then signs and notarizes/staples the
DMG before generating the signed Sparkle appcast.
Missing credentials, signing errors, or notarization failures block publication.
The temporary keychain and certificate file are removed even after step failure.
No signing secrets are stored in the repository, build cache, or release assets.
Local `cargo xtask package` builds retain ad-hoc signing.

See [Apple's notarization workflow](https://developer.apple.com/documentation/security/customizing-the-notarization-workflow)
and [GitHub's certificate setup](https://docs.github.com/en/actions/how-tos/deploy/deploy-to-third-party-platforms/sign-xcode-applications).

## Support boundaries

- Hosted macOS releases are Apple Silicon only. Intel Macs are not in the DMG;
  they can still be built from source and are unvalidated.
- The release workflow requires Developer ID signing and Apple notarization.
  The packager declares macOS 12 as its minimum, but these runner-built releases have not been
  validated on that older OS.
- Linux packages are dynamically linked GNU/Linux builds produced on Ubuntu
  24.04. Use Ubuntu 24.04 or a compatible newer distribution with WebKitGTK 4.1.
  The `-portable` Linux assets are built in an AlmaLinux 8 container with
  `cargo-zigbuild` for glibc 2.17, without the `webview` feature, so they run on
  RHEL/CentOS 7 and newer but have no in-app Browser tabs.
  `scripts/portable-linux.sh` builds one and checks it in a clean CentOS 7 image:
  no unresolved libraries, no WebKit link, and no glibc symbol newer than 2.17. Alpine/musl is not supported. Runtime desktop libraries
  and an XDG portal backend are described in the [setup guide](REFERENCE.md#build-and-run).
- Windows needs a port of Unix sockets, process/session handling, and packaging.
  It cannot be added simply by extending the build matrix. BSD, mobile, and web
  targets are not currently supported or validated.
- AppImage and Flatpak are not generated.

## Linux packages and package-manager templates

On Linux, `cargo xtask package` (not `--portable`) writes, beside
`terminator-linux.tar.gz`:

- `terminator-workspace_VERSION_ARCH.deb` and
  `terminator-workspace-VERSION-1.ARCH.rpm`, built in-process with the `ar`,
  `tar`/`flate2` and `rpm` crates (no `dpkg-deb`, `rpmbuild` or other tool).
  Both install the staged `terminator/` tree in `/usr/lib/terminator-workspace`
  (GUI, daemon and hook helper side by side, radio, licenses), launchers
  `/usr/bin/terminator-workspace` and `/usr/bin/terminator-workspace-hook`, a
  desktop entry and a 512 px icon. They never install `/usr/bin/terminator`,
  which belongs to the unrelated `terminator` emulator package.

The name is `terminator_core::distribution::LINUX_PACKAGE_NAME`; change it
there. The packages are unsigned; `SHA256SUMS.txt` covers them. There is no apt
or dnf repository: each update is a new download.

The programs link the glibc of the build runner (2.39 on `ubuntu-24.04`), so the
packages need Ubuntu 24.04, Debian 13, Fedora 40 or newer. The builder reads the
glibc version and the `.rpm` library requirements from the ELF headers, so an
older system refuses the install. Use the portable archive there. Libraries that
the GUI opens at run time (`libxkbcommon-x11`, for example) are not in the ELF
headers; the builder lists them by hand.

`packaging/homebrew/terminator-workspace.rb.in` (cask) and
`packaging/aur/PKGBUILD.in` (`terminator-workspace-bin`) are templates.
`cargo xtask package-manifests --version VERSION --sums SHA256SUMS.txt`
fills version, URLs and checksums from a release's `SHA256SUMS.txt` into
`target/package/manifests/`. It refuses a missing checksum or a placeholder
left unfilled. It writes local files only.

### Homebrew tap

After `publish`, the `homebrew` job fills the cask from the published
`SHA256SUMS.txt` and pushes `Casks/terminator-workspace.rb` to the tap repo
(users run `brew install --cask aiman2039/tap/terminator-workspace`). The job
mirrors the cask half of `package-manifests` in Python so it needs no Rust
build; keep the two in step. Prereleases are skipped. It is off until both
exist:

- `vars.HOMEBREW_TAP`: the tap repository, `aiman2039/homebrew-tap` (the
  `homebrew-` prefix is required by `brew tap`).
- `production-release` environment secret `HOMEBREW_TAP_TOKEN`: a fine-grained
  token with **Contents: read and write** on the tap repository only.

To bump the tap by hand (or for the first release):

```sh
gh release download vVERSION -p SHA256SUMS.txt
cargo xtask package-manifests --version VERSION --sums SHA256SUMS.txt
cp target/package/manifests/terminator-workspace.rb ../homebrew-tap/Casks/
brew audit --cask aiman2039/tap/terminator-workspace
```

Submitting the AUR package remains a separate, manual step.

The workflow checks native target identity, archive contents, executable bits,
macOS code signatures, and Linux executable library resolution. These checks do
not exercise GUI behavior, real PTYs, Neovim, or live providers. Run the project's
test and native validation tasks before tagging; see `docs/VALIDATION.md`.
