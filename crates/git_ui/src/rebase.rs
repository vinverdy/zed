use git::{
    Oid,
    repository::{RebaseAction, RebaseStep, RebaseStepAction},
};
use gpui::{
    App, Context, DismissEvent, Entity, EventEmitter, FocusHandle, Focusable, PromptLevel, Render,
    SharedString, WeakEntity, Window,
};
use project::git_store::Repository;
use ui::{ContextMenu, PopoverMenu, prelude::*};
use util::ResultExt;
use workspace::{ModalView, Workspace};

pub(crate) fn run(
    repository: Entity<Repository>,
    workspace: WeakEntity<Workspace>,
    action: RebaseAction,
    window: &mut Window,
    cx: &mut App,
) {
    let message = match &action {
        RebaseAction::Onto { upstream, expected_branch, .. } => format!(
            "Rebase {expected_branch} onto {}? This rewrites its commits. Commit or stash changes first.",
            upstream.display_short()
        ),
        RebaseAction::Interactive { expected_branch, steps, .. } => format!("Apply this interactive rebase plan to {expected_branch}? {} commits are in the plan. This rewrites history.", steps.len()),
        RebaseAction::Continue => "Continue the rebase using the staged conflict resolutions?".into(),
        RebaseAction::Skip => "Skip the conflicting commit? Its changes will be omitted from the rebased branch.".into(),
        RebaseAction::Abort => "Abort the rebase and return to the original branch state? Conflict resolutions will be discarded.".into(),
    };
    let action_label = match &action {
        RebaseAction::Continue => "Continue Rebase",
        RebaseAction::Skip => "Skip Commit",
        RebaseAction::Abort => "Abort Rebase",
        _ => "Rebase",
    };
    let confirmation = window.prompt(
        PromptLevel::Warning,
        &format!("{action_label}?"),
        Some(&message),
        &["Cancel", action_label],
        cx,
    );
    window.spawn(cx, async move |cx| {
        if confirmation.await != Ok(1) {
            return;
        }
        let result = repository.update(cx, |repository, cx| repository.rebase(action, cx))
            .await;
        let output = match result {
            Ok(Ok(_)) => return,
            Ok(Err(error)) => format!("{error:#}\n\nIf the rebase stopped on conflicts, open Uncommitted changes, resolve and stage the files, then use Continue Rebase. Skip Commit omits the current commit; Abort Rebase restores the original branch."),
            Err(error) => format!("Rebase job cancelled: {error}"),
        };
        workspace.update(cx, |workspace, cx| {
            crate::graph_actions::show_message(workspace, &output, cx);
        }).log_err();
    }).detach();
}

pub(crate) fn open_interactive(
    repository: Entity<Repository>,
    workspace: WeakEntity<Workspace>,
    upstream: Oid,
    drop_commit: Option<Oid>,
    window: &mut Window,
    cx: &mut App,
) {
    let snapshot = repository.read(cx);
    let Some(expected_head) = snapshot
        .head_commit
        .as_ref()
        .and_then(|commit| commit.sha.parse().ok())
    else {
        return;
    };
    let Some(expected_branch) = snapshot
        .branch
        .as_ref()
        .map(|branch| branch.ref_name.clone())
    else {
        return;
    };
    let commits = repository.update(cx, |repository, _| repository.rebase_commits(upstream));
    window
        .spawn(cx, async move |cx| {
            let result = match commits.await {
                Ok(result) => result,
                Err(error) => Err(error.into()),
            };
            workspace
                .update_in(cx, |workspace_view, window, cx| match result {
                    Ok(mut steps) if !steps.is_empty() => {
                        if let Some(sha) = drop_commit {
                            let Some(step) = steps.iter_mut().find(|step| step.sha == sha) else {
                                crate::graph_actions::show_message(workspace_view, "The selected commit is not in the current branch's rebase range.", cx);
                                return;
                            };
                            step.action = RebaseStepAction::Drop;
                        }
                        workspace_view.toggle_modal(window, cx, |_, cx| RebasePlan {
                            focus_handle: cx.focus_handle(),
                            repository,
                            workspace: workspace.clone(),
                            upstream,
                            expected_head,
                            expected_branch,
                            steps,
                        })
                    }
                    Ok(_) => crate::graph_actions::show_message(
                        workspace_view,
                        "There are no commits to replay onto this target.",
                        cx,
                    ),
                    Err(error) => crate::graph_actions::show_message(
                        workspace_view,
                        &format!("{error:#}"),
                        cx,
                    ),
                })
                .log_err();
        })
        .detach();
}

