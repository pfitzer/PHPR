//! Git integration (ADR 0004). This crate is the only place that runs git. It always uses the git
//! of the system on which the code lies, never another one, and only in trusted projects.
//!
//! Every function that runs git blocks: call them off the UI thread.

mod branches;
mod clone;
mod conflicts;
mod console;
mod git;
mod graph;
mod head;
mod history;
mod log;
mod merge_result;
mod parts;
mod push;
mod rollback;
mod stash;
mod status;
mod sync;
mod trust;
mod worktree_include;
mod worktrees;

pub use branches::{Branches, LocalBranch, Operation};
pub use clone::{CloneProblem, CloneProgress, clone_repository, repository_name, validate_clone};
pub use conflicts::{
    Choice, Conflict, Segment, Side, parse_conflicts, resolve, three_way_conflicts,
};
pub use console::{Console, ConsoleLine, LineKind};
pub use git::{CommitFile, Git, GitError, GitPaths, MINIMUM_VERSION, Repository, System, Version};
pub use graph::{GraphBuilder, GraphRow};
pub use head::{Head, read_head};
pub use history::{BlameLine, FileCommit};
pub use log::{CommitRef, LogCommit, LogFilter, RefKind};
pub use merge_result::{Anchor, MergeResult, Region, follow};
pub use parts::CommitPart;
pub use push::{CommitChange, OutgoingCommit, PushOptions, PushTarget};
pub use stash::{Stash, StashFile, Unstash};
pub use status::{Branch, Change, Entry, EntryKind, Status};
pub use sync::PullMode;
pub use trust::is_trusted;
pub use worktree_include::{IncludeReport, WORKTREE_INCLUDE, copy_worktree_include};
pub use worktrees::{NewWorktree, Worktree};
