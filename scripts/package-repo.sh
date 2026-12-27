#!/bin/sh
# Build signed APT and DNF repositories from one release's packages.
# Usage: package-repo.sh --dist DIR --base-url URL --key FILE --output DIR
#        [--passphrase-file FILE]
set -eu

dist=""
base_url=""
key_file=""
passphrase_file=""
output=""
while [ "$#" -gt 0 ]; do
    case "$1" in
        --dist) dist="$2"; shift 2 ;;
        --base-url) base_url="$2"; shift 2 ;;
        --key) key_file="$2"; shift 2 ;;
        --passphrase-file) passphrase_file="$2"; shift 2 ;;
        --output) output="$2"; shift 2 ;;
        *)
            echo "usage: $0 --dist DIR --base-url URL --key FILE --output DIR [--passphrase-file FILE]" >&2
            exit 2
            ;;
    esac
done
if [ -z "$dist" ] || [ -z "$base_url" ] || [ -z "$key_file" ] || [ -z "$output" ]; then
    echo "usage: $0 --dist DIR --base-url URL --key FILE --output DIR [--passphrase-file FILE]" >&2
    exit 2
fi
for tool in apt-ftparchive dpkg-deb gpg createrepo_c rpm python3 gzip; do
    command -v "$tool" >/dev/null 2>&1 || {
        echo "Missing repository tool: $tool" >&2
        exit 1
    }
done
root="$(cd "$(dirname "$0")/.." && pwd)"
case "$output" in
    ""|"/"|"."|"..")
        echo "Refusing unsafe output path: '$output'" >&2
        exit 2
        ;;
esac
case "$output" in
    *[[:space:]]*)
        echo "Output path must not contain whitespace: $output" >&2
        exit 2
        ;;
esac
output="$(realpath -m -- "$output")"
home_path="$(realpath -m -- "${HOME:-/nonexistent}")"
case "$output" in
    "/"|"/root"|"/home"|"/tmp"|"/var"|"/usr"|"$PWD"|"$root"|"$home_path")
        echo "Refusing unsafe output path: $output" >&2
        exit 2
        ;;
esac
base_url="${base_url%/}"
work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT
gnupg="$work/gnupg"
mkdir -m 700 "$gnupg"
own_passphrase=0
if [ -z "$passphrase_file" ]; then
    passphrase_file="$work/empty-passphrase"
    : > "$passphrase_file"
    own_passphrase=1
else
    passphrase_file="$(realpath -- "$passphrase_file")"
fi
if [ "$own_passphrase" = 1 ]; then
    chmod 600 "$passphrase_file"
fi
export GNUPGHOME="$gnupg"
gpg --batch --quiet --import "$key_file"
keyid="$(gpg --batch --with-colons --list-secret-keys | awk -F: '$1 == "sec" { print $5; exit }')"
[ -n "$keyid" ] || { echo "No secret key in $key_file" >&2; exit 1; }

sign_gpg() {
    gpg --batch --yes --quiet --pinentry-mode loopback \
        --passphrase-file "$passphrase_file" "$@"
}

rm -rf "$output"
mkdir -p "$output/apt/pool" "$output/apt/dists" "$output/rpm"
: > "$output/.nojekyll"
cat > "$output/index.html" <<'HTML'
<!doctype html>
<meta charset="utf-8">
<title>Terminator package repositories</title>
<p>APT: <a href="apt/terminator-workspace.list">terminator-workspace.list</a>
 (portable: <a href="apt/terminator-workspace-portable.list">portable</a>)</p>
<p>DNF: <a href="rpm/terminator-workspace.repo">terminator-workspace.repo</a>
 (portable: <a href="rpm/terminator-workspace-portable.repo">portable</a>)</p>
HTML

# Public keys.
mkdir -p "$output/apt" "$output/rpm"
gpg --batch --yes --armor --export "$keyid" > "$output/rpm/RPM-GPG-KEY-terminator"
gpg --batch --yes --export "$keyid" > "$output/apt/terminator-archive-keyring.gpg"
cp "$output/rpm/RPM-GPG-KEY-terminator" "$output/apt/terminator-archive-keyring.asc"

# APT packages and metadata.
deb_count=0
for file in "$dist"/terminator-workspace_*.deb; do
    [ -f "$file" ] || continue
    deb_count=$((deb_count + 1))
    name="$(basename "$file")"
    case "$name" in
        *+portable*|*~portable*) suite=portable ;;
        *) suite=stable ;;
    esac
    dir="$output/apt/pool/$suite/main/t/terminator-workspace"
    mkdir -p "$dir"
    cp "$file" "$dir/"
done
[ "$deb_count" -gt 0 ] || { echo "No .deb packages found in $dist" >&2; exit 1; }
for suite in stable portable; do
    [ -d "$output/apt/pool/$suite/main" ] || {
        echo "Missing APT $suite packages in $dist" >&2
        exit 1
    }
done
for suite in stable portable; do
    pool="$output/apt/pool/$suite/main"
    [ -d "$pool" ] || continue
    (cd "$output/apt" && apt-ftparchive packages "pool/$suite/main") > "$work/$suite.packages"
    python3 - "$work/$suite.packages" "$output/apt/dists/$suite" <<'PY'
import pathlib
import sys
stanzas = [s.strip() for s in pathlib.Path(sys.argv[1]).read_text().split("\n\n") if s.strip()]
by_arch = {}
for stanza in stanzas:
    arch = None
    for line in stanza.splitlines():
        if line.startswith("Architecture: "):
            arch = line.split(": ", 1)[1].strip()
    if not arch:
        raise SystemExit("APT package stanza has no Architecture")
    by_arch.setdefault(arch, []).append(stanza)
