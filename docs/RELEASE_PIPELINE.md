# X-Now Release Pipeline

Windows and Linux files are built on the maintainer's PC. The macOS file is built on GitHub Actions, because Apple's tools run only on a Mac. All seven files then go into one **draft** GitHub Release with one `SHA256SUMS.txt`.

| Files | Built on | Page engine |
|---|---|---|
| Windows setup, MSI, portable | Windows 11 | WebView2 |
| Linux AppImage, DEB, RPM | Ubuntu 24.04 in WSL 2 | WebKitGTK 4.1 |
| macOS universal DMG | GitHub Actions, `macos-15-intel` | WKWebView |

## Release steps

Run the checks under *Before you start a release* first, and commit everything. Every file must come from the same commit.

### 1. Windows

```powershell
npx --yes @tauri-apps/cli@2.11.5 build --ci --bundles nsis,msi
```

### 2. Linux

Use Ubuntu 24.04, not a rolling distribution such as Arch. A program built against a newer glibc does not start on older systems. The packages to install are in `build-linux` in the workflow.

```bash
bash scripts/build-linux.sh
```

The script builds the three packages, removes libraries from the AppImage that clash with the user's system, and writes the results to `dist/installers/vX.Y.Z/`.

### 3. macOS

```bash
gh workflow run release.yml --ref <release branch> -f release_tag=vX.Y.Z -f platforms=macos
gh run download <run id> --dir dist/installers/vX.Y.Z
```

### 4. Merge and draft

```bash
cd dist/installers/vX.Y.Z && sha256sum X-Now_* > SHA256SUMS.txt && sha256sum -c SHA256SUMS.txt
gh release create vX.Y.Z --draft --target <release commit> --title "X-Now X.Y.Z" --notes-file ../../../docs/releases/X-Now_vX.Y.Z.md X-Now_* SHA256SUMS.txt
```

## The workflow

[`.github/workflows/release.yml`](../.github/workflows/release.yml) is **manual only**. A push or a tag never starts it.

| Input | Example | Meaning |
|---|---|---|
| `release_tag` | `v2.7.0` | The release tag. It must equal the version in every manifest. |
| `platforms` | `macos` | `macos` builds only the DMG (default). `all` builds every file on GitHub. |
| `publish_release` | `true` | Only with `all`: creates the draft release from the run. |

| Job | Runner | Runs with |
|---|---|---|
| `version` | `ubuntu-22.04` | always |
| `build-macos` | `macos-15-intel` | always |
| `build-windows` | `windows-latest` | `all` |
| `build-linux` | `ubuntu-24.04` | `all` |
| `publish` | `ubuntu-22.04` | `all` with `publish_release` |

## What `version` checks

The run stops before any build unless all of these match `release_tag` (without the `v`):

- `src-tauri/tauri.conf.json` → `version`
- `package.json` → `version`
- `src-tauri/Cargo.toml` → `version`
- `src-tauri/Cargo.lock` → the `x-now` package `version`

It also requires:

- `release_tag` to look like `vX.Y.Z`.
- The release notes file `docs/releases/X-Now_vX.Y.Z.md` to exist. It becomes the body of the GitHub Release.

## Pinned tooling

- Tauri CLI: `TAURI_CLI_VERSION` in the workflow (`2.11.5`), matching the `tauri` crate in `Cargo.lock`. Change both together.
- Rust: stable toolchain, with `swatinem/rust-cache`.
- Node.js 22 (only to install the Tauri CLI).

## Before you start a release

Run these locally and fix anything that fails:

```bash
cd src-tauri && cargo fmt --all -- --check && cargo check && cd ..
npm run test:all
```

Also confirm that `icons/` and `src-tauri/icons/` are identical. Every build job checks this byte for byte and fails if they differ.

Do not create the tag by hand. Publishing the draft creates it.

## Release assets

The draft holds these files, shown here for `2.7.0`:

```text
X-Now_2.7.0_windows_x64-setup.exe       Windows NSIS installer
X-Now_2.7.0_windows_x64_en-US.msi       Windows MSI installer
X-Now_2.7.0_windows_x64-portable.exe    Windows standalone program, no install
X-Now_2.7.0_universal.dmg               macOS universal DMG (arm64 + x86_64)
X-Now_2.7.0_amd64.AppImage              Linux AppImage (most distributions)
X-Now_2.7.0_amd64.deb                   Debian and Ubuntu package
X-Now_2.7.0_x86_64.rpm                  Fedora, RHEL and openSUSE package
SHA256SUMS.txt                          SHA-256 for all seven files above
```

## Verifying a download

Windows (PowerShell):

```powershell
Get-FileHash .\X-Now_2.7.0_windows_x64-setup.exe -Algorithm SHA256
```

Linux and macOS (terminal):

```bash
sha256sum -c SHA256SUMS.txt
# macOS:
shasum -a 256 -c SHA256SUMS.txt
```

Compare the printed hash with `SHA256SUMS.txt`, or let the checker print `OK` for each file.

## Publish

1. Open **Releases** on the repository and check the notes and the eight files of the draft.
2. Publish it yourself. This creates the tag on the release commit.
3. Merge the release branch into `main`, so the links in the README match.

## Costs

macOS minutes count 10× Linux minutes on private repositories. A macOS build takes about 5 minutes. GitHub does not charge for standard runners on public repositories.

## Not included

- Windows ARM64 builds.
- Code signing and notarization. Packages are unsigned, so Windows SmartScreen and macOS Gatekeeper can warn.

---

Authored and maintained by [@benedictusrey](https://github.com/benedictusrey).
