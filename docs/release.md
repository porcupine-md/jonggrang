# Releasing Jonggrang

Releases are built by `.github/workflows/release.yml` in
`porcupine-md/jonggrang`. The build produces one binary, `jonggrang`
(crate `jg-cli`, with candi linked in as a library), for four targets. The
installer, `jonggrang` self-update and the Homebrew formula download those
assets from GitHub Releases.

## Cut a release

1. Bump `version` under `[workspace.package]` in the root `Cargo.toml`
   (for example `0.31.0`), and the same version on the
   `jonggrang-sdk-core` line under `[workspace.dependencies]` (the
   published SDK depends on it by version; after a minor bump cargo
   refuses to build until they match). Run `cargo build` so `Cargo.lock` picks up the new
   version. The C SDK follows the same version: `JG_SDK_VERSION` in
   `sdk/c/src/jonggrang.h` and `version=` in `sdk/c/library.properties`.
   So do the TypeScript SDK (`version` in `sdk/ts/package.json` and both
   spots in `sdk/ts/package-lock.json`, `SDK_VERSION` in
   `sdk/ts/src/client.ts`), the Python SDK (`version` in
   `sdk/python/pyproject.toml`, `__version__` in
   `sdk/python/src/jonggrang_sdk/operator.py`) and the ESP32 firmware
   (`sdk/esp32-iroh/Cargo.toml`, its own workspace: update the
   `esp32-iroh`, `jg-hook`, `jg-proto`, `jg-tunnel`, `jonggrang-sdk` and
   `jonggrang-sdk-core` versions in `sdk/esp32-iroh/Cargo.lock` by hand
   too: an offline `cargo update` there downgrades unrelated crates). Leave the operator
   protocol version alone.
2. Add the version's entry to [CHANGELOG.md](../CHANGELOG.md) (Keep a
   Changelog style: Added / Changed / Removed / Fixed, user-facing changes
   since the last tag, from `git log vPREV..HEAD`), and its compare link
   at the bottom. Commit `Cargo.toml`, `Cargo.lock` and `CHANGELOG.md` on
   `main`.
3. Create an annotated tag. Its message becomes the release notes (paste
   the CHANGELOG entry):

   ```sh
   git tag -a v0.31.0 -m "Jonggrang v0.31.0

   - what changed
   - what changed"
   git push origin v0.31.0
   ```

   With a lightweight tag, or an empty annotation, GitHub generates the
   notes from the commits and PRs since the previous release.
