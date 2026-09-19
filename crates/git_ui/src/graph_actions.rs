use askpass::AskPassDelegate;
use editor::Editor;
use futures::channel::oneshot;
use git::{
    Oid,
    repository::{GraphOperation, GraphResetMode, GraphSequencer},
};
use gpui::{
    App, Context, DismissEvent, Entity, EventEmitter, FocusHandle, Focusable, PromptLevel, Task,
    WeakEntity, Window,
};
use project::git_store::Repository;
use ui::{ContextMenu, prelude::*};
use util::ResultExt;
use workspace::{ModalView, Workspace};

pub(crate) fn run(
    repository: Entity<Repository>,
    workspace: WeakEntity<Workspace>,
    description: String,
    operation: GraphOperation,
    window: &mut Window,
    cx: &mut App,
) {
    let snapshot = repository.read(cx);
    let action_label = match &operation {
        GraphOperation::CreateBranch { .. } => "Create Branch",
        GraphOperation::RenameBranch { .. } => "Rename Branch",
        GraphOperation::DeleteBranch { .. } => "Delete Branch",
        GraphOperation::CheckoutBranch { .. } | GraphOperation::Checkout { .. } => "Check Out",
        GraphOperation::AddTag { .. } => "Create Tag",
        GraphOperation::DeleteTag { .. } => "Delete Tag",
        GraphOperation::Merge { .. } => "Merge",
        GraphOperation::CherryPick { .. } => "Cherry-pick",
        GraphOperation::Revert { .. } => "Revert Commit",
        GraphOperation::Reset { .. } => "Reset Branch",
        GraphOperation::Fetch { .. } => "Fetch",
        GraphOperation::Push { .. } => "Push",
        GraphOperation::Pull { .. } => "Pull",
        GraphOperation::AddRemote { .. } => "Add Remote",
        GraphOperation::SetRemoteUrl { .. } => "Update Remote",
        GraphOperation::RemoveRemote { .. } => "Remove Remote",
        GraphOperation::Stash { .. } => "Stash Changes",
        GraphOperation::ApplyStash { pop: true, .. } => "Pop Stash",
        GraphOperation::ApplyStash { .. } => "Apply Stash",
        GraphOperation::DropStash { .. } => "Drop Stash",
        GraphOperation::BranchFromStash { .. } => "Create Branch from Stash",
        GraphOperation::Clean => "Delete Untracked Files",
        GraphOperation::Continue { .. } => "Continue",
        GraphOperation::Abort { .. } => "Abort",
    };
    let request = git::repository::GraphOperationRequest {
        operation,
        expected_head: snapshot
            .head_commit
            .as_ref()
            .and_then(|commit| commit.sha.parse().ok()),
        expected_branch: snapshot
            .branch
            .as_ref()
            .map(|branch| branch.ref_name.clone()),
    };
    let description = format!(
        "{description}\n\nRepository: {}\nBranch: {}",
        snapshot.display_name(),
        request
            .expected_branch
            .as_deref()
            .map(|branch| branch.strip_prefix("refs/heads/").unwrap_or(branch))
            .unwrap_or("detached HEAD")
    );
    let answer = window.prompt(
        PromptLevel::Warning,
        &format!("{action_label}?"),
        Some(&description),
        &["Cancel", action_label],
        cx,
    );
    let workspace_for_prompt = workspace.clone();
    let window_handle = window.window_handle();
    let askpass = AskPassDelegate::new_with_cancellation(
        &mut cx.to_async(),
        move |prompt, sender, cancellation, cx| {
            window_handle
                .update(cx, |_, window, cx| {
                    workspace_for_prompt
                        .update(cx, |workspace, cx| {
                            workspace.toggle_modal(window, cx, |window, cx| {
                                git_ui_core::askpass_modal::AskPassModal::new(
                                    "Git Graph".into(),
                                    prompt.into(),
                                    sender,
                                    cancellation,
                                    window,
                                    cx,
                                )
                            });
                        })
                        .log_err();
                })
                .log_err();
        },
    );
    window
        .spawn(cx, async move |cx| {
            if answer.await != Ok(1) {
                return;
            }
            let result = repository
                .update(cx, |repository, cx| {
                    repository.graph_operation(request, askpass, cx)
                })
                .await;
            let output = match result {
                Ok(Ok(_)) => return,
                Ok(Err(error)) => format!("{error:#}"),
                Err(error) => format!("Git operation cancelled: {error}"),
            };
            workspace
                .update(cx, |workspace, cx| show_message(workspace, &output, cx))
                .log_err();
        })
        .detach();
}

