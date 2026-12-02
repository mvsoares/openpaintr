//! A file that the command line creates gets the permissions of any new file,
//! which the user's settings restrict, and an existing file is never replaced.

use std::{fs, io};

use openpaintr_engine::files::create_file;

#[test]
fn a_created_file_has_the_usual_permissions() -> io::Result<()> {
    let temp = tempfile::tempdir()?;
    let created = temp.path().join("created.png");
    create_file(&created, b"new")?;
    let usual = temp.path().join("usual.png");
    fs::File::create(&usual)?;
    assert_eq!(
        fs::metadata(&created)?.permissions(),
        fs::metadata(&usual)?.permissions()
    );
    assert_eq!(fs::read(&created)?, b"new");

    let error = create_file(&created, b"other").expect_err("exists");
    assert_eq!(error.kind(), io::ErrorKind::AlreadyExists);
    assert_eq!(fs::read(&created)?, b"new");
    Ok(())
}
