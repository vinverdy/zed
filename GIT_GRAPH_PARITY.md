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

## Run the custom build

From this checkout, run `./target/debug/zed /path/to/project`, then open **git graph: open** from the command palette. The executable is a development build; the installed Zed app has not been replaced. A signed or notarized DMG has not been produced.

Build prerequisites installed for this task: Homebrew rustup and CMake, Rust 1.98.1, and Xcode's Metal Toolchain. To rebuild while limiting disk use, run `CARGO_INCREMENTAL=0 cargo build -p zed`.

Tests emit an existing dependency future-compatibility notice and macOS test-linker unwind-size warning.

## Dialog polish

Git Graph input dialogs now use raised panels, bordered fields, placeholders, optional-field labels, inline validation, and Tab/Shift-Tab navigation. Create Branch and Add Tag identify the target commit before review. Confirmation dialogs separate the heading from details and name the operation on the final button. Branch filtering and interactive rebase use matching panels and explanatory labels.

Validation: all 158 Git UI tests pass, including required-field and Git-name validation and dialog submission; the repository lint script and development app build pass. Create Branch, validation, confirmation, branch filtering, and interactive rebase were visually reviewed in the preview repository. No Git mutation was applied during that review.
