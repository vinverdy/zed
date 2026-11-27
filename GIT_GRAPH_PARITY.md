# Git Graph parity work

Target: the workflows of [VS Code Git Graph 1.30](https://github.com/mhutchie/vscode-git-graph), implemented independently in Zed's native UI. This is a work tracker, not a claim of complete parity or a pixel-identical copy.

| Workflow | Status |
| --- | --- |
| Graph, refs, commit details, file tree, search, resizable columns | Existing Zed implementation |
| Searchable single/multiple branch filters and glob matching | Implemented |
| Working-tree changes from graph | Opens repository-specific Project Diff, with file count |
| Rebase onto selected commit; continue, skip, abort | Implemented; real Git conflict-recovery tests pass |
| Interactive rebase | Reorder, pick, squash, fixup, edit, drop; real Git plan test passes |
| Commit actions | Checkout, create branch/tag, merge/no-ff/squash, cherry-pick, revert, reset soft/mixed/hard |
| Branch actions | Checkout/tracking checkout, rename, delete, push, force-with-lease, remote fetch/pull/delete |
| Tags | Lightweight/annotated creation, local deletion, push |
| Compare revisions and working tree | Command/Control-click two commits; commit-to-working-tree action; split/unified diff |
| Stash operations | Create, apply, restore index, pop, drop, branch from stash |
| Repository and remote controls | Repository picker, add/set/remove remote, fetch/prune, clean untracked files |
| Review tracking | Manual file marks, persisted per repository/comparison for 90 days |
| Keyboard navigation | Search, HEAD, refresh, next/previous stash; input confirmation/cancellation |

## Remaining differences

- The UI uses Zed's native graph and diff components. Uncommitted changes have a pinned row above history, rather than a scrolling synthetic commit connected to HEAD.
- No complete replica of Git Graph's graph styling, date/avatar, per-repository configuration, issue-link, and pull-request integrations.
- Rebase plans exclude merge commits and do not support `--root` or a dedicated reword dialog. Edit pauses for amendment through the Git Panel. Squash uses Git's combined default message.
- Cherry-pick/revert currently commit immediately; merge-mainline selection is available. There is no multi-commit cherry-pick UI.
- Review marks are manual; simultaneous copies of the same comparison do not synchronize live. Comparison tabs are not restored as comparisons after restart.
- Graph mutations and comparisons support local repositories. Branch-filter protocol support requires a matching remote build.
- Remote controls accept explicit remote/ref names rather than providing a full remote-management settings page.
- Signed rebases rely on the user's existing Git signing configuration; rebase does not yet use the graph operation credential dialog.

## Validation

- `cargo test -p git`: 81 tests passed, including real Git rebase, mutation, and comparison tests.
- The comparison regression test also passes after fixing recreated untracked files.
- `cargo test -p git_ui git_graph::tests`: 30 tests passed.
- Full compiled Git UI test suite: 155 tests passed.
- `./script/clippy -p git -p project -p git_ui`: passed.
- Git documentation formatted with Prettier; `git diff --check` passed.
- `CARGO_INCREMENTAL=0 cargo build -p zed`: passed; executable at `target/debug/zed`.
- `target/debug/zed --help`: passed.
- The working-tree row was visually verified in the custom app. Clicking it invokes Project Diff; restricted projects require Zed's normal trust confirmation.
- The updated graph suite passes all 31 tests, including live working-tree status transitions.

## Current base and SSD build

The custom branch is merged with upstream stable `v1.30.2` (November 27, 2026). The merge preserves the graph mutation/rebase workflows, branch checkboxes, stash indicators, working-tree file list, double-click branch checkout, review marks, image comparisons, and conflict snapshot reconciliation. Upstream's separate Refs column and commit-view options are retained.

Upgrade validation: `./script/clippy -p git_ui -p project -p git -j 4` passes; all 87 Git backend and 220 Git UI unit tests pass. The UI suite includes a mixed text/image comparison regression covering added, modified, and deleted images.

The local app bundle is `/Volumes/SSD/zed-build/debug/Zed Git Graph.app`; despite the directory name, its executable is built with the optimized release profile. The Dock points to this bundle. Rebuilding the executable alone does not update the bundle: copy `target/release/zed` into `Contents/MacOS/zed` after validation, keeping a rollback copy of the previous executable.

To keep dependency downloads, build output, and temporary files on the SSD:

```sh
CARGO_HOME=/Volumes/SSD/zed-build/cargo-home \
CARGO_TARGET_DIR=/Volumes/SSD/zed-build \
CARGO_INCREMENTAL=0 \
CARGO_NET_GIT_FETCH_WITH_CLI=true \
TMPDIR=/Volumes/SSD/zed-build/build-tmp \
cargo build --locked --release -p zed -j 4
```

The source checkout's `target` is also a symlink to `/Volumes/SSD/zed-build`. Rust 1.98.1 and Xcode's Metal Toolchain are required by this build. A signed or notarized DMG has not been produced.