struct RebasePlan {
    focus_handle: FocusHandle,
    repository: Entity<Repository>,
    workspace: WeakEntity<Workspace>,
    upstream: Oid,
    expected_head: Oid,
    expected_branch: SharedString,
    steps: Vec<RebaseStep>,
}

impl ModalView for RebasePlan {}
impl EventEmitter<DismissEvent> for RebasePlan {}
impl Focusable for RebasePlan {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl Render for RebasePlan {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let weak = cx.weak_entity();
        let length = self.steps.len();
        v_flex().elevation_3(cx).w(rems(54.)).p_4().gap_3()
            .track_focus(&self.focus_handle)
            .on_action(cx.listener(|_, _: &menu::Cancel, _, cx| cx.emit(DismissEvent)))
            .child(Headline::new("Interactive Rebase").size(HeadlineSize::Small))
            .child(Label::new(format!("Branch: {}  ·  Target: {}  ·  {} commits", self.expected_branch.strip_prefix("refs/heads/").unwrap_or(&self.expected_branch), self.upstream.display_short(), length)).color(Color::Muted))
            .child(Label::new("Commits run from top to bottom. Squash and fixup combine with the preceding commit.").size(LabelSize::Small))
            .child(v_flex().id("rebase-plan-steps").p_2().rounded_md().border_1().border_color(cx.theme().colors().border_variant).bg(cx.theme().colors().editor_background).max_h(rems(24.)).overflow_y_scroll()
                .children(self.steps.iter().enumerate().map(|(index, step)| {
                    let weak = weak.clone();
                    h_flex().gap_2().py_1()
                        .child(PopoverMenu::new(("rebase-step-action", index))
                            .trigger(Button::new(("rebase-step-trigger", index), step.action.name()))
                            .menu(move |window, cx| {
                                let weak = weak.clone();
                                Some(ContextMenu::build(window, cx, move |menu, _, _| {
                                    let mut menu = menu;
                                    for action in [RebaseStepAction::Pick, RebaseStepAction::Squash, RebaseStepAction::Fixup, RebaseStepAction::Edit, RebaseStepAction::Drop] {
                                        let weak = weak.clone();
                                        let label = match action {
                                            RebaseStepAction::Pick => "Pick — keep this commit",
                                            RebaseStepAction::Squash => "Squash — combine changes and messages",
                                            RebaseStepAction::Fixup => "Fixup — combine changes, discard message",
                                            RebaseStepAction::Edit => "Edit — pause to amend this commit",
                                            RebaseStepAction::Drop => "Drop — remove this commit",
                                        };
                                        menu = menu.entry(label, None, move |_, cx| {
                                            weak.update(cx, |this, cx| {
                                                if let Some(step) = this.steps.get_mut(index) { step.action = action; }
                                                cx.notify();
                                            }).log_err();
                                        });
                                    }
                                    menu
                                }))
                            }))
                        .child(Label::new(step.sha.display_short()).color(Color::Muted))
                        .child(div().flex_1().min_w_0().child(Label::new(step.subject.clone()).truncate()))
                        .child(Button::new(("rebase-move-up", index), "↑").tooltip(ui::Tooltip::text("Move commit earlier")).disabled(index == 0)
                            .on_click(cx.listener(move |this, _, _, cx| {
                                if index > 0 && index < this.steps.len() { this.steps.swap(index, index - 1); cx.notify(); }
                            })))
                        .child(Button::new(("rebase-move-down", index), "↓").tooltip(ui::Tooltip::text("Move commit later")).disabled(index + 1 == length)
                            .on_click(cx.listener(move |this, _, _, cx| {
                                if index + 1 < this.steps.len() { this.steps.swap(index, index + 1); cx.notify(); }
                            })))
                })))
            .child(Label::new("Edit pauses so you can amend a commit, then continue from the graph’s Rebase menu.").size(LabelSize::Small))
            .child(h_flex().justify_end().gap_2()
                .child(Button::new("cancel-rebase-plan", "Cancel").on_click(cx.listener(|_, _, _, cx| cx.emit(DismissEvent))))
                .child(Button::new("apply-rebase-plan", "Review Rebase…").style(ButtonStyle::Tinted(ui::TintColor::Accent)).on_click(cx.listener(|this, _, window, cx| {
                    run(this.repository.clone(), this.workspace.clone(), RebaseAction::Interactive {
                        upstream: this.upstream, expected_head: this.expected_head,
                        expected_branch: this.expected_branch.clone(), steps: this.steps.clone(),
                    }, window, cx);
                    cx.emit(DismissEvent);
                }))))
    }
}
