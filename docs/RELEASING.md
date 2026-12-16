# Releasing Weile

Releases are built from a tag by `.github/workflows/release.yml`. The workflow only creates a
**draft**; publishing it is a manual click, so nothing reaches users by accident.

## Steps

1. **Pick the version** (Semantic Versioning; before 1.0, `0.x.y`). Set it in all five places:
   `package.json`, `src-tauri/tauri.conf.json`, `src-tauri/Cargo.toml`,
   `crates/weile-core/Cargo.toml`, `crates/weile-mcp/Cargo.toml`, and run `cargo check` so that
   `Cargo.lock` follows. `node scripts/release.mjs check` confirms they agree (CI runs it on every
   pull request).
2. **Date the changelog:** rename `## [Unreleased]` in `CHANGELOG.md` to
   `## [X.Y.Z] - YYYY-MM-DD` and start a new, empty `## [Unreleased]` above it. The section's text
   becomes the release notes, so links in it should be absolute URLs.
3. **Merge** both through a pull request with green CI.
4. **Tag** the merge commit on `main` and push the tag:

   ```bash
   git switch main && git pull
   git tag -a vX.Y.Z -m "Weile X.Y.Z"
   git push origin vX.Y.Z
   ```

5. **Wait for the Release workflow** (*Actions → Release*). It
   - fails at once if the tag does not match the version or the changelog section is missing,
     undated or empty (`node scripts/release.mjs check vX.Y.Z`);
   - builds the PROD installers (`tauri.prod.conf.json`) for Linux (`.deb`, `.AppImage`), macOS
     (universal `.dmg`) and Windows (`.msi`, `.exe`), without a build cache;
   - creates a draft release "Weile X.Y.Z" with the installers, `SHA256SUMS.txt`, the changelog
     section and installation notes. Versions `0.x` and versions with a suffix (`-rc.1`) are
     marked as pre-release.

   If one platform fails or its runner is unavailable, the draft is still created with the other
   installers and says that a platform is missing.
6. **Check the draft** (*Releases*): download at least the installer for your own platform,
   install it, start it. Then **Publish release**.

## If something goes wrong

- **Wrong tag before publishing:** delete the draft and the tag
  (`git push origin :refs/tags/vX.Y.Z`, `git tag -d vX.Y.Z`), fix, tag again.
- **Missing platform:** re-run the failed jobs of the workflow run; the draft job runs again and
  fails because the release exists. Delete the draft first, or attach the missing file by hand
  (`gh release upload vX.Y.Z <file>`) and add its line to `SHA256SUMS.txt`.
- **After publishing:** never move or reuse a published tag. Release a new patch version instead.

## Not covered yet

- **Signing:** installers are unsigned (macOS ad-hoc only). See OPEN_ITEMS.md, section 3.
- **Updates:** there is no in-app updater; users download new versions themselves.
