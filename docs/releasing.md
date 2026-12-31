# Desktop releases

The [Workbox preview](../workbox/README.md) builds independently. [Workbox checks](../.github/workflows/workbox.yml) test the preview and its portable project runtime. Keep these checks separate from signed release builds. After updating the engine or dependencies, update the lockfiles in `workbox` and `workbox/customizer-runtime`, then run `node tools/licenses.mjs --workbox` from the repository root.

## Integrated Maker Workbox Desktop

Use [Workbox packages](../.github/workflows/workbox-release.yml) for the app with Builder, SCAD, Planner and Export. Feature branches that change the packaging script, workflow, Workbox manifest or lockfile build test archives. They do not publish a release.

1. Set the version in `workbox/Cargo.toml` and refresh `workbox/Cargo.lock`. Use a suffix such as `-rc.1` for a prerelease.
2. Run `node tools/licenses.mjs --workbox` and commit the updated notices with the release changes.
3. Push the reviewed commit to the feature branch. Test the Windows x64 ZIP, Linux x64 tarball and macOS Intel and Apple silicon ZIPs. Check the executable on each operating system.
4. Verify that all four packages passed on the exact commit you tested. Push its matching tag, such as `workbox-v0.1.0-rc.1`, when ready to publish. The tag publishes the four archives and `SHA256SUMS` after the build and verification jobs succeed. An RC tag publishes a GitHub prerelease.
5. Confirm the files on GitHub Releases. Check that the existing SCAD editor update feed still points to its signed version.

## Standalone SCAD editor

The [desktop workflow](../.github/workflows/desktop-release.yml) builds native artifacts for `release/X.Y.Z` branches and `vX.Y.Z` tags. Only publishing a release marked **Latest** changes the [update feed](https://github.com/MakerWorkbox/makerworkbox-scad/releases/latest/download/latest.json).

| Platform | First install | Update |
| --- | --- | --- |
| Windows x64 | NSIS setup EXE | Same EXE |
| Linux x64 | AppImage | Same AppImage |
| macOS Apple silicon | arm64 DMG | arm64 app archive |
| macOS Intel | x64 DMG | x64 app archive |

## Configure signing once

1. Back up the encrypted Tauri private key and its password in secure storage. Verify that you can recover both independently of the build machine. A Windows-protected password file alone won't work on another account or computer.
2. Check that the corresponding public key matches `plugins.updater.pubkey` in [tauri.conf.json](../desktop/tauri.conf.json). Keep this key pair for future releases. Losing access requires a manual reinstall to change the trusted key.
3. For optional CI signing only, set the repository variable `DESKTOP_CI_SIGNING` to `true` and create a GitHub environment named `desktop-release`. Restrict deployment to release tags and require review before signing. Protect the release tags against unauthorized changes.
4. Set the environment secrets `TAURI_SIGNING_PRIVATE_KEY` to the encrypted key file contents and `TAURI_SIGNING_PRIVATE_KEY_PASSWORD` to its password. Keep both out of Git and logs.

## Prepare a draft

1. Update the workspace and WebAssembly Cargo versions, both npm package versions and their lockfiles. Add release notes in `docs/releases/vX.Y.Z.md`. Check the repository name in the update feed and [release script](../tools/release.mjs) before moving the repository.
2. Run `npm --prefix app test -- tests/updates.test.ts`. Build and test the desktop app. See [Building](building.md).
3. For local signing, push the reviewed commit to `release/X.Y.Z`. Download the four artifacts from the matching workflow run into `target/desktop-vX.Y.Z` within one day. Set the signing key and password in the local process environment. Run `node tools/release.mjs sign`, clear the secrets, and run `node tools/release.mjs assemble`. Create the draft from the verified commit with the assembled files. For CI signing instead, push the matching version tag and approve the signing job.
4. Inspect the draft. The signing job verifies the public key, version and filename for six files. Expect six detached signatures, four entries in `latest.json`, and a `SHA256SUMS` file.
5. Test each installer on its target OS. Test the upgrade from an earlier updater-enabled build against a private test feed using a separate test key. Confirm that modified downloads fail, unsaved edits block installation, and the new version opens existing projects. For the first release, use a lower-version test build with the updater enabled.
6. Publish the draft as the latest release after verification. Check that the feed and each asset are publicly accessible. Keep the previous release available for manual recovery.

The updater uses [Tauri signatures](https://v2.tauri.app/plugin/updater/). Windows installers have no Authenticode signature. macOS apps use [ad hoc signing](https://v2.tauri.app/distribute/sign/macos/#ad-hoc-signing) without notarization.
