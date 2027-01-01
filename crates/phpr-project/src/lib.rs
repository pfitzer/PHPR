//! Project model, virtual file system, file watching and ignore rules. UI-independent.
//!
//! File contents are read and written with [`read_file`] and [`write_file`] (encoding detection,
//! byte order marks, atomic saves).
//!
//! A [`Project`] is a root directory with a lazily loaded tree: a directory is listed when it is
//! expanded for the first time. `.gitignore` rules mark entries as ignored (the view dims them),
//! and a [`ProjectWatcher`] reports changes of the directories the tree shows.

mod composer;
mod databases;
mod delete;
mod docker;
mod docker_run;
mod error;
mod executables;
mod file;
mod ignore_rules;
mod index;
mod interpreter;
mod local_watch;
mod location;
mod matcher;
mod move_file;
mod new_file;
mod quality;
mod run;
mod search;
pub mod testing;
mod tree;
mod vfs;
pub mod watch_helper;
mod watcher;
mod wsl_distros;
mod wsl_install;
pub mod wsl_shell;
mod wsl_watch;

/// Name of this crate, used in diagnostics and log targets.
pub const CRATE_NAME: &str = env!("CARGO_PKG_NAME");

pub use composer::{
    ComposerCommand, ComposerError, ComposerLaunch, ComposerManifest, ComposerProgram,
    PackageState, composer_root, installed_packages, launch as composer_launch,
    launch_with as composer_launch_with, package_state,
};
pub use databases::{
    DatabaseCandidate, DatabaseKind, Detection, candidates_from_compose, candidates_from_env,
    candidates_from_inspect, detect_databases, detect_databases_with,
};
pub use delete::{DeleteError, Disposal, delete};
pub use docker::{ASK_LIMIT, Container, Docker, DockerError, MountCheck, RemoteEntry};
pub use docker_run::{DockerKind, DockerTarget, Lifecycle, PathMap, host_path};
pub use error::ProjectError;
pub use executables::{Chosen, ExecutablePaths, Source, project_key};
pub use file::{FileEncoding, FileError, FileStamp, LoadedFile, decode, read_file, write_file};
pub use ignore_rules::IgnoreRules;
pub use index::{FileIndex, Hit, IndexedFile};
pub use interpreter::{
    DETECT_LIMIT, InterpreterError, PhpInfo, PhpInterpreter, PhpOutput, PhpPaths, windows_paths_in,
};
pub use location::{Location, WslPath};
pub use matcher::{Match, Pattern};
pub use move_file::{
    MoveError, Transfer, check_name, free_name, move_into, moved_path, rename, transfer,
};
pub use new_file::{CreateError, Template, create, namespace_of};
pub use quality::{
    FileFindings, Finding, FindingSeverity, PhpCsFixerOptions, PhpCsOptions, PhpStanOptions,
    QualityError, QualityTool, RUN_LIMIT, Target, ToolReport, csfixer_arguments, find_program,
    fix_file, parse_csfixer, parse_phpcs, parse_phpstan, phpcs_arguments, phpstan_arguments,
    run_csfixer, run_phpcs, run_phpstan,
};
pub use run::{OutputStream, RunEvent, RunningProcess, split_arguments, xdebug_options};
pub use search::{
    CompiledQuery, FileMatches, LineMatch, MAX_MATCHES, SearchError, SearchEvent, SearchFile,
    SearchHandle, SearchQuery, replace_in_file, start_search,
};
pub use tree::{Project, Row, SortBy, Sorting};
pub use vfs::{DirEntry, EntryKind, OsFs, Vfs};
pub use watcher::ProjectWatcher;
pub use wsl_distros::{
    distribution_home, distribution_root, list_folders, parent_folder, parse_distributions,
    running_distributions,
};
pub use wsl_install::{
    Bundle, InstallError, Program, install as install_in_wsl,
    install_bundle as install_bundle_in_wsl,
};
pub use wsl_watch::HELPER_BINARY_NAME;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn crate_name_matches_package() {
        assert_eq!(CRATE_NAME, "phpr-project");
    }
}