pub(crate) fn show_message(workspace: &mut Workspace, message: &str, cx: &mut Context<Workspace>) {
    workspace.show_toast(
        workspace::Toast::new(
            workspace::notifications::NotificationId::unique::<GraphOperation>(),
            message.to_string(),
        ),
        cx,
    );
}

pub(crate) fn prompt(
    title: &'static str,
    fields: Vec<(&'static str, String)>,
    workspace: WeakEntity<Workspace>,
    window: &mut Window,
    cx: &mut App,
) -> Task<Option<Vec<String>>> {
    prompt_with_optional(title, fields, &[], None, workspace, window, cx)
}

fn prompt_with_optional(
    title: &'static str,
    fields: Vec<(&'static str, String)>,
    optional_fields: &[usize],
    description: Option<String>,
    workspace: WeakEntity<Workspace>,
    window: &mut Window,
    cx: &mut App,
) -> Task<Option<Vec<String>>> {
    let (sender, receiver) = oneshot::channel();
    workspace
        .update(cx, |workspace, cx| {
            workspace.toggle_modal(window, cx, |window, cx| {
                let fields = fields
                    .into_iter()
                    .enumerate()
                    .map(|(index, (label, value))| {
                        let editor = cx.new(|cx| {
                            let mut editor = Editor::single_line(window, cx);
                            editor.set_placeholder_text(field_placeholder(label), window, cx);
                            editor.set_text(value, window, cx);
                            editor
                        });
                        cx.subscribe(&editor, |this: &mut InputDialog, _, event, cx| {
                            if matches!(event, editor::EditorEvent::Edited { .. }) {
                                this.error = None;
                                cx.notify();
                            }
                        })
                        .detach();
                        (label, editor, !optional_fields.contains(&index))
                    })
                    .collect();
                InputDialog {
                    title,
                    description: description.unwrap_or_else(|| dialog_description(title).into()),
                    fields,
                    error: None,
                    sender: Some(sender),
                    focus_handle: cx.focus_handle(),
                }
            });
        })
        .log_err();
    cx.spawn(async move |_| receiver.await.ok())
}

struct InputDialog {
    title: &'static str,
    description: String,
    fields: Vec<(&'static str, Entity<Editor>, bool)>,
    error: Option<String>,
    sender: Option<oneshot::Sender<Vec<String>>>,
    focus_handle: FocusHandle,
}
impl ModalView for InputDialog {}
impl EventEmitter<DismissEvent> for InputDialog {}
impl Focusable for InputDialog {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        self.fields
            .first()
            .map(|(_, editor, _)| editor.focus_handle(cx))
            .unwrap_or_else(|| self.focus_handle.clone())
    }
}
fn field_placeholder(label: &str) -> &'static str {
    match label {
        "Branch name" | "New branch name" => "feature/my-change",
        "Tag name" => "v1.0.0",
        "Remote" | "Remote name" => "origin",
        "Remote URL" => "https://github.com/owner/repository.git",
        "Stash message" => "Describe the work you are saving",
        label if label.starts_with("Mainline") => "e.g. 1 — only for a merge commit",
        _ => "Optional message",
    }
}

fn dialog_description(title: &str) -> &'static str {
    match title {
        "Add Tag" => {
            "Name the selected commit. An annotation creates an annotated tag; leave it empty for a lightweight tag."
        }
        "Rename Branch" => "Enter the new name for this local branch.",
        "Stash Changes" => "Save your local changes so you can restore them later.",
        "Add Remote…" => "Add a named connection to another Git repository.",
        "Change Remote URL…" => "Update the address of an existing remote.",
        "Remove Remote…" => {
            "Remove the local remote configuration. This does not delete the hosted repository."
        }
        _ => "Enter the details below. You can review the operation before applying it.",
    }
}

fn validate_field(label: &str, value: &str, required: bool) -> Option<String> {
    if value.trim().is_empty() {
        return required.then(|| format!("{label} is required."));
    }
    if matches!(label, "Branch name" | "New branch name" | "Tag name") {
        let invalid = value.starts_with('-')
            || value.ends_with('.')
            || value.contains("..")
            || value.contains("@{")
            || value.chars().any(|character| {
                character.is_whitespace()
                    || character.is_control()
                    || "~^:?*[\\".contains(character)
            })
            || value.split('/').any(|component| {
                component.is_empty() || component.starts_with('.') || component.ends_with(".lock")
            });
        if invalid {
            return Some("Use a valid Git name, such as feature/my-change. Spaces and special ref characters are not allowed.".into());
        }
    }
    if label.starts_with("Mainline") && !value.trim().parse::<u32>().is_ok_and(|parent| parent > 0)
    {
        return Some("Enter a parent number of 1 or greater, or leave this field empty.".into());
    }
    None
}

