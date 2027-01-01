#!/bin/sh
# Shared local and CI quality checks. Clippy is the Rust linter.
set -eu
cd "$(dirname "$0")/.."
need_plugin() {
    if ! cargo "$1" --version >/dev/null 2>&1; then
        echo "missing cargo-$1; install with: cargo install cargo-$1 --locked" >&2
        exit 1
    fi
}
windows_toolchain() {
    # Cross-checking Windows from macOS/Linux needs zig's bundled Windows
    # headers as the C toolchain (check-only; real linking stays on
    # windows-2025 CI with MSVC). Fails fast when zig is missing.
    if ! command -v "${TERMINATOR_ZIG:-zig}" >/dev/null 2>&1; then
        echo "Windows-target checks need zig 0.14.x (set TERMINATOR_ZIG=/path/to/zig if not on PATH)" >&2
        exit 1
    fi
    zig_cache="${TMPDIR:-/tmp}/terminator-zigcache"
    mkdir -p "$zig_cache"
    env \
        "CC_x86_64-pc-windows-msvc=$PWD/scripts/zig-cc-win.sh" \
        "CC_x86_64_pc_windows_msvc=$PWD/scripts/zig-cc-win.sh" \
        "AR_x86_64-pc-windows-msvc=$PWD/scripts/zig-ar-msvc.sh" \
        "AR_x86_64_pc_windows_msvc=$PWD/scripts/zig-ar-msvc.sh" \
        "ZIG_LOCAL_CACHE_DIR=$zig_cache" \
        "ZIG_GLOBAL_CACHE_DIR=$zig_cache" \
        "$@"
}
case "${1:-all}" in
    async-boundary) sh scripts/async-boundary.sh ;;
    # No --all: it also checks path dependencies, including vendored upstream code.
    fmt) cargo fmt --check ;;
    lint) cargo check --workspace --all-targets --all-features --locked ;;
    build) cargo build --workspace --all-targets --all-features --locked ;;
    clippy)
        cargo clippy --workspace --all-targets --all-features --locked -- -D warnings
        # Release builds have no test-support; keep that feature set lint-clean too.
        # CI sets TERMINATOR_CLIPPY_ONE_PASS on Windows: Linux and macOS run it.
        if [ -z "${TERMINATOR_CLIPPY_ONE_PASS:-}" ]; then
            cargo clippy --workspace --all-targets --locked -- -D warnings
        fi
        ;;
    coverage)
        # The `test` step under cargo-llvm-cov: one build gives the test
        # results and the line coverage. The skipped test depends on
        # process-group signals in the environment and exercises nothing
        # under coverage; `test` still runs it on macOS.
        need_plugin nextest
        need_plugin llvm-cov
        # NEXTEST_PROFILE, not --profile: llvm-cov reads --profile as the
        # Cargo build profile.
        NEXTEST_PROFILE=ci cargo llvm-cov nextest --workspace --all-features --locked \
            --summary-only --fail-under-lines 50 \
            -- --skip signals::tests::hangup_ends_a_spawned_process_group
        ;;
    sarah)
        # Size and structure limits from sarah.toml (https://github.com/aiman2039/sarah).
        if ! command -v sarah >/dev/null 2>&1; then
            echo "missing sarah; install with: cargo install --git https://github.com/aiman2039/sarah --locked" >&2
            exit 1
        fi
        sarah --fail-on-warn -f md .
        ;;
    test)
        need_plugin nextest
        # Extra arguments go to nextest, for example a `-E` filter (CI on Windows).
        shift
        cargo nextest run --workspace --all-features --locked --profile ci "$@"
        # No `cargo test --doc`: the workspace has no doc examples, so the step
        # only compiled rustdoc test harnesses for an empty run. `cargo test`
        # (scripts/test.sh) and `cargo test --doc` still cover them on demand.
        ;;
    # --all-targets compiles the tests for Windows too, where Unix-only helpers must be cfg-gated.
    windows-check) windows_toolchain cargo check --workspace --all-targets --target x86_64-pc-windows-msvc --locked ;;
    windows-clippy) windows_toolchain cargo clippy --workspace --all-targets --all-features --target x86_64-pc-windows-msvc --locked -- -D warnings ;;
    audit)
        need_plugin audit
        cargo audit
        ;;
    deny)
        need_plugin deny
        cargo deny check bans licenses sources
        ;;
    sbom)
        need_plugin cyclonedx
        sh scripts/sbom.sh
        ;;
    quick)
        # Pre-commit set: no network, one compile. Pre-push and CI run `all`.
        sh "$0" async-boundary
        sh "$0" fmt
        TERMINATOR_CLIPPY_ONE_PASS=1 sh "$0" clippy
        ;;
    all)
        # Clippy type-checks every target; keep `lint` and `build` as standalone commands.
        for check in async-boundary fmt clippy audit deny; do
            sh "$0" "$check"
        done
        ;;
    *) echo "Usage: $0 [all|quick|async-boundary|fmt|lint|build|clippy|sarah|test|coverage|audit|deny|sbom|windows-check|windows-clippy]" >&2; exit 2 ;;
esac
