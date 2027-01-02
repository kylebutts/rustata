//! `estimates save` keeps a file that Stata saved. The files here only have the start of one:
//! the live test `start_of_saved_estimates` shows that Stata starts every file with it.

use std::path::Path;

use rustata_kernel::{MemoryFs, StataSession, WorkspaceRootPolicy};

const OF_STATA: &[u8] = b"*! Stata(R) made up\n\x00\x01 {\"format\":\"rustata-ster\"}";

const FIT: &str = "set obs 20\ngenerate x = _n\ngenerate y = x + mod(_n, 3)\nregress y x\n";

/// The return code and the message of `command`.
fn run(session: &mut StataSession, command: &str) -> (i32, String) {
    match session.run_script(command) {
        Ok(_) => (0, String::new()),
        Err(err) => (err.rc(), err.to_string()),
    }
}

fn fitted(mut session: StataSession) -> StataSession {
    assert_eq!(run(&mut session, FIT).0, 0);
    session
}

/// `save` stops, says why, and leaves the active results.
fn assert_refused(session: &mut StataSession, save: &str) {
    let (rc, message) = run(session, save);
    assert_eq!(rc, 610, "{save}: {message}");
    for part in ["saved by Stata", "Erase or rename", "under a new name"] {
        assert!(message.contains(part), "{save}: {message}");
    }
    assert_eq!(
        run(session, "assert e(cmd) == \"regress\" & _b[x] < .").0,
        0
    );
}

/// A session on the disk, a confined one (the desktop app) and one without a disk (the browser).
fn sessions(dir: &Path) -> Vec<(StataSession, Option<MemoryFs>)> {
    let mut confined = StataSession::new(dir);
    confined.set_workspace_policy(WorkspaceRootPolicy::confined(dir).unwrap());
    let fs = MemoryFs::new();
    vec![
        (fitted(StataSession::new(dir)), None),
        (fitted(confined), None),
        (
            fitted(StataSession::with_memory_fs("files", fs.clone())),
            Some(fs),
        ),
    ]
}

#[test]
fn a_file_of_stata_stays_however_it_is_named() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    for (mut session, fs) in sessions(&root) {
        assert_eq!(run(&mut session, "capture mkdir \"my files\"").0, 0);
        for (file, names) in [
            (
                "fit.ster",
                &["fit", "fit.ster", "\"fit\"", "./fit", "`name'"][..],
            ),
            ("CAPS.STER", &["CAPS.STER"]),
            ("fit.est", &["fit.est"]),
            (
                "my files/a b.ster",
                &["\"my files/a b\"", "`\"my files/a b.ster\"'"],
            ),
        ] {
            let write = |bytes: &[u8]| match &fs {
                Some(fs) => fs.write_bytes(&fs.root().join(file), bytes, true, false),
                None => std::fs::write(root.join(file), bytes),
            };
            let read = || match &fs {
                Some(fs) => fs.read_bytes(&fs.root().join(file)).unwrap(),
                None => std::fs::read(root.join(file)).unwrap(),
            };
            write(OF_STATA).unwrap();
            for name in names {
                for option in ["replace", "append"] {
                    let save = format!("local name fit\nestimates save {name}, {option}");
                    assert_refused(&mut session, &save);
                    assert_eq!(read(), OF_STATA, "{save}");
                }
                let plain = format!("local name fit\nestimates save {name}");
                assert_eq!(run(&mut session, &plain).0, 602, "{name}");
                assert_eq!(read(), OF_STATA, "{name}");
            }
            // Loading it says what is wrong, and clears the active results as before.
            let (rc, message) = run(&mut session, &format!("estimates use {}", names[0]));
            assert_eq!(rc, 610, "{message}");
            assert!(message.contains("was saved by Stata"), "{message}");
            assert_eq!(run(&mut session, "assert \"`e(cmd)'\" == \"\"").0, 0);
            assert_eq!(run(&mut session, "quietly regress y x").0, 0);

            // Our own files, and files that hold nothing of Stata's.
            for other in [
                &b""[..],
                b"made up\n",
                b"*! Stata",
                b" *! Stata(R)",
                b"*! stata(R)",
            ] {
                write(other).unwrap();
                let name = names[0];
                let save = format!("estimates save {name}, replace\nestimates save {name}, append");
                assert_eq!(run(&mut session, &save), (0, String::new()));
                let load = format!("estimates use {name}, number(2)\nquietly regress y x");
                assert_eq!(run(&mut session, &load), (0, String::new()));
            }
        }
    }
}

#[cfg(unix)]
#[test]
fn links_folders_and_files_without_the_right_to_read() {
    use std::os::unix::fs::{PermissionsExt as _, symlink};

    for confined in [false, true] {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        let at = |name: &str| root.join(name);
        let mut session = StataSession::new(&root);
        if confined {
            session.set_workspace_policy(WorkspaceRootPolicy::confined(&root).unwrap());
        }
        let mut session = fitted(session);
        std::fs::write(at("target.ster"), OF_STATA).unwrap();
        symlink("target.ster", at("link.ster")).unwrap();
        for option in ["replace", "append"] {
            assert_refused(&mut session, &format!("estimates save link, {option}"));
        }
        assert!(at("link.ster").is_symlink());
        assert_eq!(std::fs::read(at("target.ster")).unwrap(), OF_STATA);

        std::fs::create_dir(at("folder.ster")).unwrap();
        assert_eq!(run(&mut session, "estimates save folder, replace").0, 603);
        assert!(at("folder.ster").is_dir());

        // Nobody can tell what is in it, so it stays. Stata stops with `r(603)` too.
        std::fs::write(at("locked.ster"), OF_STATA).unwrap();
        let allow = |mode| std::fs::Permissions::from_mode(mode);
        std::fs::set_permissions(at("locked.ster"), allow(0o000)).unwrap();
        let may_read_all = std::fs::read(at("locked.ster")).is_ok();
        let (rc, _) = run(&mut session, "estimates save locked, replace");
        assert_eq!(rc, if may_read_all { 610 } else { 603 });
        std::fs::set_permissions(at("locked.ster"), allow(0o600)).unwrap();
        assert_eq!(std::fs::read(at("locked.ster")).unwrap(), OF_STATA);
    }
}