impl InputDialog {
    fn submit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        for (label, editor, required) in &self.fields {
            if let Some(error) = validate_field(label, &editor.read(cx).text(cx), *required) {
                self.error = Some(error);
                editor.focus_handle(cx).focus(window, cx);
                cx.notify();
                return;
            }
        }
        let values = self
            .fields
            .iter()
            .map(|(_, editor, _)| editor.read(cx).text(cx))
            .collect();
        if let Some(sender) = self.sender.take()
            && sender.send(values).is_err()
        {
            log::debug!("Git Graph input receiver was dropped");
        }
        cx.emit(DismissEvent);
    }

    fn focus_field(&self, next: bool, window: &mut Window, cx: &mut Context<Self>) {
        let count = self.fields.len();
        if count == 0 {
            return;
        }
        let current = self
            .fields
            .iter()
            .position(|(_, editor, _)| editor.focus_handle(cx).is_focused(window))
            .unwrap_or(0);
        let index = if next {
            (current + 1) % count
        } else {
            (current + count - 1) % count
        };
        if let Some((_, editor, _)) = self.fields.get(index) {
            editor.focus_handle(cx).focus(window, cx);
        }
    }
}
impl Render for InputDialog {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        v_flex()
            .key_context("GitGraphInput")
            .elevation_3(cx)
            .w(rems(36.))
            .p_4()
            .gap_4()
            .on_action(cx.listener(|_, _: &menu::Cancel, _, cx| cx.emit(DismissEvent)))
            .on_action(cx.listener(|this, _: &menu::Confirm, window, cx| this.submit(window, cx)))
            .on_action(cx.listener(|this, _: &menu::SelectNext, window, cx| {
                this.focus_field(true, window, cx)
            }))
            .on_action(cx.listener(|this, _: &menu::SelectPrevious, window, cx| {
                this.focus_field(false, window, cx)
            }))
            .child(
                v_flex()
                    .gap_1()
                    .child(
                        Headline::new(self.title.trim_end_matches('…')).size(HeadlineSize::Small),
                    )
                    .child(
                        Label::new(self.description.clone())
                            .color(Color::Muted)
                            .size(LabelSize::Small),
                    ),
            )
            .children(
                self.fields
                    .iter()
                    .enumerate()
                    .map(|(index, (label, editor, required))| {
                        let focused = editor.focus_handle(cx).is_focused(window);
                        let focus_handle = editor.focus_handle(cx);
                        v_flex()
                            .gap_1p5()
                            .child(
                                h_flex()
                                    .gap_2()
                                    .child(Label::new(*label).size(LabelSize::Small))
                                    .when(!required, |row| {
                                        row.child(
                                            Label::new("Optional")
                                                .size(LabelSize::XSmall)
                                                .color(Color::Muted),
                                        )
                                    }),
                            )
                            .child(
                                div()
                                    .id(("graph-input-field", index))
                                    .w_full()
                                    .px_2()
                                    .py_2()
                                    .rounded_md()
                                    .bg(cx.theme().colors().editor_background)
                                    .border_1()
                                    .border_color(if focused {
                                        cx.theme().colors().border_focused
                                    } else {
                                        cx.theme().colors().border
                                    })
                                    .on_mouse_down(gpui::MouseButton::Left, move |_, window, cx| {
                                        focus_handle.focus(window, cx)
                                    })
                                    .child(editor.clone()),
                            )
                    }),
            )
            .when_some(self.error.clone(), |this, error| {
                this.child(Label::new(error).color(Color::Error).size(LabelSize::Small))
            })
            .child(
                h_flex()
                    .w_full()
                    .pt_3()
                    .border_t_1()
                    .border_color(cx.theme().colors().border_variant)
                    .justify_between()
                    .child(
                        Label::new("Review before applying")
                            .size(LabelSize::XSmall)
                            .color(Color::Muted),
                    )
                    .child(
                        h_flex()
                            .gap_2()
                            .child(
                                Button::new("cancel-graph-input", "Cancel")
                                    .on_click(cx.listener(|_, _, _, cx| cx.emit(DismissEvent))),
                            )
                            .child(
                                Button::new("submit-graph-input", "Review…")
                                    .style(ButtonStyle::Tinted(ui::TintColor::Accent))
                                    .on_click(
                                        cx.listener(|this, _, window, cx| this.submit(window, cx)),
                                    ),
                            ),
                    ),
            )
    }
}

