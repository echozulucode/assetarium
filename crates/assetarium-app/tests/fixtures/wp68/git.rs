//! Windows test double for the single git invocation used by catalog setup.
use std::{env, fs, path::PathBuf};

fn main() {
    let mut args = env::args_os().skip(1);
    assert_eq!(args.next().unwrap(), "init");
    assert_eq!(args.next().unwrap(), "--quiet");
    let target = PathBuf::from(args.next().unwrap());
    assert!(args.next().is_none());
    let root = env::current_exe()
        .unwrap()
        .parent()
        .unwrap()
        .parent()
        .unwrap()
        .to_owned();
    assert_eq!(
        target.canonicalize().unwrap(),
        root.join("new-catalog").canonicalize().unwrap()
    );
    fs::write(
        root.join("git-args"),
        format!("init --quiet {}", target.display()),
    )
    .unwrap();
    fs::create_dir(target.join(".git")).unwrap();
}