4. The tag push starts the `Release` workflow:
   - **Check version** fails the run if the tag is not `v` followed by the
     workspace version.
   - **build** runs four jobs, one per target. Each builds
     `cargo build --release --locked -p jg-cli`, strips the binary, signs it
     on macOS (when the signing secrets are set) and packs the tarball.
   - **Checksums and release** writes `SHA256SUMS` and creates the GitHub
     Release for the tag with all five assets, marked as latest.
   - **Homebrew tap** pushes the new `Formula/jonggrang.rb` to the tap.
     See [Homebrew](#homebrew).
5. Once the GitHub release is published, rebuild and push jonggrang.dev so
   [jonggrang.dev/changelog](https://jonggrang.dev/changelog) shows the new
   version. See [Website](#website).

The first release of the Rust binary is `v0.30.0`. Versions continue the npm
numbering. The old `v0.19.x` and `v0.20.x` releases belong to the JavaScript
line and have none of the assets below.

## Asset contract

The installer, self-update and `scripts/homebrew/render-formula.sh` depend
on these names. Do not change them without changing all three.

| Target | Runner | Asset |
|---|---|---|
| Linux x86_64 | `ubuntu-22.04` | `jonggrang-linux-x86_64.tar.gz` |
| Linux aarch64 | `ubuntu-22.04-arm` | `jonggrang-linux-aarch64.tar.gz` |
| macOS x86_64 | `macos-15-intel` | `jonggrang-macos-x86_64.tar.gz` |
| macOS arm64 | `macos-15-intel` (cross-compiled) | `jonggrang-macos-arm64.tar.gz` |

- Asset names carry no version, so the "latest" URLs always work.
- Each tarball holds exactly one file at its root: `jonggrang`, mode `0755`.
- `SHA256SUMS` covers every tarball, in `sha256sum` format
  (`<hex>  <asset>`, two spaces). To verify a download:
  `sha256sum -c --ignore-missing SHA256SUMS`.
- Latest: `https://github.com/porcupine-md/jonggrang/releases/latest/download/<asset>`
- Pinned: `https://github.com/porcupine-md/jonggrang/releases/download/vX.Y.Z/<asset>`

### Portability notes

- Linux builds run on Ubuntu 22.04, so the binary needs glibc 2.35 or newer.
  The release build sets `RUSTFLAGS` on Linux, which overrides the root
  `.cargo/config.toml` flag `-z pack-relative-relocs`. DT_RELR would require
  glibc 2.36 or newer. A workflow step fails the build if the binary still
  requires `GLIBC_ABI_DT_RELR`.
- macOS builds set `MACOSX_DEPLOYMENT_TARGET=11.0`.
- macOS arm64 is cross-compiled on the Intel runner (`macos-15-intel`) with
  `cargo build --target aarch64-apple-darwin`. The Apple Silicon runner
  (`macos-15`) waited 15 minutes and was cancelled with no steps run, again
  and again (runs 51588109272, 51616313667, 51621124117). Apple's toolchain
  links arm64 on an Intel host, and candi's zig build reads cargo's `TARGET`.
  The arm64 binary cannot run on that host, so the job does not run
  `jonggrang --version`. Instead `lipo -archs dist/jonggrang` must print
  `arm64` (before and after signing) and the binary must contain the Cargo
  workspace version string. Signing and notarization are unchanged.
- `.github/workflows/release-smoke.yml` runs the arm64 binary on `macos-15`.
  It is a separate workflow, not a job in `release.yml`:

  | Trigger | What it smokes |
  |---|---|
  | a `Release` run succeeded | that run's `jonggrang-macos-arm64.tar.gz` artifact, dry runs included |
  | by hand (Actions, Release smoke, Run workflow) | the asset of release `tag`, default the latest |

  The `macos-15` queue is slow and sometimes cancels the job. A failed or
  cancelled smoke run never holds up a release and never turns the Release
  run red.
- candi builds libghostty-vt with zig 0.16.0, so every runner installs zig.
  See `candi/README.md`.

### Rust toolchain

- The root `rust-toolchain.toml` pins the compiler (`channel`) for the root
  workspace, which builds candi as a dependency. CI and release read
  `channel` from that file, so local builds, CI and releases use the same
  rustc and clippy. To move to a new Rust version, change only that file.
- `candi/rust-toolchain.toml` pins candi's own toolchain (currently older)
  for standalone candi work in `candi/`. CI's `candi rustfmt` and
  `candi library tests` steps run in `candi/` and so use that toolchain; CI
  installs it explicitly, so keep the version in `.github/workflows/ci.yml`
  (`Install Rust (candi)`) in sync with that file.

### Action pins

Every `uses:` in `.github/workflows/` and `candi/.github/workflows/` is
pinned to a full commit SHA. A `# vX.Y.Z` comment names the tag. Never pin
to a bare `@vN` tag. The CI step `Action pins use commit SHAs` in
`.github/workflows/ci.yml` fails if one appears.

To bump an action:

1. Find the tag: `gh api repos/<owner>/<repo>/releases/latest --jq .tag_name`.
2. Get its commit: `gh api repos/<owner>/<repo>/git/ref/tags/<tag>`. If
   `object.type` is `tag`, the tag is annotated. Then run
   `gh api repos/<owner>/<repo>/git/tags/<sha> --jq .object.sha` to get the
   commit.
3. Check that its `action.yml` says `using: node24` or `composite`.
4. Read the release notes of every new major for input changes.

The last bump moved everything off Node 20:

| Action | From | To | Note |
|---|---|---|---|
| `actions/upload-artifact` | v4.6.2 | v7.0.2 | Node 24. We keep the default zip upload. |
| `actions/download-artifact` | v4.3.0 | v8.0.2 | Node 24. A digest mismatch now fails the run. We download by name or pattern, so the v5 path change for single downloads by ID does not apply. |
| `Swatinem/rust-cache` | untagged v2 commit | v2.9.3 | Same major. Already ran on Node 24. |

These already run on Node 24 or are composite. They stay on their major:
`actions/checkout` v6.0.3, `actions/cache` v6.1.0, `vercel-labs/setup-zig`
v1.0.2, `oven-sh/setup-bun` v2.2.0, `dtolnay/rust-toolchain` v1,
`taiki-e/install-action` v2.87.22, `cachix/install-nix-action` v31.11.1.
`dtolnay/rust-toolchain` has no release tags, only branches, so its comment
stays `# v1`.

## CI

`.github/workflows/ci.yml` runs on every push to `main` and every pull
request. It has two jobs:

| Job | Runner | Runs |
|---|---|---|
| `check` | `ubuntu-latest` | action pin check, `cargo fmt --all --check`, candi rustfmt, clippy, `cargo test --workspace`, candi library tests |
| `macos` | `macos-15-intel` | build, `cargo test --workspace`, candi library tests, and the e2e scenarios `onboard`, `up-twice`, `up-wizard` and `worker-flow` with `--slow 3` |

- The `macos` job exists because Linux CI missed two macOS-only bugs: the
  tty input reader and the 1024-byte canonical line limit.
- It uses the Intel runner. The arm64 runner queue is unreliable.
- It is marked `continue-on-error` until it proves stable. A red `macos`
  job shows in the checks but does not fail the workflow. Remove
  `continue-on-error` after about ten green runs in a row.
- Both jobs read the Rust toolchain from `rust-toolchain.toml` and use the
  same cargo cache setup.

## Dry run

To build everything without publishing:

1. Go to **Actions → Release → Run workflow**.
2. Pick a branch (or a tag) and leave **dry_run** checked (the default).

You can also run it from the command line:

```sh
gh workflow run release.yml --repo porcupine-md/jonggrang --ref main -f dry_run=true
```

The run attaches the four tarballs and `SHA256SUMS` to itself as workflow
artifacts and creates no release. The job summary lists the checksums. A run
dispatched on a `v*` tag ref with `dry_run` unchecked publishes, which helps
when a tag push run failed for an unrelated reason. Delete the half-made
release first if one exists.

## macOS signing and notarization

Signing is on: since 0.31.3 the macOS binaries are signed with a Developer
ID certificate and notarized by Apple. Dry run 51616313667 was the first
run in which the certificate imported, `codesign` signed the binary and
notarization returned `Accepted` on both macos-x86_64 and macos-arm64.

If the secrets change, these rules apply: all six secrets set means sign or
fail. None set means the binaries ship unsigned and the workflow logs a
`::warning::`. A partial set fails the build, because that points to a
configuration mistake.

### Emergency switch: `MACOS_SIGNING`

The repository or organization **variable** `MACOS_SIGNING` (**Settings →
Secrets and variables → Actions → Variables**, not a secret) switches
signing off explicitly. It is not set now, but it remains as an emergency
switch. When it is `off`, the signing step logs
`::warning::macOS signing disabled (vars.MACOS_SIGNING=off): shipping
unsigned` and ships the unsigned binary, even if all six secrets are set.
Any other value, or no variable at all, keeps the rules above.

Use it only when the secrets break and a release must go out anyway. 0.31.0
never shipped because `APPLE_CERTIFICATE_P12` was not valid base64, so
0.31.1 and 0.31.2 shipped unsigned with `MACOS_SIGNING=off`.

To turn signing back on:

1. Re-upload the certificate as base64 of the `.p12` file (see the table
   below; `base64 -i cert.p12 | pbcopy` on macOS), and check the other
   secrets.
2. Delete the `MACOS_SIGNING` variable, or set it to `on`.
3. Run a dry run (or cut the next release) and check the macOS job's log for
   the `codesign -v` lines and notarization `Accepted` (and no
   `shipping unsigned` warning).

### Old unsigned versions (0.30.x–0.31.2)

Releases 0.30.x through 0.31.2 shipped unsigned. Users who download one of
those through a browser, or whose Gatekeeper blocks it ("cannot be opened
because the developer cannot be verified"), clear the quarantine flag once.
`curl` downloads are not quarantined.

```bash
xattr -d com.apple.quarantine ~/.local/bin/jonggrang
```

To sign, add these six secrets under **Settings → Secrets and variables →
Actions**. The workflow reads `secrets.*`, so organization-level secrets
shared with the repository work the same as repository secrets. Jonggrang's
own release uses organization-level ones:

| Secret | Value |
|---|---|
| `APPLE_CERTIFICATE_P12` | base64 of the exported "Developer ID Application" certificate with its private key (`.p12`) |
| `APPLE_CERTIFICATE_PASSWORD` | the password set when exporting the `.p12` |
| `APPLE_SIGNING_IDENTITY` | e.g. `Developer ID Application: Example Ltd (TEAMID1234)` |
| `APPLE_ID` | the Apple ID email used for notarization |
| `APPLE_TEAM_ID` | the 10-character team ID |
| `APPLE_APP_PASSWORD` | an app-specific password for that Apple ID (appleid.apple.com → Sign-In and Security → App-Specific Passwords) |

To export the certificate:

1. In the Apple Developer portal, create a **Developer ID Application**
   certificate. You need the Account Holder role or an admin with that
   permission. Install it into your login keychain.
2. In Keychain Access, find it under **My Certificates**, expand it so the
   private key is included, right-click it, choose **Export**, pick
   **Personal Information Exchange (.p12)** and set a password.
   If you build the `.p12` with OpenSSL 3 instead (from your key and the
   `.cer` Apple gave you), add `-legacy`. OpenSSL 3 writes AES-256/PBES2 by
   default, and macOS `security import` cannot read that ("Unable to decode
   the provided data"):

   ```sh
   openssl x509 -inform DER -in developerID_application.cer -out cert.pem
   openssl pkcs12 -export -legacy -inkey key.pem -in cert.pem -out DeveloperID.p12
   ```

   Check the file before you upload it: `openssl pkcs12 -in DeveloperID.p12
   -info -noout` (add `-legacy` with OpenSSL 3) must accept the password and
   list the certificate and its private key.
3. Base64-encode the file and store the result as `APPLE_CERTIFICATE_P12`.
   The workflow ignores line breaks and spaces in the secret, but a single
   line is easiest to paste:

   ```sh
   base64 -i DeveloperID.p12 | tr -d '\n' | pbcopy
   ```
4. Get the identity string with `security find-identity -v -p codesigning`.
   `APPLE_SIGNING_IDENTITY` must match it: use the full name or the SHA-1 hash.

When the secrets are set, the workflow takes these steps:

1. It strips whitespace from `APPLE_CERTIFICATE_P12`, base64-decodes it, and
   checks that it is a PKCS#12 file `APPLE_CERTIFICATE_PASSWORD` opens. If
   either check fails, the step fails with an `::error::` saying which.
2. It re-wraps the certificate into the legacy PKCS#12 format that macOS
   `security` reads. It uses Homebrew's `openssl@3` with `-legacy` when the
   runner has it, and `/usr/bin/openssl` (LibreSSL, legacy by default)
   otherwise. OpenSSL reads the password from the environment, so it never
   appears on its command line or in the log.
3. It imports the certificate into a temporary keychain. If
   `security find-identity -v -p codesigning` there does not list
   `APPLE_SIGNING_IDENTITY`, the step fails with an `::error::` that lists
   the identities it found. The decoded files are deleted at once, and again
   in an `always()` cleanup step.
4. It runs `codesign --options runtime --timestamp`.
5. It zips the binary and submits the zip with `xcrun notarytool submit --wait`.
6. It checks the signature with `codesign -v`, then deletes the keychain.

A bare Mach-O binary cannot be stapled. Gatekeeper looks up the notarization
ticket online the first time the binary runs.

## Homebrew

The formula is `Formula/jonggrang.rb` in
[porcupine-md/homebrew-tap](https://github.com/porcupine-md/homebrew-tap).
Users install it with `brew install porcupine-md/tap/jonggrang`. The formula
downloads the four release tarballs and checks them against the release's
`SHA256SUMS`. Do not edit the formula in the tap: the next release
overwrites it.

| File | What it does |
|---|---|
| `scripts/homebrew/render-formula.sh VERSION SHA256SUMS` | prints the formula for one release |
| `scripts/homebrew/test-render.sh` | checks the render against `scripts/homebrew/fixture-SHA256SUMS` |
| `.github/workflows/release.yml`, job `homebrew` | pushes the formula to the tap after the release is published |
| `.github/workflows/homebrew-check.yml` | installs from the tap and runs `jonggrang --version`, `brew test` and `brew audit --strict` |

### The `homebrew` job

The job runs after **Checksums and release** on a tag push. A dry run skips
it. It downloads the release's `SHA256SUMS`, renders the formula, and pushes
it to the tap's `master` branch with the commit message `jonggrang X.Y.Z`.
If the tap already has that formula, it pushes nothing, so a re-run is safe.

It needs the repository secret `HOMEBREW_TAP_TOKEN`. Create a fine-grained
personal access token with these settings:

- Repository access: only `porcupine-md/homebrew-tap`.
- Permissions: Contents, read and write.

Without the secret the job prints a warning with the manual command and
succeeds. The release itself is not affected.

### Bump the tap by hand

```sh
v=0.31.5
tap="$(mktemp -d)"
git clone https://github.com/porcupine-md/homebrew-tap "$tap"
curl -fsSL -o "$tap/SHA256SUMS" \
  "https://github.com/porcupine-md/jonggrang/releases/download/v$v/SHA256SUMS"
scripts/homebrew/render-formula.sh "$v" "$tap/SHA256SUMS" > "$tap/Formula/jonggrang.rb"
rm "$tap/SHA256SUMS"
git -C "$tap" add Formula/jonggrang.rb
git -C "$tap" commit -m "jonggrang $v"
git -C "$tap" push origin HEAD:master
```

Run it from this repository's root.

### Homebrew check

`homebrew-check.yml` runs after each successful `Release` run on a tag. It
also runs by hand: Actions, Homebrew check, Run workflow. Its `version`
input is optional and defaults to the latest release. On `ubuntu-latest`
and `macos-15-intel` it runs:

```sh
brew tap porcupine-md/tap
brew install porcupine-md/tap/jonggrang
jonggrang --version
brew test porcupine-md/tap/jonggrang
brew audit --strict --formula porcupine-md/tap/jonggrang
```

A version mismatch fails the check. It usually means the `homebrew` job
did not push, for example because `HOMEBREW_TAP_TOKEN` is not set. An audit
finding also fails the check. Fix it in `scripts/homebrew/render-formula.sh`.

The formula has no `version` line. Each `url` holds the version literally,
and Homebrew reads it from there. `brew audit --strict` flags a `version`
line that repeats it.

## Website

The site [jonggrang.dev](https://jonggrang.dev/) lives in its own repository,
[porcupine-md/jonggrang.dev](https://github.com/porcupine-md/jonggrang.dev).
Cloudflare Workers Builds deploys every push to its `main` branch. The commit
gets a check run named `Workers Builds: jonggrang`. When it passes, the site
serves the new files.

| File | What |
|---|---|
| `index.html` | the front page |
| `docs/*.html` | these docs pages, generated |
| `docs/docs.css` | the docs pages' style |
| `tools/build-docs.py` | builds `docs/*.html` from this repository's `docs/`, and `changelog.html`, `changelog.md` and `changelog.xml` (Atom) from `CHANGELOG.md`, plus `llms.txt`, `llms-full.txt` and `sitemap.xml` |
| `changelog.html` | [jonggrang.dev/changelog](https://jonggrang.dev/changelog): every release, newest first, with an anchor per release (`#v0-46-0`), generated |
| `wrangler.jsonc` | the deploy config: Workers Builds runs `npx wrangler deploy`, which serves the folder as static files |
| `.assetsignore` | files that are not served: `.git`, `tools`, the config |
| `_redirects` | `/install.sh` and `/install` redirect (302) to `install.sh` on this repository's `main`, so `curl -fsSL https://jonggrang.dev/install.sh \| sh` runs the script from here |

If a push gets no check run, the Git connection in Cloudflare is the first
thing to check. Workers Builds needs `wrangler.jsonc` to deploy.

The front page shows no version number. It links to the latest release.

After every release, once its GitHub release is published, rebuild the site
and push: the changelog page picks up the new `CHANGELOG.md` section, and a
version gets its `release` link only when `gh` lists its release.

```bash
git clone https://github.com/porcupine-md/jonggrang.dev && cd jonggrang.dev
pip install markdown-it-py
python3 tools/build-docs.py /path/to/jonggrang
git add -A && git commit -m "Docs: jonggrang vX.Y.Z" && git push origin main
gh api repos/porcupine-md/jonggrang.dev/commits/$(git rev-parse HEAD)/check-runs \
  --jq '.check_runs[] | [.name, .status, .conclusion] | @tsv'
```

A new docs page must also be listed under one `##` group in
[docs/README.md](README.md): the sidebar comes from there, and the script
refuses to run while a page is missing from it.

## Untested

These ran green for v0.31.5: the release workflow, the cross-compiled
macos-arm64 build, signing and notarization, the `homebrew` job and
`homebrew-check.yml` (Release run 51713564937, Homebrew check run
51717659911).

Still untested:

| What | Status |
|---|---|
| Linux aarch64 binary | built on `ubuntu-22.04-arm`, never run by us |
| macOS arm64 binary | run only by `release-smoke.yml` (`--version`, `lipo`, `codesign`) |
| `release-smoke.yml` | new, has not run on GitHub yet |