fn entry(
    menu: ContextMenu,
    label: &'static str,
    description: String,
    operation: GraphOperation,
    repository: Entity<Repository>,
    workspace: WeakEntity<Workspace>,
) -> ContextMenu {
    menu.entry(label, None, move |window, cx| {
        run(
            repository.clone(),
            workspace.clone(),
            description.clone(),
            operation.clone(),
            window,
            cx,
        )
    })
}

pub(crate) fn commit_actions(
    mut menu: ContextMenu,
    sha: Oid,
    merge_message: Option<String>,
    repository: Entity<Repository>,
    workspace: WeakEntity<Workspace>,
) -> ContextMenu {
    menu = menu.entry("Compare with Working Tree", None, {
        let repository = repository.clone();
        let workspace = workspace.clone();
        move |window, cx| {
            crate::commit_view::CommitView::open_comparison(
                sha,
                None,
                repository.clone(),
                workspace.clone(),
                None,
                window,
                cx,
            )
        }
    });
    let short = sha.display_short();
    menu = entry(
        menu,
        "Checkout Commit…",
        format!("Check out {short} with detached HEAD?"),
        GraphOperation::Checkout { commit: sha },
        repository.clone(),
        workspace.clone(),
    );
    menu = menu.entry("Create Branch Here…", None, {
        let repository = repository.clone();
        let workspace = workspace.clone();
        move |window, cx| {
            let values = prompt_with_optional(
                "Create Branch",
                vec![("Branch name", String::new())],
                &[],
                Some(format!(
                    "Create a branch at commit {} in {}. You will remain on your current branch.",
                    sha.display_short(),
                    repository.read(cx).display_name()
                )),
                workspace.clone(),
                window,
                cx,
            );
            let repository = repository.clone();
            let workspace = workspace.clone();
            window
                .spawn(cx, async move |cx| {
                    let Some(values) = values.await else { return };
                    let Some(name) = values.first().filter(|name| !name.is_empty()).cloned() else {
                        return;
                    };
                    cx.update(|window, cx| {
                        run(
                            repository,
                            workspace,
                            format!("Create branch {name} at {}?", sha.display_short()),
                            GraphOperation::CreateBranch {
                                name,
                                commit: sha,
                                checkout: false,
                            },
                            window,
                            cx,
                        )
                    })
                    .log_err();
                })
                .detach();
        }
    });
    menu = menu.entry("Add Tag…", None, {
        let repository = repository.clone();
        let workspace = workspace.clone();
        move |window, cx| {
            let values = prompt_with_optional(
                "Add Tag",
                vec![
                    ("Tag name", String::new()),
                    ("Annotation", String::new()),
                ],
                &[1],
                Some(format!("Tag commit {} in {}. Add an annotation, or leave it empty for a lightweight tag.", sha.display_short(), repository.read(cx).display_name())),
                workspace.clone(),
                window,
                cx,
            );
            let repository = repository.clone();
            let workspace = workspace.clone();
            window
                .spawn(cx, async move |cx| {
                    let Some(values) = values.await else { return };
                    let Some(name) = values.first().filter(|name| !name.is_empty()).cloned() else {
                        return;
                    };
                    let message = values.get(1).filter(|value| !value.is_empty()).cloned();
                    cx.update(|window, cx| {
                        run(
                            repository,
                            workspace,
                            format!("Create tag {name} at {}?", sha.display_short()),
                            GraphOperation::AddTag {
                                name,
                                commit: sha,
                                message,
                            },
                            window,
                            cx,
                        )
                    })
                    .log_err();
                })
                .detach();
        }
    });
    for (title, revert) in [("Cherry Pick…", false), ("Revert Commit…", true)] {
        let repository = repository.clone();
        let workspace = workspace.clone();
        menu = menu.entry(title, None, move |window, cx| {
            let values = prompt_with_optional(
                title,
                vec![(
                    "Mainline parent",
                    String::new(),
                )],
                &[0],
                Some(format!("Apply commit {} to the current branch. Leave the parent empty for a normal commit.", sha.display_short())),
                workspace.clone(),
                window,
                cx,
            );
            let repository = repository.clone();
            let workspace = workspace.clone();
            window
                .spawn(cx, async move |cx| {
                    let Some(values) = values.await else { return };
                    let mainline = match values
                        .first()
                        .map(|value| value.trim())
                        .filter(|value| !value.is_empty())
                    {
                        Some(value) => match value.parse::<u32>() {
                            Ok(parent) if parent > 0 => Some(parent),
                            _ => {
                                workspace.update(cx, |workspace, cx| {
                                    show_message(workspace, "Mainline parent must be a positive integer, or leave it empty for a non-merge commit.", cx);
                                }).log_err();
                                return;
                            }
                        },
                        None => None,
                    };
                    let operation = if revert {
                        GraphOperation::Revert {
                            commit: sha,
                            mainline,
                            no_commit: false,
                        }
                    } else {
                        GraphOperation::CherryPick {
                            commit: sha,
                            mainline,
                            no_commit: false,
                        }
                    };
                    cx.update(|window, cx| {
                        run(
                            repository,
                            workspace,
                            format!(
                                "{} {sha} on the current branch?",
                                if revert { "Revert" } else { "Cherry-pick" }
                            ),
                            operation,
                            window,
                            cx,
                        )
                    })
                    .log_err();
                })
                .detach();
        });
    }
    menu = menu.submenu("Merge into Current Branch", {
        let repository = repository.clone();
        let workspace = workspace.clone();
        move |mut menu, _, _| {
            for (label, squash, no_fast_forward) in [
                ("Merge…", false, false),
                ("Create Merge Commit…", false, true),
                ("Squash without Committing…", true, false),
            ] {
                menu = entry(
                    menu,
                    label,
                    merge_message.as_ref().map_or_else(
                        || format!("Merge {sha} into the current branch?"),
                        |message| {
                            format!(
                                "{message} at {} into the current branch?",
                                sha.display_short()
                            )
                        },
                    ),
                    GraphOperation::Merge {
                        commit: sha,
                        message: merge_message.clone(),
                        squash,
                        no_fast_forward,
                    },
                    repository.clone(),
                    workspace.clone(),
                );
            }
            menu
        }
    });
    menu.submenu("Reset Current Branch", move |mut menu, _, _| {
        for (label, mode, consequence) in [
            ("Soft…", GraphResetMode::Soft, "Keep changes staged."),
            ("Mixed…", GraphResetMode::Mixed, "Keep changes unstaged."),
            ("Hard…", GraphResetMode::Hard, "Discard tracked working-tree and staged changes. Commits after the target leave this branch."),
        ] {
            menu = entry(menu, label, format!("Reset the current branch to {sha}? {consequence}"), GraphOperation::Reset { commit: sha, mode }, repository.clone(), workspace.clone());
        }
        menu
    })
}

