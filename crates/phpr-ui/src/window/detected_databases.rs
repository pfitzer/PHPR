//! Data sources found in the project: the `+` of the Database tool window offers the databases of
//! the project's `.env`, its Compose file and its running containers. They are searched off the UI
//! thread; choosing one opens the Data Source dialog filled in, and nothing connects before the
//! maintainer presses `OK` (or `Test Connection`).

use gpui_kit::gpui::{AppContext as _, Context, Window};
use phpr_db::{DataSource, Kind};
use phpr_project::{DatabaseCandidate, DatabaseKind, Location};

use super::MainWindow;

/// The text of a menu entry for a found database: the name, the origin and where to reach it.
pub(super) fn detected_label(candidate: &DatabaseCandidate) -> String {
    let place = if candidate.kind == DatabaseKind::Sqlite {
        candidate.database.clone()
    } else {
        format!("{}:{}", candidate.host, candidate.port)
    };
    format!("{}  ({}, {place})", candidate.name, candidate.origin)
}

/// The data source a found database stands for.
fn data_source_of(candidate: &DatabaseCandidate) -> DataSource {
    match candidate.kind {
        DatabaseKind::Sqlite => DataSource::sqlite(&candidate.name, &candidate.database),
        DatabaseKind::MariaDb | DatabaseKind::MySql => {
            let kind = if candidate.kind == DatabaseKind::MariaDb {
                Kind::MariaDb
            } else {
                Kind::MySql
            };
            let mut source = DataSource::server(kind, &candidate.name);
            source.host.clone_from(&candidate.host);
            source.port = candidate.port;
            source.user.clone_from(&candidate.user);
            source.database.clone_from(&candidate.database);
            source
        }
    }
}

/// Whether the data source already exists: the same server and database, or the same file.
fn is_known(candidate: &DatabaseCandidate, known: &[DataSource]) -> bool {
    known.iter().any(|source| {
        if candidate.kind == DatabaseKind::Sqlite {
            source.kind == Kind::Sqlite && source.database == candidate.database
        } else {
            source.kind.is_server()
                && source.host.eq_ignore_ascii_case(&candidate.host)
                && source.port == candidate.port
                && source.database == candidate.database
        }
    })
}

impl MainWindow {
    /// The WSL distribution of the open project, if it is in one.
    pub(super) fn project_wsl_distribution(&self, cx: &gpui_kit::gpui::App) -> Option<String> {
        let root = self.project_view.read(cx).project_root()?;
        match Location::of(&root) {
            Location::Wsl(wsl) => Some(wsl.distro().to_owned()),
            Location::Local => None,
        }
    }

    /// Searches the open project for databases (`.env`, Compose file, running containers) in the
    /// background. What is found is offered by the `+` menu the next time it opens.
    pub(super) fn detect_databases(&mut self, cx: &mut Context<Self>) {
        // The tests must not ask the Docker of the machine they run on.
        if cfg!(test) {
            return;
        }
        let Some(root) = self.project_view.read(cx).project_root() else {
            return;
        };
        cx.spawn(async move |this, cx| {
            let searched = root.clone();
            let detection = cx
                .background_spawn(async move { phpr_project::detect_databases(&searched) })
                .await;
            this.update(cx, |this, cx| {
                // The project may have changed while Docker answered.
                if this.project_view.read(cx).project_root().as_deref() != Some(root.as_path()) {
                    return;
                }
                for problem in &detection.problems {
                    tracing::debug!(%problem, "databases of the project: a source was not asked");
                }
                this.detected_databases = detection.candidates;
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    /// The found databases that are not data sources yet, as many as the menu lists.
    pub(super) fn detected_entries(&self, cx: &gpui_kit::gpui::App) -> Vec<DatabaseCandidate> {
        let known = self
            .data_source_key(cx)
            .map(|key| self.session.data_sources(&key))
            .unwrap_or_default();
        self.detected_databases
            .iter()
            .filter(|candidate| !is_known(candidate, &known))
            .take(super::context_menu::DETECTED_ENTRIES)
            .cloned()
            .collect()
    }

    /// Opens the Data Source dialog with what was found. The password, if the source states one,
    /// is in the field: it is kept in the keychain only if the dialog is confirmed.
    pub(super) fn new_data_source_from(
        &mut self,
        candidate: &DatabaseCandidate,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let source = data_source_of(candidate);
        self.open_data_source_dialog_with(&source, &candidate.password, window, cx);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn candidate(kind: DatabaseKind, host: &str, port: u16, database: &str) -> DatabaseCandidate {
        DatabaseCandidate {
            origin: "container erp-db-1".to_owned(),
            name: "erp-db-1".to_owned(),
            kind,
            host: host.to_owned(),
            port,
            user: "root".to_owned(),
            password: "root".to_owned(),
            database: database.to_owned(),
        }
    }

    #[test]
    fn a_found_database_becomes_the_settings_of_a_data_source() {
        let source = data_source_of(&candidate(DatabaseKind::MariaDb, "localhost", 3307, "app"));
        assert_eq!(source.kind, Kind::MariaDb);
        assert_eq!(
            (source.host.as_str(), source.port, source.user.as_str()),
            ("localhost", 3307, "root")
        );
        assert_eq!(source.database, "app");
        let file = data_source_of(&candidate(DatabaseKind::Sqlite, "", 0, "/data/app.db"));
        assert_eq!(
            (file.kind, file.database.as_str()),
            (Kind::Sqlite, "/data/app.db")
        );
    }

    #[test]
    fn a_database_that_is_a_data_source_already_is_not_offered_again() {
        let found = candidate(DatabaseKind::MySql, "localhost", 3307, "app");
        let mut same = DataSource::server(Kind::MariaDb, "Mine");
        same.port = 3307;
        same.database = "app".to_owned();
        assert!(is_known(&found, std::slice::from_ref(&same)));
        same.port = 3308;
        assert!(!is_known(&found, std::slice::from_ref(&same)));
        assert!(!is_known(&found, &[]));
    }

    #[test]
    fn the_label_names_the_origin_and_where_it_is() {
        let label = detected_label(&candidate(DatabaseKind::MariaDb, "localhost", 3307, "app"));
        assert_eq!(label, "erp-db-1  (container erp-db-1, localhost:3307)");
    }
}
