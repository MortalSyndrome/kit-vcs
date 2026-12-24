//! Repository operations. Every function here works through libgit2 and never
//! shells out to `git`.

pub mod branch;
pub mod commit;
pub mod config_cmd;
pub mod diff;
pub mod doctor;
pub mod ignore;
pub mod init;
pub mod log;
pub mod maintenance;
pub mod merge;
pub mod rebase;
pub mod remote;
pub mod restore;
pub mod sequence;
pub mod stash;
pub mod status;
pub mod tag;
pub mod undo;
pub mod worktree;