pub(crate) fn recovery_actions(
    mut menu: ContextMenu,
    repository: Entity<Repository>,
    workspace: WeakEntity<Workspace>,
) -> ContextMenu {
    for (title, operation) in [
        ("Cherry Pick", GraphSequencer::CherryPick),
        ("Revert", GraphSequencer::Revert),
        ("Merge", GraphSequencer::Merge),
    ] {
        let repository = repository.clone();
        let workspace = workspace.clone();
        menu = menu.submenu(title, move |menu, _, _| {
            let menu = entry(
                menu,
                "Continue…",
                format!("Continue the {title} operation using staged resolutions?"),
                GraphOperation::Continue { operation },
                repository.clone(),
                workspace.clone(),
            );
            entry(
                menu,
                "Abort…",
                format!("Abort the {title} operation and discard its conflict resolutions?"),
                GraphOperation::Abort { operation },
                repository.clone(),
                workspace.clone(),
            )
        });
    }
    menu
}

pub(crate) fn ref_actions(
    mut menu: ContextMenu,
    reference: Option<&str>,
    tags: &[gpui::SharedString],
    sha: Oid,
    repository: Entity<Repository>,
    workspace: WeakEntity<Workspace>,
    cx: &App,
) -> ContextMenu {
    let branch = reference.and_then(|reference| {
        let reference = reference.strip_prefix("HEAD -> ").unwrap_or(reference);
        repository
            .read(cx)
            .branch_list
            .iter()
            .find(|branch| branch.name() == reference || branch.ref_name == reference)
            .cloned()
    });
    if let Some(branch) = branch {
        let name = branch.name().to_string();
        if !branch.is_remote() {
            menu = entry(
                menu.separator(),
                "Checkout Branch…",
                format!("Check out branch {name}?"),
                GraphOperation::CheckoutBranch { name: name.clone() },
                repository.clone(),
                workspace.clone(),
            );
            menu = menu.entry("Rename Branch…", None, {
                let repository = repository.clone();
                let workspace = workspace.clone();
                let name = name.clone();
                move |window, cx| {
                    let values = prompt(
                        "Rename Branch",
                        vec![("New branch name", name.clone())],
                        workspace.clone(),
                        window,
                        cx,
                    );
                    let repository = repository.clone();
                    let workspace = workspace.clone();
                    let name = name.clone();
                    window
                        .spawn(cx, async move |cx| {
                            let Some(values) = values.await else { return };
                            let Some(new_name) =
                                values.first().filter(|value| !value.is_empty()).cloned()
                            else {
                                return;
                            };
                            cx.update(|window, cx| {
                                run(
                                    repository,
                                    workspace,
                                    format!("Rename branch {name} to {new_name}?"),
                                    GraphOperation::RenameBranch {
                                        old_name: name,
                                        new_name,
                                    },
                                    window,
                                    cx,
                                )
                            })
                            .log_err();
                        })
                        .detach();
                }
            });
            for (label, force) in [("Delete Branch…", false), ("Force Delete Branch…", true)] {
                menu = entry(
                    menu,
                    label,
                    format!(
                        "Delete branch {name}? {}",
                        if force {
                            "This also deletes the branch when it has unmerged commits."
                        } else {
                            "Git will refuse if it has unmerged commits."
                        }
                    ),
                    GraphOperation::DeleteBranch {
                        name: name.clone(),
                        force,
                    },
                    repository.clone(),
                    workspace.clone(),
                );
            }
            menu = remote_prompt_entry(
                menu,
                "Push Branch…",
                format!("refs/heads/{name}:refs/heads/{name}"),
                false,
                repository.clone(),
                workspace.clone(),
            );
            menu = remote_prompt_entry(
                menu,
                "Force Push Branch with Lease…",
                format!("refs/heads/{name}:refs/heads/{name}"),
                true,
                repository.clone(),
                workspace.clone(),
            );
        } else if let Some(remote) = branch.remote_name() {
            menu = entry(
                menu,
                "Checkout Tracking Branch…",
                format!("Check out a local branch tracking {name}?"),
                GraphOperation::CheckoutBranch { name: name.clone() },
                repository.clone(),
                workspace.clone(),
            );
            let remote = remote.to_string();
            let remote_branch = name
                .strip_prefix(&format!("{remote}/"))
                .unwrap_or(&name)
                .to_string();
            menu = entry(
                menu.separator(),
                "Fetch Remote…",
                format!("Fetch {remote}?"),
                GraphOperation::Fetch {
                    remote: remote.clone(),
                    prune: false,
                },
                repository.clone(),
                workspace.clone(),
            );
            menu = entry(
                menu,
                "Pull into Current Branch…",
                format!("Pull {remote}/{remote_branch} into the current branch?"),
                GraphOperation::Pull {
                    remote: remote.clone(),
                    branch: remote_branch.clone(),
                    rebase: false,
                },
                repository.clone(),
                workspace.clone(),
            );
            menu = entry(
                menu,
                "Delete Remote Branch…",
                format!(
                    "Delete branch {remote_branch} from remote {remote}? This changes the shared remote repository."
                ),
                GraphOperation::Push {
                    remote,
                    refspec: format!(":refs/heads/{remote_branch}"),
                    force_with_lease: false,
                },
                repository.clone(),
                workspace.clone(),
            );
        }
    }
    for tag in tags {
        let tag = tag.to_string();
        let repository = repository.clone();
        let workspace = workspace.clone();
        menu = menu.submenu(format!("Tag: {tag}"), move |menu, _, _| {
            let menu = entry(
                menu,
                "Delete Local Tag…",
                format!("Delete local tag {tag}?"),
                GraphOperation::DeleteTag { name: tag.clone() },
                repository.clone(),
                workspace.clone(),
            );
            remote_prompt_entry(
                menu,
                "Push Tag…",
                format!("refs/tags/{tag}:refs/tags/{tag}"),
                false,
                repository.clone(),
                workspace.clone(),
            )
        });
    }
    if let Some(stash) = repository
        .read(cx)
        .cached_stash()
        .entries
        .iter()
        .find(|stash| stash.oid == sha)
        .cloned()
    {
        menu = menu.separator().header(format!("Stash {}", stash.index));
        for (label, pop, restore_index) in [
            ("Apply Stash…", false, false),
            ("Apply Stash and Restore Index…", false, true),
            ("Pop Stash…", true, false),
        ] {
            menu = entry(
                menu,
                label,
                format!(
                    "{} stash {}?",
                    if pop { "Pop" } else { "Apply" },
                    stash.index
                ),
                GraphOperation::ApplyStash {
                    expected_oid: stash.oid,
                    index: stash.index,
                    pop,
                    restore_index,
                },
                repository.clone(),
                workspace.clone(),
            );
        }
        menu = entry(
            menu,
            "Drop Stash…",
            format!("Permanently drop stash {}?", stash.index),
            GraphOperation::DropStash {
                index: stash.index,
                expected_oid: stash.oid,
            },
            repository.clone(),
            workspace.clone(),
        );
        menu = menu.entry("Create Branch from Stash…", None, move |window, cx| {
            let values = prompt_with_optional(
                "Create Branch from Stash",
                vec![("Branch name", String::new())],
                &[],
                Some(format!("Create and switch to a branch from stash {} ({}), then restore its saved changes.", stash.index, stash.oid.display_short())),
                workspace.clone(),
                window,
                cx,
            );
            let repository = repository.clone();
            let workspace = workspace.clone();
            window
                .spawn(cx, async move |cx| {
                    let Some(values) = values.await else { return };
                    let Some(name) = values.first().filter(|name| !name.is_empty()).cloned() else {
                        return;
                    };
                    cx.update(|window, cx| {
                        run(
                            repository,
                            workspace,
                            format!("Create and check out {name} from stash {}?", stash.index),
                            GraphOperation::BranchFromStash {
                                expected_oid: stash.oid,
                                name,
                                index: stash.index,
                            },
                            window,
                            cx,
                        )
                    })
                    .log_err();
                })
                .detach();
        });
    }
    menu
}