if not by_arch:
    raise SystemExit(f"No packages for suite {sys.argv[2]}")
out = pathlib.Path(sys.argv[2])
for arch, stanzas in sorted(by_arch.items()):
    directory = out / "main" / f"binary-{arch}"
    directory.mkdir(parents=True, exist_ok=True)
    (directory / "Packages").write_text("\n\n".join(stanzas) + "\n\n")
PY
    for arch_dir in "$output/apt/dists/$suite/main"/binary-*; do
        gzip -9 -n -c "$arch_dir/Packages" > "$arch_dir/Packages.gz"
    done
    (cd "$output/apt" && apt-ftparchive \
        -o APT::FTPArchive::Release::Origin=Terminator \
        -o APT::FTPArchive::Release::Label=Terminator \
        -o "APT::FTPArchive::Release::Suite=$suite" \
        -o "APT::FTPArchive::Release::Codename=$suite" \
        -o "APT::FTPArchive::Release::Architectures=amd64 arm64" \
        -o "APT::FTPArchive::Release::Components=main" \
        release "dists/$suite" > "dists/$suite/Release")
    sign_gpg --clearsign -o "$output/apt/dists/$suite/InRelease" \
        "$output/apt/dists/$suite/Release"
    sign_gpg --armor --detach-sign -o "$output/apt/dists/$suite/Release.gpg" \
        "$output/apt/dists/$suite/Release"
done
for list in terminator-workspace.list terminator-workspace-portable.list; do
    sed "s|@REPO_URL@|$base_url|g" "$root/packaging/apt/$list.in" > "$output/apt/$list"
done

# RPM packages, signatures, metadata and signed repomd.xml.
wrapper="$work/gpg-wrap"
cat > "$wrapper" <<'WRAP'
#!/bin/sh
# rpm 4.18/4.20 expands %{__gpg} followed by a literal "gpg" token.
if [ "${1:-}" = gpg ]; then
    shift
fi
exec gpg --batch --yes --quiet --pinentry-mode loopback \
    --passphrase-file "$TERMINATOR_REPO_PASSPHRASE_FILE" "$@"
WRAP
chmod 0755 "$wrapper"
export TERMINATOR_REPO_PASSPHRASE_FILE="$passphrase_file"
rpm_count=0
for file in "$dist"/terminator-workspace-*.rpm; do
    [ -f "$file" ] || continue
    rpm_count=$((rpm_count + 1))
    name="$(basename "$file")"
    case "$name" in
        *+portable*|*~portable*) suite=portable ;;
        *) suite=stable ;;
    esac
    dir="$output/rpm/$suite"
    mkdir -p "$dir"
    cp "$file" "$dir/"
    rpm --define "__gpg $wrapper" --define "_gpg_name $keyid" \
        --define "_gpg_path $gnupg" --addsign "$dir/$name" >/dev/null
done
[ "$rpm_count" -gt 0 ] || { echo "No .rpm packages found in $dist" >&2; exit 1; }
for suite in stable portable; do
    dir="$output/rpm/$suite"
    [ -d "$dir" ] || {
        echo "Missing RPM $suite packages in $dist" >&2
        exit 1
    }
    createrepo_c --quiet --checksum sha256 "$dir"
    sign_gpg --armor --detach-sign -o "$dir/repodata/repomd.xml.asc" \
        "$dir/repodata/repomd.xml"
done
for repo in terminator-workspace.repo terminator-workspace-portable.repo; do
    sed "s|@REPO_URL@|$base_url|g" "$root/packaging/rpm/$repo.in" > "$output/rpm/$repo"
done

# Local checks: verify the metadata signatures and that apt accepts the repo.
for suite in stable portable; do
    [ -f "$output/apt/dists/$suite/InRelease" ] || continue
    keyring="$output/apt/terminator-archive-keyring.gpg"
    gpg --batch --quiet --verify "$output/apt/dists/$suite/InRelease" >/dev/null 2>&1
    printf 'deb [signed-by=%s] file:%s %s main\n' "$keyring" "$output/apt" "$suite" \
        >> "$work/apt-sources.list"
done
if command -v apt-get >/dev/null 2>&1 && [ -s "$work/apt-sources.list" ]; then
    check="$work/apt-check"
    mkdir -p "$check/lists/partial" "$check/cache/archives/partial" "$check/etc"
    cp "$work/apt-sources.list" "$check/etc/sources.list"
    apt-get -o "Dir::Etc::sourcelist=$check/etc/sources.list" \
        -o Dir::Etc::sourceparts=- -o "Dir::State::lists=$check/lists" \
        -o "Dir::Cache=$check/cache" -o APT::Get::List-Cleanup=0 \
        -o Debug::NoLocking=1 update >/dev/null 2>&1
fi
for suite in stable portable; do
    asc="$output/rpm/$suite/repodata/repomd.xml.asc"
    [ -f "$asc" ] && gpg --batch --quiet --verify "$asc" \
        "$output/rpm/$suite/repodata/repomd.xml" >/dev/null 2>&1
done
if command -v rpmkeys >/dev/null 2>&1; then
    rpmdb="$work/rpmdb"
    mkdir -p "$rpmdb"
    rpm --dbpath "$rpmdb" --import "$output/rpm/RPM-GPG-KEY-terminator"
    for package in "$output"/rpm/*/*.rpm; do
        [ -f "$package" ] || continue
        rpm --dbpath "$rpmdb" --checksig "$package" | grep -q 'signatures OK'
    done
fi
echo "Packages in $output:"
find "$output" -type f | sort | sed "s|^$output/||"
