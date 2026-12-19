//! The bar above `composer.json` that offers `Install` and `Update` when the packages of the
//! project do not match its files (`docs/parity/composer.md`). The files are looked at off the UI
//! thread, a few seconds apart, while a `composer.json` is the file in the editor.

use std::path::{Path, PathBuf};
use std::time::Duration;

use gpui_kit::gpui::{
    AnyElement, AppContext as _, ClickEvent, Context, InteractiveElement, IntoElement,
    ParentElement, SharedString, StatefulInteractiveElement, Styled, div, px,
};
use phpr_project::{ComposerCommand, ComposerManifest, PackageState, package_state, project_key};

use super::{MainWindow, color};

/// How often the files are looked at.
const POLL: Duration = Duration::from_secs(2);

/// What the bar knows.
#[derive(Debug, Default)]
pub(super) struct ComposerBar {
    /// The `composer.json` that is shown and how its packages stand; none if they are fine.
    shown: Option<(PathBuf, PackageState)>,
    /// The state that was dismissed: the bar stays away until the state changes.
    dismissed: Option<(PathBuf, PackageState)>,
}

impl ComposerBar {
    /// The state to say something about, unless it was dismissed.
    fn visible(&self, path: &Path) -> Option<PackageState> {
        let (shown, state) = self.shown.as_ref()?;
        (shown == path && self.dismissed.as_ref() != self.shown.as_ref()).then_some(*state)
    }
}

/// The message of the bar.
pub(super) fn message(state: PackageState) -> &'static str {
    match state {
        PackageState::NotInstalled => "Composer dependencies are not installed",
        PackageState::LockChanged => "composer.lock is newer than the installed packages",
        PackageState::ManifestChanged => "composer.json is newer than composer.lock",
        PackageState::UpToDate => "",
    }
}

/// How the packages of the project of `composer_json` stand; `None` if they are fine or the file
/// cannot be used.
fn check(composer_json: &Path, notify_vendor: bool) -> Option<PackageState> {
    let root = composer_json.parent()?;
    let manifest = ComposerManifest::read(root).ok()??;
    package_state(root, &manifest).filter(|state| {
        *state != PackageState::UpToDate && (notify_vendor || *state != PackageState::NotInstalled)
    })
}

impl MainWindow {
    /// Looks at the packages while a `composer.json` is open, until the window is gone.
    pub(super) fn watch_composer(&mut self, cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(POLL).await;
                let Ok(path) = this.update(cx, |this, cx| this.active_composer_json(cx)) else {
                    break;
                };
                let state = match path {
                    Some((path, notify_vendor)) => {
                        let file = path.clone();
                        cx.background_spawn(async move { check(&file, notify_vendor) })
                            .await
                            .map(|state| (path, state))
                    }
                    None => None,
                };
                if this
                    .update(cx, |this, cx| {
                        if this.composer_bar.shown != state {
                            this.composer_bar.shown = state;
                            cx.notify();
                        }
                    })
                    .is_err()
                {
                    break;
                }
            }
        })
        .detach();
    }

    /// The `composer.json` in the editor, if that is the file, and whether to notify about a
    /// missing `vendor` directory. `None` where the settings turn the bar off.
    fn active_composer_json(&self, cx: &Context<Self>) -> Option<(PathBuf, bool)> {
        let path = self.active_editor()?.read(cx).path()?.to_owned();
        if path.file_name()? != "composer.json" {
            return None;
        }
        let project = self.project_view.read(cx).project_root()?;
        let settings = self.session.composer_settings(&project_key(&project));
        settings.top_panel.then_some((path, settings.notify_vendor))
    }

    /// Hides the bar until the state of the packages changes.
    pub(super) fn dismiss_composer_bar(&mut self, cx: &mut Context<Self>) {
        self.composer_bar.dismissed = self.composer_bar.shown.clone();
        cx.notify();
    }

    /// Whether the bar has something to say for `path`.
    #[cfg(test)]
    pub(super) fn composer_bar_is_shown_for(&self, path: &Path) -> bool {
        self.composer_bar.visible(path).is_some()
    }

    /// The bar for the file `path` of a group, if it has something to say.
    pub(super) fn composer_bar_view(
        &self,
        path: Option<&Path>,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let state = self.composer_bar.visible(path?)?;
        let ui = &self.theme.ui;
        let button = |id: &'static str, label: &'static str, command: Option<ComposerCommand>| {
            div()
                .id(SharedString::from(id))
                .px(px(8.0))
                .py(px(1.0))
                .border_1()
                .border_color(color(ui.border))
                .rounded(px(3.0))
                .cursor_pointer()
                .hover(|style| style.bg(color(ui.hover_background)))
                .child(label)
                .on_click(
                    cx.listener(move |this, _: &ClickEvent, window, cx| match &command {
                        Some(command) => this.run_composer(command, window, cx),
                        None => this.dismiss_composer_bar(cx),
                    }),
                )
        };
        Some(
            div()
                .flex()
                .flex_none()
                .items_center()
                .gap(px(8.0))
                .px(px(10.0))
                .py(px(3.0))
                .bg(color(ui.tab_bar_background))
                .border_b_1()
                .border_color(color(ui.border))
                .text_color(color(ui.foreground))
                .child(message(state))
                .child(button(
                    "composer-install",
                    "Install",
                    Some(ComposerCommand::Install),
                ))
                .child(button(
                    "composer-update",
                    "Update",
                    Some(ComposerCommand::Update),
                ))
                .child(button("composer-dismiss", "Dismiss", None))
                .into_any_element(),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_dismissed_state_stays_away_until_it_changes() {
        let path = PathBuf::from("/p/composer.json");
        let mut bar = ComposerBar {
            shown: Some((path.clone(), PackageState::NotInstalled)),
            dismissed: None,
        };
        assert_eq!(bar.visible(&path), Some(PackageState::NotInstalled));
        bar.dismissed = bar.shown.clone();
        assert_eq!(bar.visible(&path), None);
        bar.shown = Some((path.clone(), PackageState::LockChanged));
        assert_eq!(bar.visible(&path), Some(PackageState::LockChanged));
        // Another file has no bar.
        assert_eq!(bar.visible(Path::new("/q/composer.json")), None);
    }

    #[test]
    fn the_bar_says_why() {
        assert!(message(PackageState::NotInstalled).contains("not installed"));
        assert!(message(PackageState::ManifestChanged).contains("composer.lock"));
    }
}