fn remote_prompt_entry(
    menu: ContextMenu,
    label: &'static str,
    refspec: String,
    force_with_lease: bool,
    repository: Entity<Repository>,
    workspace: WeakEntity<Workspace>,
) -> ContextMenu {
    menu.entry(label, None, move |window, cx| {
        let values = prompt(
            label,
            vec![("Remote", "origin".into())],
            workspace.clone(),
            window,
            cx,
        );
        let repository = repository.clone();
        let workspace = workspace.clone();
        let refspec = refspec.clone();
        window
            .spawn(cx, async move |cx| {
                let Some(values) = values.await else { return };
                let Some(remote) = values.first().filter(|remote| !remote.is_empty()).cloned()
                else {
                    return;
                };
                cx.update(|window, cx| {
                    run(
                        repository,
                        workspace,
                        format!(
                            "Push {refspec} to {remote}?{}",
                            if force_with_lease {
                                " This may rewrite remote history; Git will check its lease."
                            } else {
                                ""
                            }
                        ),
                        GraphOperation::Push {
                            remote,
                            refspec,
                            force_with_lease,
                        },
                        window,
                        cx,
                    )
                })
                .log_err();
            })
            .detach();
    })
}

pub(crate) fn repository_actions(
    mut menu: ContextMenu,
    repository: Entity<Repository>,
    workspace: WeakEntity<Workspace>,
) -> ContextMenu {
    for (label, prune) in [("Fetch Remote…", false), ("Fetch and Prune…", true)] {
        let repository = repository.clone();
        let workspace = workspace.clone();
        menu = menu.entry(label, None, move |window, cx| {
            let values = prompt(
                label,
                vec![("Remote", "origin".into())],
                workspace.clone(),
                window,
                cx,
            );
            let repository = repository.clone();
            let workspace = workspace.clone();
            window
                .spawn(cx, async move |cx| {
                    let Some(values) = values.await else { return };
                    let Some(remote) = values.first().filter(|remote| !remote.is_empty()).cloned()
                    else {
                        return;
                    };
                    cx.update(|window, cx| {
                        run(
                            repository,
                            workspace,
                            format!(
                                "Fetch {remote}{}?",
                                if prune {
                                    " and prune stale remote-tracking refs"
                                } else {
                                    ""
                                }
                            ),
                            GraphOperation::Fetch { remote, prune },
                            window,
                            cx,
                        )
                    })
                    .log_err();
                })
                .detach();
        });
    }
    for (label, mode) in [
        ("Add Remote…", 0),
        ("Change Remote URL…", 1),
        ("Remove Remote…", 2),
    ] {
        let repository = repository.clone();
        let workspace = workspace.clone();
        menu = menu.entry(label, None, move |window, cx| {
            let mut fields = vec![("Remote name", "origin".into())];
            if mode != 2 {
                fields.push(("Remote URL", String::new()));
            }
            let values = prompt(label, fields, workspace.clone(), window, cx);
            let repository = repository.clone();
            let workspace = workspace.clone();
            window
                .spawn(cx, async move |cx| {
                    let Some(values) = values.await else { return };
                    let Some(name) = values.first().filter(|name| !name.is_empty()).cloned() else {
                        return;
                    };
                    let operation = match mode {
                        0 => GraphOperation::AddRemote {
                            name: name.clone(),
                            url: values.get(1).cloned().unwrap_or_default(),
                        },
                        1 => GraphOperation::SetRemoteUrl {
                            name: name.clone(),
                            url: values.get(1).cloned().unwrap_or_default(),
                        },
                        _ => GraphOperation::RemoveRemote { name: name.clone() },
                    };
                    cx.update(|window, cx| {
                        run(
                            repository,
                            workspace,
                            format!("{label} Remote: {name}"),
                            operation,
                            window,
                            cx,
                        )
                    })
                    .log_err();
                })
                .detach();
        });
    }
    menu = stash_actions(menu.separator(), repository.clone(), workspace.clone());
    entry(menu, "Clean Untracked Files…", "Permanently delete untracked files and folders? Ignored files are kept. This cannot be undone with Git.".into(), GraphOperation::Clean, repository, workspace)
}

pub(crate) fn stash_actions(
    mut menu: ContextMenu,
    repository: Entity<Repository>,
    workspace: WeakEntity<Workspace>,
) -> ContextMenu {
    for (label, include_untracked) in [
        ("Stash Tracked Changes…", false),
        ("Stash including Untracked Files…", true),
    ] {
        let repository = repository.clone();
        let workspace = workspace.clone();
        menu = menu.entry(label, None, move |window, cx| {
            let values = prompt("Stash Changes", vec![("Stash message", "Git Graph stash".into())], workspace.clone(), window, cx);
            let repository = repository.clone(); let workspace = workspace.clone();
            window.spawn(cx, async move |cx| {
                let Some(values) = values.await else { return };
                let message = values.first().cloned().unwrap_or_default();
                cx.update(|window, cx| run(repository, workspace, "Stash current changes? The working tree will be cleaned for the stashed files.".into(), GraphOperation::Stash { message, include_untracked }, window, cx)).log_err();
            }).detach();
        });
    }
    menu
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::TestAppContext;
    use settings::SettingsStore;

    #[gpui::test]
    async fn input_dialog_validates_before_dismissal(cx: &mut TestAppContext) {
        cx.update(|cx| {
            let settings = SettingsStore::test(cx);
            cx.set_global(settings);
            theme_settings::init(theme::LoadThemes::JustBase, cx);
            language_model::init(cx);
            editor::init(cx);
            crate::init(cx);
        });
        let fs = fs::FakeFs::new(cx.executor());
        fs.insert_tree(
            std::path::Path::new("/project"),
            serde_json::json!({".git": {}}),
        )
        .await;
        let project = project::Project::test(fs, [std::path::Path::new("/project")], cx).await;
        let (multi, cx) = cx.add_window_view(|window, cx| {
            workspace::MultiWorkspace::test_new(project.clone(), window, cx)
        });
        let workspace = multi.read_with(&*cx, |multi, _| multi.workspace().clone());
        let result = cx.update(|window, cx| {
            prompt(
                "Create Branch",
                vec![("Branch name", String::new())],
                workspace.downgrade(),
                window,
                cx,
            )
        });
        cx.run_until_parked();
        let dialog = workspace.read_with(cx, |workspace, cx| {
            workspace.active_modal::<InputDialog>(cx).unwrap()
        });
        dialog.update_in(cx, |dialog, window, cx| {
            dialog.submit(window, cx);
            assert!(dialog.error.is_some());
            assert!(dialog.sender.is_some());
            dialog.fields[0].1.update(cx, |editor, cx| {
                editor.set_text("feature/polished-ui", window, cx)
            });
        });
        cx.run_until_parked();
        dialog.update_in(cx, |dialog, window, cx| {
            assert!(dialog.error.is_none());
            dialog.submit(window, cx);
        });
        cx.run_until_parked();
        assert_eq!(result.await, Some(vec!["feature/polished-ui".to_string()]));
        assert!(workspace.read_with(cx, |workspace, cx| {
            workspace.active_modal::<InputDialog>(cx).is_none()
        }));
    }

    #[test]
    fn validates_ref_names_and_optional_merge_parent() {
        for name in ["feature/new-ui", "release/v1.2", "fix-123"] {
            assert!(validate_field("Branch name", name, true).is_none());
        }
        for name in [
            "", "bad name", "a..b", "a//b", ".hidden", "a.lock", "a\\b", "a@{b", "-flag",
        ] {
            assert!(
                validate_field("Branch name", name, true).is_some(),
                "{name}"
            );
        }
        assert!(validate_field("Mainline parent", "", false).is_none());
        assert!(validate_field("Mainline parent", "1", false).is_none());
        assert!(validate_field("Mainline parent", "0", false).is_some());
        assert!(validate_field("Mainline parent", "one", false).is_some());
    }
}
